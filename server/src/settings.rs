use std::{collections::HashSet, io::Cursor};

use rmpv::Value;
use rusqlite::{Connection, OptionalExtension};

const SETTINGS_FEATURE: &str = "settings";

fn request_value(key: &str, value: &Value) -> Result<Option<Value>, String> {
    if value.is_nil() {
        return Ok(None);
    }
    // shortcut: field types are inferred from names until IL2CPP native type links are available.
    match key {
        "soundEnabled"
        | "autoBattleEnabled"
        | "cutinPlayEnabled"
        | "myPageBrokenEnabled"
        | "potentialMultiOpenEnabled"
            if value.is_bool() =>
        {
            Ok(Some(value.clone()))
        }
        "bgmVolume" | "seVolume" | "voiceVolume" => match value {
            Value::F32(number) if number.is_finite() => Ok(Some(value.clone())),
            Value::F64(number) if number.is_finite() => Ok(Some(value.clone())),
            _ => Err(format!("invalid {key}")),
        },
        "battleSpeed"
        | "enabledBattleControlStatus"
        | "disabledBattleControlStatus"
        | "weaponAutoSaleTarget"
        | "armorAutoSaleTarget"
        | "analyzedRecipeAutoSaleTarget"
        | "enabledAdvControlStatus"
        | "disabledAdvControlStatus"
        | "advWindowOpacity" => value
            .as_i64()
            .filter(|number| i32::try_from(*number).is_ok())
            .map(|_| Some(value.clone()))
            .ok_or_else(|| format!("invalid {key}")),
        _ => Err(format!("unsupported settings field: {key}")),
    }
}

fn numeric_string(value: &Value, key: &str) -> Result<String, String> {
    match (key, value) {
        (
            "soundEnabled"
            | "autoBattleEnabled"
            | "cutinPlayEnabled"
            | "myPageBrokenEnabled"
            | "potentialMultiOpenEnabled",
            Value::Boolean(enabled),
        ) => Ok(if *enabled { "1" } else { "0" }.to_owned()),
        ("bgmVolume" | "seVolume" | "voiceVolume", Value::F32(number)) if number.is_finite() => {
            Ok(number.to_string())
        }
        ("bgmVolume" | "seVolume" | "voiceVolume", Value::F64(number)) if number.is_finite() => {
            Ok(number.to_string())
        }
        (
            "battleSpeed"
            | "battleControlStatus"
            | "advControlStatus"
            | "enabledBattleControlStatus"
            | "disabledBattleControlStatus"
            | "weaponAutoSaleTarget"
            | "armorAutoSaleTarget"
            | "analyzedRecipeAutoSaleTarget"
            | "enabledAdvControlStatus"
            | "disabledAdvControlStatus"
            | "advWindowOpacity",
            Value::Integer(number),
        ) => number
            .as_i64()
            .filter(|number| i32::try_from(*number).is_ok())
            .map(|number| number.to_string())
            .ok_or_else(|| format!("invalid saved {key}")),
        _ => Err(format!("invalid saved {key}")),
    }
}

/// Merges the client's nullable SettingsChange fields into this player's saved settings.
pub fn update(db: &mut Connection, player_id: i64, request: &Value) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let pairs = request.as_map().ok_or("invalid SettingsChange request")?;
    let mut seen = HashSet::new();
    let mut patch = Vec::new();
    for (key, value) in pairs {
        let key = key.as_str().ok_or("invalid SettingsChange key")?;
        if !seen.insert(key) {
            return Err(format!("duplicate SettingsChange field: {key}"));
        }
        if matches!(
            key,
            "loginSessionToken"
                | "supportDataFormat"
                | "platformType"
                | "ipAddress"
                | "fetchPolicy"
        ) {
            continue;
        }
        if let Some(value) = request_value(key, value)? {
            patch.push((key.to_owned(), value));
        }
    }
    if patch.is_empty() {
        return Ok(Value::Map(Vec::new()));
    }

    let tx = db.transaction().map_err(|e| e.to_string())?;
    let saved: Option<Vec<u8>> = tx
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature=?2",
            rusqlite::params![player_id, SETTINGS_FEATURE],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let mut fields = match saved {
        Some(bytes) => {
            match rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())? {
                Value::Map(fields) => fields,
                _ => return Err("invalid saved settings map".into()),
            }
        }
        None => Vec::new(),
    };
    let mut stored_keys = HashSet::new();
    for (key, _) in &fields {
        let key = key.as_str().ok_or("invalid saved settings key")?;
        if !stored_keys.insert(key) {
            return Err(format!("duplicate saved settings field: {key}"));
        }
    }
    for (key, value) in patch {
        if let Some((_, saved)) = fields
            .iter_mut()
            .find(|(name, _)| name.as_str() == Some(key.as_str()))
        {
            *saved = value;
        } else {
            fields.push((Value::from(key), value));
        }
    }
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &Value::Map(fields)).map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(?1,?2,?3)
         ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
        rusqlite::params![player_id, SETTINGS_FEATURE, bytes],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(Value::Map(Vec::new()))
}

/// Builds SettingsFetch from the contract, applying saved fields and defaulting untouched settings.
pub fn fetch(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let fields = contracts
        .get("/api/SettingsFetch")
        .and_then(|value| value.get("fields"))
        .and_then(|value| value.get("data"))
        .and_then(|value| value.get("fields"))
        .and_then(serde_json::Value::as_object)
        .ok_or("missing SettingsFetch contract")?;
    let saved: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature=?2",
            rusqlite::params![player_id, SETTINGS_FEATURE],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let saved = match saved {
        Some(bytes) => {
            match rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())? {
                Value::Map(fields) => fields,
                _ => return Err("invalid saved settings map".into()),
            }
        }
        None => Vec::new(),
    };
    let mut data = Vec::with_capacity(fields.len());
    for (name, spec) in fields {
        if spec.get("type").and_then(serde_json::Value::as_str) != Some("numeric_string") {
            return Err(format!("unsupported SettingsFetch field: {name}"));
        }
        let value = if name == "ownerUniqueId" {
            player_id.to_string()
        } else if name == "settingsUniqueId" {
            if saved.is_empty() {
                "0".to_owned()
            } else {
                "1".to_owned()
            }
        } else {
            // shortcut: fetch has one status per client pair; use disabled until a selector is exposed.
            let saved_name = match name.as_str() {
                "advControlStatus" => "disabledAdvControlStatus",
                "battleControlStatus" => "disabledBattleControlStatus",
                _ => name.as_str(),
            };
            match saved
                .iter()
                .find(|(key, _)| key.as_str() == Some(saved_name))
            {
                Some((_, value)) => numeric_string(value, saved_name)?,
                None => "0".to_owned(),
            }
        };
        data.push((Value::from(name.as_str()), Value::from(value)));
    }
    Ok(Value::Map(vec![(Value::from("data"), Value::Map(data))]))
}
