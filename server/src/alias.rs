use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension};

const SETTINGS_ALIAS_ID: &str = "settings_alias_id";

fn unique_id(request: &Value, field: &str) -> Result<i64, String> {
    let fields = request.as_map().ok_or("invalid alias request")?;
    let mut values = fields.iter().filter(|(key, _)| key.as_str() == Some(field));
    let (_, value) = values.next().ok_or_else(|| format!("missing {field}"))?;
    if values.next().is_some() {
        return Err(format!("duplicate {field}"));
    }
    value
        .as_i64()
        .filter(|id| *id > 0)
        .ok_or_else(|| format!("invalid {field}"))
}

pub fn change(db: &mut Connection, player_id: i64, request: &Value) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let alias_id = unique_id(request, "aliasUniqueId")?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let amount: Option<i64> = tx
        .query_row(
            "SELECT amount FROM player_aliases WHERE player_id=?1 AND alias_id=?2",
            params![player_id, alias_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if !amount.is_some_and(|amount| amount > 0) {
        return Err("alias not owned".into());
    }
    tx.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(?1,?2,?3)
         ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
        params![
            player_id,
            SETTINGS_ALIAS_ID,
            alias_id.to_string().into_bytes()
        ],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(Value::Map(Vec::new()))
}

pub fn settings(db: &Connection, player_id: i64) -> Result<(i64, i64), String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let selected: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature=?2",
            params![player_id, SETTINGS_ALIAS_ID],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some(selected) = selected else {
        return Ok((0, 0));
    };
    let alias_id = std::str::from_utf8(&selected)
        .map_err(|_| "invalid saved alias selection")?
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or("invalid saved alias selection")?;
    let amount: i64 = db
        .query_row(
            "SELECT amount FROM player_aliases WHERE player_id=?1 AND alias_id=?2",
            params![player_id, alias_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or("selected alias is missing")?;
    if amount < 0 {
        return Err("invalid selected alias amount".into());
    }
    Ok((alias_id, amount))
}

pub fn look(db: &mut Connection, player_id: i64, request: &Value) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let fields = request.as_map().ok_or("invalid alias request")?;
    let mut values = fields
        .iter()
        .filter(|(key, _)| key.as_str() == Some("aliasUniqueIds"));
    let (_, ids) = values.next().ok_or("missing aliasUniqueIds")?;
    if values.next().is_some() {
        return Err("duplicate aliasUniqueIds".into());
    }
    let ids = ids
        .as_array()
        .ok_or("invalid aliasUniqueIds")?
        .iter()
        .map(|value| {
            value
                .as_i64()
                .filter(|id| *id > 0)
                .ok_or_else(|| "invalid aliasUniqueIds value".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;

    let tx = db.transaction().map_err(|e| e.to_string())?;
    for id in ids {
        tx.execute(
            "UPDATE player_aliases SET looked=1 WHERE player_id=?1 AND alias_id=?2",
            params![player_id, id],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(Value::Map(Vec::new()))
}
