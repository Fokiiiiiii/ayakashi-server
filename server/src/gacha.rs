use std::io::Cursor;

use rmpv::Value;
use rusqlite::{Connection, OptionalExtension, Transaction};
use uuid::Uuid;

/// Returns the static gacha master rows with their field names.
pub fn masters(db: &Connection) -> Result<Vec<Value>, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name='gam'",
            [],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let value = rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let rows = value.as_array().ok_or("invalid gacha master rows")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing gacha master header")?;
    let mut fields = Vec::with_capacity(header.len());
    for field in header {
        let name = field.as_str().ok_or("invalid gacha master field")?;
        if fields.contains(&name) {
            return Err("duplicate gacha master field".into());
        }
        fields.push(name);
    }
    if !fields.contains(&"gachaId") {
        return Err("missing gacha master ID".into());
    }
    rows.iter()
        .skip(1)
        .map(|row| {
            let row = row.as_array().ok_or("invalid gacha master row")?;
            if row.len() != fields.len() {
                return Err("invalid gacha master row length".into());
            }
            Ok(Value::Map(
                fields
                    .iter()
                    .zip(row)
                    .map(|(name, value)| (Value::from(*name), value.clone()))
                    .collect(),
            ))
        })
        .collect()
}

/// Builds a contract-shaped fetch response from this player's local gacha state.
/// Each feature contains MessagePack records keyed by field name.
pub fn progress(
    db: &Connection,
    contracts: &serde_json::Value,
    path: &str,
    player_id: i64,
) -> Result<Value, String> {
    let feature = match path {
        "/api/BoxGachaBuyRecordFetch" => "box_gacha_buy_records",
        "/api/GachaBuyRecordFetch" => "gacha_buy_records",
        "/api/GachaPickUpFetch" => "gacha_pickups",
        "/api/GachaPointListFetch" => "gacha_points",
        "/api/GachaSimulationProgressFetch" => "gacha_simulation_progress",
        "/api/GachaTicketListFetch" => "gacha_tickets",
        _ => return Err("unsupported gacha endpoint".into()),
    };
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let header = contracts
        .get(path)
        .and_then(|s| s.get("fields"))
        .and_then(|s| s.get("header"))
        .and_then(|s| s.get("fields"))
        .and_then(|s| s.as_array())
        .ok_or("missing gacha contract header")?;
    let header: Vec<Value> = header
        .iter()
        .map(|field| {
            field
                .as_str()
                .map(Value::from)
                .ok_or("invalid gacha contract field".to_owned())
        })
        .collect::<Result<_, _>>()?;
    let owner = header
        .iter()
        .position(|field| field.as_str() == Some("ownerUniqueId"))
        .ok_or("missing owner field")?;
    let bytes: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature=?2",
            rusqlite::params![player_id, feature],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let records = match bytes {
        Some(bytes) => {
            match rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())? {
                Value::Array(records) => records,
                _ => return Err("invalid gacha progress".into()),
            }
        }
        None => Vec::new(),
    };
    let mut datas = Vec::with_capacity(records.len());
    for record in records {
        let fields = record.as_map().ok_or("invalid gacha progress record")?;
        let mut row = Vec::with_capacity(header.len());
        for (index, name) in header.iter().enumerate() {
            if index == owner {
                row.push(Value::from(player_id.to_string()));
            } else {
                let mut matches = fields.iter().filter(|(key, _)| key == name);
                let value = matches
                    .next()
                    .ok_or("missing gacha progress field")?
                    .1
                    .clone();
                if matches.next().is_some() {
                    return Err("duplicate gacha progress field".into());
                }
                row.push(value);
            }
        }
        datas.push(Value::Array(row));
    }
    Ok(Value::Map(vec![
        (Value::from("header"), Value::Array(header)),
        (Value::from("datas"), Value::Array(datas)),
    ]))
}

