use base64::{engine::general_purpose::URL_SAFE, Engine};
use rmpv::Value;
use rusqlite::Connection;
use rusqlite::OptionalExtension;
use serde_json::Value as Schema;

fn value(schema: &Schema, field: &str, name: &str, tutorial: i64) -> Result<Value, String> {
    Ok(
        match schema["type"].as_str().ok_or("invalid field schema")? {
            "map" => {
                let fields = schema["fields"].as_object().ok_or("invalid map schema")?;
                Value::Map(
                    fields
                        .iter()
                        .map(|(key, spec)| {
                            Ok((Value::from(key.clone()), value(spec, key, name, tutorial)?))
                        })
                        .collect::<Result<_, String>>()?,
                )
            }
            "header" => Value::Array(
                schema["fields"]
                    .as_array()
                    .ok_or("invalid header")?
                    .iter()
                    .map(|v| {
                        v.as_str()
                            .map(Value::from)
                            .ok_or("invalid header field".to_owned())
                    })
                    .collect::<Result<_, _>>()?,
            ),
            "array" => Value::Array(Vec::new()),
            "numeric_string" => Value::from(match field {
                "ownerUniqueId" | "userSearchId" | "userLevelId" | "lastUsedPartyUniqueId" => {
                    "1".to_owned()
                }
                "tutorialStep" => tutorial.to_string(),
                "bp" => "10".to_owned(),
                _ => "0".to_owned(),
            }),
            "string" => Value::from(if field == "userName" { name } else { "" }),
            "int" => Value::from(0),
            "float" => Value::F64(0.0),
            "bool" => Value::Boolean(false),
            "binary" => Value::Binary(Vec::new()),
            "nil" => Value::Nil,
            _ => return Err("unsupported field schema".into()),
        },
    )
}

