use std::time::{SystemTime, UNIX_EPOCH};

use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension, Transaction};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RewardGrant {
    pub present_unique_id: i64,
    pub present_history_unique_id: i64,
    pub reward_kind: i64,
    pub reward_id: i64,
    pub amount: i64,
}

pub fn initialize_schema(db: &Connection) -> Result<(), String> {
    db.execute_batch("SAVEPOINT present_schema")
        .map_err(|e| e.to_string())?;
    let result = (|| -> Result<(), String> {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS player_presents (
                present_unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
                owner_unique_id INTEGER NOT NULL REFERENCES players(id),
                reward_kind INTEGER NOT NULL,
                reward_id INTEGER NOT NULL,
                reward_amount INTEGER NOT NULL CHECK(reward_amount > 0),
                description TEXT NOT NULL,
                distribution_time INTEGER NOT NULL CHECK(distribution_time >= 0),
                receivable_term INTEGER NOT NULL CHECK(receivable_term >= 0),
                received_time INTEGER,
                received_number INTEGER NOT NULL DEFAULT 0 CHECK(received_number IN (0, 1)),
                CHECK((received_time IS NULL AND received_number = 0) OR
                      (received_time IS NOT NULL AND received_number = 1))
            );",
        )
        .map_err(|e| e.to_string())?;
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='player_present_history')",
            [], |row| row.get(0),
        ).map_err(|e| e.to_string())?;
        if !exists {
            // Preserve IDs already exposed by the old history list.
            db.execute_batch(
                "CREATE TABLE player_present_history (
                    history_id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(history_id BETWEEN 1 AND 2147483647),
                    present_id INTEGER NOT NULL UNIQUE REFERENCES player_presents(present_unique_id)
                );
                INSERT INTO player_present_history(history_id, present_id)
                SELECT present_unique_id, present_unique_id FROM player_presents
                WHERE received_time IS NOT NULL ORDER BY present_unique_id;",
            ).map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => db
            .execute_batch("RELEASE present_schema")
            .map_err(|e| e.to_string()),
        Err(error) => {
            db.execute_batch("ROLLBACK TO present_schema; RELEASE present_schema")
                .map_err(|e| format!("{error}; rollback failed: {e}"))?;
            Err(error)
        }
    }
}

pub fn issue(
    db: &mut Connection,
    player_id: i64,
    reward_kind: i64,
    reward_id: i64,
    amount: i64,
    description: &str,
    distribution_time: i64,
    receivable_term: i64,
) -> Result<i64, String> {
    if player_id <= 0
        || reward_kind <= 0
        || reward_id < 0
        || amount <= 0
        || description.len() > 4096
        || distribution_time < 0
        || receivable_term < 0
    {
        return Err("invalid present".into());
    }

    let tx = db.transaction().map_err(|error| error.to_string())?;
    initialize_schema(&tx)?;
    let inserted = tx
        .execute(
            "INSERT INTO player_presents(
                owner_unique_id, reward_kind, reward_id, reward_amount, description,
                distribution_time, receivable_term
             )
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7
             WHERE EXISTS(SELECT 1 FROM players WHERE id=?1)",
            params![
                player_id,
                reward_kind,
                reward_id,
                amount,
                description,
                distribution_time,
                receivable_term
            ],
        )
        .map_err(|error| error.to_string())?;
    if inserted != 1 {
        return Err("present owner not found".into());
    }
    let id = tx.last_insert_rowid();
    tx.commit().map_err(|error| error.to_string())?;
    Ok(id)
}

pub fn build_list(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let contract = contracts
        .get("/api/PresentListFetch")
        .ok_or("missing PresentListFetch contract")?;
    let header = |name: &str| -> Result<Value, String> {
        let fields = contract
            .get("fields")
            .and_then(|fields| fields.get(name))
            .and_then(|field| field.get("fields"))
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| format!("missing PresentListFetch {name} header"))?;
        Ok(Value::Array(
            fields
                .iter()
                .map(|field| {
                    field
                        .as_str()
                        .map(Value::from)
                        .ok_or_else(|| format!("invalid PresentListFetch {name} header"))
                })
                .collect::<Result<_, _>>()?,
        ))
    };

    let mut pending = Vec::new();
    let mut history = Vec::new();
    let mut statement = db
        .prepare(
            "SELECT p.present_unique_id, p.reward_kind, p.reward_id, p.reward_amount, p.description,
                    p.distribution_time, p.receivable_term, p.received_time, p.received_number, h.history_id
             FROM player_presents p LEFT JOIN player_present_history h ON h.present_id=p.present_unique_id
             WHERE p.owner_unique_id=?1
             ORDER BY CASE WHEN p.received_time IS NULL THEN 0 ELSE 1 END,
                      COALESCE(p.received_time, p.distribution_time), p.present_unique_id",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([player_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, Option<i64>>(7)?,
                row.get::<_, i64>(8)?,
                row.get::<_, Option<i64>>(9)?,
            ))
        })
        .map_err(|error| error.to_string())?;
    for row in rows {
        let (
            id,
            kind,
            reward_id,
            amount,
            description,
            distributed,
            term,
            received,
            number,
            history_id,
        ) = row.map_err(|error| error.to_string())?;
        let mut values = vec![
            Value::from(id.to_string()),
            Value::from(player_id.to_string()),
            Value::from(kind.to_string()),
            Value::from(reward_id.to_string()),
            Value::from(amount.to_string()),
            Value::from(description),
            Value::from(distributed.to_string()),
        ];
        if let Some(received) = received {
            values[0] = Value::from(history_id.ok_or("missing present history ID")?.to_string());
            values.push(Value::from(received.to_string()));
            values.push(Value::from(number.to_string()));
            history.push(Value::Array(values));
        } else {
            values.push(Value::from(term.to_string()));
            pending.push(Value::Array(values));
        }
    }

    Ok(Value::Map(vec![
        (Value::from("datas"), Value::Array(pending)),
        (Value::from("header"), header("header")?),
        (Value::from("historyDatas"), Value::Array(history)),
        (Value::from("historyHeader"), header("historyHeader")?),
    ]))
}

