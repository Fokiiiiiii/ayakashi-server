use rmpv::Value;
use rusqlite::Transaction;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::{collections::HashSet, io::Cursor};
use uuid::Uuid;

const PROGRESS_TABLE: &str = r#"CREATE TABLE IF NOT EXISTS event_quest_progress_records (
    event_quest_progress_unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
    owner_unique_id INTEGER NOT NULL REFERENCES players(id),
    event_quest_id INTEGER NOT NULL CHECK(event_quest_id BETWEEN 1 AND 2147483647),
    clear_count INTEGER NOT NULL DEFAULT 0 CHECK(clear_count >= 0),
    daily_challenge_count INTEGER NOT NULL DEFAULT 0 CHECK(daily_challenge_count >= 0),
    daily_ex_level_clear_count INTEGER NOT NULL DEFAULT 0 CHECK(daily_ex_level_clear_count >= 0),
    last_challenged_level_id INTEGER NOT NULL DEFAULT 0 CHECK(last_challenged_level_id >= 0),
    level_clear_count_csv TEXT NOT NULL DEFAULT '',
    challenge_day INTEGER NOT NULL,
    UNIQUE(owner_unique_id,event_quest_id)
);"#;
const SESSION_TABLE: &str = r#"CREATE TABLE IF NOT EXISTS event_quest_battle_sessions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    owner_unique_id INTEGER NOT NULL REFERENCES players(id),
    token TEXT NOT NULL UNIQUE,
    event_quest_id INTEGER NOT NULL,
    event_quest_level_id INTEGER NOT NULL,
    party_unique_id INTEGER NOT NULL,
    wave_id INTEGER NOT NULL,
    ap_cost INTEGER NOT NULL CHECK(ap_cost >= 0),
    status TEXT NOT NULL CHECK(status IN ('active','succeeded','failed')),
    started_at INTEGER NOT NULL CHECK(started_at >= 0)
);
CREATE UNIQUE INDEX IF NOT EXISTS one_active_event_quest_battle
    ON event_quest_battle_sessions(owner_unique_id) WHERE status='active';"#;
const PROGRESS_HEADER: [&str; 8] = [
    "eventQuestProgressUniqueId",
    "ownerUniqueId",
    "eventQuestId",
    "clearCount",
    "dailyChallengeCount",
    "dailyExLevelClearCount",
    "lastChallengedLevelId",
    "levelClearCountCsv",
];

pub struct StartedEventBattle {
    pub token: String,
    pub wave_id: i64,
}

fn integer(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|v| v.parse().ok()))
}

fn master_records(
    db: &Connection,
    cache: &str,
    keys: &[(&str, i64)],
) -> Result<Vec<Vec<(String, Value)>>, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [cache],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let records = rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let records = records.as_array().ok_or("invalid event master rows")?;
    let header = records
        .first()
        .and_then(Value::as_array)
        .ok_or("missing event master header")?;
    let names: Vec<String> = header
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or("invalid event master field".to_owned())
        })
        .collect::<Result<_, _>>()?;
    let indexes: Vec<usize> = keys
        .iter()
        .map(|(key, _)| {
            names
                .iter()
                .position(|name| name == key)
                .ok_or_else(|| format!("missing event master field: {key}"))
        })
        .collect::<Result<_, _>>()?;
    let mut matches = Vec::new();
    for raw_row in records.iter().skip(1) {
        let row = raw_row.as_array().ok_or("invalid event master row")?;
        if row.len() != names.len() {
            return Err("invalid event master row".into());
        }
        if indexes
            .iter()
            .zip(keys)
            .all(|(index, (_, expected))| row.get(*index).and_then(integer) == Some(*expected))
        {
            matches.push(names.iter().cloned().zip(row.iter().cloned()).collect());
        }
    }
    Ok(matches)
}

fn master_record(
    db: &Connection,
    cache: &str,
    keys: &[(&str, i64)],
) -> Result<Vec<(String, Value)>, String> {
    let mut rows = master_records(db, cache, keys)?;
    if rows.len() != 1 {
        return Err(if rows.is_empty() {
            "event master record not found".into()
        } else {
            "ambiguous event master record".into()
        });
    }
    Ok(rows.pop().unwrap())
}

