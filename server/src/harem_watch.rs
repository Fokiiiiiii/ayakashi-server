use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension};

const CREATE_TABLE: &str = r#"CREATE TABLE IF NOT EXISTS harem_episode_personal_records (
    record_unique_id INTEGER PRIMARY KEY CHECK(record_unique_id BETWEEN 1 AND 2147483647),
    owner_unique_id INTEGER NOT NULL UNIQUE REFERENCES players(id),
    total_watched_count INTEGER NOT NULL CHECK(total_watched_count BETWEEN 0 AND 2147483647)
);"#;

pub fn record_watch_done(
    db: &mut Connection,
    owner_id: i64,
    watched_number: i64,
) -> Result<(), String> {
    if !(1..=i32::MAX as i64).contains(&owner_id) {
        return Err("invalid owner ID".into());
    }
    if !(0..=i32::MAX as i64).contains(&watched_number) {
        return Err("invalid watchedNumber".into());
    }

    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    tx.execute_batch(CREATE_TABLE).map_err(|e| e.to_string())?;
    // One personal record exists per owner, so its owner key is also a stable record key.
    tx.execute(
        "INSERT INTO harem_episode_personal_records(record_unique_id,owner_unique_id,total_watched_count)
         VALUES (?1,?1,?2)
         ON CONFLICT(owner_unique_id)
         DO UPDATE SET total_watched_count=MAX(total_watched_count,excluded.total_watched_count)",
        params![owner_id, watched_number],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

pub fn fetch_personal_record(db: &Connection, owner_id: i64) -> Result<Value, String> {
    if !(1..=i32::MAX as i64).contains(&owner_id) {
        return Err("invalid owner ID".into());
    }

    let table_exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='harem_episode_personal_records')",
            [],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let total_watched_count = if table_exists {
        db.query_row(
            "SELECT total_watched_count FROM harem_episode_personal_records WHERE owner_unique_id=?1",
            [owner_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or(0)
    } else {
        0
    };

    Ok(Value::Map(vec![(
        Value::from("data"),
        Value::Array(vec![
            Value::from(owner_id),
            Value::from(owner_id),
            Value::from(total_watched_count),
        ]),
    )]))
}
