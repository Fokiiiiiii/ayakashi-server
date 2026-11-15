use std::time::{SystemTime, UNIX_EPOCH};

use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

const MESSAGE_HEADER: [&str; 6] = [
    "chatMessageUniqueId",
    "originOwnerUniqueId",
    "chatTargetUniqueId",
    "comment",
    "chatStampId",
    "sentTime",
];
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
    let mut seen = std::collections::HashSet::with_capacity(fields.len());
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

fn client_id(value: i64, field: &str) -> Result<i32, String> {
    i32::try_from(value)
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| format!("invalid {field}"))
}

fn request_id(request: &Value, key: &str) -> Result<i32, String> {
    request[key]
        .as_i64()
        .ok_or_else(|| format!("invalid {key}"))
        .and_then(|value| client_id(value, key))
}

fn now() -> Result<i64, String> {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_secs(),
    )
    .map_err(|error| error.to_string())
}

fn initialize_schema(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS guild_chat_sessions (
             session_token TEXT PRIMARY KEY,
             guild_id INTEGER NOT NULL,
             owner_id INTEGER NOT NULL,
             speech_number INTEGER NOT NULL DEFAULT 0 CHECK(speech_number >= 0),
             active INTEGER NOT NULL CHECK(active IN (0,1)),
             started_time INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS guild_chat_sessions_owner
             ON guild_chat_sessions(owner_id, active);
         CREATE TABLE IF NOT EXISTS guild_chat_messages (
             message_id INTEGER PRIMARY KEY AUTOINCREMENT,
             guild_id INTEGER NOT NULL,
             owner_id INTEGER NOT NULL,
             session_token TEXT NOT NULL,
             speech_number INTEGER NOT NULL CHECK(speech_number >= 0),
             comment TEXT NOT NULL,
             stamp_id INTEGER NOT NULL CHECK(stamp_id >= 0),
             sent_time INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS guild_chat_messages_guild
             ON guild_chat_messages(guild_id, message_id);
         CREATE TABLE IF NOT EXISTS guild_chat_reads (
             owner_id INTEGER NOT NULL,
             guild_id INTEGER NOT NULL,
             last_message_id INTEGER NOT NULL DEFAULT 0,
             PRIMARY KEY(owner_id, guild_id)
         );",
    )
    .map_err(|error| error.to_string())
}

fn belonging_guild(db: &Connection, owner_id: i32) -> Result<i32, String> {
    db.query_row(
        "SELECT guild_id FROM guild_memberships WHERE owner_id=?1",
        [owner_id],
        |row| row.get::<_, i64>(0),
    )
    .optional()
    .map_err(|error| error.to_string())?
    .ok_or_else(|| "owner does not belong to a guild".to_owned())
    .and_then(|guild_id| client_id(guild_id, "guild ID"))
}

fn session_guild(db: &Connection, owner_id: i32, token: &str) -> Result<(i32, i32), String> {
    let session = db
        .query_row(
            "SELECT guild_id, speech_number FROM guild_chat_sessions
             WHERE session_token=?1 AND owner_id=?2 AND active=1",
            params![token, owner_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "invalid or inactive chatSessionToken".to_owned())?;
    let guild_id = client_id(session.0, "guild ID")?;
    if belonging_guild(db, owner_id)? != guild_id {
        return Err("owner is no longer a member of the chat guild".into());
    }
    Ok((guild_id, client_id(session.1 + 1, "session speech number")?))
}

fn empty_response() -> Value {
    Value::Map(Vec::new())
}

pub fn session_fetch(db: &Connection, owner_id: i64, request: &Value) -> Result<Value, String> {
    validate_request(request, "ChatSessionFetch", &[])?;
    let owner_id = client_id(owner_id, "owner ID")?;
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='guild_chat_sessions')",
            [],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    let session = if exists {
        db.query_row(
            "SELECT s.rowid,s.session_token,s.guild_id,s.speech_number,s.started_time
             FROM guild_chat_sessions s
             JOIN guild_memberships m ON m.owner_id=s.owner_id AND m.guild_id=s.guild_id
             WHERE s.owner_id=?1 AND s.active=1 ORDER BY s.rowid DESC LIMIT 1",
            [owner_id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            },
        )
        .optional()
        .map_err(|error| error.to_string())?
    } else {
        None
    };
    let data = if let Some((id, token, guild_id, speech_count, started_time)) = session {
        Value::Map(vec![
            (
                Value::from("chatSessionUniqueId"),
                Value::from(client_id(id, "chat session ID")?),
            ),
            (Value::from("ownerUniqueId"), Value::from(owner_id)),
            (Value::from("chatSessionToken"), Value::from(token)),
            (
                Value::from("guildUniqueId"),
                Value::from(client_id(guild_id, "guild ID")?),
            ),
            (Value::from("friendOwnerUniqueId"), Value::from(0)),
            (
                Value::from("sessionSpeechCount"),
                Value::from(i32::try_from(speech_count).map_err(|_| "invalid speech count")?),
            ),
            (
                Value::from("sessionStartTime"),
                Value::F64(started_time as f64),
            ),
        ])
    } else {
        Value::Map(Vec::new())
    };
    Ok(Value::Map(vec![
        (
            Value::from("started"),
            Value::from(!data.as_map().unwrap().is_empty()),
        ),
        (Value::from("data"), data),
    ]))
}

pub fn start(db: &mut Connection, owner_id: i64, request: &Value) -> Result<Value, String> {
    validate_request(request, "GuildChatStart", &[])?;
    let owner_id = client_id(owner_id, "owner ID")?;
    let guild_id = belonging_guild(db, owner_id)?;
    initialize_schema(db)?;
    let token = uuid::Uuid::new_v4().to_string();
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    tx.execute(
        "UPDATE guild_chat_sessions SET active=0 WHERE owner_id=?1 AND active=1",
        [owner_id],
    )
    .map_err(|error| error.to_string())?;
    tx.execute(
        "INSERT INTO guild_chat_sessions(session_token,guild_id,owner_id,active,started_time)
         VALUES(?1,?2,?3,1,?4)",
        params![token, guild_id, owner_id, now()?],
    )
    .map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())?;

    // shortcut: the client declares no Start response extractor; the token key is inferred from subsequent post requests.
    Ok(Value::Map(vec![(
        Value::from("chatSessionToken"),
        Value::from(token),
    )]))
}

