use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::Cursor,
};

use rmpv::Value;
use rusqlite::{Connection, OptionalExtension, Transaction};

const ASSUMED_LIMIT_BREAK_COUNT: i64 = 5; // Assumption: no limit-break cap is present in the available unit masters.
const UNIT_FEATURE: &str = "max_roster_units";
const POTENTIAL_FEATURE: &str = "max_roster_potential";
const BLOOM_FEATURE: &str = "max_roster_bonds_bloom";

fn master_rows(db: &Connection, name: &str) -> Result<(Vec<String>, Vec<Vec<Value>>), String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [name],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let value = rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let rows = value.as_array().ok_or("invalid unit master rows")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing unit master header")?;
    let mut fields = Vec::with_capacity(header.len());
    for value in header {
        let field = value.as_str().ok_or("invalid unit master field")?;
        if fields.iter().any(|seen| seen == field) {
            return Err("duplicate unit master field".into());
        }
        fields.push(field.to_owned());
    }
    let mut records = Vec::with_capacity(rows.len().saturating_sub(1));
    for row in rows.iter().skip(1) {
        let row = row.as_array().ok_or("invalid unit master row")?;
        if row.len() != fields.len() {
            return Err("invalid unit master row length".into());
        }
        records.push(row.clone());
    }
    Ok((fields, records))
}

fn field<'a>(header: &[String], row: &'a [Value], name: &str) -> Result<&'a Value, String> {
    let index = header
        .iter()
        .position(|field| field == name)
        .ok_or_else(|| format!("missing unit master field: {name}"))?;
    row.get(index)
        .ok_or_else(|| format!("missing unit master value: {name}"))
}

fn positive_integer(value: &Value, name: &str) -> Result<i64, String> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
        .filter(|value| *value > 0)
        .ok_or_else(|| format!("invalid unit master value: {name}"))
}

fn integer(value: &Value, name: &str) -> Result<i64, String> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
        .filter(|value| *value >= 0)
        .ok_or_else(|| format!("invalid unit master value: {name}"))
}

fn max_by_group(
    db: &Connection,
    name: &str,
    group_field: &str,
    value_field: &str,
) -> Result<HashMap<i64, i64>, String> {
    let (header, rows) = master_rows(db, name)?;
    let mut maximums = HashMap::new();
    for row in rows {
        let group = integer(field(&header, &row, group_field)?, group_field)?;
        let value = integer(field(&header, &row, value_field)?, value_field)?;
        maximums
            .entry(group)
            .and_modify(|maximum: &mut i64| *maximum = (*maximum).max(value))
            .or_insert(value);
    }
    Ok(maximums)
}

fn store(
    tx: &Transaction<'_>,
    player_id: i64,
    feature: &str,
    rows: Vec<Value>,
) -> Result<(), String> {
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &Value::Array(rows)).map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(?1,?2,?3)
         ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
        rusqlite::params![player_id, feature, bytes],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Seeds every unit master entry and saves its maximum master-defined roster progress.