/// Replaces the current pickup targets for this player's gacha group.
pub fn pickup_select(
    db: &mut Connection,
    player_id: i64,
    gacha_id: i64,
    target_kinds: &Value,
    target_ids: &Value,
    now: i64,
) -> Result<Value, String> {
    if player_id <= 0 || gacha_id <= 0 || now < 0 {
        return Err("invalid gacha pickup request".into());
    }
    let gacha = master_rows(db, "gam")?
        .into_iter()
        .find(|row| integer(&row, "gachaId").ok() == Some(gacha_id))
        .ok_or("gacha not found")?;
    let group_id = integer(&gacha, "gachaGroupId")?;
    if group_id <= 0 {
        return Err("invalid gacha group".into());
    }
    let kinds = target_kinds
        .as_array()
        .ok_or("targetKinds must be an array")?;
    let ids = target_ids.as_array().ok_or("targetIds must be an array")?;
    if kinds.len() != ids.len() {
        return Err("targetKinds and targetIds length mismatch".into());
    }

    let targets = kinds
        .iter()
        .zip(ids)
        .map(|(kind, id)| {
            let kind = value_integer(kind)?;
            let id = value_integer(id)?;
            if !matches!(kind, 1 | 2 | 20) || id <= 0 {
                return Err("unsupported gacha pickup target".into());
            }
            Ok((kind, id))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut distinct = std::collections::HashSet::new();
    if targets.iter().any(|target| !distinct.insert(*target)) {
        return Err("duplicate gacha pickup target".into());
    }
    let candidates = pickup_candidates(db, group_id)?;
    if targets.iter().any(|target| !candidates.contains(target)) {
        return Err("gacha pickup target is not emitted by this group".into());
    }

    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let saved: Option<Vec<u8>> = tx
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature='gacha_pickups'",
            [player_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let mut records = match saved {
        Some(bytes) => {
            match rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())? {
                Value::Array(records) => records,
                _ => return Err("invalid gacha pickup state".into()),
            }
        }
        None => Vec::new(),
    };
    let mut next_id = records
        .iter()
        .map(|row| integer(row, "gachaPickUpUniqueId"))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or("gacha pickup ID overflow")?;
    records.retain(|row| integer(row, "gachaGroupId").ok() != Some(group_id));
    for (kind, id) in targets {
        records.push(record(&[
            ("gachaPickUpUniqueId", Value::from(next_id.to_string())),
            ("ownerUniqueId", Value::from(player_id.to_string())),
            ("gachaId", Value::from(gacha_id.to_string())),
            ("gachaGroupId", Value::from(group_id.to_string())),
            ("selectRewardKind", Value::from(kind.to_string())),
            ("selectRewardId", Value::from(id.to_string())),
            ("selectTime", Value::from(now.to_string())),
        ]));
        next_id = next_id.checked_add(1).ok_or("gacha pickup ID overflow")?;
    }
    store_feature(&tx, player_id, "gacha_pickups", records)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(Value::Map(Vec::new()))
}

fn pickup_candidates(
    db: &Connection,
    group_id: i64,
) -> Result<std::collections::HashSet<(i64, i64)>, String> {
    let mut tables = std::collections::HashSet::new();
    for gacha in master_rows(db, "gam")? {
        if integer(&gacha, "gachaGroupId")? == group_id {
            for field in ["gachaTableId", "tenTimesLastGachaTableId"] {
                let table_id = integer(&gacha, field)?;
                if table_id > 0 {
                    tables.insert(table_id);
                }
            }
        }
    }
    let master_tables = master_rows(db, "gatm")?;
    let specs = [
        (
            1,
            "unitEmissionRate",
            "gachaUnitEmissionGroupId",
            "gauem",
            "gachaUnitEmissionGroupId",
            "unitId",
            "unm",
        ),
        (
            2,
            "equipmentEmissionRate",
            "gachaEquipmentEmissionGroupId",
            "gaeem",
            "gachaEquipmentEmissionGroupId",
            "equipmentId",
            "eqm",
        ),
        (
            20,
            "galleryEmissionRate",
            "gachaGalleryEmissionGroupId",
            "ggem",
            "gachaGalleryEmissionGroupId",
            "galleryId",
            "galm",
        ),
    ];
    let mut candidates = std::collections::HashSet::new();
    for (kind, rate_field, group_field, cache, emission_group_field, id_field, master_cache) in
        specs
    {
        let mut groups = std::collections::HashSet::new();
        for table_id in &tables {
            let table = master_tables
                .iter()
                .find(|row| integer(row, "gachaTableId").ok() == Some(*table_id))
                .ok_or("gacha table not found")?;
            if integer(table, rate_field)? > 0 {
                let group = integer(table, group_field)?;
                if group > 0 {
                    groups.insert(group);
                }
            }
        }
        if groups.is_empty() {
            continue;
        }
        let valid_ids: std::collections::HashSet<i64> = master_rows(db, master_cache)?
            .iter()
            .map(|row| integer(row, id_field))
            .collect::<Result<_, _>>()?;
        let emissions = master_rows(db, cache)?;
        for group in groups {
            for emission in &emissions {
                if integer(emission, emission_group_field)? != group {
                    continue;
                }
                let weight = integer(emission, "weight")?;
                let id = integer(emission, id_field)?;
                if weight > 0 && id > 0 && valid_ids.contains(&id) {
                    candidates.insert((kind, id));
                }
            }
        }
    }
    Ok(candidates)
}

fn master_rows(db: &Connection, name: &str) -> Result<Vec<Value>, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [name],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let rows = rmpv::decode::read_value(&mut Cursor::new(bytes))
        .map_err(|e| e.to_string())?
        .as_array()
        .cloned()
        .ok_or("invalid gacha master rows")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing gacha master header")?;
    let names = header
        .iter()
        .map(|v| v.as_str().ok_or("invalid gacha master field"))
        .collect::<Result<Vec<_>, _>>()?;
    if names
        .iter()
        .enumerate()
        .any(|(index, name)| names[..index].contains(name))
    {
        return Err("duplicate gacha master field".into());
    }
    rows.iter()
        .skip(1)
        .map(|row| {
            let values = row.as_array().ok_or("invalid gacha master row")?;
            if values.len() != names.len() {
                return Err("invalid gacha master row length".into());
            }
            Ok(Value::Map(
                names
                    .iter()
                    .zip(values)
                    .map(|(name, value)| (Value::from(*name), value.clone()))
                    .collect(),
            ))
        })
        .collect()
}

fn value_field<'a>(row: &'a Value, name: &str) -> Result<&'a Value, String> {
    row.as_map()
        .and_then(|fields| {
            fields
                .iter()
                .find(|(key, _)| key.as_str() == Some(name))
                .map(|(_, value)| value)
        })
        .ok_or_else(|| format!("missing gacha master field: {name}"))
}

