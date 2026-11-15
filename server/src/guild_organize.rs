use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};

const GUILD_USER_DATA_HEADER: [&str; 16] = [
    "guildUniqueId",
    "guildName",
    "comment",
    "guildSearchId",
    "guildPoint",
    "totalGuildPoint",
    "guildMoodId",
    "autoApprovalEnabled",
    "organizedTime",
    "selectedGuardianUniqueId",
    "selectedGuardianGrade",
    "leaderOwnerUniqueId",
    "memberCount",
    "chatSpeechCount",
    "leaderActiveTime",
    "guildBattleModeId",
];

struct GuildUserData {
    guild_id: i32,
    guild_name: String,
    comment: String,
    guild_search_id: i32,
    guild_point: i32,
    total_guild_point: i32,
    guild_mood_id: i32,
    auto_approval_enabled: bool,
    organized_time: f64,
    selected_guardian_id: i32,
    selected_guardian_grade: i32,
    leader_owner_id: i32,
    member_count: i32,
    chat_speech_count: i32,
    leader_active_time: f64,
    guild_battle_mode_id: i32,
}

impl GuildUserData {
    fn to_row(&self) -> Value {
        Value::Array(vec![
            Value::from(self.guild_id),
            Value::from(self.guild_name.as_str()),
            Value::from(self.comment.as_str()),
            Value::from(self.guild_search_id),
            Value::from(self.guild_point),
            Value::from(self.total_guild_point),
            Value::from(self.guild_mood_id),
            Value::from(self.auto_approval_enabled),
            Value::F64(self.organized_time),
            Value::from(self.selected_guardian_id),
            Value::from(self.selected_guardian_grade),
            Value::from(self.leader_owner_id),
            Value::from(self.member_count),
            Value::from(self.chat_speech_count),
            Value::F64(self.leader_active_time),
            Value::from(self.guild_battle_mode_id),
        ])
    }

    fn to_map(&self) -> Value {
        let Value::Array(values) = self.to_row() else {
            unreachable!()
        };
        Value::Map(
            GUILD_USER_DATA_HEADER
                .iter()
                .zip(values)
                .map(|(key, value)| (Value::from(*key), value))
                .collect(),
        )
    }
}