fn field(row: &[(String, Value)], name: &str) -> Result<i64, String> {
    row.iter()
        .find(|(key, _)| key == name)
        .and_then(|(_, value)| integer(value))
        .ok_or_else(|| format!("invalid event master field: {name}"))
}

fn optional_limit(row: &[(String, Value)], name: &str) -> Result<Option<i64>, String> {
    let limit = field(row, name)?;
    Ok((limit > 0).then_some(limit))
}

#[derive(Clone)]
struct InventoryReward {
    kind: i64,
    id: i64,
    amount: i64,
    treasure_box_id: i64,
}

fn append_drop_reward(
    db: &Connection,
    kind: i64,
    id: i64,
    amount: i64,
    treasure_box_id: i64,
    pack_path: &mut HashSet<i64>,
    rewards: &mut Vec<InventoryReward>,
    depth: usize,
) -> Result<(), String> {
    if kind < 0 || id < 0 || amount < 0 || treasure_box_id < 0 {
        return Err("invalid event drop reward".into());
    }
    if amount == 0 {
        return Ok(());
    }
    if kind != 7 {
        rewards.push(InventoryReward {
            kind,
            id,
            amount,
            treasure_box_id,
        });
        return Ok(());
    }
    if id <= 0 || depth >= 16 || !pack_path.insert(id) {
        return Err("invalid item pack nesting".into());
    }
    let pack = master_record(db, "itpm", &[("itemPackId", id)])?;
    let group = field(&pack, "itemPackContentsGroupId")?;
    if group <= 0 {
        return Err("invalid item pack contents group".into());
    }
    let contents = master_records(db, "itpcm", &[("itemPackContentsGroupId", group)])?;
    if contents.is_empty() {
        return Err("item pack contents not found".into());
    }
    for content in contents {
        let content_id = field(&content, "itemPackContentsId")?;
        let reward_kind = field(&content, "rewardKind")?;
        let reward_id = field(&content, "rewardId")?;
        let content_amount = field(&content, "rewardAmount")?;
        let is_bonus = field(&content, "isBonusItem")?;
        if content_id <= 0 || !(0..=1).contains(&is_bonus) {
            return Err("invalid item pack contents".into());
        }
        let amount = content_amount
            .checked_mul(amount)
            .ok_or("item pack reward amount overflow")?;
        append_drop_reward(
            db,
            reward_kind,
            reward_id,
            amount,
            treasure_box_id,
            pack_path,
            rewards,
            depth + 1,
        )?;
    }
    pack_path.remove(&id);
    Ok(())
}

