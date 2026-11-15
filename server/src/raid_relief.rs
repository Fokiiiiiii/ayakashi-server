use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

fn integer(value: &Value, field: &str) -> Result<i64, String> {
    value
        .as_i64()
        .or_else(|| value.as_str()?.parse().ok())
        .ok_or_else(|| format!("invalid {field}"))
}

pub fn request(
    db: &mut Connection,
    owner_unique_id: i64,
    request: &Value,
    now: i64,
) -> Result<Value, String> {
    if owner_unique_id <= 0 || now < 0 || !request.is_map() {
        return Err("invalid RaidQuestReliefRequest".into());
    }
    let kind = integer(&request["raidQuestKind"], "raidQuestKind")?;
    let boss_id = integer(&request["raidQuestBossUniqueId"], "raidQuestBossUniqueId")?;
    if !(1..=2).contains(&kind) || !(1..=i32::MAX as i64).contains(&boss_id) {
        return Err("unsupported RaidQuestReliefRequest".into());
    }

    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    crate::raid_boss::ensure_schema(&tx)?;
    let (legacy_id, count, hp, escape_time): (String, i64, i64, i64) = tx
        .query_row(
            "SELECT b.raid_quest_boss_unique_id,b.relief_request_count,
                    COALESCE(s.remaining_hp,b.remaining_hp),b.escape_time
             FROM raid_quest_bosses b
             JOIN raid_boss_client_state s
               ON s.legacy_id=b.raid_quest_boss_unique_id
             WHERE s.client_id=?1 AND b.owner_unique_id=?2
               AND b.raid_quest_kind=?3 AND b.raid_quest_boss_state=1",
            params![boss_id, owner_unique_id, kind.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or("raid boss unavailable")?;
    if hp <= 0 || now >= escape_time {
        return Err("raid boss unavailable".into());
    }
    let next_count = count
        .checked_add(1)
        .filter(|count| *count <= i32::MAX as i64)
        .ok_or("relief request count overflow")?;
    if tx
        .execute(
            "UPDATE raid_quest_bosses
         SET relief_request_count=?1,last_relief_request_time=?2
         WHERE raid_quest_boss_unique_id=?3 AND owner_unique_id=?4
           AND raid_quest_boss_state=1 AND relief_request_count=?5",
            params![next_count, now, legacy_id, owner_unique_id, count],
        )
        .map_err(|e| e.to_string())?
        != 1
    {
        return Err("raid boss changed during relief request".into());
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(Value::Map(Vec::new()))
}