pub fn organize(db: &mut Connection, owner_id: i64, request: &Value) -> Result<Value, String> {
    let owner_id = client_id(owner_id, "owner ID")?;
    let fields = request.as_map().ok_or("invalid GuildOrganize request")?;
    let mut seen = HashSet::with_capacity(fields.len());
    for (key, _) in fields {
        let key = key.as_str().ok_or("invalid GuildOrganize field")?;
        if !seen.insert(key) {
            return Err(format!("duplicate GuildOrganize field: {key}"));
        }
        if !matches!(
            key,
            "guildName"
                | "guildMoodId"
                | "autoApprovalEnabled"
                | "initialGuardianId"
                | "guildBattleModeId"
                | "platformType"
                | "ipAddress"
                | "loginSessionToken"
                | "fetchPolicy"
                | "supportDataFormat"
        ) {
            return Err(format!("unexpected GuildOrganize field: {key}"));
        }
    }

    let guild_name = request["guildName"]
        .as_str()
        .filter(|name| !name.trim().is_empty())
        .ok_or("invalid guildName")?;
    let guild_mood_id = request_i32(request, "guildMoodId")?;
    let auto_approval_enabled = request["autoApprovalEnabled"]
        .as_bool()
        .ok_or("invalid autoApprovalEnabled")?;
    let initial_guardian_id = request_i32(request, "initialGuardianId")?;
    let guild_battle_mode_id = request_i32(request, "guildBattleModeId")?;
    // shortcut: leader activity starts at organization time; refresh it when owner activity is wired.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_secs_f64();

    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    ensure_schema_tx(&tx)?;

    tx.execute(
        "INSERT INTO guild_organizations(
             created_by_owner_id,guild_name,guild_mood_id,auto_approval_enabled,
             initial_guardian_id,guild_battle_mode_id,organized_time,leader_active_time
         ) VALUES(?1,?2,?3,?4,?5,?6,?7,?7)
         ON CONFLICT(created_by_owner_id) DO UPDATE SET
             guild_name=excluded.guild_name,
             guild_mood_id=excluded.guild_mood_id,
             auto_approval_enabled=excluded.auto_approval_enabled,
             initial_guardian_id=excluded.initial_guardian_id,
             guild_battle_mode_id=excluded.guild_battle_mode_id",
        params![
            owner_id,
            guild_name,
            guild_mood_id,
            auto_approval_enabled,
            initial_guardian_id,
            guild_battle_mode_id,
            now
        ],
    )
    .map_err(|error| error.to_string())?;

    let guild_id: i64 = tx
        .query_row(
            "SELECT guild_id FROM guild_organizations WHERE created_by_owner_id=?1",
            [owner_id],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    let guild_id = client_id(guild_id, "guild ID")?;
    // shortcut: GuildSearchId mirrors GuildUniqueId until a separate allocation rule is recovered.
    tx.execute(
        "UPDATE guild_organizations SET guild_search_id=?1 WHERE guild_id=?1 AND guild_search_id=0",
        [guild_id],
    )
    .map_err(|error| error.to_string())?;

    let membership: Option<i64> = tx
        .query_row(
            "SELECT guild_id FROM guild_memberships WHERE owner_id=?1",
            [owner_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    if membership.is_some_and(|member_guild_id| member_guild_id != i64::from(guild_id)) {
        return Err("owner already belongs to another guild".into());
    }
    if membership.is_none() {
        tx.execute(
            "INSERT INTO guild_memberships(owner_id,guild_id) VALUES(?1,?2)",
            params![owner_id, guild_id],
        )
        .map_err(|error| error.to_string())?;
    }

    tx.commit().map_err(|error| error.to_string())?;
    Ok(Value::Map(Vec::new()))
}

pub fn fetch_belonging_guild_unique_id(db: &Connection, owner_id: i64) -> Result<String, String> {
    let owner_id = client_id(owner_id, "owner ID")?;
    match schema_table_count(db)? {
        0 => return Ok("0".into()),
        2 => (),
        _ => return Err("incomplete guild schema".into()),
    }
    let guild_id: Option<i64> = db
        .query_row(
            "SELECT guild_id FROM guild_memberships WHERE owner_id=?1",
            [owner_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    guild_id
        .map(|id| client_id(id, "guild ID").map(|id| id.to_string()))
        .unwrap_or_else(|| Ok("0".into()))
}

pub fn fetch_personal_info(db: &mut Connection, owner_id: i64) -> Result<Option<Value>, String> {
    let owner_id = client_id(owner_id, "owner ID")?;
    let tables = schema_table_count(db)?;
    if tables == 0 {
        return Ok(None);
    }
    if schema_needs_migration(db)? {
        ensure_schema(db)?;
    }
    let guild_id: Option<i64> = db
        .query_row(
            "SELECT guild_id FROM guild_memberships WHERE owner_id=?1",
            [owner_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let Some(guild_id) = guild_id else {
        return Ok(None);
    };
    Ok(fetch_guild_user_data(db, client_id(guild_id, "guild ID")?)?.map(|data| data.to_map()))
}

pub fn fetch_info(db: &mut Connection, guild_ids: &[i64]) -> Result<Value, String> {
    let mut datas = Vec::with_capacity(guild_ids.len());
    if schema_table_count(db)? != 0 {
        if schema_needs_migration(db)? {
            ensure_schema(db)?;
        }
        for guild_id in guild_ids {
            let guild_id = client_id(*guild_id, "guildUniqueId")?;
            if let Some(data) = fetch_guild_user_data(db, guild_id)? {
                datas.push(data.to_row());
            }
        }
    } else {
        for guild_id in guild_ids {
            client_id(*guild_id, "guildUniqueId")?;
        }
    }

    Ok(Value::Map(vec![
        (
            Value::from("header"),
            Value::Array(
                GUILD_USER_DATA_HEADER
                    .iter()
                    .map(|field| Value::from(*field))
                    .collect(),
            ),
        ),
        (Value::from("datas"), Value::Array(datas)),
    ]))
}

fn client_id(value: i64, field: &str) -> Result<i32, String> {
    i32::try_from(value)
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| format!("invalid {field}"))
}

fn request_i32(request: &Value, field: &str) -> Result<i32, String> {
    request[field]
        .as_i64()
        .ok_or_else(|| format!("invalid {field}"))
        .and_then(|value| client_i32(value, field))
}

fn client_i32(value: i64, field: &str) -> Result<i32, String> {
    i32::try_from(value).map_err(|_| format!("invalid {field}"))
}

fn schema_table_count(db: &Connection) -> Result<i64, String> {
    db.query_row(
        "SELECT count(*) FROM sqlite_master
         WHERE type='table' AND name IN ('guild_organizations','guild_memberships')",
        [],
        |row| row.get(0),
    )
    .map_err(|error| error.to_string())
}

fn schema_needs_migration(db: &Connection) -> Result<bool, String> {
    if schema_table_count(db)? != 2 {
        return Ok(true);
    }

    let organization = table_columns(db, "guild_organizations")?;
    let membership = table_columns(db, "guild_memberships")?;
    let organization_columns = [
        "guild_id",
        "created_by_owner_id",
        "guild_name",
        "guild_mood_id",
        "auto_approval_enabled",
        "initial_guardian_id",
        "guild_battle_mode_id",
        "comment",
        "guild_search_id",
        "guild_point",
        "total_guild_point",
        "organized_time",
        "selected_guardian_unique_id",
        "selected_guardian_grade",
        "chat_speech_count",
        "leader_active_time",
    ];
    if organization_columns
        .iter()
        .any(|column| !organization.contains(*column))
        || !membership.contains("owner_id")
        || !membership.contains("guild_id")
    {
        return Ok(true);
    }

    let missing_search_id: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM guild_organizations WHERE guild_search_id=0)",
            [],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    let missing_owner_membership: bool = db
        .query_row(
            "SELECT EXISTS(
                 SELECT 1 FROM guild_organizations g
                 WHERE NOT EXISTS (
                     SELECT 1 FROM guild_memberships m WHERE m.owner_id=g.created_by_owner_id
                 )
             )",
            [],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    Ok(missing_search_id || missing_owner_membership)
}

fn table_columns(db: &Connection, table: &str) -> Result<HashSet<String>, String> {
    let pragma = match table {
        "guild_organizations" => "PRAGMA table_info(guild_organizations)",
        "guild_memberships" => "PRAGMA table_info(guild_memberships)",
        _ => return Err("invalid guild table".into()),
    };
    let mut statement = db.prepare(pragma).map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|error| error.to_string())?;
    let mut columns = HashSet::new();
    for column in rows {
        columns.insert(column.map_err(|error| error.to_string())?);
    }
    Ok(columns)
}

fn ensure_schema(db: &mut Connection) -> Result<(), String> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    ensure_schema_tx(&tx)?;
    tx.commit().map_err(|error| error.to_string())
}

fn ensure_schema_tx(tx: &Transaction<'_>) -> Result<(), String> {
    // shortcut: selected GuardianUniqueId stays 0 until GuardianId-to-owner mapping is available.
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS guild_organizations (
             guild_id INTEGER PRIMARY KEY AUTOINCREMENT,
             created_by_owner_id INTEGER NOT NULL UNIQUE,
             guild_name TEXT NOT NULL,
             guild_mood_id INTEGER NOT NULL,
             auto_approval_enabled INTEGER NOT NULL CHECK(auto_approval_enabled IN (0,1)),
             initial_guardian_id INTEGER NOT NULL,
             guild_battle_mode_id INTEGER NOT NULL,
             comment TEXT NOT NULL DEFAULT '',
             guild_search_id INTEGER NOT NULL DEFAULT 0,
             guild_point INTEGER NOT NULL DEFAULT 0,
             total_guild_point INTEGER NOT NULL DEFAULT 0,
             organized_time REAL NOT NULL DEFAULT 0,
             selected_guardian_unique_id INTEGER NOT NULL DEFAULT 0,
             selected_guardian_grade INTEGER NOT NULL DEFAULT 0,
             chat_speech_count INTEGER NOT NULL DEFAULT 0,
             leader_active_time REAL NOT NULL DEFAULT 0
         );
         CREATE TABLE IF NOT EXISTS guild_memberships (
             owner_id INTEGER PRIMARY KEY,
             guild_id INTEGER NOT NULL
         );",
    )
    .map_err(|error| error.to_string())?;

    let columns = table_columns(tx, "guild_organizations")?;
    for column in [
        "guild_id",
        "created_by_owner_id",
        "guild_name",
        "guild_mood_id",
        "auto_approval_enabled",
        "initial_guardian_id",
        "guild_battle_mode_id",
    ] {
        if !columns.contains(column) {
            return Err(format!("incomplete guild_organizations schema: {column}"));
        }
    }
    for (name, definition) in [
        ("comment", "TEXT NOT NULL DEFAULT ''"),
        ("guild_search_id", "INTEGER NOT NULL DEFAULT 0"),
        ("guild_point", "INTEGER NOT NULL DEFAULT 0"),
        ("total_guild_point", "INTEGER NOT NULL DEFAULT 0"),
        ("organized_time", "REAL NOT NULL DEFAULT 0"),
        ("selected_guardian_unique_id", "INTEGER NOT NULL DEFAULT 0"),
        ("selected_guardian_grade", "INTEGER NOT NULL DEFAULT 0"),
        ("chat_speech_count", "INTEGER NOT NULL DEFAULT 0"),
        ("leader_active_time", "REAL NOT NULL DEFAULT 0"),
    ] {
        if !columns.contains(name) {
            tx.execute_batch(&format!(
                "ALTER TABLE guild_organizations ADD COLUMN {name} {definition}"
            ))
            .map_err(|error| error.to_string())?;
        }
    }
    tx.execute(
        "UPDATE guild_organizations SET guild_search_id=guild_id WHERE guild_search_id=0",
        [],
    )
    .map_err(|error| error.to_string())?;
    tx.execute(
        "INSERT OR IGNORE INTO guild_memberships(owner_id,guild_id)
         SELECT created_by_owner_id,guild_id FROM guild_organizations",
        [],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

fn fetch_guild_user_data(db: &Connection, guild_id: i32) -> Result<Option<GuildUserData>, String> {
    let raw: Option<(
        i64,
        String,
        String,
        i64,
        i64,
        i64,
        i64,
        i64,
        f64,
        i64,
        i64,
        i64,
        i64,
        i64,
        f64,
        i64,
    )> = db
        .query_row(
            "SELECT g.guild_id,g.guild_name,g.comment,g.guild_search_id,g.guild_point,
                    g.total_guild_point,g.guild_mood_id,g.auto_approval_enabled,
                    g.organized_time,g.selected_guardian_unique_id,g.selected_guardian_grade,
                    g.created_by_owner_id,
                    (SELECT count(*) FROM guild_memberships m WHERE m.guild_id=g.guild_id),
                    g.chat_speech_count,g.leader_active_time,g.guild_battle_mode_id
             FROM guild_organizations g WHERE g.guild_id=?1",
            [guild_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get(9)?,
                    row.get(10)?,
                    row.get(11)?,
                    row.get(12)?,
                    row.get(13)?,
                    row.get(14)?,
                    row.get(15)?,
                ))
            },
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let Some((
        guild_id,
        guild_name,
        comment,
        guild_search_id,
        guild_point,
        total_guild_point,
        guild_mood_id,
        auto_approval_enabled,
        organized_time,
        selected_guardian_id,
        selected_guardian_grade,
        leader_owner_id,
        member_count,
        chat_speech_count,
        leader_active_time,
        guild_battle_mode_id,
    )) = raw
    else {
        return Ok(None);
    };

    let auto_approval_enabled = match auto_approval_enabled {
        0 => false,
        1 => true,
        _ => return Err("invalid saved autoApprovalEnabled".into()),
    };
    Ok(Some(GuildUserData {
        guild_id: client_id(guild_id, "saved guild ID")?,
        guild_name,
        comment,
        guild_search_id: client_id(guild_search_id, "saved guildSearchId")?,
        guild_point: client_i32(guild_point, "saved guildPoint")?,
        total_guild_point: client_i32(total_guild_point, "saved totalGuildPoint")?,
        guild_mood_id: client_i32(guild_mood_id, "saved guildMoodId")?,
        auto_approval_enabled,
        organized_time,
        selected_guardian_id: client_i32(selected_guardian_id, "saved selectedGuardianUniqueId")?,
        selected_guardian_grade: client_i32(
            selected_guardian_grade,
            "saved selectedGuardianGrade",
        )?,
        leader_owner_id: client_id(leader_owner_id, "saved leaderOwnerUniqueId")?,
        member_count: client_i32(member_count, "saved memberCount")?,
        chat_speech_count: client_i32(chat_speech_count, "saved chatSpeechCount")?,
        leader_active_time,
        guild_battle_mode_id: client_i32(guild_battle_mode_id, "saved guildBattleModeId")?,
    }))
}
