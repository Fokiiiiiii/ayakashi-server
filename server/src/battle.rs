use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension};
use std::{collections::HashSet, io::Cursor};
use uuid::Uuid;

pub struct StartedBattle {
    pub token: String,
    pub wave_id: i64,
}

#[derive(Clone, Copy)]
pub enum Outcome {
    Success,
    Failure,
}

fn integer(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|v| v.parse().ok()))
}

fn record(
    db: &Connection,
    name: &str,
    id_field: &str,
    id: i64,
) -> Result<Vec<(String, Value)>, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [name],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let value = rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let rows = value.as_array().ok_or("invalid master rows")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing master header")?;
    let index = header
        .iter()
        .position(|x| x.as_str() == Some(id_field))
        .ok_or("missing master ID")?;
    for row in rows.iter().skip(1).filter_map(Value::as_array) {
        if row.get(index).and_then(integer) == Some(id) {
            if row.len() != header.len() {
                return Err("invalid master row".into());
            }
            return header
                .iter()
                .zip(row)
                .map(|(k, v)| {
                    Ok((
                        k.as_str().ok_or("invalid master field")?.to_owned(),
                        v.clone(),
                    ))
                })
                .collect();
        }
    }
    Err("master record not found".into())
}

fn field(row: &[(String, Value)], name: &str) -> Result<i64, String> {
    row.iter()
        .find(|(key, _)| key == name)
        .and_then(|(_, value)| integer(value))
        .ok_or_else(|| format!("invalid master field: {name}"))
}

#[derive(Debug, PartialEq, Eq)]
pub struct RewardSlot {
    pub weight: i64,
    pub kind: i64,
    pub id: i64,
    pub amount: i64,
    pub treasure_box_id: i64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct DropCandidate {
    pub wave_enemy_id: i64,
    pub drop_id: i64,
    pub drop_rate: i64,
    pub slots: Vec<RewardSlot>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct RewardPreview {
    pub wave_id: i64,
    pub user_experience: i64,
    pub unit_experience: i64,
    pub drop_candidates: Vec<DropCandidate>,
}

fn records_matching(
    db: &Connection,
    name: &str,
    key: &str,
    value: i64,
) -> Result<Vec<Vec<(String, Value)>>, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [name],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let rows = rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let rows = rows.as_array().ok_or("invalid master rows")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing master header")?;
    let names: Vec<String> = header
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or("invalid master field".to_string())
        })
        .collect::<Result<_, _>>()?;
    let index = names
        .iter()
        .position(|v| v == key)
        .ok_or("missing master group field")?;
    let mut result = Vec::new();
    for row in rows.iter().skip(1) {
        let row = row.as_array().ok_or("invalid master row")?;
        if row.len() != names.len() {
            return Err("invalid master row".into());
        }
        if row
            .get(index)
            .and_then(integer)
            .ok_or("invalid master group")?
            == value
        {
            result.push(names.iter().cloned().zip(row.iter().cloned()).collect());
        }
    }
    Ok(result)
}

