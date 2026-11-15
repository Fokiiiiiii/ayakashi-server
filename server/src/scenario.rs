use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension};

const CREATE_HAREM_TABLE: &str = r#"CREATE TABLE IF NOT EXISTS harem_browse_records (
    harem_browse_unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
    owner_unique_id INTEGER NOT NULL REFERENCES players(id),
    harem_id INTEGER NOT NULL CHECK(harem_id BETWEEN 1 AND 2147483647),
    browse_count INTEGER NOT NULL CHECK(browse_count BETWEEN 0 AND 2147483647),
    UNIQUE(owner_unique_id, harem_id)
);"#;
const HAREM_FETCH_PATH: &str = "/api/HaremBrowseListFetch";
const FETCH_PATH: &str = "/api/ScenarioReadRecordFetch";

#[derive(Debug, PartialEq, Eq)]
struct HaremBrowseRecord {
    harem_browse_unique_id: i64,
    owner_unique_id: i64,
    harem_id: i64,
    browse_count: i64,
}

impl HaremBrowseRecord {
    fn into_value(self) -> Value {
        Value::Array(vec![
            Value::from(self.harem_browse_unique_id.to_string()),
            Value::from(self.owner_unique_id.to_string()),
            Value::from(self.harem_id.to_string()),
            Value::from(self.browse_count.to_string()),
        ])
    }
}

#[derive(Debug, PartialEq, Eq)]
struct ScenarioReadRecord {
    record_unique_id: i64,
    owner_unique_id: i64,
    adventure_id: i64,
    play_count: i64,
    skip_count: i64,
    last_read_time: i64,
}

impl ScenarioReadRecord {
    fn into_value(self) -> Value {
        Value::Array(vec![
            Value::from(self.record_unique_id.to_string()),
            Value::from(self.owner_unique_id.to_string()),
            Value::from(self.adventure_id.to_string()),
            Value::from(self.play_count.to_string()),
            Value::from(self.skip_count.to_string()),
            Value::from(self.last_read_time),
        ])
    }
}

