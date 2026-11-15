use base64::{engine::general_purpose::URL_SAFE, Engine};
use rmpv::Value;
use rusqlite::Connection;
use rusqlite::OptionalExtension;
use serde_json::Value as Schema;
use std::collections::BTreeSet;
use std::io::Cursor;

fn completed_sub_tutorials(db: &Connection) -> Result<String, String> {
    let data: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name='sutm'",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let value = rmpv::decode::read_value(&mut Cursor::new(data)).map_err(|e| e.to_string())?;
    let rows = value.as_array().ok_or("invalid sub-tutorial master")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing sub-tutorial header")?;
    let index = header
        .iter()
        .position(|v| v.as_str() == Some("subTutorialId"))
        .ok_or("missing sub-tutorial id")?;
    let mut ids = BTreeSet::new();
    for row in rows.iter().skip(1) {
        let field = row
            .as_array()
            .and_then(|r| r.get(index))
            .ok_or("invalid sub-tutorial row")?;
        let id = field
            .as_i64()
            .or_else(|| field.as_str().and_then(|v| v.parse().ok()))
            .filter(|v| *v > 0)
            .ok_or("invalid sub-tutorial id")?;
        ids.insert(id);
    }
    Ok(ids
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(","))
}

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
    build_for_owner(db, contracts, path, 1)
}

