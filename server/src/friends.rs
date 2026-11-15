use std::collections::HashSet;

use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension, Transaction};

const FRIEND_HEADER: [&str; 4] = [
    "friendUniqueId",
    "originOwnerUniqueId",
    "targetOwnerUniqueId",
    "friendState",
];
const REQUESTING: i64 = 1;
const CANCELED: i64 = 2;
const COMPLETED: i64 = 3;

pub fn initialize_schema(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS friend_relations (
            friend_unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
            origin_owner_unique_id INTEGER NOT NULL REFERENCES players(id),
            target_owner_unique_id INTEGER NOT NULL REFERENCES players(id),
            friend_state INTEGER NOT NULL CHECK(friend_state BETWEEN 1 AND 3),
            CHECK(origin_owner_unique_id <> target_owner_unique_id),
            UNIQUE(origin_owner_unique_id, target_owner_unique_id)
        );",
    )
    .map_err(|error| error.to_string())
}

fn parse_integer(value: &Value, name: &str) -> Result<i64, String> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
        .filter(|value: &i64| *value > 0 && *value <= i32::MAX as i64)
        .ok_or_else(|| format!("invalid friend field: {name}"))
}

fn parse_request(
    request: &Value,
    action: &str,
    has_answer: bool,
) -> Result<(i64, Option<i64>), String> {
    let fields = request
        .as_map()
        .ok_or_else(|| format!("invalid {action} request"))?;
    let mut seen = HashSet::new();
    let mut target = None;
    let mut answer = None;
    for (key, value) in fields {
        let key = key
            .as_str()
            .ok_or_else(|| format!("invalid {action} field"))?;
        if !seen.insert(key) {
            return Err(format!("duplicate {action} field: {key}"));
        }
        match key {
            "targetOwnerUniqueId" => target = Some(parse_integer(value, key)?),
            "answerKind" if has_answer => answer = Some(parse_integer(value, key)?),
            "platformType" | "ipAddress" | "loginSessionToken" | "fetchPolicy"
            | "supportDataFormat" => {}
            _ => return Err(format!("unsupported {action} field: {key}")),
        }
    }
    let target = target.ok_or_else(|| format!("missing {action} field: targetOwnerUniqueId"))?;
    let answer = if has_answer {
        Some(answer.ok_or_else(|| format!("missing {action} field: answerKind"))?)
    } else {
        None
    };
    Ok((target, answer))
}

fn validate_owner(tx: &Transaction<'_>, owner_id: i64) -> Result<(), String> {
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
            [owner_id],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    if !exists {
        return Err("invalid player ID".into());
    }
    Ok(())
}

fn relation_state(tx: &Transaction<'_>, origin: i64, target: i64) -> Result<Option<i64>, String> {
    tx.query_row(
        "SELECT friend_state FROM friend_relations
         WHERE origin_owner_unique_id=?1 AND target_owner_unique_id=?2",
        params![origin, target],
        |row| row.get(0),
    )
    .optional()
    .map_err(|error| error.to_string())
}

fn empty_response() -> Value {
    Value::Map(Vec::new())
}