fn integer(row: &Value, name: &str) -> Result<i64, String> {
    let value = value_field(row, name)?;
    value
        .as_i64()
        .or_else(|| value.as_str()?.parse().ok())
        .ok_or_else(|| format!("invalid gacha master integer: {name}"))
}

fn weighted_index(weights: &[i64]) -> Result<usize, String> {
    let total = weights.iter().try_fold(0_i64, |sum, weight| {
        if *weight < 0 {
            return Err("negative gacha weight".to_owned());
        }
        sum.checked_add(*weight)
            .ok_or_else(|| "gacha weight overflow".to_owned())
    })?;
    if total <= 0 {
        return Err("empty gacha emission weights".into());
    }
    let mut point = (Uuid::new_v4().as_u128() % total as u128) as i64;
    for (index, weight) in weights.iter().enumerate() {
        if point < *weight {
            return Ok(index);
        }
        point -= weight;
    }
    Err("gacha weight selection failed".into())
}

fn record(fields: &[(&str, Value)]) -> Value {
    Value::Map(
        fields
            .iter()
            .map(|(key, value)| (Value::from(*key), value.clone()))
            .collect(),
    )
}

fn roll(db: &Connection, table_id: i64) -> Result<Value, String> {
    let table = master_rows(db, "gatm")?
        .into_iter()
        .find(|row| integer(row, "gachaTableId").ok() == Some(table_id))
        .ok_or("gacha table not found")?;
    let categories = ["unit", "equipment", "item", "gallery"];
    let rates = [
        "unitEmissionRate",
        "equipmentEmissionRate",
        "itemEmissionRate",
        "galleryEmissionRate",
    ]
    .iter()
    .map(|field| integer(&table, field))
    .collect::<Result<Vec<_>, _>>()?;
    let category = categories[weighted_index(&rates)?];
    let (
        group_field,
        cache,
        emission_group_field,
        id_field,
        master_cache,
        rarity_field,
        rarity_stars,
    ) = match category {
        "unit" => (
            "gachaUnitEmissionGroupId",
            "gauem",
            "gachaUnitEmissionGroupId",
            "unitId",
            Some("unm"),
            Some("unitRarityId"),
            vec![1, 2, 3, 4, 5],
        ),
        "equipment" => (
            "gachaEquipmentEmissionGroupId",
            "gaeem",
            "gachaEquipmentEmissionGroupId",
            "equipmentId",
            Some("eqm"),
            Some("equipmentRarityId"),
            vec![1, 2, 3, 4, 5],
        ),
        "gallery" => (
            "gachaGalleryEmissionGroupId",
            "ggem",
            "gachaGalleryEmissionGroupId",
            "galleryId",
            Some("galm"),
            Some("rarityId"),
            vec![4, 5],
        ),
        _ => (
            "gachaItemEmissionGroupId",
            "gaiem",
            "gachaItemEmissionGroupId",
            "gachaItemId",
            None,
            None,
            Vec::new(),
        ),
    };
    let group = integer(&table, group_field)?;
    let emissions = master_rows(db, cache)?;
    let (id, kind, amount) = if category == "item" {
        let candidates = emissions
            .into_iter()
            .filter(|row| integer(row, emission_group_field).ok() == Some(group))
            .collect::<Vec<_>>();
        let weights = candidates
            .iter()
            .map(|row| integer(row, "weight"))
            .collect::<Result<Vec<_>, _>>()?;
        let emission = candidates
            .get(weighted_index(&weights)?)
            .ok_or("gacha item emission not found")?;
        let item_id = integer(emission, id_field)?;
        let item = master_rows(db, "gaim")?
            .into_iter()
            .find(|row| integer(row, "gachaItemId").ok() == Some(item_id))
            .ok_or("gacha item not found")?;
        let kind = integer(&item, "rewardKind")?;
        let amount = integer(&item, "rewardAmount")?;
        (
            integer(&item, "rewardId")?,
            kind,
            if amount == 0 && matches!(kind, 1 | 2) {
                1
            } else if amount == 0 {
                return Err("invalid gacha item reward amount".into());
            } else {
                amount
            },
        )
    } else {
        let masters = master_rows(db, master_cache.unwrap())?;
        let rarity_by_id: std::collections::HashMap<i64, i64> = masters
            .into_iter()
            .map(|row| {
                Ok((
                    integer(&row, id_field)?,
                    integer(&row, rarity_field.unwrap())?,
                ))
            })
            .collect::<Result<_, String>>()?;
        let rate_fields: Vec<String> = if category == "gallery" {
            vec![
                "galleryStar4EmissionRate".into(),
                "galleryStar5EmissionRate".into(),
            ]
        } else {
            rarity_stars
                .iter()
                .map(|star| format!("{category}Star{star}EmissionRate"))
                .collect()
        };
        let mut star_weights = Vec::new();
        let mut by_star = Vec::new();
        for (index, star) in rarity_stars.iter().enumerate() {
            let candidates = emissions
                .iter()
                .filter(|row| {
                    integer(row, emission_group_field).ok() == Some(group)
                        && integer(row, id_field)
                            .ok()
                            .and_then(|id| rarity_by_id.get(&id).copied())
                            == Some(*star)
                })
                .cloned()
                .collect::<Vec<_>>();
            if !candidates.is_empty() {
                star_weights.push(integer(&table, &rate_fields[index])?);
                by_star.push(candidates);
            }
        }
        let star_index = weighted_index(&star_weights)?;
        let candidates = &by_star[star_index];
        let weights = candidates
            .iter()
            .map(|row| integer(row, "weight"))
            .collect::<Result<Vec<_>, _>>()?;
        let emission = &candidates[weighted_index(&weights)?];
        let kind = match category {
            "unit" => 1,
            "equipment" => 2,
            _ => 20,
        };
        (integer(emission, id_field)?, kind, 1)
    };
    if id < 0 || (id == 0 && !matches!(kind, 3 | 13)) || kind <= 0 || amount < 0 {
        return Err("invalid gacha reward master".into());
    }
    Ok(record(&[
        ("rewardKind", Value::from(kind)),
        ("rewardId", Value::from(id)),
        ("rewardAmount", Value::from(amount)),
        ("rewardStatus", Value::from(1)),
    ]))
}