/// Records a completed story. Assumption: play_number is monotonically increasing per adventure;
/// static client evidence did not confirm this, and this rule makes retries/out-of-order reports safe.
pub fn record_read(
    db: &mut Connection,
    player_id: i64,
    adventure_id: i64,
    skipped: bool,
    play_number: i64,
) -> Result<(), String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    if !(1..=i32::MAX as i64).contains(&adventure_id) {
        return Err("invalid adventureId".into());
    }
    if !(1..=i32::MAX as i64).contains(&play_number) {
        return Err("invalid playNumber".into());
    }
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs(),
    )
    .map_err(|e| e.to_string())?;

    let tx = db.transaction().map_err(|e| e.to_string())?;
    let current: Option<(i64, i64)> = tx
        .query_row(
            "SELECT play_count,skip_count FROM scenario_read_records WHERE owner_unique_id=?1 AND adventure_id=?2",
            params![player_id, adventure_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;

    match current {
        Some((play_count, _)) if play_number <= play_count => {}
        Some((_, skip_count)) => {
            let skip_count = skip_count
                .checked_add(i64::from(skipped))
                .ok_or("skipCount overflow")?;
            tx.execute(
                "UPDATE scenario_read_records SET play_count=?1,skip_count=?2,last_read_time=?3 WHERE owner_unique_id=?4 AND adventure_id=?5",
                params![play_number, skip_count, now, player_id, adventure_id],
            )
            .map_err(|e| e.to_string())?;
        }
        None => {
            tx.execute(
                "INSERT INTO scenario_read_records(owner_unique_id,adventure_id,play_count,skip_count,last_read_time) VALUES (?1,?2,?3,?4,?5)",
                params![player_id, adventure_id, play_number, i64::from(skipped), now],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())
}

/// Persists a HaremBrowse report in player state.
/// Assumption: browse_number is cumulative per harem; the static endpoint table does not define its counting semantics.
pub fn record_harem_browse(
    db: &mut Connection,
    player_id: i64,
    harem_id: i64,
    browse_number: i64,
) -> Result<(), String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    if !(1..=i32::MAX as i64).contains(&harem_id) {
        return Err("invalid haremId".into());
    }
    if !(0..=i32::MAX as i64).contains(&browse_number) {
        return Err("invalid browseNumber".into());
    }

    if !master_contains_id(db, "ham", "haremId", harem_id)? {
        return Err("unknown haremId".into());
    }

    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    tx.execute_batch(CREATE_HAREM_TABLE)
        .map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO harem_browse_records(owner_unique_id,harem_id,browse_count)
         VALUES (?1,?2,?3)
         ON CONFLICT(owner_unique_id,harem_id)
         DO UPDATE SET browse_count=MAX(browse_count,excluded.browse_count)",
        params![player_id, harem_id, browse_number],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

fn master_contains_id(db: &Connection, cache: &str, field: &str, id: i64) -> Result<bool, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [cache],
            |row| row.get(0),
        )
        .map_err(|error| format!("missing {cache} master: {error}"))?;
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
        .filter_map(|(index, value)| (value.as_str() == Some(field)).then_some(index));
    let index = indices
        .next()
        .ok_or_else(|| format!("missing master field: {field}"))?;
    if indices.next().is_some() {
        return Err(format!("duplicate master field: {field}"));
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

pub fn fetch_harem_browse_records(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let header = contracts
        .get(HAREM_FETCH_PATH)
        .and_then(|schema| schema.get("fields"))
        .and_then(|fields| fields.get("header"))
        .and_then(|header| header.get("fields"))
        .and_then(serde_json::Value::as_array)
        .ok_or("missing HaremBrowseListFetch header")?;
    let header: Vec<Value> = header
        .iter()
        .map(|field| {
            field
                .as_str()
                .map(Value::from)
                .ok_or_else(|| "invalid HaremBrowseListFetch header field".to_owned())
        })
        .collect::<Result<_, _>>()?;
    let expected = [
        "haremBrowseUniqueId",
        "ownerUniqueId",
        "haremId",
        "browseCount",
    ];
    if header.len() != expected.len()
        || header
            .iter()
            .zip(expected)
            .any(|(actual, expected)| actual.as_str() != Some(expected))
    {
        return Err("invalid HaremBrowseListFetch header".into());
    }

    let table_exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='harem_browse_records')",
            [],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let mut datas = Vec::new();
    if table_exists {
        let mut statement = db
            .prepare(
                "SELECT harem_browse_unique_id,owner_unique_id,harem_id,browse_count
                 FROM harem_browse_records WHERE owner_unique_id=?1 ORDER BY harem_id",
            )
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([player_id], |row| {
                Ok(HaremBrowseRecord {
                    harem_browse_unique_id: row.get(0)?,
                    owner_unique_id: row.get(1)?,
                    harem_id: row.get(2)?,
                    browse_count: row.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            datas.push(row.map_err(|e| e.to_string())?.into_value());
        }
    }
    Ok(Value::Map(vec![
        (Value::from("header"), Value::Array(header)),
        (Value::from("datas"), Value::Array(datas)),
    ]))
}

fn fetch_rows(db: &Connection, player_id: i64) -> Result<Vec<ScenarioReadRecord>, String> {
    let mut statement = db
        .prepare(
            "SELECT record_unique_id,owner_unique_id,adventure_id,play_count,skip_count,last_read_time FROM scenario_read_records WHERE owner_unique_id=?1 ORDER BY adventure_id",
        )
        .map_err(|e| e.to_string())?;
    let rows = statement
        .query_map([player_id], |row| {
            Ok(ScenarioReadRecord {
                record_unique_id: row.get(0)?,
                owner_unique_id: row.get(1)?,
                adventure_id: row.get(2)?,
                play_count: row.get(3)?,
                skip_count: row.get(4)?,
                last_read_time: row.get(5)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.map(|row| row.map_err(|e| e.to_string())).collect()
}

/// Builds the response rows in the order declared by the endpoint contract.
pub fn fetch_records(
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
        .ok_or("missing ScenarioReadRecordFetch header")?;
    let header: Vec<Value> = header
        .iter()
        .map(|field| {
            field
                .as_str()
                .map(Value::from)
                .ok_or_else(|| "invalid ScenarioReadRecordFetch header field".to_owned())
        })
        .collect::<Result<_, _>>()?;
    let expected = [
        "recordUniqueId",
        "ownerUniqueId",
        "adventureId",
        "playCount",
        "skipCount",
        "lastReadTime",
    ];
    if header.len() != expected.len()
        || header
            .iter()
            .zip(expected)
            .any(|(actual, expected)| actual.as_str() != Some(expected))
    {
        return Err("invalid ScenarioReadRecordFetch header".into());
    }

    let rows = fetch_rows(db, player_id)?;
    let datas = rows
        .into_iter()
        .map(ScenarioReadRecord::into_value)
        .collect();
    Ok(Value::Map(vec![
        (Value::from("header"), Value::Array(header)),
        (Value::from("datas"), Value::Array(datas)),
    ]))
}