fn wave_drop_rewards(db: &Connection, wave_id: i64) -> Result<Vec<InventoryReward>, String> {
    let mut rewards = Vec::new();
    for wave_enemy in master_records(db, "waem", &[("waveId", wave_id)])? {
        let wave_enemy_id = field(&wave_enemy, "waveEnemyId")?;
        let enemy_id = field(&wave_enemy, "enemyId")?;
        if wave_enemy_id <= 0 || enemy_id < 0 {
            return Err("invalid wave enemy master".into());
        }
        if enemy_id == 0 {
            continue;
        }
        let enemy = master_record(db, "enm", &[("enemyId", enemy_id)])?;
        let group_id = field(&enemy, "dropGroupId")?;
        if group_id < 0 {
            return Err("invalid enemy drop group".into());
        }
        if group_id == 0 {
            continue;
        }
        let drops = master_records(db, "drm", &[("dropGroupId", group_id)])?;
        if drops.is_empty() {
            return Err("event drop group not found".into());
        }
        for drop in drops {
            let drop_id = field(&drop, "dropId")?;
            let rate = field(&drop, "dropRate")?;
            if drop_id <= 0 || !(0..=10_000).contains(&rate) {
                return Err("invalid event drop master".into());
            }
            if Uuid::new_v4().as_u128() % 10_000 >= rate as u128 {
                continue;
            }
            let mut slots = Vec::with_capacity(5);
            for i in 1..=5 {
                let slot = InventoryReward {
                    kind: field(&drop, &format!("rewardKind{i}"))?,
                    id: field(&drop, &format!("rewardId{i}"))?,
                    amount: field(&drop, &format!("rewardAmount{i}"))?,
                    treasure_box_id: field(&drop, &format!("treasureBoxId{i}"))?,
                };
                let weight = field(&drop, &format!("dropWeight{i}"))?;
                if weight < 0
                    || slot.kind < 0
                    || slot.id < 0
                    || slot.amount < 0
                    || slot.treasure_box_id < 0
                {
                    return Err("invalid event drop slot".into());
                }
                slots.push((weight, slot));
            }
            let total_weight = slots.iter().try_fold(0_i64, |sum, (weight, _)| {
                sum.checked_add(*weight).ok_or("event drop weight overflow")
            })?;
            if total_weight == 0 {
                continue;
            }
            let mut selected = (Uuid::new_v4().as_u128() % total_weight as u128) as i64;
            let chosen = slots
                .into_iter()
                .find_map(|(weight, reward)| {
                    if selected < weight {
                        Some(reward)
                    } else {
                        selected -= weight;
                        None
                    }
                })
                .ok_or("event drop weight selection failed")?;
            append_drop_reward(
                db,
                chosen.kind,
                chosen.id,
                chosen.amount,
                chosen.treasure_box_id,
                &mut HashSet::new(),
                &mut rewards,
                0,
            )?;
        }
    }
    Ok(rewards)
}

fn grant_inventory_reward(
    tx: &Transaction<'_>,
    player_id: i64,
    reward: &InventoryReward,
) -> Result<(), String> {
    if reward.amount == 0 {
        return Ok(());
    }
    if reward.amount < 0 || reward.id < 0 {
        return Err("invalid event reward".into());
    }
    match (reward.kind, reward.id) {
        (2, id) if id > 0 => crate::equipment::grant_equipment(tx, player_id, id, reward.amount),
        (5, id) if id > 0 => crate::equipment::grant_rune(tx, player_id, id, reward.amount),
        (3, 0) | (13, 0) => {
            let column = if reward.kind == 3 {
                "game_money"
            } else {
                "free_stones"
            };
            let sql = format!(
                "UPDATE players SET {column}={column}+?1
                 WHERE id=?2 AND {column}>=0 AND {column}<=?3"
            );
            let maximum = i64::MAX
                .checked_sub(reward.amount)
                .ok_or("event reward overflow")?;
            if tx
                .execute(&sql, params![reward.amount, player_id, maximum])
                .map_err(|e| e.to_string())?
                != 1
            {
                return Err("invalid event reward balance".into());
            }
            Ok(())
        }
        (1 | 8 | 9 | 11 | 20, id) if id > 0 => crate::rewards::grant_in_transaction(
            tx,
            player_id,
            &[crate::rewards::Reward {
                kind: reward.kind,
                id,
                amount: reward.amount,
            }],
        ),
        _ => Err(format!(
            "unsupported event reward kind: kind={}, id={}",
            reward.kind, reward.id
        )),
    }
}

