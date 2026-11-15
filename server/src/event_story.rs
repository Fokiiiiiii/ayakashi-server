use rmpv::Value;
use rusqlite::{params, Connection};

const TABLE: &str = r#"CREATE TABLE IF NOT EXISTS raid_event_story_progress_records (
    raid_event_story_progress_unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
    owner_unique_id INTEGER NOT NULL REFERENCES players(id),
    raid_event_story_id INTEGER NOT NULL CHECK(raid_event_story_id BETWEEN 1 AND 2147483647),
    clear_count INTEGER NOT NULL CHECK(clear_count BETWEEN 0 AND 2147483647),
    UNIQUE(owner_unique_id, raid_event_story_id)
);"#;
const FETCH_PATH: &str = "/api/RaidEventStoryProgressFetch";
const EXPECTED_HEADER: [&str; 4] = [
    "raidEventStoryProgressUniqueId",
    "ownerUniqueId",
    "raidEventStoryId",
    "clearCount",
];

/// Stores the cumulative count supplied by the caller. The client-side meaning of
/// clearCount was not confirmed; treating it as cumulative makes retries safe.
pub fn set_progress_count(
    db: &mut Connection,
    player_id: i64,
    raid_event_story_id: i64,
    clear_count: i64,
) -> Result<(), String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    if !(1..=i32::MAX as i64).contains(&raid_event_story_id) {
        return Err("invalid raidEventStoryId".into());
    }
    if !(0..=i32::MAX as i64).contains(&clear_count) {
        return Err("invalid clearCount".into());
    }

    if !master_contains_id(db, raid_event_story_id)? {
        return Err("unknown raidEventStoryId".into());
    }

    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    tx.execute_batch(TABLE).map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO raid_event_story_progress_records(owner_unique_id,raid_event_story_id,clear_count)
         VALUES (?1,?2,?3)
         ON CONFLICT(owner_unique_id,raid_event_story_id)
         DO UPDATE SET clear_count=MAX(clear_count,excluded.clear_count)",
        params![player_id, raid_event_story_id, clear_count],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

fn master_contains_id(db: &Connection, id: i64) -> Result<bool, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name='raesm'",
            [],
            |row| row.get(0),
        )
        .map_err(|error| format!("missing raesm master: {error}"))?;
    let rows = rmpv::decode::read_value(&mut std::io::Cursor::new(bytes))
        .map_err(|error| error.to_string())?;
    let rows = rows.as_array().ok_or("invalid master records")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing master header")?;
    let mut indices = header
        .iter()
        .enumerate()
        .filter_map(|(index, value)| (value.as_str() == Some("raidEventStoryId")).then_some(index));
    let index = indices
        .next()
        .ok_or("missing master field: raidEventStoryId")?;
    if indices.next().is_some() {
        return Err("duplicate master field: raidEventStoryId".into());
    }
    for row in rows.iter().skip(1) {
        let values = row.as_array().ok_or("invalid master row")?;
        if values.len() != header.len() {
            return Err("invalid master row length".into());
        }
        if values[index]
            .as_i64()
            .or_else(|| values[index].as_str().and_then(|value| value.parse().ok()))
            == Some(id)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn fetch_progress(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let header = contracts
        .get(FETCH_PATH)
        .and_then(|schema| schema.get("fields"))
        .and_then(|fields| fields.get("header"))
        .and_then(|header| header.get("fields"))
        .and_then(serde_json::Value::as_array)
        .ok_or("missing RaidEventStoryProgressFetch header")?;
    let header: Vec<Value> = header
        .iter()
        .map(|field| {
            field
                .as_str()
                .map(Value::from)
                .ok_or_else(|| "invalid RaidEventStoryProgressFetch header field".to_owned())
        })
        .collect::<Result<_, _>>()?;
    if header.len() != EXPECTED_HEADER.len()
        || header
            .iter()
            .zip(EXPECTED_HEADER)
            .any(|(actual, expected)| actual.as_str() != Some(expected))
    {
        return Err("invalid RaidEventStoryProgressFetch header".into());
    }

    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='raid_event_story_progress_records')",
            [],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let mut datas = Vec::new();
    if exists {
        let mut statement = db
            .prepare(
                "SELECT raid_event_story_progress_unique_id,owner_unique_id,raid_event_story_id,clear_count
                 FROM raid_event_story_progress_records WHERE owner_unique_id=?1
                 ORDER BY raid_event_story_id",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([player_id], |row| {
                Ok([
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ])
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            datas.push(Value::Array(
                row.map_err(|e| e.to_string())?
                    .into_iter()
                    .map(|value| Value::from(value.to_string()))
                    .collect(),
            ));
        }
    }

    Ok(Value::Map(vec![
        (Value::from("header"), Value::Array(header)),
        (Value::from("datas"), Value::Array(datas)),
    ]))
}
