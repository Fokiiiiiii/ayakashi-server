use std::collections::BTreeSet;
use std::io::Cursor;

use rmpv::Value;
use rusqlite::{Connection, OptionalExtension};

const UNIT_LOCK_FEATURE: &str = "unit_locking";

// UnitListFetch has no locking column, so retain lock IDs as player feature state.
pub fn change_locking(
    db: &mut Connection,
    player_id: i64,
    unit_unique_id: i64,
    locking: bool,
) -> Result<(), String> {
    if player_id <= 0 || unit_unique_id <= 0 {
        return Err("invalid player or unit ID".into());
    }

    let tx = db.transaction().map_err(|error| error.to_string())?;
    let owned: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM units WHERE player_id=?1 AND id=?2)",
            rusqlite::params![player_id, unit_unique_id],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    if !owned {
        return Err("unit not found or not owned".into());
    }

    let mut locked = read_locked_unit_ids(&tx, player_id)?;
    if locking {
        locked.insert(unit_unique_id);
    } else {
        locked.remove(&unit_unique_id);
    }

    if locked.is_empty() {
        tx.execute(
            "DELETE FROM player_features WHERE player_id=?1 AND feature=?2",
            rusqlite::params![player_id, UNIT_LOCK_FEATURE],
        )
        .map_err(|error| error.to_string())?;
    } else {
        let value = Value::Array(
            locked
                .iter()
                .map(|id| Value::from(id.to_string()))
                .collect(),
        );
        let mut encoded = Vec::new();
        rmpv::encode::write_value(&mut encoded, &value).map_err(|error| error.to_string())?;
        tx.execute(
            "INSERT INTO player_features(player_id,feature,value) VALUES(?1,?2,?3)
             ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
            rusqlite::params![player_id, UNIT_LOCK_FEATURE, encoded],
        )
        .map_err(|error| error.to_string())?;
    }
    tx.commit().map_err(|error| error.to_string())
}

pub fn locked_unit_ids(db: &Connection, player_id: i64) -> Result<Vec<i64>, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    Ok(read_locked_unit_ids(db, player_id)?.into_iter().collect())
}

fn read_locked_unit_ids(db: &Connection, player_id: i64) -> Result<BTreeSet<i64>, String> {
    let encoded: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature=?2",
            rusqlite::params![player_id, UNIT_LOCK_FEATURE],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let Some(encoded) = encoded else {
        return Ok(BTreeSet::new());
    };

    let mut cursor = Cursor::new(encoded.as_slice());
    let value = rmpv::decode::read_value(&mut cursor).map_err(|error| error.to_string())?;
    if cursor.position() != encoded.len() as u64 {
        return Err("invalid saved unit lock state".into());
    }
    let values = value.as_array().ok_or("invalid saved unit lock state")?;
    let mut locked = BTreeSet::new();
    for value in values {
        let id = value
            .as_str()
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|id| *id > 0)
            .ok_or("invalid saved unit lock ID")?;
        if !locked.insert(id) {
            return Err("duplicate saved unit lock ID".into());
        }
    }
    Ok(locked)
}
