use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

const SYSTEM_FIELDS: [&str; 5] = [
    "platformType",
    "ipAddress",
    "loginSessionToken",
    "fetchPolicy",
    "supportDataFormat",
];

fn validate_request(request: &Value, api: &str, allowed: &[&str]) -> Result<(), String> {
    let fields = request
        .as_map()
        .ok_or_else(|| format!("invalid {api} request"))?;
    let mut seen = HashSet::with_capacity(fields.len());
    for (key, _) in fields {
        let key = key.as_str().ok_or_else(|| format!("invalid {api} field"))?;
        if !seen.insert(key) {
            return Err(format!("duplicate {api} field: {key}"));
        }
        if !allowed.contains(&key) && !SYSTEM_FIELDS.contains(&key) {
            return Err(format!("unexpected {api} field: {key}"));
        }
    }
    Ok(())
}

fn request_i32(request: &Value, field: &str) -> Result<i32, String> {
    request[field]
        .as_i64()
        .and_then(|value| i32::try_from(value).ok())
        .filter(|value| *value >= 0)
        .ok_or_else(|| format!("invalid {field}"))
}

fn client_id(value: i64, field: &str) -> Result<i32, String> {
    i32::try_from(value)
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| format!("invalid {field}"))
}

fn table_exists(db: &Connection, table: &str) -> Result<bool, String> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [table],
        |row| row.get(0),
    )
    .map_err(|error| error.to_string())
}

fn empty_response() -> Value {
    Value::Map(Vec::new())
}

pub fn guild_id_search(db: &Connection, request: &Value) -> Result<Value, String> {
    validate_request(request, "GuildIdSearch", &["guildSearchId"])?;
    let search_id = request_i32(request, "guildSearchId")?;
    let guild_id = if search_id == 0 || !table_exists(db, "guild_organizations")? {
        0
    } else {
        db.query_row(
            "SELECT guild_id FROM guild_organizations WHERE guild_search_id=?1",
            [search_id],
            |row| row.get::<_, i32>(0),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .unwrap_or(0)
    };
    Ok(Value::Map(vec![(
        Value::from("guildUniqueId"),
        Value::from(guild_id),
    )]))
}

pub fn guild_condition_search(db: &Connection, request: &Value) -> Result<Value, String> {
    validate_request(
        request,
        "GuildConditionSearch",
        &[
            "guildMoodId",
            "autoApprovalCondition",
            "capacityCondition",
            "guildBattleModeId",
        ],
    )?;
    let mood_id = request_i32(request, "guildMoodId")?;
    let approval = request_i32(request, "autoApprovalCondition")?;
    let capacity = request_i32(request, "capacityCondition")?;
    let battle_mode = request_i32(request, "guildBattleModeId")?;
    if approval > 2 || capacity > 1 || battle_mode > 2 {
        return Err("invalid GuildConditionSearch condition".into());
    }
    if capacity == 1 {
        return Err("unsupported FullMemberExclusive capacity condition".into());
    }

    let mut ids = Vec::new();
    if table_exists(db, "guild_organizations")? {
        let mut statement = db
            .prepare(
                "SELECT guild_id FROM guild_organizations
                 WHERE (?1=0 OR guild_mood_id=?1)
                   AND (?2=0 OR auto_approval_enabled=(?2=1))
                   AND (?3=0 OR guild_battle_mode_id=?3)
                 ORDER BY guild_id",
            )
            .map_err(|error| error.to_string())?;
        ids = statement
            .query_map(params![mood_id, approval, battle_mode], |row| {
                row.get::<_, i32>(0)
            })
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
    }
    Ok(Value::Map(vec![(
        Value::from("guildUniqueIds"),
        Value::Array(ids.into_iter().map(Value::from).collect()),
    )]))
}

pub fn guild_join_request(
    db: &mut Connection,
    owner_id: i64,
    request: &Value,
) -> Result<Value, String> {
    validate_request(request, "GuildJoinRequest", &["targetGuildUniqueId"])?;
    let owner_id = client_id(owner_id, "owner ID")?;
    let guild_id = client_id(
        request["targetGuildUniqueId"]
            .as_i64()
            .ok_or("invalid targetGuildUniqueId")?,
        "targetGuildUniqueId",
    )?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_secs_f64();

    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    if !table_exists(&tx, "guild_organizations")? || !table_exists(&tx, "guild_memberships")? {
        return Err("guild not found".into());
    }
    let auto_approval: Option<bool> = tx
        .query_row(
            "SELECT auto_approval_enabled FROM guild_organizations WHERE guild_id=?1",
            [guild_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let auto_approval = auto_approval.ok_or("guild not found")?;
    let membership: Option<i32> = tx
        .query_row(
            "SELECT guild_id FROM guild_memberships WHERE owner_id=?1",
            [owner_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    if membership.is_some() {
        return Err("owner already belongs to a guild".into());
    }

    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS guild_join_requests (
             request_id INTEGER PRIMARY KEY AUTOINCREMENT,
             owner_id INTEGER NOT NULL,
             guild_id INTEGER NOT NULL,
             state INTEGER NOT NULL CHECK(state IN (1,2,3)),
             request_time REAL NOT NULL,
             UNIQUE(owner_id,guild_id)
         );",
    )
    .map_err(|error| error.to_string())?;
    let existing_state: Option<i32> = tx
        .query_row(
            "SELECT state FROM guild_join_requests WHERE owner_id=?1 AND guild_id=?2",
            params![owner_id, guild_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    if existing_state == Some(1) {
        tx.commit().map_err(|error| error.to_string())?;
        return Ok(empty_response());
    }
    let state = if auto_approval { 3 } else { 1 };
    tx.execute(
        "INSERT INTO guild_join_requests(owner_id,guild_id,state,request_time)
         VALUES(?1,?2,?3,?4)
         ON CONFLICT(owner_id,guild_id) DO UPDATE SET
             state=excluded.state,request_time=excluded.request_time",
        params![owner_id, guild_id, state, now],
    )
    .map_err(|error| error.to_string())?;
    if auto_approval {
        tx.execute(
            "INSERT INTO guild_memberships(owner_id,guild_id) VALUES(?1,?2)",
            params![owner_id, guild_id],
        )
        .map_err(|error| error.to_string())?;
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(empty_response())
}

pub fn guild_leave(db: &mut Connection, owner_id: i64, request: &Value) -> Result<Value, String> {
    validate_request(request, "GuildLeave", &[])?;
    let owner_id = client_id(owner_id, "owner ID")?;
    if table_exists(db, "guild_memberships")? {
        db.execute(
            "DELETE FROM guild_memberships WHERE owner_id=?1",
            [owner_id],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(empty_response())
}
