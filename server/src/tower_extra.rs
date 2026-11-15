use rmpv::Value;
use rusqlite::{params, Connection, TransactionBehavior};

const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS tower_season_progress (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    owner_id INTEGER NOT NULL REFERENCES players(id),
    season_id INTEGER NOT NULL,
    clear_floor_count INTEGER NOT NULL DEFAULT 0,
    received_first_csv TEXT NOT NULL DEFAULT '',
    received_csv TEXT NOT NULL DEFAULT '',
    receivable_csv TEXT NOT NULL DEFAULT '',
    last_reward_received INTEGER NOT NULL DEFAULT 0,
    skip_executed INTEGER NOT NULL DEFAULT 0,
    UNIQUE(owner_id, season_id)
)";

fn integer(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|v| v.parse().ok()))
}

/// Records entry to an open season. Repeated entry preserves the existing progress.
pub fn entry(db: &mut Connection, owner: i64, season_id: i64, now: i64) -> Result<(), String> {
    if owner <= 0 || season_id <= 0 || now < 0 {
        return Err("invalid tower entry".into());
    }
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let (header, rows) = crate::raid_boss::master_records(&tx, "tqsm")?;
    let position = |name: &str| {
        header
            .iter()
            .position(|field| field == name)
            .ok_or_else(|| format!("missing tower season master field: {name}"))
    };
    let (id, start, end) = (
        position("towerQuestSeasonId")?,
        position("openStartTime")?,
        position("openEndTime")?,
    );
    let matching: Vec<_> = rows
        .iter()
        .filter(|row| integer(&row[id]) == Some(season_id))
        .collect();
    let [season] = matching.as_slice() else {
        return Err("missing or ambiguous tower season".into());
    };
    let start = integer(&season[start]).ok_or("invalid tower season start")?;
    let end = integer(&season[end]).ok_or("invalid tower season end")?;
    if start < 0 || end < start || now < start || now > end {
        return Err("tower season is not open".into());
    }
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
            [owner],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !exists {
        return Err("player not found".into());
    }
    tx.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
    tx.execute("INSERT INTO tower_season_progress(owner_id,season_id) VALUES(?1,?2) ON CONFLICT(owner_id,season_id) DO NOTHING", params![owner,season_id]).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

/// Reads persisted season state in the declared client response shape.
pub fn progress_fetch(
    db: &Connection,
    contracts: &serde_json::Value,
    owner: i64,
    path: &str,
) -> Result<Value, String> {
    if owner <= 0 {
        return Err("invalid owner".into());
    }
    if path != "/api/TowerQuestSeasonProgressFetch" {
        return Err("tower progress endpoint not implemented".into());
    }
    let fields = [
        "progressUniqueId",
        "ownerUniqueId",
        "towerQuestSeasonId",
        "clearQuestNormalFloorCount",
        "rewardReceivedFirstQuestNormalAccumulationIdCsv",
        "rewardReceivedQuestNormalAccumulationIdCsv",
        "rewardReceivableQuestNormalAccumulationIdCsv",
        "lastRewardReceived",
        "towerQuestSkipExecuted",
    ];
    let header = contracts
        .get(path)
        .and_then(|v| v.get("fields"))
        .and_then(|v| v.get("header"))
        .and_then(|v| v.get("fields"))
        .and_then(|v| v.as_array())
        .ok_or("missing tower season contract")?;
    if header.len() != fields.len()
        || !header
            .iter()
            .zip(fields)
            .all(|(a, b)| a.as_str() == Some(b))
    {
        return Err("invalid tower season contract".into());
    }
    let table_exists: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='tower_season_progress')", [], |row| row.get(0)).map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    if table_exists {
        let mut statement = db.prepare("SELECT id,owner_id,season_id,clear_floor_count,received_first_csv,received_csv,receivable_csv,last_reward_received,skip_executed FROM tower_season_progress WHERE owner_id=?1 ORDER BY id").map_err(|e| e.to_string())?;
        let values = statement
            .query_map([owner], |r| {
                Ok(Value::Array(vec![
                    Value::from(r.get::<_, i64>(0)?),
                    Value::from(r.get::<_, i64>(1)?),
                    Value::from(r.get::<_, i64>(2)?),
                    Value::from(r.get::<_, i64>(3)?),
                    Value::from(r.get::<_, String>(4)?),
                    Value::from(r.get::<_, String>(5)?),
                    Value::from(r.get::<_, String>(6)?),
                    Value::from(r.get::<_, bool>(7)?),
                    Value::from(r.get::<_, bool>(8)?),
                ]))
            })
            .map_err(|e| e.to_string())?;
        for value in values {
            rows.push(value.map_err(|e| e.to_string())?);
        }
    }
    Ok(Value::Map(vec![
        (
            Value::from("header"),
            Value::Array(fields.iter().map(|field| Value::from(*field)).collect()),
        ),
        (Value::from("datas"), Value::Array(rows)),
    ]))
}
