use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

#[derive(Debug)]
pub struct StartedRaid {
    pub id: i64,
    pub token: String,
    pub wave_id: i64,
    pub party_id: i64,
    pub started_at: i64,
}

fn integer(value: &Value, name: &str) -> Result<i64, String> {
    value
        .as_i64()
        .or_else(|| value.as_u64().and_then(|v| i64::try_from(v).ok()))
        .or_else(|| value.as_str().and_then(|v| v.parse().ok()))
        .ok_or_else(|| format!("invalid {name}"))
}

fn master_field(
    db: &Connection,
    name: &str,
    id_field: &str,
    id: i64,
    field: &str,
) -> Result<i64, String> {
    let (header, rows) = crate::raid_boss::master_records(db, name)?;
    let key = header
        .iter()
        .position(|x| x == id_field)
        .ok_or("missing master id field")?;
    let value = header
        .iter()
        .position(|x| x == field)
        .ok_or("missing master field")?;
    let matches: Vec<_> = rows
        .iter()
        .filter(|row| integer(&row[key], id_field).ok() == Some(id))
        .collect();
    let [row] = matches.as_slice() else {
        return Err(format!("missing or ambiguous {name}"));
    };
    integer(&row[value], field)
}

pub fn start(
    db: &mut Connection,
    owner: i64,
    request: &Value,
    now: i64,
) -> Result<StartedRaid, String> {
    if owner <= 0 || now < 0 || !request.is_map() {
        return Err("invalid raid start".into());
    }
    let kind = integer(&request["raidQuestKind"], "raidQuestKind")?;
    let boss = integer(&request["raidQuestBossUniqueId"], "raidQuestBossUniqueId")?;
    let settings = integer(
        &request["raidQuestBattleSettingsId"],
        "raidQuestBattleSettingsId",
    )?;
    let party = integer(&request["partyUniqueId"], "partyUniqueId")?;
    if !(1..=2).contains(&kind)
        || !(1..=i32::MAX as i64).contains(&boss)
        || !(1..=3).contains(&settings)
        || party <= 0
    {
        return Err("unsupported raid start".into());
    }
    match &request["harvestMemoBinary"] {
        Value::Nil => (),
        Value::Binary(bytes) if bytes.is_empty() => (),
        Value::Binary(_) => return Err("raid harvest memo not implemented".into()),
        _ => return Err("invalid harvestMemoBinary".into()),
    }
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    crate::raid_boss::ensure_schema(&tx)?;
    crate::items::initialize_schema(&tx)?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS raid_extra_sessions (
        id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id BETWEEN 1 AND 2147483647),
        owner_id INTEGER NOT NULL, boss_id INTEGER NOT NULL, token TEXT NOT NULL UNIQUE,
        party_id INTEGER NOT NULL, wave_id INTEGER NOT NULL, start_hp INTEGER NOT NULL,
        started_at INTEGER NOT NULL, status TEXT NOT NULL CHECK(status IN ('active','finished'))
    );
    CREATE UNIQUE INDEX IF NOT EXISTS raid_extra_active_owner ON raid_extra_sessions(owner_id) WHERE status='active';").map_err(|e| e.to_string())?;
    let (master_id, difficulty, hp, escape): (i64, i64, i64, i64) = tx.query_row(
        "SELECT b.raid_quest_boss_id,b.raid_quest_difficulty,COALESCE(s.remaining_hp,b.remaining_hp),b.escape_time
         FROM raid_quest_bosses b JOIN raid_boss_client_state s ON s.legacy_id=b.raid_quest_boss_unique_id
         WHERE s.client_id=?1 AND b.owner_unique_id=?2 AND b.raid_quest_kind=?3 AND b.raid_quest_boss_state=1",
        params![boss,owner,kind.to_string()], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))
    ).optional().map_err(|e| e.to_string())?.ok_or("raid boss unavailable")?;
    if hp <= 0 || now >= escape {
        return Err("raid boss unavailable".into());
    }
    let party_ok: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM parties WHERE id=?1 AND player_id=?2)",
            params![party, owner],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !party_ok {
        return Err("party not found".into());
    }
    for (table, column) in [
        ("battle_sessions", "player_id"),
        ("event_quest_battle_sessions", "owner_unique_id"),
    ] {
        let exists: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
                [table],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if exists && tx.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE {column}=?1 AND status='active')"), [owner], |r| r.get::<_,bool>(0)).map_err(|e| e.to_string())? {
            return Err("battle already active".into());
        }
    }
    let wave_field = match difficulty {
        1 => "beginnerWaveId",
        2 => "intermediateWaveId",
        3 => "advancedWaveId",
        4 => "rareWaveId",
        _ => return Err("invalid difficulty".into()),
    };
    let bp_field = if kind == 2 {
        "eventSelfConsumedBp"
    } else {
        match difficulty {
            1 => "beginnerSelfConsumedBp",
            2 => "intermediateSelfConsumedBp",
            3 => "advancedSelfConsumedBp",
            _ => return Err("unsupported normal raid difficulty".into()),
        }
    };
    let wave = master_field(&tx, "raqbm", "raidQuestBossId", master_id, wave_field)?;
    let cost = master_field(
        &tx,
        "raqbsm",
        "raidQuestBattleSettingsId",
        settings,
        bp_field,
    )?;
    if wave <= 0 || cost < 0 {
        return Err("invalid raid master".into());
    }
    tx.execute(
        "INSERT OR IGNORE INTO player_bp(player_id,bp) VALUES(?1,10)",
        [owner],
    )
    .map_err(|e| e.to_string())?;
    if tx
        .execute(
            "UPDATE player_bp SET bp=bp-?1 WHERE player_id=?2 AND bp>=?1",
            params![cost, owner],
        )
        .map_err(|e| e.to_string())?
        != 1
    {
        return Err("insufficient BP".into());
    }
    let token = uuid::Uuid::new_v4().to_string();
    tx.execute("INSERT INTO raid_extra_sessions(owner_id,boss_id,token,party_id,wave_id,start_hp,started_at,status) VALUES(?1,?2,?3,?4,?5,?6,?7,'active')",params![owner,boss,token,party,wave,hp,now]).map_err(|e| e.to_string())?;
    let id = tx.last_insert_rowid();
    tx.commit().map_err(|e| e.to_string())?;
    Ok(StartedRaid {
        id,
        token,
        wave_id: wave,
        party_id: party,
        started_at: now,
    })
}