/// Master-defined candidates only; does not roll or award rewards.
pub fn preview_rewards(
    db: &Connection,
    episode: i64,
    difficulty: i64,
) -> Result<RewardPreview, String> {
    let quest_field = match difficulty {
        1 => "beginnerMainQuestId",
        2 => "intermediateMainQuestId",
        3 => "advancedMainQuestId",
        _ => return Err("unsupported difficulty".into()),
    };
    let episode_data = record(db, "maqem", "mainQuestEpisodeId", episode)?;
    let quest_id = field(&episode_data, quest_field)?;
    if quest_id <= 0 {
        return Err("quest not available".into());
    }
    let quest = record(db, "maqm", "mainQuestId", quest_id)?;
    let wave_id = field(&quest, "waveId")?;
    let user_experience = field(&quest, "obtainedUserExperience")?;
    let unit_experience = field(&quest, "obtainedUnitExperience")?;
    if wave_id <= 0 || user_experience < 0 || unit_experience < 0 {
        return Err("invalid quest reward master".into());
    }
    let mut drop_candidates = Vec::new();
    for wave_enemy in records_matching(db, "waem", "waveId", wave_id)? {
        let wave_enemy_id = field(&wave_enemy, "waveEnemyId")?;
        let enemy_id = field(&wave_enemy, "enemyId")?;
        if wave_enemy_id <= 0 || enemy_id < 0 {
            return Err("invalid wave enemy master".into());
        }
        if enemy_id == 0 {
            continue;
        }
        let enemy = record(db, "enm", "enemyId", enemy_id)?;
        let group = field(&enemy, "dropGroupId")?;
        if group < 0 {
            return Err("invalid drop group".into());
        }
        if group == 0 {
            continue;
        }
        let drops = records_matching(db, "drm", "dropGroupId", group)?;
        if drops.is_empty() {
            return Err("drop group not found".into());
        }
        for drop in drops {
            let drop_id = field(&drop, "dropId")?;
            let drop_rate = field(&drop, "dropRate")?;
            if drop_id <= 0 || !(0..=10_000).contains(&drop_rate) {
                return Err("invalid drop master".into());
            }
            let mut slots = Vec::with_capacity(5);
            for i in 1..=5 {
                let slot = RewardSlot {
                    weight: field(&drop, &format!("dropWeight{i}"))?,
                    kind: field(&drop, &format!("rewardKind{i}"))?,
                    id: field(&drop, &format!("rewardId{i}"))?,
                    amount: field(&drop, &format!("rewardAmount{i}"))?,
                    treasure_box_id: field(&drop, &format!("treasureBoxId{i}"))?,
                };
                if [
                    slot.weight,
                    slot.kind,
                    slot.id,
                    slot.amount,
                    slot.treasure_box_id,
                ]
                .iter()
                .any(|v| *v < 0)
                {
                    return Err("invalid drop slot".into());
                }
                slots.push(slot);
            }
            drop_candidates.push(DropCandidate {
                wave_enemy_id,
                drop_id,
                drop_rate,
                slots,
            });
        }
    }
    Ok(RewardPreview {
        wave_id,
        user_experience,
        unit_experience,
        drop_candidates,
    })
}

const SESSION_TABLES: [(&str, &str); 3] = [
    ("battle_sessions", "player_id"),
    ("event_quest_battle_sessions", "owner_unique_id"),
    ("raid_extra_sessions", "owner_id"),
];

fn session_table_exists(db: &Connection, table: &str) -> Result<bool, String> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [table],
        |r| r.get(0),
    )
    .map_err(|e| e.to_string())
}

/// Call while holding an immediate write transaction.
pub fn ensure_no_active_session(db: &Connection, owner: i64) -> Result<(), String> {
    if owner <= 0 {
        return Err("invalid owner".into());
    }
    for (table, column) in SESSION_TABLES {
        if session_table_exists(db, table)? {
            let active: bool = db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE {column}=?1 AND status='active')"), [owner], |r| r.get(0)).map_err(|e| e.to_string())?;
            if active {
                return Err("battle already active".into());
            }
        }
    }
    Ok(())
}