fn user_level_thresholds(db: &Connection) -> Result<Vec<(i64, i64)>, String> {
    let rows = master_records(db, "uslm", &[])?;
    let levels = rows
        .iter()
        .map(|row| {
            Ok((
                field(row, "userLevelId")?,
                field(row, "needTotalExperience")?,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    if levels.is_empty() {
        return Err("UserLevel master is empty".into());
    }
    Ok(levels)
}

fn add_party_unit_experience(
    tx: &Transaction<'_>,
    player_id: i64,
    party_id: i64,
    amount: i64,
) -> Result<(), String> {
    if amount <= 0 {
        return Err("invalid unit experience reward".into());
    }
    // shortcut: the persisted party schema holds one unit_id, matching battle::finish.
    let unit_unique_id: Option<i64> = tx
        .query_row(
            "SELECT unit_id FROM parties WHERE id=?1 AND player_id=?2",
            params![party_id, player_id],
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
            params![unit_unique_id, player_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or("party unit record not found")?;

    let bytes: Vec<u8> = tx
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature='max_roster_units'",
            [player_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let byte_len = bytes.len() as u64;
    let mut cursor = Cursor::new(bytes);
    let mut rows = rmpv::decode::read_value(&mut cursor)
        .map_err(|e| e.to_string())?
        .as_array()
        .cloned()
        .ok_or("invalid saved unit roster")?;
    if cursor.position() != byte_len {
        return Err("trailing roster data".into());
    }
    let indexes: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            row.as_array()
                .and_then(|f| f.first())
                .and_then(integer)
                .filter(|id| *id == unit_unique_id)
                .map(|_| index)
        })
        .collect();
    let [index] = indexes.as_slice() else {
        return Err("party unit missing or duplicated in roster".into());
    };
    let fields = match &mut rows[*index] {
        Value::Array(fields) if fields.len() == 14 => fields,
        _ => return Err("invalid saved unit roster row".into()),
    };
    let level = integer(&fields[3]).ok_or("invalid roster unit level")?;
    let experience = integer(&fields[4]).ok_or("invalid roster unit experience")?;
    if stored_level <= 0 || level != stored_level || experience < 0 {
        return Err("unit database and roster state mismatch".into());
    }
    let unit = master_record(tx, "unm", &[("unitId", unit_id)])?;
    let rarity_id = field(&unit, "unitRarityId")?;
    let rarity = master_record(tx, "unrm", &[("unitRarityId", rarity_id)])?;
    let max_level = field(&rarity, "maxUnitLevelId")?;
    if !(1..=1000).contains(&max_level) || level > max_level {
        return Err("invalid unit level cap".into());
    }
    let mut thresholds = Vec::with_capacity(max_level as usize);
    for level_id in 1..=max_level {
        let master = master_record(tx, "unlm", &[("unitLevelId", level_id)])?;
        let threshold = field(&master, "needTotalExperience")?;
        if threshold < 0 || thresholds.last().is_some_and(|old| *old > threshold) {
            return Err("invalid unit experience master".into());
        }
        thresholds.push(threshold);
    }
    let max_experience = *thresholds.last().ok_or("unit level master is empty")?;
    let master_level = thresholds
        .iter()
        .rposition(|required| *required <= experience)
        .map(|index| index as i64 + 1)
        .ok_or("unit experience below level-one requirement")?;
    if master_level != level || experience > max_experience {
        return Err("unit level and experience are inconsistent".into());
    }
    let next_experience = experience
        .checked_add(amount)
        .ok_or("unit experience overflow")?
        .min(max_experience);
    let next_level = thresholds
        .iter()
        .rposition(|required| *required <= next_experience)
        .map(|index| index as i64 + 1)
        .ok_or("unit experience below level-one requirement")?;
    fields[3] = Value::from(next_level.to_string());
    fields[4] = Value::from(next_experience.to_string());
    if tx
        .execute(
            "UPDATE units SET level=?1 WHERE id=?2 AND player_id=?3",
            params![next_level, unit_unique_id, player_id],
        )
        .map_err(|e| e.to_string())?
        != 1
    {
        return Err("party unit update failed".into());
    }
    let mut encoded = Vec::new();
    rmpv::encode::write_value(&mut encoded, &Value::Array(rows)).map_err(|e| e.to_string())?;
    if tx
        .execute(
            "UPDATE player_features SET value=?1 WHERE player_id=?2 AND feature='max_roster_units'",
            params![encoded, player_id],
        )
        .map_err(|e| e.to_string())?
        != 1
    {
        return Err("unit roster update failed".into());
    }
    Ok(())
}

pub fn start(
    db: &mut Connection,
    player_id: i64,
    event_quest_id: i64,
    event_quest_level_id: i64,
    party_unique_id: i64,
    now: i64,
) -> Result<StartedEventBattle, String> {
    if player_id <= 0
        || !(1..=i32::MAX as i64).contains(&event_quest_id)
        || !(1..=4096).contains(&event_quest_level_id)
        || party_unique_id <= 0
        || now < 0
    {
        return Err("invalid event quest start".into());
    }
    let quest = master_record(db, "evqm", &[("eventQuestId", event_quest_id)])?;
    let group_id = field(&quest, "eventQuestBattleGroupId")?;
    let quest_start = field(&quest, "openStartTime")?;
    let quest_end = field(&quest, "openEndTime")?;
    let quest_limit = optional_limit(&quest, "dailyChallengeLimitCount")?;
    if now < quest_start || now > quest_end {
        return Err("event quest is not open".into());
    }
    let (wave_id, ap_cost, level_start, level_end, battle_limit) = if group_id > 0 {
        let battle = master_record(
            db,
            "evqbm",
            &[
                ("eventQuestBattleGroupId", group_id),
                ("eventQuestLevelId", event_quest_level_id),
            ],
        )?;
        (
            field(&battle, "waveId")?,
            field(&battle, "consumedAp")?,
            field(&battle, "openStartTime")?,
            field(&battle, "openEndTime")?,
            optional_limit(&battle, "dailyChallengeLimitCount")?,
        )
    } else {
        let growth_group_id = field(&quest, "eventQuestGrowthGroupId")?;
        if growth_group_id <= 0 {
            return Err("event quest level growth is unavailable".into());
        }
        master_record(
            db,
            "evqgm",
            &[
                ("eventQuestGrowthGroupId", growth_group_id),
                ("eventQuestLevelId", event_quest_level_id),
            ],
        )?;
        (
            field(&quest, "waveId")?,
            field(&quest, "consumedAp")?,
            quest_start,
            quest_end,
            None,
        )
    };
    if wave_id <= 0 || ap_cost < 0 || now < level_start || now > level_end {
        return Err("event quest level is not open".into());
    }

    // shortcut: UTC day boundaries, change if the client uses a server-local reset time.
    let day = now / 86_400;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    tx.execute_batch(PROGRESS_TABLE)
        .map_err(|e| e.to_string())?;
    tx.execute_batch(SESSION_TABLE).map_err(|e| e.to_string())?;
    let has_main_sessions: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='battle_sessions')",
        [], |r| r.get(0),
    ).map_err(|e| e.to_string())?;
    if has_main_sessions {
        let main_active: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM battle_sessions WHERE player_id=?1 AND status='active')",
            [player_id], |r| r.get(0),
        ).map_err(|e| e.to_string())?;
        if main_active {
            return Err("battle already active".into());
        }
    }
    let party_exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM parties WHERE id=?1 AND player_id=?2)",
            params![party_unique_id, player_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !party_exists {
        return Err("party not found".into());
    }
    let active: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM event_quest_battle_sessions WHERE owner_unique_id=?1 AND status='active')",
        [player_id], |r| r.get(0),
    ).map_err(|e| e.to_string())?;
    if active {
        return Err("event battle already active".into());
    }
    let daily_count: i64 = tx
        .query_row(
            "SELECT CASE WHEN challenge_day=?3 THEN daily_challenge_count ELSE 0 END
         FROM event_quest_progress_records WHERE owner_unique_id=?1 AND event_quest_id=?2",
            params![player_id, event_quest_id, day],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or(0);
    if quest_limit
        .into_iter()
        .chain(battle_limit)
        .any(|limit| daily_count >= limit)
    {
        return Err("event quest daily challenge limit reached".into());
    }
    let changed = tx
        .execute(
            "UPDATE players SET ap=ap-?1 WHERE id=?2 AND ap>=?1 AND ap>=0",
            params![ap_cost, player_id],
        )
        .map_err(|e| e.to_string())?;
    if changed != 1 {
        return Err("insufficient AP".into());
    }
    tx.execute(
        "INSERT INTO event_quest_progress_records(owner_unique_id,event_quest_id,daily_challenge_count,last_challenged_level_id,challenge_day)
         VALUES (?1,?2,1,?3,?4)
         ON CONFLICT(owner_unique_id,event_quest_id) DO UPDATE SET
           daily_challenge_count=CASE WHEN challenge_day=excluded.challenge_day THEN daily_challenge_count+1 ELSE 1 END,
           last_challenged_level_id=excluded.last_challenged_level_id,challenge_day=excluded.challenge_day",
        params![player_id, event_quest_id, event_quest_level_id, day],
    ).map_err(|e| e.to_string())?;
    let token = Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO event_quest_battle_sessions(owner_unique_id,token,event_quest_id,event_quest_level_id,party_unique_id,wave_id,ap_cost,status,started_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,'active',?8)",
        params![player_id, token, event_quest_id, event_quest_level_id, party_unique_id, wave_id, ap_cost, now],
    ).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(StartedEventBattle { token, wave_id })
}

