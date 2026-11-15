use std::collections::{HashMap, HashSet};
use std::io::Cursor;

use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension, Transaction};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RewardGrant {
    pub mission_id: i64,
    pub reward_kind: i64,
    pub reward_id: i64,
    pub amount: i64,
}

pub fn receive(
    db: &mut Connection,
    player_id: i64,
    mission_ids: &[i64],
) -> Result<Vec<RewardGrant>, String> {
    if player_id <= 0 || mission_ids.is_empty() {
        return Err("invalid mission reward request".into());
    }
    let mut requested = HashSet::new();
    for &mission_id in mission_ids {
        if mission_id <= 0 || !requested.insert(mission_id) {
            return Err("invalid or duplicate mission id".into());
        }
    }

    let tx = db.transaction().map_err(|e| e.to_string())?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS mission_reward_receipts (
            player_id INTEGER NOT NULL REFERENCES players(id),
            mission_id INTEGER NOT NULL,
            PRIMARY KEY(player_id, mission_id)
        )",
    )
    .map_err(|e| e.to_string())?;
    let rewards = master_rewards(&tx, &requested)?;
    let mut granted = Vec::with_capacity(mission_ids.len());
    for &mission_id in mission_ids {
        let inserted = tx
            .execute(
                "INSERT OR IGNORE INTO mission_reward_receipts(player_id, mission_id)
                 VALUES(?1, ?2)",
                params![player_id, mission_id],
            )
            .map_err(|e| e.to_string())?;
        if inserted == 0 {
            continue;
        }

        let progress: Option<f64> = tx
            .query_row(
                "SELECT progress_rate FROM mission_progress
                 WHERE player_id=?1 AND mission_id=?2",
                params![player_id, mission_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if !progress.is_some_and(|rate| rate.is_finite() && rate >= 1.0) {
            return Err(format!("mission {mission_id} is not complete"));
        }

        let reward = rewards
            .get(&mission_id)
            .ok_or_else(|| format!("mission {mission_id} not found in master data"))?;
        apply_reward(&tx, player_id, reward)?;
        granted.push(reward.clone());
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(granted)
}

pub fn reward_received(db: &Connection, player_id: i64, mission_id: i64) -> Result<bool, String> {
    if player_id <= 0 || mission_id <= 0 {
        return Err("invalid mission reward receipt key".into());
    }
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM sqlite_master
                WHERE type='table' AND name='mission_reward_receipts'
            )",
            [],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !exists {
        return Ok(false);
    }
    db.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM mission_reward_receipts
            WHERE player_id=?1 AND mission_id=?2
        )",
        params![player_id, mission_id],
        |row| row.get(0),
    )
    .map_err(|e| e.to_string())
}

pub fn fetch_progress(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid mission progress owner".into());
    }
    let header = contracts
        .get("/api/MissionProgressListFetch")
        .and_then(|schema| schema.get("fields"))
        .and_then(|fields| fields.get("header"))
        .and_then(|header| header.get("fields"))
        .and_then(serde_json::Value::as_array)
        .ok_or("mission progress schema missing header")?
        .iter()
        .map(|field| {
            field
                .as_str()
                .map(Value::from)
                .ok_or_else(|| "invalid mission progress header field".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut query = db
        .prepare(
            "SELECT mission_id,progress_rate FROM mission_progress
             WHERE player_id=?1 ORDER BY mission_id",
        )
        .map_err(|error| error.to_string())?;
    let rows = query
        .query_map([player_id], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, f64>(1)?))
        })
        .map_err(|error| error.to_string())?;
    let mut data = Vec::new();
    for row in rows {
        let (mission_id, progress_rate) = row.map_err(|error| error.to_string())?;
        data.push(Value::Array(vec![
            Value::from(mission_id.to_string()),
            Value::from(player_id.to_string()),
            Value::from(mission_id.to_string()),
            Value::from(if reward_received(db, player_id, mission_id)? {
                "1"
            } else {
                "0"
            }),
            Value::from("0"),
            Value::from(progress_rate.to_string()),
            Value::from(0),
        ]));
    }
    Ok(Value::Map(vec![
        (Value::from("header"), Value::Array(header)),
        (Value::from("datas"), Value::Array(data)),
    ]))
}

