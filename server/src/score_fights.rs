use rmpv::Value;
use rusqlite::{params, Connection, TransactionBehavior};
use std::io::Cursor;

const TEAM_PROGRESS_TABLE: &str = r#"
CREATE TABLE IF NOT EXISTS score_fights_team_progress_records (
    score_fights_team_progress_unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
    owner_unique_id INTEGER NOT NULL REFERENCES players(id),
    quest_id INTEGER NOT NULL CHECK(quest_id BETWEEN 1 AND 2147483647),
    battle_id INTEGER NOT NULL CHECK(battle_id BETWEEN 1 AND 2147483647),
    unit_unique_id1 INTEGER NOT NULL DEFAULT 0 CHECK(unit_unique_id1 >= 0),
    unit_unique_id2 INTEGER NOT NULL DEFAULT 0 CHECK(unit_unique_id2 >= 0),
    unit_unique_id3 INTEGER NOT NULL DEFAULT 0 CHECK(unit_unique_id3 >= 0),
    unit_unique_id4 INTEGER NOT NULL DEFAULT 0 CHECK(unit_unique_id4 >= 0),
    unit_unique_id5 INTEGER NOT NULL DEFAULT 0 CHECK(unit_unique_id5 >= 0),
    unit_unique_id6 INTEGER NOT NULL DEFAULT 0 CHECK(unit_unique_id6 >= 0),
    score_keep INTEGER NOT NULL CHECK(score_keep IN (0,1)),
    score_load INTEGER NOT NULL CHECK(score_load IN (0,1)),
    UNIQUE(owner_unique_id, battle_id)
);
"#;

fn integer(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
}

fn master_quest_id(db: &Connection, battle_id: i64) -> Result<i64, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name='scfbm'",
            [],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    let records =
        rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|error| error.to_string())?;
    let records = records
        .as_array()
        .ok_or("invalid ScoreFightsBattle master")?;
    let header = records
        .first()
        .and_then(Value::as_array)
        .ok_or("missing ScoreFightsBattle header")?;
    let battle_index = header
        .iter()
        .position(|field| field.as_str() == Some("battleId"))
        .ok_or("missing ScoreFightsBattle battleId field")?;
    let quest_index = header
        .iter()
        .position(|field| field.as_str() == Some("questId"))
        .ok_or("missing ScoreFightsBattle questId field")?;

    let mut quest_id = None;
    for raw in records.iter().skip(1) {
        let row = raw.as_array().ok_or("invalid ScoreFightsBattle row")?;
        if row.len() != header.len() {
            return Err("invalid ScoreFightsBattle row".into());
        }
        if row.get(battle_index).and_then(integer) == Some(battle_id) {
            let found = row
                .get(quest_index)
                .and_then(integer)
                .filter(|value| (1..=i32::MAX as i64).contains(value))
                .ok_or("invalid ScoreFightsBattle questId")?;
            if quest_id.replace(found).is_some() {
                return Err("ambiguous ScoreFightsBattle battleId".into());
            }
        }
    }
    quest_id.ok_or_else(|| "ScoreFightsBattle record not found".into())
}

fn positive_id(value: &Value, field: &str) -> Result<i64, String> {
    integer(value)
        .filter(|value| (1..=i32::MAX as i64).contains(value))
        .ok_or_else(|| format!("invalid {field}"))
}

/// Saves the per-battle team selections submitted by ScoreFightsTeamPartyOrganize.
pub fn organize_team(
    db: &mut Connection,
    owner_unique_id: i64,
    request: &Value,
) -> Result<(), String> {
    if owner_unique_id <= 0 {
        return Err("invalid ownerUniqueId".into());
    }

    let battle_ids = request["battleIds"].as_array().ok_or("invalid battleIds")?;
    let unit_sets = request["unitUniqueIdsSet"]
        .as_array()
        .ok_or("invalid unitUniqueIdsSet")?;
    let score_keeps = request["scoreKeeps"]
        .as_array()
        .ok_or("invalid scoreKeeps")?;
    let score_loads = request["scoreLoads"]
        .as_array()
        .ok_or("invalid scoreLoads")?;
    if battle_ids.is_empty()
        || battle_ids.len() != unit_sets.len()
        || battle_ids.len() != score_keeps.len()
        || battle_ids.len() != score_loads.len()
    {
        return Err("ScoreFights team arrays must have matching non-empty lengths".into());
    }

    let mut entries = Vec::with_capacity(battle_ids.len());
    let mut seen_battles = std::collections::HashSet::new();
    for index in 0..battle_ids.len() {
        let battle_id = positive_id(&battle_ids[index], "battleId")?;
        if !seen_battles.insert(battle_id) {
            return Err("duplicate ScoreFights battleId".into());
        }

        let units = unit_sets[index]
            .as_array()
            .filter(|units| units.len() == 6)
            .ok_or("each ScoreFights team must contain six unit IDs")?;
        let units: Vec<i64> = units
            .iter()
            .map(|unit| {
                integer(unit)
                    .filter(|value| (0..=i32::MAX as i64).contains(value))
                    .ok_or_else(|| "invalid unitUniqueId".to_owned())
            })
            .collect::<Result<_, _>>()?;
        let score_keep = score_keeps[index].as_bool().ok_or("invalid scoreKeeps")?;
        let score_load = score_loads[index].as_bool().ok_or("invalid scoreLoads")?;
        entries.push((battle_id, units, score_keep, score_load));
    }

    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    tx.execute_batch(TEAM_PROGRESS_TABLE)
        .map_err(|error| error.to_string())?;

    let mut validated = Vec::with_capacity(entries.len());
    for (battle_id, units, score_keep, score_load) in entries {
        let quest_id = master_quest_id(&tx, battle_id)?;
        for unit_id in units.iter().copied().filter(|unit_id| *unit_id > 0) {
            let owned: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM units WHERE id=?1 AND player_id=?2)",
                    params![unit_id, owner_unique_id],
                    |row| row.get(0),
                )
                .map_err(|error| error.to_string())?;
            if !owned {
                return Err("ScoreFights team contains an unowned unit".into());
            }
        }
        validated.push((battle_id, quest_id, units, score_keep, score_load));
    }

    for (battle_id, quest_id, units, score_keep, score_load) in validated {
        tx.execute(
            "INSERT INTO score_fights_team_progress_records
                (owner_unique_id,quest_id,battle_id,unit_unique_id1,unit_unique_id2,
                 unit_unique_id3,unit_unique_id4,unit_unique_id5,unit_unique_id6,score_keep,score_load)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(owner_unique_id,battle_id) DO UPDATE SET
                quest_id=excluded.quest_id,
                unit_unique_id1=excluded.unit_unique_id1,
                unit_unique_id2=excluded.unit_unique_id2,
                unit_unique_id3=excluded.unit_unique_id3,
                unit_unique_id4=excluded.unit_unique_id4,
                unit_unique_id5=excluded.unit_unique_id5,
                unit_unique_id6=excluded.unit_unique_id6,
                score_keep=excluded.score_keep,
                score_load=excluded.score_load",
            params![
                owner_unique_id,
                quest_id,
                battle_id,
                units[0],
                units[1],
                units[2],
                units[3],
                units[4],
                units[5],
                score_keep,
                score_load
            ],
        )
        .map_err(|error| error.to_string())?;
    }
    tx.commit().map_err(|error| error.to_string())
}