pub fn finish(
    db: &mut Connection,
    player_id: i64,
    token: &str,
    succeeded: bool,
) -> Result<(), String> {
    if player_id <= 0 || token.is_empty() {
        return Err("invalid event battle session".into());
    }
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let (session_id, event_quest_id, level_id, party_id, session_wave, ap_cost): (
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
    ) = tx
        .query_row(
            "SELECT id,event_quest_id,event_quest_level_id,party_unique_id,wave_id,ap_cost
             FROM event_quest_battle_sessions
             WHERE owner_unique_id=?1 AND token=?2 AND status='active'",
            params![player_id, token],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or("active event battle not found")?;
    if succeeded {
        let quest = master_record(&tx, "evqm", &[("eventQuestId", event_quest_id)])?;
        let group_id = field(&quest, "eventQuestBattleGroupId")?;
        let (wave_id, user_experience, unit_experience) = if group_id > 0 {
            let battle = master_record(
                &tx,
                "evqbm",
                &[
                    ("eventQuestBattleGroupId", group_id),
                    ("eventQuestLevelId", level_id),
                ],
            )?;
            (
                field(&battle, "waveId")?,
                field(&battle, "obtainedUserExperience")?,
                field(&battle, "obtainedUnitExperience")?,
            )
        } else {
            let growth_group_id = field(&quest, "eventQuestGrowthGroupId")?;
            master_record(
                &tx,
                "evqgm",
                &[
                    ("eventQuestGrowthGroupId", growth_group_id),
                    ("eventQuestLevelId", level_id),
                ],
            )?;
            (
                field(&quest, "waveId")?,
                field(&quest, "obtainedUserExperience")?,
                field(&quest, "obtainedUnitExperience")?,
            )
        };
        if wave_id <= 0 || wave_id != session_wave || user_experience < 0 || unit_experience < 0 {
            return Err("invalid event quest reward master".into());
        }
        let (old_count, csv): (i64, String) = tx
            .query_row(
                "SELECT clear_count,level_clear_count_csv
                 FROM event_quest_progress_records
                 WHERE owner_unique_id=?1 AND event_quest_id=?2",
                params![player_id, event_quest_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|e| e.to_string())?;
        let clear_count = old_count
            .checked_add(1)
            .ok_or("event quest clear count overflow")?;
        let mut counts: Vec<i64> = if csv.is_empty() {
            Vec::new()
        } else {
            csv.split(',')
                .map(|value| {
                    value
                        .parse::<i64>()
                        .map_err(|_| "invalid saved level clear counts".to_owned())
                })
                .collect::<Result<_, _>>()?
        };
        // shortcut: CSV index is level ID minus one, revise if RE confirms a different ordering.
        let index = usize::try_from(level_id - 1).map_err(|_| "invalid event level")?;
        if counts.len() <= index {
            counts.resize(index + 1, 0);
        }
        counts[index] = counts[index]
            .checked_add(1)
            .ok_or("event level clear count overflow")?;
        let csv = counts
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");

        let rewards = wave_drop_rewards(&tx, wave_id)?;
        let first_kind = field(&quest, "firstClearRewardKind")?;
        let first_id = field(&quest, "firstClearRewardId")?;
        let first_amount = field(&quest, "firstClearRewardAmount")?;
        if first_kind < 0
            || first_id < 0
            || first_amount < 0
            || (first_kind == 0 && (first_id != 0 || first_amount != 0))
            || (first_kind > 0 && first_amount == 0)
        {
            return Err("invalid first clear reward master".into());
        }

        crate::equipment::initialize_schema(&tx)?;
        crate::items::initialize_schema(&tx)?;
        crate::exchange::initialize_schema(&tx)?;
        if user_experience > 0 {
            crate::player_progress::add_experience(
                &tx,
                player_id,
                user_experience,
                &user_level_thresholds(&tx)?,
            )?;
        }
        if unit_experience > 0 {
            add_party_unit_experience(&tx, player_id, party_id, unit_experience)?;
        }
        if old_count == 0 && first_amount > 0 {
            grant_inventory_reward(
                &tx,
                player_id,
                &InventoryReward {
                    kind: first_kind,
                    id: first_id,
                    amount: first_amount,
                    treasure_box_id: 0,
                },
            )?;
        }
        for reward in &rewards {
            grant_inventory_reward(&tx, player_id, reward)?;
        }
        tx.execute(
            "UPDATE event_quest_progress_records
             SET clear_count=?1,level_clear_count_csv=?2
             WHERE owner_unique_id=?3 AND event_quest_id=?4",
            params![clear_count, csv, player_id, event_quest_id],
        )
        .map_err(|e| e.to_string())?;
    } else {
        let changed = tx
            .execute(
                "UPDATE players SET ap=ap+?1 WHERE id=?2 AND ap>=0 AND ap<=?3",
                params![ap_cost, player_id, i64::MAX.saturating_sub(ap_cost)],
            )
            .map_err(|e| e.to_string())?;
        if changed != 1 {
            return Err("invalid AP refund".into());
        }
    }
    let status = if succeeded { "succeeded" } else { "failed" };
    tx.execute(
        "UPDATE event_quest_battle_sessions SET status=?1 WHERE id=?2 AND status='active'",
        params![status, session_id],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

pub fn fetch_progress(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
    now: i64,
) -> Result<Value, String> {
    if player_id <= 0 || now < 0 {
        return Err("invalid player ID".into());
    }
    let header = contracts
        .get("/api/EventQuestProgressFetch")
        .and_then(|v| v.get("fields"))
        .and_then(|v| v.get("header"))
        .and_then(|v| v.get("fields"))
        .and_then(serde_json::Value::as_array)
        .ok_or("missing EventQuestProgressFetch header")?;
    if header.len() != PROGRESS_HEADER.len()
        || header
            .iter()
            .zip(PROGRESS_HEADER)
            .any(|(actual, expected)| actual.as_str() != Some(expected))
    {
        return Err("invalid EventQuestProgressFetch header".into());
    }
    let header: Vec<Value> = header
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(Value::from)
                .ok_or_else(|| "invalid EventQuestProgressFetch header field".to_owned())
        })
        .collect::<Result<_, _>>()?;
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='event_quest_progress_records')",
        [], |r| r.get(0),
    ).map_err(|e| e.to_string())?;
    let mut datas = Vec::new();
    if exists {
        let mut query = db.prepare(
            "SELECT event_quest_progress_unique_id,owner_unique_id,event_quest_id,clear_count,CASE WHEN challenge_day=?2 THEN daily_challenge_count ELSE 0 END,daily_ex_level_clear_count,last_challenged_level_id,level_clear_count_csv
             FROM event_quest_progress_records WHERE owner_unique_id=?1 ORDER BY event_quest_id",
        ).map_err(|e| e.to_string())?;
        let rows = query
            .query_map(params![player_id, now / 86_400], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, String>(7)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (id, owner, quest, clears, daily, daily_ex, level, csv) =
                row.map_err(|e| e.to_string())?;
            datas.push(Value::Array(vec![
                id.to_string().into(),
                owner.to_string().into(),
                quest.to_string().into(),
                clears.to_string().into(),
                daily.to_string().into(),
                daily_ex.to_string().into(),
                level.to_string().into(),
                csv.into(),
            ]));
        }
    }
    Ok(Value::Map(vec![
        (Value::from("header"), Value::Array(header)),
        (Value::from("datas"), Value::Array(datas)),
    ]))
}