pub fn build(db: &Connection, contracts: &Schema, path: &str) -> Result<Value, String> {
    let schema = contracts.get(path).ok_or("unknown endpoint")?;
    // shortcut: Fetch schemas describe only the empty local state until each subsystem is implemented.
    if !path.starts_with("/api/") || !path.ends_with("Fetch") {
        return Err("unsupported endpoint".into());
    }
    let (name, tutorial): (String, i64) = db
        .query_row(
            "SELECT name,tutorial_step FROM players WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| e.to_string())?;
    let mut response = value(schema, "", &name, tutorial)?;
    if path == "/api/MainQuestProgressFetch" {
        let mut query = db
            .prepare("SELECT episode_id,status FROM quest_progress WHERE player_id=1 ORDER BY episode_id")
            .map_err(|e| e.to_string())?;
        let rows = query
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .map_err(|e| e.to_string())?;
        let mut data = Vec::new();
        for row in rows {
            let (episode, status) = row.map_err(|e| e.to_string())?;
            data.push(Value::Array(vec![
                Value::from(episode.to_string()),
                Value::from("1"),
                Value::from(episode.to_string()),
                Value::from(status.to_string()),
            ]));
        }
        if let Value::Map(ref mut entries) = response {
            if let Some((_, value)) = entries
                .iter_mut()
                .find(|(k, _)| k.as_str() == Some("episodeDatas"))
            {
                *value = Value::Array(data);
            }
        }
    }
    if path == "/api/AliasListFetch" {
        let mut query = db.prepare("SELECT alias_id,amount,looked FROM player_aliases WHERE player_id=1 ORDER BY alias_id").map_err(|e| e.to_string())?;
        let rows = query
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut data = Vec::new();
        for row in rows {
            let (id, amount, looked) = row.map_err(|e| e.to_string())?;
            data.push(Value::Array(vec![
                Value::from(id.to_string()),
                Value::from("1"),
                Value::from(id.to_string()),
                Value::from(amount.to_string()),
                Value::from(looked.to_string()),
            ]));
        }
        if let Value::Map(ref mut entries) = response {
            if let Some((_, value)) = entries
                .iter_mut()
                .find(|(k, _)| k.as_str() == Some("datas"))
            {
                *value = Value::Array(data);
            }
        }
    }
    if path == "/api/OwnerInfoFetch" {
        let (ap, max_ap, updated, units): (i64, i64, i64, i64) = db.query_row(
            "SELECT ap,max_ap,ap_updated_at,(SELECT count(*) FROM units WHERE player_id=1) FROM players WHERE id=1", [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        ).map_err(|e| e.to_string())?;
        if ap < 0 || max_ap < 0 || updated < 0 {
            return Err("invalid player AP".into());
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs();
        let now = i64::try_from(now).map_err(|e| e.to_string())?;
        let restored = if ap < max_ap && updated != 0 {
            (now.saturating_sub(updated).max(0) / 180).min(max_ap - ap)
        } else {
            0
        };
        let current = ap.checked_add(restored).ok_or("AP overflow")?;
        let recovery_time = updated.saturating_add(restored * 180);
        if let Value::Map(ref mut entries) = response {
            if let Some((_, Value::Map(fields))) =
                entries.iter_mut().find(|(k, _)| k.as_str() == Some("data"))
            {
                for (key, val) in fields {
                    match key.as_str() {
                        Some("ap") => *val = Value::from(current.to_string()),
                        Some("lastApRecoveryTime") => *val = Value::from(recovery_time),
                        Some("havingUnitCount") => *val = Value::from(units.to_string()),
                        _ => {}
                    }
                }
            }
        }
    }
    if path == "/api/OwnerRecordInfoFetch" {
        let (changes, status): (i64, i64) = db
            .query_row(
                "SELECT name_change_count,owner_status FROM players WHERE id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|e| e.to_string())?;
        let skipped: Option<Vec<u8>> = db.query_row("SELECT value FROM player_features WHERE player_id=1 AND feature='information_skip'",[],|r| r.get(0)).optional().map_err(|e| e.to_string())?;
        if let Value::Map(ref mut entries) = response {
            if let Some((_, Value::Map(fields))) =
                entries.iter_mut().find(|(k, _)| k.as_str() == Some("data"))
            {
                for (key, val) in fields {
                    match key.as_str() {
                        Some("userNameChangeCount") => *val = Value::from(changes.to_string()),
                        Some("ownerStatus") => *val = Value::from(status.to_string()),
                        Some("todaySkipInformationVisualIdCsv") => {
                            *val = Value::from(
                                String::from_utf8_lossy(skipped.as_deref().unwrap_or_default())
                                    .to_string(),
                            )
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    if path == "/api/ApFlowerPersonalInfoFetch" {
        let exists = db
            .query_row(
                "SELECT 1 FROM player_features WHERE player_id=1 AND feature='ap_flower'",
                [],
                |_| Ok(()),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .is_some();
        if exists {
            if let Value::Map(ref mut entries) = response {
                if let Some((_, Value::Map(fields))) =
                    entries.iter_mut().find(|(k, _)| k.as_str() == Some("data"))
                {
                    for (key, val) in fields {
                        if matches!(key.as_str(), Some("personalUniqueId") | Some("level")) {
                            *val = Value::from("1");
                        }
                    }
                }
            }
        }
    }
    if path == "/api/MissionSituationSaveInfoFetch" || path == "/api/MenuSituationSaveInfoFetch" {
        let feature = if path == "/api/MissionSituationSaveInfoFetch" {
            "mission_situation"
        } else {
            "menu_situation"
        };
        let saved: Option<Vec<u8>> = db
            .query_row(
                "SELECT value FROM player_features WHERE player_id=1 AND feature=?1",
                [feature],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(saved) = saved {
            if let Value::Map(ref mut entries) = response {
                if let Some((_, Value::Map(fields))) =
                    entries.iter_mut().find(|(k, _)| k.as_str() == Some("data"))
                {
                    for (key, val) in fields {
                        if key.as_str() == Some("encodedBinary") {
                            *val = Value::from(URL_SAFE.encode(&saved).replace('=', "."));
                        }
                        if matches!(
                            key.as_str(),
                            Some("saveUniqueId") | Some("menuSituationSaveUniqueId")
                        ) {
                            *val = Value::from("1");
                        }
                    }
                }
            }
        }
    }
    if path == "/api/MissionProgressListFetch" {
        let mut query = db.prepare("SELECT mission_id,progress_rate FROM mission_progress WHERE player_id=1 ORDER BY mission_id").map_err(|e| e.to_string())?;
        let rows = query
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)))
            .map_err(|e| e.to_string())?;
        let mut data = Vec::new();
        for row in rows {
            let (id, rate) = row.map_err(|e| e.to_string())?;
            data.push(Value::Array(vec![
                Value::from(id.to_string()),
                Value::from("1"),
                Value::from(id.to_string()),
                Value::from("0"),
                Value::from("0"),
                Value::from(rate.to_string()),
                Value::from(0),
            ]));
        }
        if let Value::Map(ref mut entries) = response {
            if let Some((_, value)) = entries
                .iter_mut()
                .find(|(k, _)| k.as_str() == Some("datas"))
            {
                *value = Value::Array(data);
            }
        }
    }
    if path == "/api/UnitListFetch" {
        let mut query = db
            .prepare("SELECT id,unit_id,level FROM units WHERE player_id=1 ORDER BY id")
            .map_err(|e| e.to_string())?;
        let rows = query
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut data = Vec::new();
        for row in rows {
            let (id, unit, level) = row.map_err(|e| e.to_string())?;
            data.push(Value::Array(vec![
                Value::from(id.to_string()),
                Value::from("1"),
                Value::from(unit.to_string()),
                Value::from(level.to_string()),
                Value::from("0"),
                Value::from("0"),
                Value::from(0),
                Value::from("1"),
                Value::from("0"),
                Value::from("1"),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
            ]));
        }
        if let Value::Map(ref mut entries) = response {
            if let Some((_, v)) = entries
                .iter_mut()
                .find(|(k, _)| k.as_str() == Some("datas"))
            {
                *v = Value::Array(data);
            }
        }
    } else if path == "/api/PartyListFetch" {
        let mut query = db
            .prepare("SELECT id,name,category,unit_id FROM parties WHERE player_id=1 ORDER BY id")
            .map_err(|e| e.to_string())?;
        let rows = query
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut data = Vec::new();
        for row in rows {
            let (id, name, category, unit) = row.map_err(|e| e.to_string())?;
            let mut record = vec![
                Value::from(id.to_string()),
                Value::from("1"),
                Value::from(category.to_string()),
                Value::from(name),
            ];
            for position in 0..6 {
                record.push(Value::from(if position == 0 {
                    unit.unwrap_or(0).to_string()
                } else {
                    "0".to_owned()
                }));
                record.push(Value::from("0"));
                record.push(Value::from("0"));
            }
            record.extend((0..4).map(|_| Value::from("0")));
            data.push(Value::Array(record));
        }
        if let Value::Map(ref mut entries) = response {
            if let Some((_, v)) = entries
                .iter_mut()
                .find(|(k, _)| k.as_str() == Some("datas"))
            {
                *v = Value::Array(data);
            }
        }
    }
    Ok(response)
}