/// Allocate and insert within the same immediate transaction.
pub fn next_session_id(db: &Connection) -> Result<i64, String> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS battle_session_id_counter (
        id INTEGER PRIMARY KEY CHECK(id=1), last_id INTEGER NOT NULL CHECK(last_id BETWEEN 0 AND 2147483647)
    )").map_err(|e| e.to_string())?;
    let mut max_id: i64 = db
        .query_row(
            "SELECT last_id FROM battle_session_id_counter WHERE id=1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or(0);
    for (table, _) in SESSION_TABLES {
        if session_table_exists(db, table)? {
            let value: Option<i64> = db
                .query_row(&format!("SELECT MAX(id) FROM {table}"), [], |r| r.get(0))
                .map_err(|e| e.to_string())?;
            max_id = max_id.max(value.unwrap_or(0));
        }
    }
    if session_table_exists(db, "sqlite_sequence")? {
        for (table, _) in SESSION_TABLES {
            let value: Option<i64> = db
                .query_row(
                    "SELECT seq FROM sqlite_sequence WHERE name=?1",
                    [table],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            max_id = max_id.max(value.unwrap_or(0));
        }
    }
    let id = max_id
        .checked_add(1)
        .filter(|v| *v <= i32::MAX as i64)
        .ok_or("battle session IDs exhausted")?;
    db.execute("INSERT INTO battle_session_id_counter(id,last_id) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET last_id=excluded.last_id", [id]).map_err(|e| e.to_string())?;
    Ok(id)
}

/// Build the session response using stored values; reject ambiguous legacy rows.
pub fn fetch_session_response(db: &Connection, owner: i64) -> Result<Value, String> {
    db.execute_batch("SAVEPOINT fetch_battle_session")
        .map_err(|e| e.to_string())?;
    let result = fetch_session_response_inner(db, owner);
    match result {
        Ok(value) => {
            db.execute_batch("RELEASE fetch_battle_session")
                .map_err(|e| e.to_string())?;
            Ok(value)
        }
        Err(error) => {
            db.execute_batch("ROLLBACK TO fetch_battle_session; RELEASE fetch_battle_session")
                .map_err(|e| format!("{error}; rollback failed: {e}"))?;
            Err(error)
        }
    }
}

fn fetch_session_response_inner(db: &Connection, owner: i64) -> Result<Value, String> {
    if owner <= 0 {
        return Err("invalid owner".into());
    }
    let mut sessions: Vec<(i64, String, i64, i64, i64, Vec<(&str, i64)>, &str)> = Vec::new();
    if session_table_exists(db, "battle_sessions")? {
        let mut q = db.prepare("SELECT id,token,party_id,wave_id,started_at,episode_id,difficulty FROM battle_sessions WHERE player_id=?1 AND status='active'").map_err(|e| e.to_string())?;
        let rows = q
            .query_map([owner], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    vec![
                        ("mainQuestEpisodeId", r.get(5)?),
                        ("mainQuestDifficulty", r.get(6)?),
                    ],
                    "battle_sessions",
                ))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            sessions.push(row.map_err(|e| e.to_string())?);
        }
    }
    if session_table_exists(db, "event_quest_battle_sessions")? {
        let mut q = db.prepare("SELECT id,token,party_unique_id,wave_id,started_at,event_quest_id,event_quest_level_id FROM event_quest_battle_sessions WHERE owner_unique_id=?1 AND status='active'").map_err(|e| e.to_string())?;
        let rows = q
            .query_map([owner], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    vec![
                        ("eventQuestId", r.get(5)?),
                        ("eventQuestLevelId", r.get(6)?),
                    ],
                    "event_quest_battle_sessions",
                ))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            sessions.push(row.map_err(|e| e.to_string())?);
        }
    }
    if session_table_exists(db, "raid_extra_sessions")? {
        let mut q = db.prepare("SELECT id,token,party_id,wave_id,started_at,boss_id FROM raid_extra_sessions WHERE owner_id=?1 AND status='active'").map_err(|e| e.to_string())?;
        let rows = q
            .query_map([owner], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (id, token, party, wave, time, boss) = row.map_err(|e| e.to_string())?;
            if !session_table_exists(db, "raid_session_settings")? {
                return Err("raid session settings unavailable".into());
            }
            let (kind,settings): (String,i64) = db.query_row("SELECT b.raid_quest_kind,t.settings_id FROM raid_boss_client_state s JOIN raid_quest_bosses b ON b.raid_quest_boss_unique_id=s.legacy_id JOIN raid_session_settings t ON t.session_id=?1 WHERE s.client_id=?2 AND b.owner_unique_id=?3",params![id,boss,owner],|r| Ok((r.get(0)?,r.get(1)?))).optional().map_err(|e| e.to_string())?.ok_or("raid session metadata unavailable")?;
            let kind: i64 = kind.parse().map_err(|_| "invalid saved raid kind")?;
            sessions.push((
                id,
                token,
                party,
                wave,
                time,
                vec![
                    ("raidQuestKind", kind),
                    ("raidQuestBossUniqueId", boss),
                    ("raidQuestBattleSettingsId", settings),
                ],
                "raid_extra_sessions",
            ));
        }
    }
    if sessions.len() > 1 {
        return Err("multiple active battle sessions".into());
    }
    let Some((id, token, party, wave, time, extra, source)) = sessions.pop() else {
        return Ok(Value::Map(vec![(
            Value::from("started"),
            Value::from(false),
        )]));
    };
    if !(1..=i32::MAX as i64).contains(&id) {
        return Err("invalid battle session id".into());
    }
    for (table, _) in SESSION_TABLES {
        if table != source && session_table_exists(db, table)? {
            let collision: bool = db
                .query_row(
                    &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id=?1)"),
                    [id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            if collision {
                return Err("ambiguous legacy battle session id".into());
            }
        }
    }
    // shortcut: battleRuleId and partyEntryJson follow the existing response until client evidence is available.
    let mut data = vec![
        (Value::from("battleSessionUniqueId"), Value::from(id)),
        (Value::from("ownerUniqueId"), Value::from(owner)),
        (Value::from("battleSessionToken"), Value::from(token)),
        (Value::from("waveId"), Value::from(wave)),
        (Value::from("battleRuleId"), Value::from(1)),
        (Value::from("partyUniqueId"), Value::from(party)),
        (Value::from("partyEntryJson"), Value::from("")),
        (Value::from("sessionStartTime"), Value::from(time)),
    ];
    data.extend(
        extra
            .into_iter()
            .map(|(k, v)| (Value::from(k), Value::from(v))),
    );
    Ok(Value::Map(vec![
        (Value::from("started"), Value::from(true)),
        (Value::from("data"), Value::Map(data)),
    ]))
}