fn value_integer(value: &Value) -> Result<i64, String> {
    value
        .as_i64()
        .or_else(|| value.as_str()?.parse().ok())
        .ok_or("invalid saved gacha state".into())
}

fn increment_feature_count(
    tx: &Transaction<'_>,
    player_id: i64,
    feature: &str,
    unique_field: &str,
    id_field: &str,
    id: i64,
    amount: i64,
) -> Result<(), String> {
    if amount <= 0 || id <= 0 {
        return Err("invalid gacha inventory reward".into());
    }
    let saved: Option<Vec<u8>> = tx
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature=?2",
            rusqlite::params![player_id, feature],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let mut rows = match saved {
        Some(bytes) => {
            match rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())? {
                Value::Array(rows) => rows,
                _ => return Err("invalid saved gacha inventory".into()),
            }
        }
        None => Vec::new(),
    };
    for row in &mut rows {
        if value_integer(value_field(row, id_field)?)? == id {
            let count = value_integer(value_field(row, "havingCount")?)?
                .checked_add(amount)
                .ok_or("gacha inventory count overflow")?;
            let Value::Map(fields) = row else {
                return Err("invalid saved gacha inventory row".into());
            };
            let (_, value) = fields
                .iter_mut()
                .find(|(key, _)| key.as_str() == Some("havingCount"))
                .ok_or("missing saved gacha inventory count")?;
            *value = Value::from(count.to_string());
            return store_feature(tx, player_id, feature, rows);
        }
    }
    let unique_id = rows
        .iter()
        .filter_map(|row| {
            value_field(row, unique_field)
                .ok()
                .and_then(|v| value_integer(v).ok())
        })
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or("gacha inventory ID overflow")?;
    rows.push(record(&[
        (unique_field, Value::from(unique_id.to_string())),
        ("ownerUniqueId", Value::from(player_id.to_string())),
        (id_field, Value::from(id.to_string())),
        ("havingCount", Value::from(amount.to_string())),
    ]));
    store_feature(tx, player_id, feature, rows)
}