fn post(db: &mut Connection, owner_id: i64, request: &Value, stamp: bool) -> Result<Value, String> {
    let api = if stamp {
        "GuildChatStampPost"
    } else {
        "GuildChatCommentPost"
    };
    validate_request(
        request,
        api,
        if stamp {
            &["chatSessionToken", "sessionSpeechNumber", "chatStampId"]
        } else {
            &["chatSessionToken", "sessionSpeechNumber", "comment"]
        },
    )?;
    let owner_id = client_id(owner_id, "owner ID")?;
    let token = request["chatSessionToken"]
        .as_str()
        .filter(|token| !token.is_empty())
        .ok_or("invalid chatSessionToken")?;
    let speech_number = request_id(request, "sessionSpeechNumber")?;
    let (guild_id, next_speech) = session_guild(db, owner_id, token)?;
    if speech_number < next_speech {
        return Err("sessionSpeechNumber must increase".into());
    }
    let comment = if stamp {
        String::new()
    } else {
        request["comment"]
            .as_str()
            .filter(|comment| !comment.is_empty())
            .ok_or("invalid comment")?
            .to_owned()
    };
    let stamp_id = if stamp {
        request_id(request, "chatStampId")?
    } else {
        0
    };
    let sent_time = now()?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    tx.execute(
        "INSERT INTO guild_chat_messages
             (guild_id,owner_id,session_token,speech_number,comment,stamp_id,sent_time)
         VALUES(?1,?2,?3,?4,?5,?6,?7)",
        params![
            guild_id,
            owner_id,
            token,
            speech_number,
            comment,
            stamp_id,
            sent_time
        ],
    )
    .map_err(|error| error.to_string())?;
    tx.execute(
        "UPDATE guild_chat_sessions SET speech_number=?1
         WHERE session_token=?2 AND owner_id=?3 AND active=1",
        params![speech_number, token, owner_id],
    )
    .map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(empty_response())
}

pub fn comment_post(db: &mut Connection, owner_id: i64, request: &Value) -> Result<Value, String> {
    post(db, owner_id, request, false)
}

pub fn stamp_post(db: &mut Connection, owner_id: i64, request: &Value) -> Result<Value, String> {
    post(db, owner_id, request, true)
}