pub fn provision(db: &mut Connection, player_id: i64) -> Result<usize, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let (unit_header, unit_rows) = master_rows(db, "unm")?;
    let (rarity_header, rarity_rows) = master_rows(db, "unrm")?;
    let (level_header, level_rows) = master_rows(db, "unlm")?;
    let (bond_header, bond_rows) = master_rows(db, "reblm")?;
    let (spirit_header, spirit_rows) = master_rows(db, "spg")?;
    let (power_header, power_rows) = master_rows(db, "popm")?;
    let (bloom_header, bloom_rows) = master_rows(db, "bbsm")?;

    let mut level_caps = HashMap::new();
    for row in rarity_rows {
        let rarity =
            positive_integer(field(&rarity_header, &row, "unitRarityId")?, "unitRarityId")?;
        let level = positive_integer(
            field(&rarity_header, &row, "maxUnitLevelId")?,
            "maxUnitLevelId",
        )?;
        if level_caps.insert(rarity, level).is_some() {
            return Err("duplicate unit rarity master row".into());
        }
    }
    let mut level_experience = HashMap::new();
    for row in level_rows {
        let level = positive_integer(field(&level_header, &row, "unitLevelId")?, "unitLevelId")?;
        let experience = integer(
            field(&level_header, &row, "needTotalExperience")?,
            "needTotalExperience",
        )?;
        if level_experience.insert(level, experience).is_some() {
            return Err("duplicate unit level master row".into());
        }
    }

    let mut max_bond = None;
    for row in &bond_rows {
        let level = positive_integer(field(&bond_header, row, "bondsLevel")?, "bondsLevel")?;
        let experience = integer(
            field(&bond_header, row, "needTotalExperience")?,
            "needTotalExperience",
        )?;
        if max_bond.is_none_or(|(max_level, max_experience)| {
            (level, experience) > (max_level, max_experience)
        }) {
            max_bond = Some((level, experience));
        }
    }
    let (max_bond_level, max_bond_experience) = max_bond.ok_or("bond level master is empty")?;

    let mut spirit_grade = HashMap::new();
    for row in spirit_rows {
        let unit = positive_integer(field(&spirit_header, &row, "unitId")?, "unitId")?;
        let grade = positive_integer(field(&spirit_header, &row, "spiritGrade")?, "spiritGrade")?;
        spirit_grade
            .entry(unit)
            .and_modify(|maximum: &mut i64| *maximum = (*maximum).max(grade))
            .or_insert(grade);
    }
    let mind_grade = max_by_group(db, "mdm", "mindGroupId", "grade")?;
    // Assumption: every node in a unit's potential group is available once the unit is fully grown.
    let mut potentials: HashMap<i64, BTreeMap<i64, ()>> = HashMap::new();
    for row in power_rows {
        let group = positive_integer(
            field(&power_header, &row, "potentialGroupId")?,
            "potentialGroupId",
        )?;
        let node = positive_integer(
            field(&power_header, &row, "potentialNodeId")?,
            "potentialNodeId",
        )?;
        potentials.entry(group).or_default().insert(node, ());
    }
    let mut bloom_experience = HashMap::new();
    for row in bloom_rows {
        let settings = positive_integer(field(&bloom_header, &row, "settingsId")?, "settingsId")?;
        let experience = integer(
            field(&bloom_header, &row, "needExperience")?,
            "needExperience",
        )?;
        bloom_experience
            .entry(settings)
            .and_modify(|maximum: &mut i64| *maximum = (*maximum).max(experience))
            .or_insert(experience);
    }

    let mut roster = Vec::with_capacity(unit_rows.len());
    let mut seen = HashSet::new();
    for row in unit_rows {
        let unit_id = positive_integer(field(&unit_header, &row, "unitId")?, "unitId")?;
        let rarity = positive_integer(field(&unit_header, &row, "unitRarityId")?, "unitRarityId")?;
        let potential_group = integer(
            field(&unit_header, &row, "potentialGroupId")?,
            "potentialGroupId",
        )?;
        let mind_group = integer(field(&unit_header, &row, "mindGroupId")?, "mindGroupId")?;
        let bloom_settings = integer(
            field(&unit_header, &row, "bondsBloomSettingsId")?,
            "bondsBloomSettingsId",
        )?;
        let level = *level_caps
            .get(&rarity)
            .ok_or("missing unit rarity level cap")?;
        let experience = *level_experience
            .get(&level)
            .ok_or("unit level cap missing from experience master")?;
        if !seen.insert(unit_id) {
            return Err("duplicate unit master ID".into());
        }
        roster.push((
            unit_id,
            level,
            experience,
            potential_group,
            mind_group,
            bloom_settings,
        ));
    }
    if roster.is_empty() {
        return Err("unit master is empty".into());
    }

    let tx = db.transaction().map_err(|e| e.to_string())?;
    let mut inserted = 0;
    let mut unit_rows = Vec::with_capacity(roster.len());
    let mut potential_rows = Vec::new();
    let mut bloom_rows = Vec::new();
    let mut potential_unique_id = 1_i64;
    for (unit_id, level, experience, potential_group, mind_group, bloom_settings) in roster {
        tx.execute(
            "UPDATE units SET level=?1 WHERE player_id=?2 AND unit_id=?3",
            rusqlite::params![level, player_id, unit_id],
        )
        .map_err(|e| e.to_string())?;
        let unit_unique_id: Option<i64> = tx
            .query_row(
                "SELECT id FROM units WHERE player_id=?1 AND unit_id=?2 ORDER BY id LIMIT 1",
                rusqlite::params![player_id, unit_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let unit_unique_id = match unit_unique_id {
            Some(id) => id,
            None => {
                tx.execute(
                    "INSERT INTO units(player_id,unit_id,level) VALUES(?1,?2,?3)",
                    rusqlite::params![player_id, unit_id, level],
                )
                .map_err(|e| e.to_string())?;
                inserted += 1;
                tx.last_insert_rowid()
            }
        };
        let spirit = spirit_grade.get(&unit_id).copied().unwrap_or(0);
        let mind = mind_grade.get(&mind_group).copied().unwrap_or(0);
        unit_rows.push(Value::Array(vec![
            Value::from(unit_unique_id.to_string()),
            Value::from(player_id.to_string()),
            Value::from(unit_id.to_string()),
            Value::from(level.to_string()),
            Value::from(experience.to_string()),
            Value::from(ASSUMED_LIMIT_BREAK_COUNT.to_string()),
            Value::from(0),
            Value::from("1"),
            Value::from(spirit.to_string()),
            Value::from(max_bond_level.to_string()),
            Value::from(max_bond_experience.to_string()),
            Value::from("0"),
            Value::from(mind.to_string()),
            Value::from("0"),
        ]));
        if let Some(nodes) = potentials.get(&potential_group) {
            for node_id in nodes.keys() {
                potential_rows.push(Value::Array(vec![
                    Value::from(potential_unique_id.to_string()),
                    Value::from(unit_unique_id.to_string()),
                    Value::from(node_id.to_string()),
                ]));
                potential_unique_id = potential_unique_id
                    .checked_add(1)
                    .ok_or("potential ID overflow")?;
            }
        }
        // Assumption: reaching the master experience requirement means the bloom is marked done.
        if let Some(experience) = bloom_experience.get(&bloom_settings) {
            if bloom_settings > 0 {
                bloom_rows.push(Value::Array(vec![
                    Value::from((bloom_rows.len() as i64 + 1).to_string()),
                    Value::from(player_id.to_string()),
                    Value::from(unit_unique_id.to_string()),
                    Value::from(experience.to_string()),
                    Value::from("1"),
                ]));
            }
        }
    }
    store(&tx, player_id, UNIT_FEATURE, unit_rows)?;
    store(&tx, player_id, POTENTIAL_FEATURE, potential_rows)?;
    store(&tx, player_id, BLOOM_FEATURE, bloom_rows)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(inserted)
}

/// Builds the contract-shaped rows saved by `provision` for supported roster fetches.
pub fn build(
    db: &Connection,
    contracts: &serde_json::Value,
    path: &str,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let (feature, header_field) = match path {
        "/api/UnitListFetch" => (UNIT_FEATURE, "header"),
        "/api/PotentialOpenListFetch" => (POTENTIAL_FEATURE, "header"),
        "/api/BondsBloomProgressFetch" => (BLOOM_FEATURE, "header"),
        _ => return Err("unsupported roster endpoint".into()),
    };
    let header = contracts
        .get(path)
        .and_then(|value| value.get("fields"))
        .and_then(|value| value.get(header_field))
        .and_then(|value| value.get("fields"))
        .and_then(|value| value.as_array())
        .ok_or("missing roster contract header")?;
    let header: Vec<Value> = header
        .iter()
        .map(|field| {
            field
                .as_str()
                .map(Value::from)
                .ok_or("invalid roster contract field".to_owned())
        })
        .collect::<Result<_, _>>()?;
    let bytes: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature=?2",
            rusqlite::params![player_id, feature],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let rows = match bytes {
        Some(bytes) => {
            match rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())? {
                Value::Array(rows) => rows,
                _ => return Err("invalid saved roster state".into()),
            }
        }
        None => Vec::new(),
    };
    if rows.iter().any(|row| {
        row.as_array()
            .is_none_or(|fields| fields.len() != header.len())
    }) {
        return Err("saved roster row does not match contract".into());
    }
    Ok(Value::Map(vec![
        (Value::from(header_field), Value::Array(header)),
        (Value::from("datas"), Value::Array(rows)),
    ]))
}