fn store_feature(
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

fn increment_unit_obtained(
    tx: &Transaction<'_>,
    player_id: i64,
    unit_id: i64,
    amount: i64,
) -> Result<bool, String> {
    let saved: Option<Vec<u8>> = tx
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature='max_roster_units'",
            [player_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some(bytes) = saved else { return Ok(false) };
    let mut rows =
        match rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())? {
            Value::Array(rows) => rows,
            _ => return Err("invalid saved unit roster".into()),
        };
    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).map_err(|e| e.to_string())?;
    let header = contracts
        .get("/api/UnitListFetch")
        .and_then(|v| v.get("fields"))
        .and_then(|v| v.get("header"))
        .and_then(|v| v.get("fields"))
        .and_then(serde_json::Value::as_array)
        .ok_or("missing unit roster contract")?;
    let column = |name: &str| {
        header
            .iter()
            .position(|v| v.as_str() == Some(name))
            .ok_or_else(|| format!("missing unit roster field: {name}"))
    };
    let unit_index = column("unitId")?;
    let obtained_index = column("obtainedCount")?;
    for row in &mut rows {
        let Value::Array(fields) = row else {
            return Err("invalid saved unit roster row".into());
        };
        if fields.len() != header.len() {
            return Err("invalid saved unit roster row length".into());
        }
        if value_integer(&fields[unit_index])? == unit_id {
            let count = value_integer(&fields[obtained_index])?
                .checked_add(amount)
                .ok_or("unit obtained count overflow")?;
            fields[obtained_index] = Value::from(count.to_string());
            store_feature(tx, player_id, "max_roster_units", rows)?;
            return Ok(true);
        }
    }
    Ok(false)
}