pub fn message_list_fetch(
    db: &mut Connection,
    owner_id: i64,
    request: &Value,
) -> Result<Value, String> {
    validate_request(request, "GuildChatMessageListFetch", &["fetchPolicy"])?;
    let owner_id = client_id(owner_id, "owner ID")?;
    let guild_id = belonging_guild(db, owner_id)?;
    initialize_schema(db)?;
    let mut statement = db
        .prepare(
            "SELECT message_id,owner_id,guild_id,comment,stamp_id,sent_time
             FROM guild_chat_messages WHERE guild_id=?1 ORDER BY message_id",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([guild_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })
        .map_err(|error| error.to_string())?;
    let mut data = Vec::new();
    for row in rows {
        let (message_id, origin_owner_id, target_id, comment, stamp_id, sent_time) =
            row.map_err(|error| error.to_string())?;
        data.push(Value::Array(vec![
            Value::from(client_id(message_id, "chat message ID")?),
            Value::from(client_id(origin_owner_id, "origin owner ID")?),
            Value::from(client_id(target_id, "chat target ID")?),
            Value::from(comment),
            Value::from(i32::try_from(stamp_id).map_err(|_| "invalid chatStampId")?),
            Value::from(sent_time),
        ]));
    }
    Ok(Value::Map(vec![
        (
            Value::from("header"),
            Value::Array(
                MESSAGE_HEADER
                    .iter()
                    .map(|field| Value::from(*field))
                    .collect(),
            ),
        ),
        (Value::from("datas"), Value::Array(data)),
    ]))
}

pub fn message_delete(
    db: &mut Connection,
    owner_id: i64,
    request: &Value,
) -> Result<Value, String> {
    validate_request(
        request,
        "GuildChatMessageDelete",
        &["chatSessionToken", "chatMessageUniqueId"],
    )?;
    let owner_id = client_id(owner_id, "owner ID")?;
    let token = request["chatSessionToken"]
        .as_str()
        .filter(|token| !token.is_empty())
        .ok_or("invalid chatSessionToken")?;
    let (guild_id, _) = session_guild(db, owner_id, token)?;
    let message_id = request_id(request, "chatMessageUniqueId")?;
    db.execute(
        "DELETE FROM guild_chat_messages WHERE message_id=?1 AND guild_id=?2 AND owner_id=?3",
        params![message_id, guild_id, owner_id],
    )
    .map_err(|error| error.to_string())?;
    Ok(empty_response())
}

pub fn finish(db: &mut Connection, owner_id: i64, request: &Value) -> Result<Value, String> {
    validate_request(request, "GuildChatFinish", &["chatSessionToken"])?;
    let owner_id = client_id(owner_id, "owner ID")?;
    let token = request["chatSessionToken"]
        .as_str()
        .filter(|token| !token.is_empty())
        .ok_or("invalid chatSessionToken")?;
    session_guild(db, owner_id, token)?;
    db.execute(
        "UPDATE guild_chat_sessions SET active=0 WHERE session_token=?1 AND owner_id=?2",
        params![token, owner_id],
    )
    .map_err(|error| error.to_string())?;
    Ok(empty_response())
}

pub fn read(db: &mut Connection, owner_id: i64, request: &Value) -> Result<Value, String> {
    validate_request(request, "GuildChatRead", &["chatSessionToken"])?;
    let owner_id = client_id(owner_id, "owner ID")?;
    let token = request["chatSessionToken"]
        .as_str()
        .filter(|token| !token.is_empty())
        .ok_or("invalid chatSessionToken")?;
    let (guild_id, _) = session_guild(db, owner_id, token)?;
    initialize_schema(db)?;
    let last_message_id: i64 = db
        .query_row(
            "SELECT coalesce(max(message_id),0) FROM guild_chat_messages WHERE guild_id=?1",
            [guild_id],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    db.execute(
        "INSERT INTO guild_chat_reads(owner_id,guild_id,last_message_id) VALUES(?1,?2,?3)
         ON CONFLICT(owner_id,guild_id) DO UPDATE SET last_message_id=excluded.last_message_id",
        params![owner_id, guild_id, last_message_id],
    )
    .map_err(|error| error.to_string())?;
    Ok(empty_response())
}
