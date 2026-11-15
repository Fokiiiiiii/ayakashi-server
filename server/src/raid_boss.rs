use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension};
use std::io::Cursor;
use std::time::{SystemTime, UNIX_EPOCH};

const LIST_PATH: &str = "/api/RaidQuestBossListFetch";
const LIST_HEADER: [&str; 14] = [
    "raidQuestBossUniqueId",
    "originOwnerUniqueId",
    "raidQuestBossId",
    "raidQuestDifficulty",
    "raidQuestBossState",
    "appearanceTime",
    "remainingHp",
    "escapeTime",
    "damageLogBinary",
    "appearedRaidEventStoryId",
    "appearedGuildBattleBossId",
    "reliefRequestCount",
    "lastReliefRequestTime",
    "rewardReceiveLogBinary",
];

const CREATE_TABLE: &str = r#"CREATE TABLE IF NOT EXISTS raid_quest_bosses (
    raid_quest_boss_unique_id TEXT PRIMARY KEY,
    owner_unique_id INTEGER NOT NULL REFERENCES players(id),
    raid_quest_kind TEXT NOT NULL,
    raid_quest_boss_id INTEGER NOT NULL,
    raid_quest_difficulty INTEGER NOT NULL CHECK(raid_quest_difficulty BETWEEN 1 AND 4),
    raid_quest_boss_state INTEGER NOT NULL CHECK(raid_quest_boss_state BETWEEN 1 AND 3),
    appearance_number INTEGER NOT NULL CHECK(appearance_number >= 0),
    appearance_time INTEGER NOT NULL CHECK(appearance_time >= 0),
    remaining_hp INTEGER NOT NULL CHECK(remaining_hp > 0),
    escape_time INTEGER NOT NULL CHECK(escape_time >= appearance_time),
    damage_log_binary BLOB NOT NULL,
    appeared_raid_event_story_id INTEGER NOT NULL CHECK(appeared_raid_event_story_id >= 0),
    appeared_guild_battle_boss_id INTEGER NOT NULL CHECK(appeared_guild_battle_boss_id >= 0),
    guild_battle_id INTEGER NOT NULL CHECK(guild_battle_id >= 0),
    lap_number INTEGER NOT NULL CHECK(lap_number >= 0),
    turn_number INTEGER NOT NULL CHECK(turn_number >= 0),
    relief_request_count INTEGER NOT NULL DEFAULT 0 CHECK(relief_request_count >= 0),
    last_relief_request_time INTEGER NOT NULL DEFAULT 0 CHECK(last_relief_request_time >= 0),
    reward_receive_log_binary BLOB NOT NULL,
    UNIQUE(
        owner_unique_id, raid_quest_kind, raid_quest_boss_id, raid_quest_difficulty,
        appearance_number, appeared_raid_event_story_id, guild_battle_id, lap_number, turn_number
    )
);"#;

fn scalar(value: &Value, field: &str) -> Result<String, String> {
    value
        .as_str()
        .map(str::to_owned)
        .or_else(|| value.as_i64().map(|n| n.to_string()))
        .or_else(|| value.as_u64().map(|n| n.to_string()))
        .filter(|value| !value.is_empty() && value.len() <= 64)
        .ok_or_else(|| format!("invalid {field}"))
}

fn number(value: &Value, field: &str) -> Result<i64, String> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|v| v.parse().ok()))
        .or_else(|| value.as_u64().and_then(|v| i64::try_from(v).ok()))
        .filter(|n| *n >= 0 && *n <= i32::MAX as i64)
        .ok_or_else(|| format!("invalid {field}"))
}

fn optional_number(request: &Value, field: &str) -> Result<i64, String> {
    let value = &request[field];
    if value.is_nil() || value.as_str() == Some("") {
        return Ok(0);
    }
    number(value, field)
}