fn grant_unit(
    tx: &Transaction<'_>,
    player_id: i64,
    unit_id: i64,
    amount: i64,
) -> Result<i64, String> {
    if unit_id <= 0 || amount <= 0 {
        return Err("invalid gacha unit reward".into());
    }
    if increment_unit_obtained(tx, player_id, unit_id, amount)? {
        return Ok(64);
    }
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM units WHERE player_id=?1 AND unit_id=?2)",
            rusqlite::params![player_id, unit_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if exists {
        return Ok(64);
    }
    if amount != 1 {
        return Err("unsupported new unit reward count".into());
    }
    tx.execute(
        "INSERT INTO units(player_id,unit_id,level) VALUES(?1,?2,1)",
        rusqlite::params![player_id, unit_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(1)
}

fn grant_reward(
    tx: &Transaction<'_>,
    player_id: i64,
    kind: i64,
    id: i64,
    amount: i64,
) -> Result<i64, String> {
    if amount <= 0 {
        return Err("invalid gacha reward amount".into());
    }
    match kind {
        1 => grant_unit(tx, player_id, id, amount),
        2 => {
            crate::equipment::grant_equipment(tx, player_id, id, amount)?;
            Ok(1)
        }
        3 if id == 0 => {
            let changed = tx
                .execute(
                    "UPDATE players SET game_money=game_money+?1
                 WHERE id=?2 AND game_money>=0 AND game_money<=?3",
                    rusqlite::params![amount, player_id, i64::MAX - amount],
                )
                .map_err(|e| e.to_string())?;
            if changed != 1 {
                return Err("invalid gacha money balance".into());
            }
            Ok(1)
        }
        5 => {
            crate::equipment::grant_rune(tx, player_id, id, amount)?;
            Ok(1)
        }
        8 => {
            crate::items::grant_ap_potion(tx, player_id, id, amount)?;
            Ok(1)
        }
        9 => {
            crate::items::grant_bp_potion(tx, player_id, id, amount)?;
            Ok(1)
        }
        10 => {
            increment_feature_count(
                tx,
                player_id,
                "gacha_tickets",
                "gachaTicketUniqueId",
                "gachaTicketId",
                id,
                amount,
            )?;
            Ok(1)
        }
        11 => {
            crate::rewards::grant_in_transaction(
                tx,
                player_id,
                &[crate::rewards::Reward { kind, id, amount }],
            )?;
            Ok(1)
        }
        13 if id == 0 => {
            let changed = tx
                .execute(
                    "UPDATE players SET free_stones=free_stones+?1
                 WHERE id=?2 AND free_stones>=0 AND free_stones<=?3",
                    rusqlite::params![amount, player_id, i64::MAX - amount],
                )
                .map_err(|e| e.to_string())?;
            if changed != 1 {
                return Err("invalid gacha stone balance".into());
            }
            Ok(1)
        }
        20 => {
            if player_id <= 0 || id <= 0 || amount != 1 {
                return Err("invalid gallery reward".into());
            }
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
                    [player_id],
                    |row| row.get(0),
                )
                .map_err(|e| e.to_string())?;
            if !exists {
                return Err("gallery reward owner not found".into());
            }
            let mut ids = std::collections::HashSet::new();
            for row in master_rows(tx, "galm")? {
                let gallery_id = integer(&row, "galleryId")?;
                if gallery_id <= 0 || !ids.insert(gallery_id) {
                    return Err("invalid or duplicate gallery master ID".into());
                }
            }
            if !ids.contains(&id) {
                return Err("gallery ID missing from master data".into());
            }
            let inserted = tx.execute(
                "INSERT INTO player_galleries(player_id,gallery_id) VALUES(?1,?2) ON CONFLICT(player_id,gallery_id) DO NOTHING",
                rusqlite::params![player_id, id],
            ).map_err(|e| e.to_string())?;
            Ok(if inserted == 1 { 1 } else { 64 })
        }
        21 => {
            increment_feature_count(
                tx,
                player_id,
                "gacha_points",
                "gachaPointUniqueId",
                "gachaPointId",
                id,
                amount,
            )?;
            Ok(1)
        }
        _ => Err(format!("unsupported gacha reward kind: {kind}")),
    }
}

fn grant_result(tx: &Transaction<'_>, player_id: i64, result: &mut Value) -> Result<(), String> {
    let kind = integer(result, "rewardKind")?;
    let id = integer(result, "rewardId")?;
    let amount = integer(result, "rewardAmount")?;
    let status = grant_reward(tx, player_id, kind, id, amount)?;
    if let Value::Map(fields) = result {
        let (_, value) = fields
            .iter_mut()
            .find(|(key, _)| key.as_str() == Some("rewardStatus"))
            .ok_or("missing gacha reward status")?;
        *value = Value::from(status);
        Ok(())
    } else {
        Err("invalid gacha reward result".into())
    }
}

fn cycle_key(now: i64, cycle: i64) -> Result<i64, String> {
    match cycle {
        0 => Ok(0),
        1 => Ok(now.div_euclid(86_400)),
        2 => Ok(now
            .checked_add(259_200)
            .ok_or("gacha week overflow")?
            .div_euclid(604_800)),
        3 => Ok(month_key(now.div_euclid(86_400))),
        _ => Err("unsupported gacha cycle".into()),
    }
}

fn month_key(day: i64) -> i64 {
    let z = day + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 }.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096).div_euclid(365);
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2).div_euclid(153);
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = year + if month <= 2 { 1 } else { 0 };
    year * 12 + month - 1
}