pub fn build_for_owner(
    db: &Connection,
    contracts: &Schema,
    path: &str,
    owner_id: i64,
) -> Result<Value, String> {
    let schema = contracts.get(path).ok_or("unknown endpoint")?;
    if matches!(
        path,
        "/api/BoxGachaBuyRecordFetch"
            | "/api/GachaBuyRecordFetch"
            | "/api/GachaPickUpFetch"
            | "/api/GachaPointListFetch"
            | "/api/GachaSimulationProgressFetch"
            | "/api/GachaTicketListFetch"
    ) {
        return crate::gacha::progress(db, contracts, path, 1);
    }
    // shortcut: Fetch schemas describe only the empty local state until each subsystem is implemented.
    if !path.starts_with("/api/") || !path.ends_with("Fetch") {
        return Err("unsupported endpoint".into());
    }
    let (name, tutorial): (String, i64) = db
        .query_row(
            "SELECT name,tutorial_step FROM players WHERE id=?1",
            [if path == "/api/OwnerInfoFetch" {
                owner_id
            } else {
                1
            }],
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
    if path == "/api/MyPageBackgroundListFetch" {
        let mut query = db
            .prepare(
                "SELECT id,background_id FROM player_backgrounds WHERE player_id=1 ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let rows = query
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            .map_err(|e| e.to_string())?;
        let mut data = Vec::new();
        for row in rows {
            let (id, background) = row.map_err(|e| e.to_string())?;
            data.push(Value::Array(vec![
                Value::from(id.to_string()),
                Value::from("1"),
                Value::from(background.to_string()),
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
        let user_level = crate::player_progress::current_user_level(db, owner_id)?;
        db.execute(
            "UPDATE players SET max_ap=?1 WHERE id=?2 AND max_ap<>?1",
            rusqlite::params![user_level.max_ap, owner_id],
        )
        .map_err(|error| error.to_string())?;
        let (ap, max_ap, updated, units, background, stones, money): (i64, i64, i64, i64, i64, i64, i64) = db.query_row(
            "SELECT ap,max_ap,ap_updated_at,(SELECT count(*) FROM units WHERE player_id=?1),selected_background_id,free_stones,game_money FROM players WHERE id=?1", [owner_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        ).map_err(|e| e.to_string())?;
        if ap < 0 || max_ap < 0 || updated < 0 {
            return Err("invalid player AP".into());
        }
        let experience: Option<Vec<u8>> = db
            .query_row(
                "SELECT value FROM player_features WHERE player_id=?1 AND feature='user_experience'",
                [owner_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let experience = experience
            .map(|bytes| {
                std::str::from_utf8(&bytes)
                    .map_err(|e| e.to_string())?
                    .parse::<i64>()
                    .map_err(|e| e.to_string())
            })
            .transpose()?
            .unwrap_or(0);
        if experience < 0 {
            return Err("invalid user experience".into());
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
        let (selected_alias, selected_alias_count) = crate::alias::settings(db, owner_id)?;
        let guild_id = crate::guild_organize::fetch_belonging_guild_unique_id(db, owner_id)?;
        let bp = crate::items::current_bp(db, owner_id)?;
        let galleries: i64 = db
            .query_row(
                "SELECT count(*) FROM player_galleries WHERE player_id=?1",
                [owner_id],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if let Value::Map(ref mut entries) = response {
            if let Some((_, Value::Map(fields))) =
                entries.iter_mut().find(|(k, _)| k.as_str() == Some("data"))
            {
                for (key, val) in fields {
                    match key.as_str() {
                        Some("ownerUniqueId" | "userSearchId") => {
                            *val = Value::from(owner_id.to_string())
                        }
                        // shortcut: last used party is not stored; use zero for other owners until tracked.
                        Some("lastUsedPartyUniqueId") if owner_id != 1 => *val = Value::from("0"),
                        Some("ap") => *val = Value::from(current.to_string()),
                        Some("bp") => *val = Value::from(bp.to_string()),
                        Some("freePaymentStoneCount") => *val = Value::from(stones.to_string()),
                        Some("gameMoneyCount") => *val = Value::from(money.to_string()),
                        Some("belongingGuildUniqueId") => *val = Value::from(guild_id.clone()),
                        Some("settingsAliasId") => *val = Value::from(selected_alias.to_string()),
                        Some("settingsAliasCount") => {
                            *val = Value::from(selected_alias_count.to_string())
                        }
                        Some("userExperience") => *val = Value::from(experience.to_string()),
                        Some("userLevelId") => *val = Value::from(user_level.level_id.to_string()),
                        Some("lastApRecoveryTime") => *val = Value::from(recovery_time),
                        Some("havingUnitCount") => *val = Value::from(units.to_string()),
                        Some("havingGalleryCount") => *val = Value::from(galleries.to_string()),
                        Some("selectedMyPageBackgroundUniqueId") => {
                            *val = Value::from(background.to_string())
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    if path == "/api/OwnerRecordInfoFetch" {
        let sub_tutorials = if tutorial >= 10000 {
            Some(completed_sub_tutorials(db)?)
        } else {
            None
        };
        let (changes, status, last_episode): (i64, i64, i64) = db
            .query_row(
                "SELECT name_change_count,owner_status,last_played_episode FROM players WHERE id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|e| e.to_string())?;
        let skipped: Option<Vec<u8>> = db.query_row("SELECT value FROM player_features WHERE player_id=1 AND feature='information_skip'",[],|r| r.get(0)).optional().map_err(|e| e.to_string())?;
        let scenes: Option<Vec<u8>> = db
            .query_row(
                "SELECT value FROM player_features WHERE player_id=1 AND feature='scene_changes'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Value::Map(ref mut entries) = response {
            if let Some((_, Value::Map(fields))) =
                entries.iter_mut().find(|(k, _)| k.as_str() == Some("data"))
            {
                for (key, val) in fields {
                    match key.as_str() {
                        Some("sceneChangeSceneIdCsv") => {
                            *val = Value::from(
                                String::from_utf8_lossy(scenes.as_deref().unwrap_or_default())
                                    .to_string(),
                            )
                        }
                        Some("readSubTutorialIdCsv") if sub_tutorials.is_some() => {
                            *val = Value::from(sub_tutorials.clone().unwrap_or_default())
                        }
                        Some("lastPlayedMainQuestEpisodeId") => {
                            *val = Value::from(last_episode.to_string())
                        }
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
                Value::from(if crate::mission::reward_received(db, 1, id)? {
                    "1"
                } else {
                    "0"
                }),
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

/// Builds a roster response for one player and keeps pre-existing unit instances not represented in the master snapshot.
pub fn preserve_existing_units(
    db: &Connection,
    path: &str,
    player_id: i64,
    mut response: Value,
) -> Result<Value, String> {
    if path != "/api/UnitListFetch" {
        return Ok(response);
    }
    let header: Vec<String> = response
        .as_map()
        .and_then(|entries| {
            entries
                .iter()
                .find(|(key, _)| key.as_str() == Some("header"))
        })
        .and_then(|(_, value)| value.as_array())
        .ok_or("missing roster response header")?
        .iter()
        .map(|field| {
            field
                .as_str()
                .map(str::to_owned)
                .ok_or("invalid roster response field".to_owned())
        })
        .collect::<Result<_, _>>()?;
    let column = |name: &str| {
        header
            .iter()
            .position(|field| field == name)
            .ok_or_else(|| format!("missing roster response field: {name}"))
    };
    let unique_index = column("unitUniqueId")?;
    let owner_index = column("ownerUniqueId")?;
    let unit_index = column("unitId")?;
    let level_index = column("unitLevelId")?;
    let Value::Map(entries) = &mut response else {
        return Err("invalid roster response".into());
    };
    let rows = match entries
        .iter_mut()
        .find(|(key, _)| key.as_str() == Some("datas"))
    {
        Some((_, Value::Array(rows))) => rows,
        _ => return Err("missing roster response rows".into()),
    };
    let mut seen: std::collections::HashSet<String> = rows
        .iter()
        .filter_map(|row| {
            row.as_array()?
                .get(unique_index)?
                .as_str()
                .map(str::to_owned)
        })
        .collect();
    let mut query = db
        .prepare("SELECT id,unit_id,level FROM units WHERE player_id=?1 ORDER BY id")
        .map_err(|e| e.to_string())?;
    let units = query
        .query_map([player_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    for unit in units {
        let (id, unit_id, level) = unit.map_err(|e| e.to_string())?;
        let unique_id = id.to_string();
        if !seen.insert(unique_id.clone()) {
            continue;
        }
        let unit_id_text = unit_id.to_string();
        let template = rows
            .iter()
            .find(|row| {
                row.as_array()
                    .and_then(|values| values.get(unit_index))
                    .and_then(Value::as_str)
                    == Some(unit_id_text.as_str())
            })
            .and_then(Value::as_array)
            .cloned();
        let mut tuple = match template {
            Some(tuple) => tuple,
            None => header
                .iter()
                .map(|field| match field.as_str() {
                    "unitUniqueId" => Ok(Value::from(unique_id.clone())),
                    "ownerUniqueId" => Ok(Value::from(player_id.to_string())),
                    "unitId" => Ok(Value::from(unit_id.to_string())),
                    "unitLevelId" => Ok(Value::from(level.to_string())),
                    "acquiredTime" => Ok(Value::from(0)),
                    "obtainedCount" => Ok(Value::from("1")),
                    "bondsLevel" => Ok(Value::from("1")),
                    "experience" | "limitBreakCount" | "spiritGrade" | "bondsExperience"
                    | "rebornUnitId" | "mindGrade" | "iconUpdated" => Ok(Value::from("0")),
                    _ => Err(format!("unsupported roster response field: {field}")),
                })
                .collect::<Result<Vec<_>, _>>()?,
        };
        if tuple.len() != header.len() {
            return Err("invalid roster unit row".into());
        }
        tuple[unique_index] = Value::from(unique_id);
        tuple[owner_index] = Value::from(player_id.to_string());
        tuple[level_index] = Value::from(level.to_string());
        rows.push(Value::Array(tuple));
    }
    Ok(response)
}