pub fn start(
    db: &mut Connection,
    player: i64,
    episode: i64,
    difficulty: i64,
    party: i64,
    now: i64,
) -> Result<StartedBattle, String> {
    if now < 0 {
        return Err("invalid time".into());
    }
    let (quest_field, tried) = match difficulty {
        1 => ("beginnerMainQuestId", 1),
        2 => ("intermediateMainQuestId", 2),
        3 => ("advancedMainQuestId", 4),
        _ => return Err("unsupported difficulty".into()),
    };
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    ensure_no_active_session(&tx, player)?;
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM parties WHERE id=?1 AND player_id=?2)",
            params![party, player],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !exists {
        return Err("party not found".into());
    }
    let progress: i64 = tx
        .query_row(
            "SELECT status FROM quest_progress WHERE player_id=?1 AND episode_id=?2",
            params![player, episode],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or(0);
    if difficulty > 1 && progress & 8 == 0 {
        return Err("beginner quest not cleared".into());
    }
    let episode_data = record(&tx, "maqem", "mainQuestEpisodeId", episode)?;
    let quest_id = field(&episode_data, quest_field)?;
    if quest_id <= 0 {
        return Err("quest not available".into());
    }
    let quest = record(&tx, "maqm", "mainQuestId", quest_id)?;
    let cost = field(&quest, "consumedAp")?;
    let wave = field(&quest, "waveId")?;
    if cost < 0 || wave <= 0 {
        return Err("invalid quest master".into());
    }
    let (ap, max_ap, updated): (i64, i64, i64) = tx
        .query_row(
            "SELECT ap,max_ap,ap_updated_at FROM players WHERE id=?1",
            [player],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|e| e.to_string())?;
    if ap < 0 || max_ap < 0 || updated < 0 {
        return Err("invalid player AP".into());
    }
    if updated > now {
        return Err("invalid player AP time".into());
    }
    let elapsed = now - updated;
    let restored = if ap < max_ap && updated != 0 {
        (elapsed / 180).min(max_ap - ap)
    } else {
        0
    };
    let available = ap.checked_add(restored).ok_or("AP overflow")?;
    if available < cost {
        return Err("insufficient AP".into());
    }
    let next_update = if updated == 0 || available >= max_ap {
        now
    } else {
        updated.saturating_add(restored * 180)
    };
    tx.execute(
        "UPDATE players SET ap=?1,ap_updated_at=?2 WHERE id=?3",
        params![available - cost, next_update, player],
    )
    .map_err(|e| e.to_string())?;
    tx.execute("INSERT INTO quest_progress(player_id,episode_id,status) VALUES (?1,?2,?3) ON CONFLICT(player_id,episode_id) DO UPDATE SET status=status | excluded.status",params![player,episode,tried]).map_err(|e|e.to_string())?;
    let token = Uuid::new_v4().to_string();
    let id = next_session_id(&tx)?;
    tx.execute("INSERT INTO battle_sessions(id,player_id,token,episode_id,difficulty,party_id,wave_id,ap_cost,status,started_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'active',?9)",params![id,player,token,episode,difficulty,party,wave,cost,now]).map_err(|e|e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(StartedBattle {
        token,
        wave_id: wave,
    })
}

pub fn read_adventure(db: &mut Connection, player: i64, episode: i64) -> Result<(), String> {
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let data = record(&tx, "maqem", "mainQuestEpisodeId", episode)?;
    if field(&data, "mainQuestPartKind")? != 2 {
        return Err("episode is not an adventure".into());
    }
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
            [player],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !exists {
        return Err("player not found".into());
    }
    tx.execute("INSERT INTO quest_progress(player_id,episode_id,status) VALUES (?1,?2,63) ON CONFLICT(player_id,episode_id) DO UPDATE SET status=status | 63",params![player,episode]).map_err(|e|e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Debug)]
struct RewardGrant {
    reward_type: &'static str,
    reward_kind: i64,
    reward_id: i64,
    amount: i64,
    treasure_box_id: i64,
}

fn append_drop_reward(
    db: &Connection,
    reward_kind: i64,
    reward_id: i64,
    amount: i64,
    treasure_box_id: i64,
    pack_path: &mut HashSet<i64>,
    grants: &mut Vec<RewardGrant>,
    depth: usize,
) -> Result<(), String> {
    if amount == 0 {
        return Ok(());
    }
    if reward_kind != 7 {
        grants.push(RewardGrant {
            reward_type: "drop",
            reward_kind,
            reward_id,
            amount,
            treasure_box_id,
        });
        return Ok(());
    }
    if depth >= 16 || !pack_path.insert(reward_id) {
        return Err("invalid item pack nesting".into());
    }
    let pack = record(db, "itpm", "itemPackId", reward_id)?;
    let group = field(&pack, "itemPackContentsGroupId")?;
    if group <= 0 {
        return Err("invalid item pack contents group".into());
    }
    let contents = records_matching(db, "itpcm", "itemPackContentsGroupId", group)?;
    if contents.is_empty() {
        return Err("item pack contents not found".into());
    }
    for content in contents {
        let content_id = field(&content, "itemPackContentsId")?;
        let kind = field(&content, "rewardKind")?;
        let id = field(&content, "rewardId")?;
        let content_amount = field(&content, "rewardAmount")?;
        let bonus = field(&content, "isBonusItem")?;
        if content_id <= 0 || kind < 0 || id < 0 || content_amount < 0 || !(0..=1).contains(&bonus)
        {
            return Err("invalid item pack contents".into());
        }
        let amount = content_amount
            .checked_mul(amount)
            .ok_or("item pack reward amount overflow")?;
        append_drop_reward(
            db,
            kind,
            id,
            amount,
            treasure_box_id,
            pack_path,
            grants,
            depth + 1,
        )?;
    }
    pack_path.remove(&reward_id);
    Ok(())
}

fn reward_grants(db: &Connection, preview: &RewardPreview) -> Result<Vec<RewardGrant>, String> {
    let mut grants = Vec::new();
    for (reward_type, amount) in [
        ("user_experience", preview.user_experience),
        ("unit_experience", preview.unit_experience),
    ] {
        if amount > 0 {
            grants.push(RewardGrant {
                reward_type,
                reward_kind: 0,
                reward_id: 0,
                amount,
                treasure_box_id: 0,
            });
        }
    }

    for candidate in &preview.drop_candidates {
        let drop_roll = Uuid::new_v4().as_u128() % 10_000;
        if drop_roll >= candidate.drop_rate as u128 {
            continue;
        }
        let total_weight = candidate.slots.iter().try_fold(0_i64, |total, slot| {
            total.checked_add(slot.weight).ok_or("drop weight overflow")
        })?;
        if total_weight == 0 {
            continue;
        }
        let mut selected_weight = (Uuid::new_v4().as_u128() % total_weight as u128) as i64;
        let Some(slot) = candidate.slots.iter().find(|slot| {
            if selected_weight < slot.weight {
                true
            } else {
                selected_weight -= slot.weight;
                false
            }
        }) else {
            return Err("drop weight selection failed".into());
        };
        let mut pack_path = HashSet::new();
        append_drop_reward(
            db,
            slot.kind,
            slot.id,
            slot.amount,
            slot.treasure_box_id,
            &mut pack_path,
            &mut grants,
            0,
        )?;
    }
    Ok(grants)
}

fn add_party_unit_experience(
    tx: &rusqlite::Transaction<'_>,
    player: i64,
    party: i64,
    amount: i64,
) -> Result<i64, String> {
    // shortcut: the current party schema stores one unit_id; expand this when multi-member links are persisted.
    let unit_unique_id: Option<i64> = tx
        .query_row(
            "SELECT unit_id FROM parties WHERE id=?1 AND player_id=?2",
            params![party, player],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .flatten();
    let unit_unique_id = unit_unique_id
        .filter(|id| *id > 0)
        .ok_or("party unit not found")?;
    let (unit_id, stored_level): (i64, i64) = tx
        .query_row(
            "SELECT unit_id,level FROM units WHERE id=?1 AND player_id=?2",
            params![unit_unique_id, player],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or("party unit record not found")?;
    if stored_level <= 0 {
        return Err("invalid party unit level".into());
    }

    let bytes: Vec<u8> = tx
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature='max_roster_units'",
            [player],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let byte_len = bytes.len() as u64;
    let mut cursor = Cursor::new(bytes);
    let value = rmpv::decode::read_value(&mut cursor).map_err(|e| e.to_string())?;
    if cursor.position() != byte_len {
        return Err("trailing roster data".into());
    }
    let mut rows = value
        .as_array()
        .cloned()
        .ok_or("invalid saved unit roster")?;
    let matching: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            row.as_array()
                .and_then(|fields| fields.first())
                .and_then(integer)
                .filter(|id| *id == unit_unique_id)
                .map(|_| index)
        })
        .collect();
    let [row_index] = matching.as_slice() else {
        return Err("party unit missing or duplicated in roster".into());
    };
    let fields = match &mut rows[*row_index] {
        Value::Array(fields) if fields.len() == 14 => fields,
        _ => return Err("invalid saved unit roster row".into()),
    };
    let current_level = integer(&fields[3]).ok_or("invalid roster unit level")?;
    let current_experience = integer(&fields[4]).ok_or("invalid roster unit experience")?;
    if current_level != stored_level || current_level <= 0 || current_experience < 0 {
        return Err("unit database and roster state mismatch".into());
    }

    let unit_master = record(tx, "unm", "unitId", unit_id)?;
    let rarity_id = field(&unit_master, "unitRarityId")?;
    let rarity = record(tx, "unrm", "unitRarityId", rarity_id)?;
    let max_level = field(&rarity, "maxUnitLevelId")?;
    if !(1..=1000).contains(&max_level) || current_level > max_level {
        return Err("invalid unit level cap".into());
    }

    let mut thresholds = Vec::with_capacity(max_level as usize);
    for level in 1..=max_level {
        let master = record(tx, "unlm", "unitLevelId", level)?;
        let threshold = field(&master, "needTotalExperience")?;
        if threshold < 0 || thresholds.last().is_some_and(|last| *last > threshold) {
            return Err("invalid unit experience master".into());
        }
        thresholds.push(threshold);
    }
    let max_experience = *thresholds.last().ok_or("unit level master is empty")?;
    let current_master_level = thresholds
        .iter()
        .rposition(|threshold| *threshold <= current_experience)
        .map(|index| index as i64 + 1)
        .ok_or("unit experience below level-one requirement")?;
    if current_master_level != current_level || current_experience > max_experience {
        return Err("unit level and experience are inconsistent".into());
    }

    let total_experience = current_experience
        .checked_add(amount)
        .ok_or("unit experience overflow")?;
    // The master defines no overflow conversion; keep experience at the max-level threshold.
    let experience = total_experience.min(max_experience);
    let level = thresholds
        .iter()
        .rposition(|threshold| *threshold <= experience)
        .map(|index| index as i64 + 1)
        .ok_or("unit experience below level-one requirement")?;
    fields[3] = Value::from(level.to_string());
    fields[4] = Value::from(experience.to_string());

    let changed = tx
        .execute(
            "UPDATE units SET level=?1 WHERE id=?2 AND player_id=?3",
            params![level, unit_unique_id, player],
        )
        .map_err(|e| e.to_string())?;
    if changed != 1 {
        return Err("party unit update failed".into());
    }
    let mut encoded = Vec::new();
    rmpv::encode::write_value(&mut encoded, &Value::Array(rows)).map_err(|e| e.to_string())?;
    let changed = tx
        .execute(
            "UPDATE player_features SET value=?1
             WHERE player_id=?2 AND feature='max_roster_units'",
            params![encoded, player],
        )
        .map_err(|e| e.to_string())?;
    if changed != 1 {
        return Err("unit roster update failed".into());
    }
    Ok(experience - current_experience)
}

fn store_reward_grants(
    tx: &rusqlite::Transaction<'_>,
    session_id: i64,
    player: i64,
    party: i64,
    grants: &[RewardGrant],
) -> Result<(), String> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS player_battle_rewards (
            id INTEGER PRIMARY KEY,
            battle_session_id INTEGER NOT NULL REFERENCES battle_sessions(id),
            player_id INTEGER NOT NULL REFERENCES players(id),
            reward_type TEXT NOT NULL,
            reward_kind INTEGER NOT NULL,
            reward_id INTEGER NOT NULL,
            amount INTEGER NOT NULL CHECK(amount > 0),
            treasure_box_id INTEGER NOT NULL DEFAULT 0
        );",
    )
    .map_err(|e| e.to_string())?;
    for grant in grants {
        let applied_amount = match grant.reward_type {
            "user_experience" => {
                let current: Option<Vec<u8>> = tx
                    .query_row(
                        "SELECT value FROM player_features WHERE player_id=?1 AND feature='user_experience'",
                        [player],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?;
                let current = current
                    .map(|bytes| {
                        std::str::from_utf8(&bytes)
                            .map_err(|e| e.to_string())?
                            .parse::<i64>()
                            .map_err(|e| e.to_string())
                    })
                    .transpose()?
                    .unwrap_or(0);
                if current < 0 {
                    return Err("invalid user experience".into());
                }
                let experience = current
                    .checked_add(grant.amount)
                    .ok_or("user experience overflow")?;
                let changed = tx
                    .execute(
                        "UPDATE player_features SET value=?1 WHERE player_id=?2 AND feature='user_experience'",
                        params![experience.to_string().into_bytes(), player],
                    )
                    .map_err(|e| e.to_string())?;
                if changed == 0 {
                    tx.execute(
                        "INSERT INTO player_features(player_id,feature,value) VALUES(?1,'user_experience',?2)",
                        params![player, experience.to_string().into_bytes()],
                    )
                    .map_err(|e| e.to_string())?;
                } else if changed != 1 {
                    return Err("duplicate user experience feature".into());
                }
                grant.amount
            }
            "unit_experience" => add_party_unit_experience(tx, player, party, grant.amount)?,
            "drop" if grant.reward_kind == 2 => {
                crate::equipment::grant_equipment(tx, player, grant.reward_id, grant.amount)?;
                grant.amount
            }
            "drop" if grant.reward_kind == 5 => {
                crate::equipment::grant_rune(tx, player, grant.reward_id, grant.amount)?;
                grant.amount
            }
            "drop" => {
                let maximum = i64::MAX
                    .checked_sub(grant.amount)
                    .ok_or("reward amount overflow")?;
                let changed = match (grant.reward_kind, grant.reward_id) {
                    (3, 0) => tx.execute(
                        "UPDATE players SET game_money=game_money+?1
                         WHERE id=?2 AND game_money>=0 AND game_money<=?3",
                        params![grant.amount, player, maximum],
                    ),
                    (13, 0) => tx.execute(
                        "UPDATE players SET free_stones=free_stones+?1
                         WHERE id=?2 AND free_stones>=0 AND free_stones<=?3",
                        params![grant.amount, player, maximum],
                    ),
                    _ => {
                        return Err(format!(
                            "unsupported reward: kind={}, id={}",
                            grant.reward_kind, grant.reward_id
                        ))
                    }
                }
                .map_err(|e| e.to_string())?;
                if changed != 1 {
                    return Err("invalid player reward balance".into());
                }
                grant.amount
            }
            _ => return Err(format!("unsupported reward type: {}", grant.reward_type)),
        };
        if applied_amount == 0 {
            continue;
        }
        tx.execute(
            "INSERT INTO player_battle_rewards(
                battle_session_id,player_id,reward_type,reward_kind,reward_id,amount,treasure_box_id
             ) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![
                session_id,
                player,
                grant.reward_type,
                grant.reward_kind,
                grant.reward_id,
                applied_amount,
                grant.treasure_box_id
            ],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn finish(
    db: &mut Connection,
    player: i64,
    token: &str,
    outcome: Outcome,
) -> Result<(), String> {
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let (session_id, episode, difficulty, cost, party): (i64, i64, i64, i64, i64) = tx
        .query_row(
            "SELECT id,episode_id,difficulty,ap_cost,party_id FROM battle_sessions
             WHERE player_id=?1 AND token=?2 AND status='active'",
            params![player, token],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or("active battle not found")?;
    let status = match outcome {
        Outcome::Success => "succeeded",
        Outcome::Failure => "failed",
    };
    tx.execute(
        "UPDATE battle_sessions SET status=?1 WHERE player_id=?2 AND token=?3 AND status='active'",
        params![status, player, token],
    )
    .map_err(|e| e.to_string())?;
    match outcome {
        Outcome::Failure => {
            let changed = tx
                .execute(
                    "UPDATE players SET ap=ap+?1 WHERE id=?2 AND ap>=0 AND ?1>=0 AND ap<=?3",
                    params![cost, player, i64::MAX.saturating_sub(cost)],
                )
                .map_err(|e| e.to_string())?;
            if changed != 1 {
                return Err("invalid AP refund".into());
            }
        }
        Outcome::Success => {
            let cleared = match difficulty {
                1 => 8,
                2 => 16,
                3 => 32,
                _ => return Err("unsupported difficulty".into()),
            };
            let rewards = preview_rewards(&tx, episode, difficulty)?;
            let grants = reward_grants(&tx, &rewards)?;
            store_reward_grants(&tx, session_id, player, party, &grants)?;
            let updated = tx.execute(
                "UPDATE quest_progress SET status=status | ?1 WHERE player_id=?2 AND episode_id=?3",
                params![cleared, player, episode],
            ).map_err(|e| e.to_string())?;
            if updated != 1 {
                return Err("quest progress missing".into());
            }
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}