fn period_count(old: Option<&Value>, field: &str, now: i64, cycle: i64) -> Result<i64, String> {
    let previous = old.map(|row| integer(row, "lastBuyTime")).transpose()?;
    let count = old.map(|row| integer(row, field)).transpose()?.unwrap_or(0);
    if count < 0 {
        return Err("invalid gacha period count".into());
    }
    if previous
        .is_some_and(|previous| cycle_key(previous, cycle).ok() == cycle_key(now, cycle).ok())
    {
        count
            .checked_add(1)
            .ok_or_else(|| "gacha period count overflow".into())
    } else {
        Ok(1)
    }
}

fn roll_bonuses(db: &Connection, group_id: i64, draws: i64) -> Result<Vec<Value>, String> {
    if group_id == 0 {
        return Ok(Vec::new());
    }
    let rows = master_rows(db, "gabm")?
        .into_iter()
        .filter(|row| {
            integer(row, "gachaBonusGroupId").ok() == Some(group_id)
                && integer(row, "buyCount").ok() == Some(draws)
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        return Err("gacha bonus group not found".into());
    }
    let mut results = Vec::new();
    let mut random_groups: std::collections::BTreeMap<i64, Vec<Value>> =
        std::collections::BTreeMap::new();
    for row in rows {
        if integer(&row, "isRandom")? == 0 {
            results.push(row);
        } else {
            random_groups
                .entry(integer(&row, "randomGroupId")?)
                .or_default()
                .push(row);
        }
    }
    for candidates in random_groups.into_values() {
        let weights = candidates
            .iter()
            .map(|row| integer(row, "randomWeight"))
            .collect::<Result<Vec<_>, _>>()?;
        results.push(candidates[weighted_index(&weights)?].clone());
    }
    results
        .into_iter()
        .map(|row| {
            let kind = integer(&row, "rewardKind")?;
            let id = integer(&row, "rewardId")?;
            let amount = integer(&row, "rewardAmount")?;
            if kind <= 0 || id < 0 || amount <= 0 {
                return Err("invalid gacha bonus reward".into());
            }
            Ok(record(&[
                ("rewardKind", Value::from(kind)),
                ("rewardId", Value::from(id)),
                ("rewardAmount", Value::from(amount)),
                ("rewardStatus", Value::from(1)),
            ]))
        })
        .collect()
}

pub fn buy(
    db: &mut Connection,
    player_id: i64,
    gacha_id: i64,
    _is_use_alternative_ticket: bool,
    now: i64,
) -> Result<Value, String> {
    if player_id <= 0 || gacha_id <= 0 || now < 0 {
        return Err("invalid gacha request".into());
    }
    let gacha = master_rows(db, "gam")?
        .into_iter()
        .find(|row| integer(row, "gachaId").ok() == Some(gacha_id))
        .ok_or("gacha not found")?;
    let cycle = integer(&gacha, "buyableCycleKind")?;
    cycle_key(now, cycle)?;
    let term = integer(&gacha, "buyableTermKind")?;
    if !matches!(term, 0 | 1 | 2) {
        return Err("unsupported gacha term".into());
    }
    if term == 1
        && !(integer(&gacha, "buyableTermValue1")?..=integer(&gacha, "buyableTermValue2")?)
            .contains(&now)
    {
        return Err("gacha is outside its term".into());
    }
    let draws = match integer(&gacha, "gachaBuyKind")? {
        1 => 1,
        2 => 10,
        3 => {
            let count = integer(&gacha, "buyValue1")?;
            if count <= 0 {
                return Err("invalid gacha draw count".into());
            }
            count
        }
        _ => return Err("unsupported gacha buy kind".into()),
    };
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let saved: Option<Vec<u8>> = tx
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature='gacha_buy_records'",
            [player_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let mut records = match saved {
        Some(bytes) => {
            match rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())? {
                Value::Array(records) => records,
                _ => return Err("invalid gacha purchase state".into()),
            }
        }
        None => Vec::new(),
    };
    let mut index = None;
    for (row_index, row) in records.iter().enumerate() {
        if integer(row, "gachaId")? == gacha_id {
            if index.replace(row_index).is_some() {
                return Err("duplicate gacha purchase records".into());
            }
        }
    }
    let old_record = index.map(|i| records.remove(i));
    let bought = old_record
        .as_ref()
        .map(|row| integer(row, "boughtCount"))
        .transpose()?
        .unwrap_or(0);
    if bought < 0 {
        return Err("invalid gacha purchase count".into());
    }
    let count_field = match cycle {
        0 => "boughtCount",
        1 => "dailyBoughtCount",
        2 => "weeklyBoughtCount",
        _ => "monthlyBoughtCount",
    };
    let cycle_count = old_record
        .as_ref()
        .map(|row| period_count(Some(row), count_field, now, cycle))
        .transpose()?
        .unwrap_or(1)
        - 1;
    let limit = integer(&gacha, "buyableLimitCount")?;
    if limit > 0 && cycle_count >= limit {
        return Err("gacha purchase limit reached".into());
    }

    let first_table = integer(&gacha, "gachaTableId")?;
    let last_table = integer(&gacha, "tenTimesLastGachaTableId")?;
    let mut rewards = Vec::with_capacity(draws as usize);
    for draw in 0..draws {
        let mut reward = roll(
            &tx,
            if draws == 10 && draw == 9 && last_table > 0 {
                last_table
            } else {
                first_table
            },
        )?;
        grant_result(&tx, player_id, &mut reward)?;
        rewards.push(reward);
    }
    let bonus_group = if draws == 10 {
        integer(&gacha, "tenTimesGachaBonusGroupId")?
    } else {
        0
    };
    let mut bonuses = roll_bonuses(&tx, bonus_group, draws)?;
    for bonus in &mut bonuses {
        grant_result(&tx, player_id, bonus)?;
    }
    let gacha_point_id = integer(&gacha, "gachaPointId")?;
    if gacha_point_id > 0 {
        increment_feature_count(
            &tx,
            player_id,
            "gacha_points",
            "gachaPointUniqueId",
            "gachaPointId",
            gacha_point_id,
            draws,
        )?;
    }

    let unique_id = if let Some(row) = old_record.as_ref() {
        integer(row, "gachaBuyRecordUniqueId")?
    } else {
        records
            .iter()
            .filter_map(|row| integer(row, "gachaBuyRecordUniqueId").ok())
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("gacha record ID overflow")?
    };
    let next = bought
        .checked_add(1)
        .ok_or("gacha purchase count overflow")?;
    let updated = record(&[
        ("gachaBuyRecordUniqueId", Value::from(unique_id.to_string())),
        ("ownerUniqueId", Value::from(player_id.to_string())),
        ("gachaId", Value::from(gacha_id.to_string())),
        ("boughtCount", Value::from(next.to_string())),
        (
            "dailyBoughtCount",
            Value::from(period_count(old_record.as_ref(), "dailyBoughtCount", now, 1)?.to_string()),
        ),
        (
            "weeklyBoughtCount",
            Value::from(
                period_count(old_record.as_ref(), "weeklyBoughtCount", now, 2)?.to_string(),
            ),
        ),
        (
            "monthlyBoughtCount",
            Value::from(
                period_count(old_record.as_ref(), "monthlyBoughtCount", now, 3)?.to_string(),
            ),
        ),
        ("lastBuyTime", Value::from(now.to_string())),
    ]);
    records.push(updated);
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &Value::Array(records)).map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(?1,'gacha_buy_records',?2)
         ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
        rusqlite::params![player_id, bytes],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;

    Ok(record(&[
        ("datas", Value::Array(rewards)),
        ("bonuses", Value::Array(bonuses)),
    ]))
}