fn master_rewards(
    db: &Connection,
    requested: &HashSet<i64>,
) -> Result<HashMap<i64, RewardGrant>, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name='mim'",
            [],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let rows = rmpv::decode::read_value(&mut Cursor::new(bytes))
        .map_err(|_| "invalid mission master data")?
        .as_array()
        .cloned()
        .ok_or("invalid mission master rows")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing mission master header")?;
    let mut fields = HashMap::new();
    for (index, value) in header.iter().enumerate() {
        let name = value.as_str().ok_or("invalid mission master field")?;
        if fields.insert(name, index).is_some() {
            return Err("duplicate mission master field".into());
        }
    }
    let index = |name| {
        fields
            .get(name)
            .copied()
            .ok_or_else(|| format!("missing mission master field: {name}"))
    };
    let (id_index, kind_index, reward_id_index, amount_index) = (
        index("missionId")?,
        index("rewardKind")?,
        index("rewardId")?,
        index("rewardAmount")?,
    );
    let mut rewards = HashMap::new();
    for row in rows.iter().skip(1) {
        let values = row.as_array().ok_or("invalid mission master row")?;
        if values.len() != header.len() {
            return Err("invalid mission master row length".into());
        }
        let mission_id = integer(&values[id_index], "missionId")?;
        if !requested.contains(&mission_id) {
            continue;
        }
        let grant = RewardGrant {
            mission_id,
            reward_kind: integer(&values[kind_index], "rewardKind")?,
            reward_id: integer(&values[reward_id_index], "rewardId")?,
            amount: integer(&values[amount_index], "rewardAmount")?,
        };
        if rewards.insert(mission_id, grant).is_some() {
            return Err(format!("duplicate mission master ID: {mission_id}"));
        }
    }
    if requested.iter().any(|id| !rewards.contains_key(id)) {
        return Err("mission id missing from master data".into());
    }
    Ok(rewards)
}

fn integer(value: &Value, field: &str) -> Result<i64, String> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
        .ok_or_else(|| format!("invalid mission master {field}"))
}

fn background_exists(db: &Connection, background_id: i64) -> Result<(), String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name='mypbgm'",
            [],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    let rows = rmpv::decode::read_value(&mut Cursor::new(bytes))
        .map_err(|_| "invalid MyPage background master data")?
        .as_array()
        .cloned()
        .ok_or("invalid MyPage background master rows")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing MyPage background master header")?;
    let index = header
        .iter()
        .position(|field| field.as_str() == Some("myPageBackgroundId"))
        .ok_or("missing MyPage background master ID")?;
    let mut found = false;
    for row in rows.iter().skip(1) {
        let values = row
            .as_array()
            .ok_or("invalid MyPage background master row")?;
        if values.len() != header.len() {
            return Err("invalid MyPage background master row length".into());
        }
        if integer(&values[index], "myPageBackgroundId")? == background_id {
            if found {
                return Err(format!(
                    "duplicate MyPage background master ID: {background_id}"
                ));
            }
            found = true;
        }
    }
    if found {
        Ok(())
    } else {
        Err(format!(
            "myPageBackgroundId {background_id} not found in master data"
        ))
    }
}

fn apply_reward(tx: &Transaction<'_>, player_id: i64, reward: &RewardGrant) -> Result<(), String> {
    if reward.amount <= 0 {
        return Err("invalid mission reward amount".into());
    }
    match (reward.reward_kind, reward.reward_id) {
        (2, id) if id > 0 => {
            crate::equipment::grant_equipment(tx, player_id, id, reward.amount)?;
        }
        (5, id) if id > 0 => {
            crate::equipment::grant_rune(tx, player_id, id, reward.amount)?;
        }
        (3, 0) | (13, 0) => {
            let error = if reward.reward_kind == 3 {
                "mission money balance"
            } else {
                "mission stone balance"
            };
            let sql = if reward.reward_kind == 3 {
                "UPDATE players SET game_money=game_money+?1
                 WHERE id=?2 AND game_money>=0 AND game_money<=?3"
            } else {
                "UPDATE players SET free_stones=free_stones+?1
                 WHERE id=?2 AND free_stones>=0 AND free_stones<=?3"
            };
            let changed = tx
                .execute(
                    sql,
                    params![
                        reward.amount,
                        player_id,
                        i64::MAX
                            .checked_sub(reward.amount)
                            .ok_or("mission reward amount overflow")?
                    ],
                )
                .map_err(|e| e.to_string())?;
            if changed != 1 {
                return Err(format!("{error} owner not found or balance overflow"));
            }
        }
        (14, id) if id > 0 && reward.amount == 1 => {
            background_exists(tx, id)?;
            let changed = tx
                .execute(
                    "INSERT INTO player_backgrounds(player_id,background_id)
                     SELECT ?1,?2 WHERE EXISTS(SELECT 1 FROM players WHERE id=?1)",
                    params![player_id, id],
                )
                .map_err(|error| error.to_string())?;
            if changed != 1 {
                return Err("mission background owner not found".into());
            }
        }
        (14, _) => return Err("invalid mission background reward".into()),
        (kind, _) => return Err(format!("unsupported mission reward: kind={kind}")),
    }
    Ok(())
}