pub fn request(db: &mut Connection, player_id: i64, request: &Value) -> Result<Value, String> {
    let (target_id, _) = parse_request(request, "FriendRequest", false)?;
    if player_id <= 0 || player_id > i32::MAX as i64 || player_id == target_id {
        return Err("invalid FriendRequest owner".into());
    }
    let tx = db.transaction().map_err(|error| error.to_string())?;
    validate_owner(&tx, player_id)?;
    validate_owner(&tx, target_id)?;

    if relation_state(&tx, player_id, target_id)? == Some(COMPLETED)
        || relation_state(&tx, target_id, player_id)? == Some(COMPLETED)
    {
        tx.commit().map_err(|error| error.to_string())?;
        return Ok(empty_response());
    }

    match relation_state(&tx, player_id, target_id)? {
        Some(REQUESTING) => {}
        Some(CANCELED) => {
            tx.execute(
                "UPDATE friend_relations SET friend_state=?1
                 WHERE origin_owner_unique_id=?2 AND target_owner_unique_id=?3",
                params![REQUESTING, player_id, target_id],
            )
            .map_err(|error| error.to_string())?;
        }
        Some(_) => return Err("invalid saved friend state".into()),
        None => {
            tx.execute(
                "INSERT INTO friend_relations
                 (origin_owner_unique_id,target_owner_unique_id,friend_state)
                 VALUES(?1,?2,?3)",
                params![player_id, target_id, REQUESTING],
            )
            .map_err(|error| error.to_string())?;
        }
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(empty_response())
}

pub fn cancel(db: &mut Connection, player_id: i64, request: &Value) -> Result<Value, String> {
    let (target_id, _) = parse_request(request, "FriendRequestCancel", false)?;
    if player_id <= 0 || player_id > i32::MAX as i64 {
        return Err("invalid player ID".into());
    }
    let tx = db.transaction().map_err(|error| error.to_string())?;
    validate_owner(&tx, player_id)?;
    validate_owner(&tx, target_id)?;
    match relation_state(&tx, player_id, target_id)? {
        Some(REQUESTING) => {
            tx.execute(
                "UPDATE friend_relations SET friend_state=?1
                 WHERE origin_owner_unique_id=?2 AND target_owner_unique_id=?3",
                params![CANCELED, player_id, target_id],
            )
            .map_err(|error| error.to_string())?;
        }
        Some(CANCELED) => {}
        _ => return Err("no outgoing friend request".into()),
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(empty_response())
}

pub fn answer(db: &mut Connection, player_id: i64, request: &Value) -> Result<Value, String> {
    let (origin_id, answer) = parse_request(request, "FriendRequestAnswer", true)?;
    let state = match answer {
        Some(1) => COMPLETED,
        Some(2) => CANCELED,
        _ => return Err("invalid FriendRequestAnswer answerKind".into()),
    };
    if player_id <= 0 || player_id > i32::MAX as i64 {
        return Err("invalid player ID".into());
    }
    let tx = db.transaction().map_err(|error| error.to_string())?;
    validate_owner(&tx, player_id)?;
    validate_owner(&tx, origin_id)?;
    match relation_state(&tx, origin_id, player_id)? {
        Some(REQUESTING) => {
            tx.execute(
                "UPDATE friend_relations SET friend_state=?1
                 WHERE origin_owner_unique_id=?2 AND target_owner_unique_id=?3",
                params![state, origin_id, player_id],
            )
            .map_err(|error| error.to_string())?;
        }
        Some(saved) if saved == state => {}
        _ => return Err("no incoming friend request".into()),
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(empty_response())
}

pub fn break_friend(db: &mut Connection, player_id: i64, request: &Value) -> Result<Value, String> {
    let (target_id, _) = parse_request(request, "FriendBreak", false)?;
    if player_id <= 0 || player_id > i32::MAX as i64 {
        return Err("invalid player ID".into());
    }
    let tx = db.transaction().map_err(|error| error.to_string())?;
    validate_owner(&tx, player_id)?;
    validate_owner(&tx, target_id)?;
    tx.execute(
        "DELETE FROM friend_relations
         WHERE friend_state=?1 AND
           ((origin_owner_unique_id=?2 AND target_owner_unique_id=?3)
            OR (origin_owner_unique_id=?3 AND target_owner_unique_id=?2))",
        params![COMPLETED, player_id, target_id],
    )
    .map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(empty_response())
}

fn friend_list(db: &Connection, owner_id: i64, column: &str) -> Result<Value, String> {
    let sql = match column {
        "origin_owner_unique_id" => format!(
            "SELECT friend_unique_id,origin_owner_unique_id,target_owner_unique_id,friend_state
             FROM friend_relations WHERE origin_owner_unique_id=?1 AND friend_state IN (?2,?3)
             ORDER BY friend_unique_id"
        ),
        "target_owner_unique_id" => format!(
            "SELECT friend_unique_id,origin_owner_unique_id,target_owner_unique_id,friend_state
             FROM friend_relations WHERE target_owner_unique_id=?1 AND friend_state IN (?2,?3)
             ORDER BY friend_unique_id"
        ),
        _ => return Err("invalid friend list direction".into()),
    };
    let mut statement = db.prepare(&sql).map_err(|error| error.to_string())?;
    let rows = statement
        .query_map(params![owner_id, REQUESTING, COMPLETED], |row| {
            Ok([
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ])
        })
        .map_err(|error| error.to_string())?;
    let mut records = Vec::new();
    for row in rows {
        let values = row.map_err(|error| error.to_string())?;
        records.push(Value::Array(
            values
                .into_iter()
                .map(|value| Value::from(value.to_string()))
                .collect(),
        ));
    }
    Ok(Value::Map(vec![
        (
            Value::from("header"),
            Value::Array(
                FRIEND_HEADER
                    .iter()
                    .map(|field| Value::from(*field))
                    .collect(),
            ),
        ),
        (Value::from("datas"), Value::Array(records)),
    ]))
}

pub fn fetch(db: &Connection, player_id: i64) -> Result<Value, String> {
    if player_id <= 0 || player_id > i32::MAX as i64 {
        return Err("invalid player ID".into());
    }
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
            [player_id],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    if !exists {
        return Err("invalid player ID".into());
    }
    Ok(Value::Map(vec![
        (
            Value::from("givenFriendUserDatas"),
            friend_list(db, player_id, "origin_owner_unique_id")?,
        ),
        (
            Value::from("takenFriendUserDatas"),
            friend_list(db, player_id, "target_owner_unique_id")?,
        ),
    ]))
}