fn difficulty(request: &Value) -> Result<(i64, &'static str, &'static str), String> {
    let value = scalar(&request["raidQuestDifficulty"], "raidQuestDifficulty")?;
    match value.as_str() {
        "1" | "Beginner" => Ok((1, "beginnerWaveId", "escapeSeconds")),
        "2" | "Intermediate" => Ok((2, "intermediateWaveId", "escapeSeconds")),
        "3" | "Advanced" => Ok((3, "advancedWaveId", "escapeSeconds")),
        "4" | "Rare" => Ok((4, "rareWaveId", "rareEscapeSeconds")),
        _ => Err("invalid raidQuestDifficulty".into()),
    }
}

pub(crate) fn master_records(
    db: &Connection,
    name: &str,
) -> Result<(Vec<String>, Vec<Vec<Value>>), String> {
    let bytes: Option<Vec<u8>> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [name],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let bytes = bytes.ok_or_else(|| format!("missing master: {name}"))?;
    let mut cursor = Cursor::new(bytes.as_slice());
    let value = rmpv::decode::read_value(&mut cursor).map_err(|e| e.to_string())?;
    if cursor.position() != bytes.len() as u64 {
        return Err(format!("invalid master: {name}"));
    }
    let rows = value
        .as_array()
        .ok_or_else(|| format!("invalid master: {name}"))?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or_else(|| format!("missing master header: {name}"))?
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("invalid master header: {name}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let records = rows
        .iter()
        .skip(1)
        .map(|row| {
            let row = row
                .as_array()
                .ok_or_else(|| format!("invalid master row: {name}"))?;
            if row.len() != header.len() {
                return Err(format!("invalid master row: {name}"));
            }
            Ok(row.clone())
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok((header, records))
}

fn column(header: &[String], name: &str) -> Result<usize, String> {
    header
        .iter()
        .position(|field| field == name)
        .ok_or_else(|| format!("missing master field: {name}"))
}

fn master_number(header: &[String], row: &[Value], name: &str) -> Result<i64, String> {
    let index = column(header, name)?;
    number(&row[index], name)
}

fn resolve_master_state(
    db: &Connection,
    boss_id: i64,
    wave_field: &str,
    escape_field: &str,
) -> Result<(i64, i64), String> {
    let (boss_header, bosses) = master_records(db, "raqbm")?;
    let boss_id_index = column(&boss_header, "raidQuestBossId")?;
    let matches: Vec<_> = bosses
        .iter()
        .filter(|row| number(&row[boss_id_index], "raidQuestBossId").ok() == Some(boss_id))
        .collect();
    let [boss] = matches.as_slice() else {
        return Err("RaidQuestBoss master not found or ambiguous".into());
    };
    let wave_id = master_number(&boss_header, boss, wave_field)?;
    let escape_seconds = master_number(&boss_header, boss, escape_field)?;
    if wave_id <= 0 || escape_seconds <= 0 {
        return Err("RaidQuestBoss difficulty has no valid wave or escape time".into());
    }

    let (wave_header, waves) = master_records(db, "waem")?;
    let wave_id_index = column(&wave_header, "waveId")?;
    let enemy_id_index = column(&wave_header, "enemyId")?;
    let wave_enemies: Vec<_> = waves
        .iter()
        .filter(|row| number(&row[wave_id_index], "waveId").ok() == Some(wave_id))
        .collect();
    if wave_enemies.is_empty() {
        return Err("RaidQuestBoss wave has no enemies".into());
    }

    let (enemy_header, enemies) = master_records(db, "enm")?;
    let enemy_id_column = column(&enemy_header, "enemyId")?;
    let hp_column = column(&enemy_header, "hp")?;
    let mut hit_points = Vec::with_capacity(wave_enemies.len());
    for wave_enemy in wave_enemies {
        let enemy_id = number(&wave_enemy[enemy_id_index], "enemyId")?;
        let matching: Vec<_> = enemies
            .iter()
            .filter(|row| number(&row[enemy_id_column], "enemyId").ok() == Some(enemy_id))
            .collect();
        let [enemy] = matching.as_slice() else {
            return Err("RaidQuest wave enemy master not found or ambiguous".into());
        };
        let hp = number(&enemy[hp_column], "enemy hp")?;
        if hp <= 0 {
            return Err("RaidQuest wave has invalid enemy HP".into());
        }
        hit_points.push(hp);
    }
    // shortcut: use the unique highest enemy HP as boss HP; reject ties until client role metadata is available.
    let max_hp = *hit_points
        .iter()
        .max()
        .ok_or("RaidQuest wave has no enemy HP")?;
    if hit_points.iter().filter(|&&hp| hp == max_hp).count() != 1 {
        return Err("RaidQuest boss HP is ambiguous".into());
    }
    Ok((max_hp, escape_seconds))
}

pub fn ensure_schema(db: &Connection) -> Result<(), String> {
    db.execute_batch("SAVEPOINT raid_boss_upgrade")
        .map_err(|e| e.to_string())?;
    let result = (|| {
        db.execute_batch(CREATE_TABLE).map_err(|e| e.to_string())?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS raid_boss_client_state (
                client_id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(client_id BETWEEN 1 AND 2147483647),
                legacy_id TEXT NOT NULL UNIQUE REFERENCES raid_quest_bosses(raid_quest_boss_unique_id),
                remaining_hp INTEGER CHECK(remaining_hp >= 0)
            );
            INSERT INTO raid_boss_client_state(legacy_id)
            SELECT b.raid_quest_boss_unique_id FROM raid_quest_bosses b
            WHERE NOT EXISTS (SELECT 1 FROM raid_boss_client_state s WHERE s.legacy_id=b.raid_quest_boss_unique_id)
            ORDER BY b.rowid;"
        ).map_err(|e| e.to_string())?;
        Ok::<(), String>(())
    })();
    match result {
        Ok(()) => db
            .execute_batch("RELEASE raid_boss_upgrade")
            .map_err(|e| e.to_string()),
        Err(error) => {
            db.execute_batch("ROLLBACK TO raid_boss_upgrade; RELEASE raid_boss_upgrade")
                .map_err(|e| format!("{error}; rollback failed: {e}"))?;
            Err(error)
        }
    }
}

pub fn register(
    db: &mut Connection,
    owner_unique_id: i64,
    request: &Value,
) -> Result<Value, String> {
    if owner_unique_id <= 0 || !request.is_map() {
        return Err("invalid RaidQuestBossRegister request".into());
    }
    let raid_quest_kind = scalar(&request["raidQuestKind"], "raidQuestKind")?;
    let raid_quest_boss_id = number(&request["raidQuestBossId"], "raidQuestBossId")?;
    let (raid_quest_difficulty, wave_field, escape_field) = difficulty(request)?;
    let appearance_number = number(&request["appearanceNumber"], "appearanceNumber")?;
    let raid_event_story_id = optional_number(request, "raidEventStoryId")?;
    let guild_battle_id = optional_number(request, "guildBattleId")?;
    let lap_number = optional_number(request, "lapNumber")?;
    let turn_number = optional_number(request, "turnNumber")?;
    let (remaining_hp, escape_seconds) =
        resolve_master_state(db, raid_quest_boss_id, wave_field, escape_field)?;
    let appearance_time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let appearance_time = i64::try_from(appearance_time).map_err(|e| e.to_string())?;
    let escape_time = appearance_time
        .checked_add(escape_seconds)
        .ok_or("escape time overflow")?;
    let boss_unique_id = uuid::Uuid::new_v4().simple().to_string();
    let mut empty_log = Vec::new();
    rmpv::encode::write_value(&mut empty_log, &Value::Array(Vec::new()))
        .map_err(|e| e.to_string())?;

    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    ensure_schema(&tx)?;
    tx.execute(
        "INSERT OR IGNORE INTO raid_quest_bosses(
            raid_quest_boss_unique_id,owner_unique_id,raid_quest_kind,raid_quest_boss_id,
            raid_quest_difficulty,raid_quest_boss_state,appearance_number,appearance_time,
            remaining_hp,escape_time,damage_log_binary,appeared_raid_event_story_id,
            appeared_guild_battle_boss_id,guild_battle_id,lap_number,turn_number,
            reward_receive_log_binary
         ) VALUES (?1,?2,?3,?4,?5,1,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?10)",
        params![
            boss_unique_id,
            owner_unique_id,
            raid_quest_kind,
            raid_quest_boss_id,
            raid_quest_difficulty,
            appearance_number,
            appearance_time,
            remaining_hp,
            escape_time,
            empty_log,
            raid_event_story_id,
            guild_battle_id,
            guild_battle_id,
            lap_number,
            turn_number
        ],
    )
    .map_err(|e| e.to_string())?;
    ensure_schema(&tx)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(Value::Map(Vec::new()))
}

pub fn fetch_list(
    db: &Connection,
    contracts: &serde_json::Value,
    owner_unique_id: i64,
) -> Result<Value, String> {
    if owner_unique_id <= 0 {
        return Err("invalid ownerUniqueId".into());
    }
    let expected_header = contracts
        .get(LIST_PATH)
        .and_then(|schema| schema.get("fields"))
        .and_then(|fields| fields.get("header"))
        .and_then(|header| header.get("fields"))
        .and_then(serde_json::Value::as_array)
        .ok_or("missing RaidQuestBossListFetch header")?;
    if expected_header.len() != LIST_HEADER.len()
        || expected_header
            .iter()
            .zip(LIST_HEADER)
            .any(|(field, expected)| field.as_str() != Some(expected))
    {
        return Err("invalid RaidQuestBossListFetch header".into());
    }
    let header = Value::Array(
        LIST_HEADER
            .iter()
            .map(|field| Value::from(*field))
            .collect(),
    );
    ensure_schema(db)?;

    let mut statement = db
        .prepare(
            "SELECT s.client_id,owner_unique_id,raid_quest_boss_id,
                    raid_quest_difficulty,raid_quest_boss_state,appearance_time,COALESCE(s.remaining_hp,b.remaining_hp),
                    escape_time,damage_log_binary,appeared_raid_event_story_id,
                    appeared_guild_battle_boss_id,relief_request_count,last_relief_request_time,
                    reward_receive_log_binary
             FROM raid_quest_bosses b JOIN raid_boss_client_state s ON s.legacy_id=b.raid_quest_boss_unique_id
             WHERE owner_unique_id=?1
             ORDER BY appearance_time,b.raid_quest_boss_unique_id",
        )
        .map_err(|e| e.to_string())?;
    let rows = statement
        .query_map([owner_unique_id], |row| {
            Ok(Value::Array(vec![
                Value::from(row.get::<_, i64>(0)?.to_string()),
                Value::from(row.get::<_, i64>(1)?.to_string()),
                Value::from(row.get::<_, i64>(2)?.to_string()),
                Value::from(row.get::<_, i64>(3)?.to_string()),
                Value::from(row.get::<_, i64>(4)?.to_string()),
                Value::from(row.get::<_, i64>(5)?.to_string()),
                Value::from(row.get::<_, i64>(6)?.to_string()),
                Value::from(row.get::<_, i64>(7)?.to_string()),
                Value::Binary(row.get::<_, Vec<u8>>(8)?),
                Value::from(row.get::<_, i64>(9)?.to_string()),
                Value::from(row.get::<_, i64>(10)?.to_string()),
                Value::from(row.get::<_, i64>(11)?.to_string()),
                Value::from(row.get::<_, i64>(12)?.to_string()),
                Value::Binary(row.get::<_, Vec<u8>>(13)?),
            ]))
        })
        .map_err(|e| e.to_string())?;
    let datas = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    Ok(Value::Map(vec![
        (Value::from("header"), header),
        (Value::from("datas"), Value::Array(datas)),
    ]))
}