pub fn finish(db: &mut Connection, owner: i64, request: &Value) -> Result<(), String> {
    let token = request["battleSessionToken"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("invalid battleSessionToken")?;
    let damage = integer(&request["damageValue"], "damageValue")?;
    if owner <= 0 || damage < 0 {
        return Err("invalid raid finish".into());
    }
    for field in ["partyRecordBinary", "logBinary", "playingRecordBinary"] {
        if !request[field].is_nil() && !matches!(request[field], Value::Binary(_)) {
            return Err(format!("invalid {field}"));
        }
    }
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let (boss, start_hp): (i64,i64) = tx.query_row("SELECT boss_id,start_hp FROM raid_extra_sessions WHERE owner_id=?1 AND token=?2 AND status='active'",params![owner,token],|r| Ok((r.get(0)?,r.get(1)?))).optional().map_err(|e| e.to_string())?.ok_or("active raid session not found")?;
    if !request["startHp"].is_nil() && integer(&request["startHp"], "startHp")? != start_hp {
        return Err("raid start HP mismatch".into());
    }
    let hp: i64 = tx.query_row("SELECT COALESCE(s.remaining_hp,b.remaining_hp) FROM raid_boss_client_state s JOIN raid_quest_bosses b ON b.raid_quest_boss_unique_id=s.legacy_id WHERE s.client_id=?1 AND b.owner_unique_id=?2 AND b.raid_quest_boss_state=1",params![boss,owner],|r|r.get(0)).optional().map_err(|e|e.to_string())?.ok_or("raid boss unavailable")?;
    if hp != start_hp {
        return Err("raid boss HP changed during battle".into());
    }
    // shortcut: damage is client reported; require authoritative combat verification when available.
    let remaining = hp.saturating_sub(damage).max(0);
    tx.execute(
        "UPDATE raid_boss_client_state SET remaining_hp=?1 WHERE client_id=?2",
        params![remaining, boss],
    )
    .map_err(|e| e.to_string())?;
    if remaining == 0 {
        tx.execute("UPDATE raid_quest_bosses SET raid_quest_boss_state=2 WHERE raid_quest_boss_unique_id=(SELECT legacy_id FROM raid_boss_client_state WHERE client_id=?1)",[boss]).map_err(|e|e.to_string())?;
    }
    tx.execute("UPDATE raid_extra_sessions SET status='finished' WHERE owner_id=?1 AND token=?2 AND status='active'",params![owner,token]).map_err(|e|e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

pub fn receive_reward(
    _db: &mut Connection,
    _owner: i64,
    _request: &Value,
) -> Result<Value, String> {
    Err("raid reward selection and claim are not implemented".into())
}