pub fn receive(
    db: &mut Connection,
    player_id: i64,
    present_ids: &[i64],
) -> Result<Vec<RewardGrant>, String> {
    let received_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_secs();
    let received_at = i64::try_from(received_at).map_err(|error| error.to_string())?;
    receive_at(db, player_id, present_ids, received_at)
}

pub fn receive_at(
    db: &mut Connection,
    player_id: i64,
    present_ids: &[i64],
    received_at: i64,
) -> Result<Vec<RewardGrant>, String> {
    if player_id <= 0 || present_ids.is_empty() || received_at < 0 || present_ids.len() > 100 {
        return Err("invalid present receive request".into());
    }
    let mut unique_ids = std::collections::HashSet::new();
    if present_ids
        .iter()
        .any(|id| *id <= 0 || !unique_ids.insert(*id))
    {
        return Err("invalid or duplicate present ID".into());
    }

    let tx = db.transaction().map_err(|error| error.to_string())?;
    initialize_schema(&tx)?;
    crate::equipment::initialize_schema(&tx)?;
    let mut granted = Vec::new();
    for &id in present_ids {
        let present: Option<(i64, i64, i64, Option<i64>)> = tx
            .query_row(
                "SELECT reward_kind, reward_id, reward_amount, received_time
                 FROM player_presents
                 WHERE present_unique_id=?1 AND owner_unique_id=?2",
                params![id, player_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        let (kind, reward_id, amount, received) =
            present.ok_or_else(|| format!("present {id} not found"))?;
        if received.is_some() {
            continue;
        }
        tx.execute(
            "INSERT INTO player_present_history(present_id) VALUES(?1)",
            [id],
        )
        .map_err(|error| error.to_string())?;
        let history_id = tx.last_insert_rowid();
        apply_reward(&tx, player_id, kind, reward_id, amount)?;
        // Assumption: a single stored gift row contributes one received unit.
        let updated = tx
            .execute(
                "UPDATE player_presents SET received_time=?1, received_number=1
                 WHERE present_unique_id=?2 AND owner_unique_id=?3 AND received_time IS NULL",
                params![received_at, id, player_id],
            )
            .map_err(|error| error.to_string())?;
        if updated != 1 {
            return Err(format!("present {id} changed during receipt"));
        }
        granted.push(RewardGrant {
            present_unique_id: id,
            present_history_unique_id: history_id,
            reward_kind: kind,
            reward_id,
            amount,
        });
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(granted)
}

pub fn received_count(db: &Connection, player_id: i64) -> Result<i64, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master
             WHERE type='table' AND name='player_presents')",
            [],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    if !exists {
        return Ok(0);
    }
    db.query_row(
        "SELECT count(*) FROM player_presents
         WHERE owner_unique_id=?1 AND received_time IS NOT NULL",
        [player_id],
        |row| row.get(0),
    )
    .map_err(|error| error.to_string())
}

/// Builds the wire response for PresentReceive from received present history IDs.
pub fn receive_response(received_present_history_unique_ids: &[i64]) -> Result<Value, String> {
    let received_ids = received_present_history_unique_ids
        .iter()
        .map(|&id| {
            let id = i32::try_from(id)
                .map_err(|_| "present history ID is outside the client int32 range")?;
            if id <= 0 {
                return Err("invalid present history ID".into());
            }
            Ok(Value::from(id))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Value::Map(vec![(
        Value::from("presentHistoryUniqueIds"),
        Value::Array(received_ids),
    )]))
}

// Assumption: present rewards use the four reward kinds currently supported by mission claims.
fn apply_reward(
    tx: &Transaction<'_>,
    player_id: i64,
    kind: i64,
    reward_id: i64,
    amount: i64,
) -> Result<(), String> {
    if amount <= 0 {
        return Err("invalid present reward amount".into());
    }
    match (kind, reward_id) {
        (2, id) if id > 0 => crate::equipment::grant_equipment(tx, player_id, id, amount)?,
        (5, id) if id > 0 => crate::equipment::grant_rune(tx, player_id, id, amount)?,
        (3, 0) => {
            let changed = tx
                .execute(
                    "UPDATE players SET game_money=game_money+?1
                     WHERE id=?2 AND game_money>=0 AND game_money<=?3",
                    params![
                        amount,
                        player_id,
                        i64::MAX
                            .checked_sub(amount)
                            .ok_or("present reward amount overflow")?
                    ],
                )
                .map_err(|error| error.to_string())?;
            if changed != 1 {
                return Err("present money owner not found or balance overflow".into());
            }
        }
        (13, 0) => {
            let changed = tx
                .execute(
                    "UPDATE players SET free_stones=free_stones+?1
                     WHERE id=?2 AND free_stones>=0 AND free_stones<=?3",
                    params![
                        amount,
                        player_id,
                        i64::MAX
                            .checked_sub(amount)
                            .ok_or("present reward amount overflow")?
                    ],
                )
                .map_err(|error| error.to_string())?;
            if changed != 1 {
                return Err("present stones owner not found or balance overflow".into());
            }
        }
        _ => {
            return Err(format!(
                "unsupported present reward: kind={kind}, id={reward_id}"
            ))
        }
    }
    Ok(())
}
