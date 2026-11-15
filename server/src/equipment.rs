use std::{collections::HashMap, io::Cursor};

use rmpv::Value;
use rusqlite::{Connection, OptionalExtension, Transaction};

const EQUIPMENT_HEADER: &[&str] = &[
    "equipmentUniqueId",
    "ownerUniqueId",
    "equipmentId",
    "equipmentLevelId",
    "experience",
    "limitBreakCount",
    "locking",
    "obtainedNumber",
    "forgingEnchantUniqueId",
    "acquiredTime",
];
const ENCHANT_HEADER: &[&str] = &[
    "enchantUniqueId",
    "ownerUniqueId",
    "recipeRarityId",
    "skillId1",
    "skillId2",
    "skillId3",
    "skillId4",
    "skillId5",
    "enchantableTarget",
    "originRecipeTransferUniqueId",
];
const RUNE_HEADER: &[&str] = &["runeUniqueId", "ownerUniqueId", "runeId", "havingCount"];
const EQUIPMENT_MATERIAL_HEADER: &[&str] = &[
    "materialUniqueId",
    "ownerUniqueId",
    "materialId",
    "havingCount",
];

/// Creates the owner-scoped inventory tables used by equipment and Rune list APIs.
pub fn initialize_schema(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS player_equipments (
            player_id INTEGER NOT NULL REFERENCES players(id),
            equipment_unique_id TEXT NOT NULL,
            equipment_id TEXT NOT NULL,
            equipment_level_id TEXT NOT NULL,
            experience TEXT NOT NULL,
            limit_break_count TEXT NOT NULL,
            locking TEXT NOT NULL,
            obtained_number TEXT NOT NULL,
            forging_enchant_unique_id TEXT NOT NULL,
            acquired_time TEXT NOT NULL,
            PRIMARY KEY (player_id, equipment_unique_id)
        );
        CREATE TABLE IF NOT EXISTS player_enchantments (
            player_id INTEGER NOT NULL REFERENCES players(id),
            enchant_unique_id TEXT NOT NULL,
            recipe_rarity_id TEXT NOT NULL,
            skill_id1 TEXT NOT NULL,
            skill_id2 TEXT NOT NULL,
            skill_id3 TEXT NOT NULL,
            skill_id4 TEXT NOT NULL,
            skill_id5 TEXT NOT NULL,
            enchantable_target TEXT NOT NULL,
            origin_recipe_transfer_unique_id TEXT NOT NULL,
            PRIMARY KEY (player_id, enchant_unique_id)
        );
        CREATE TABLE IF NOT EXISTS player_equipment_ids (
            id INTEGER PRIMARY KEY AUTOINCREMENT
        );
        CREATE TABLE IF NOT EXISTS player_runes (
            rune_unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
            player_id INTEGER NOT NULL REFERENCES players(id),
            rune_id INTEGER NOT NULL CHECK(rune_id > 0),
            having_count INTEGER NOT NULL CHECK(having_count > 0),
            UNIQUE(player_id, rune_id)
        );
        CREATE TABLE IF NOT EXISTS player_equipment_materials (
            material_unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
            player_id INTEGER NOT NULL REFERENCES players(id),
            material_id INTEGER NOT NULL CHECK(material_id > 0),
            having_count INTEGER NOT NULL CHECK(having_count > 0),
            UNIQUE(player_id, material_id)
        );",
    )
    .map_err(|e| e.to_string())
}

/// Builds the EquipmentListFetch tuple arrays for one local player.
pub fn build(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let fields = contracts
        .get("/api/EquipmentListFetch")
        .and_then(|value| value.get("fields"))
        .ok_or("missing equipment contract")?;
    let equipment_header = contract_header(fields, "header", EQUIPMENT_HEADER)?;
    let enchant_header = contract_header(fields, "enchantHeader", ENCHANT_HEADER)?;
    let equipment_kinds = equipment_kinds(db)?;

    let mut weapon_rows = Vec::new();
    let mut armor_rows = Vec::new();
    let mut query = db
        .prepare(
            "SELECT equipment_unique_id,equipment_id,equipment_level_id,experience,
                    limit_break_count,locking,obtained_number,forging_enchant_unique_id,acquired_time
             FROM player_equipments WHERE player_id=?1 ORDER BY equipment_unique_id",
        )
        .map_err(|e| e.to_string())?;
    let rows = query
        .query_map([player_id], |row| {
            Ok((0..9)
                .map(|i| row.get::<_, String>(i))
                .collect::<Result<Vec<_>, _>>()?)
        })
        .map_err(|e| e.to_string())?;
    for row in rows {
        let values = row.map_err(|e| e.to_string())?;
        let kind = equipment_kinds
            .get(&values[1])
            .ok_or("equipment ID missing from master data")?;
        let mut tuple = Vec::with_capacity(EQUIPMENT_HEADER.len());
        tuple.push(Value::from(values[0].clone()));
        tuple.push(Value::from(player_id.to_string()));
        tuple.extend(values.iter().skip(1).cloned().map(Value::from));
        match kind.as_str() {
            "1" => weapon_rows.push(Value::Array(tuple)),
            "2" => armor_rows.push(Value::Array(tuple)),
            _ => return Err("unsupported equipment kind".into()),
        }
    }

    let mut enchant_rows = Vec::new();
    let mut query = db
        .prepare(
            "SELECT enchant_unique_id,recipe_rarity_id,skill_id1,skill_id2,skill_id3,
                    skill_id4,skill_id5,enchantable_target,origin_recipe_transfer_unique_id
             FROM player_enchantments WHERE player_id=?1 ORDER BY enchant_unique_id",
        )
        .map_err(|e| e.to_string())?;
    let rows = query
        .query_map([player_id], |row| {
            Ok((0..9)
                .map(|i| row.get::<_, String>(i))
                .collect::<Result<Vec<_>, _>>()?)
        })
        .map_err(|e| e.to_string())?;
    for row in rows {
        let values = row.map_err(|e| e.to_string())?;
        let mut tuple = Vec::with_capacity(ENCHANT_HEADER.len());
        tuple.push(Value::from(values[0].clone()));
        tuple.push(Value::from(player_id.to_string()));
        tuple.extend(values.iter().skip(1).cloned().map(Value::from));
        enchant_rows.push(Value::Array(tuple));
    }

    Ok(Value::Map(vec![
        (Value::from("header"), Value::Array(equipment_header)),
        (Value::from("weaponDatas"), Value::Array(weapon_rows)),
        (Value::from("armorDatas"), Value::Array(armor_rows)),
        (Value::from("enchantHeader"), Value::Array(enchant_header)),
        (Value::from("enchantDatas"), Value::Array(enchant_rows)),
    ]))
}

/// Persists one row per owned equipment item inside the caller's transaction.
pub fn grant_equipment(
    tx: &Transaction<'_>,
    player_id: i64,
    equipment_id: i64,
    amount: i64,
) -> Result<(), String> {
    if player_id <= 0 || equipment_id <= 0 || amount <= 0 {
        return Err("invalid equipment reward".into());
    }
    let player_exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
            [player_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !player_exists {
        return Err("equipment reward owner not found".into());
    }
    let equipment_id = equipment_id.to_string();
    let kind = equipment_kinds(tx)?
        .remove(&equipment_id)
        .ok_or("equipment ID missing from master data")?;
    if !matches!(kind.as_str(), "1" | "2") {
        return Err("unsupported equipment kind".into());
    }

    let maximum_existing: Option<i64> = tx
        .query_row(
            "SELECT MAX(CAST(equipment_unique_id AS INTEGER))
             FROM player_equipments WHERE CAST(equipment_unique_id AS INTEGER)>0",
            [],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let sequence: Option<i64> = tx
        .query_row(
            "SELECT seq FROM sqlite_sequence WHERE name='player_equipment_ids'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let maximum_existing = maximum_existing.unwrap_or(0);
    let sequence = sequence.unwrap_or(0);
    match maximum_existing.max(sequence).checked_add(amount) {
        Some(last_id) if last_id <= i32::MAX as i64 => {}
        _ => return Err("equipment unique ID exhausted".into()),
    }
    if maximum_existing > sequence {
        tx.execute(
            "INSERT INTO player_equipment_ids(id) VALUES(?1)",
            [maximum_existing],
        )
        .map_err(|e| e.to_string())?;
    }

    for _ in 0..amount {
        tx.execute("INSERT INTO player_equipment_ids DEFAULT VALUES", [])
            .map_err(|e| e.to_string())?;
        let equipment_unique_id = tx.last_insert_rowid().to_string();
        tx.execute(
            "INSERT INTO player_equipments(
                player_id,equipment_unique_id,equipment_id,equipment_level_id,experience,
                limit_break_count,locking,obtained_number,forging_enchant_unique_id,acquired_time
             ) VALUES(?1,?2,?3,'1001','0','0','0','1','0',CAST(strftime('%s','now') AS TEXT))",
            rusqlite::params![player_id, equipment_unique_id, equipment_id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Adds Rune counts; Rune inventory is aggregated by (player_id, rune_id).
pub fn grant_rune(
    tx: &Transaction<'_>,
    player_id: i64,
    rune_id: i64,
    amount: i64,
) -> Result<(), String> {
    if player_id <= 0 || rune_id <= 0 || amount <= 0 {
        return Err("invalid Rune reward".into());
    }
    let player_exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
            [player_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !player_exists {
        return Err("Rune reward owner not found".into());
    }
    let changed = tx
        .execute(
            "INSERT INTO player_runes(player_id,rune_id,having_count) VALUES(?1,?2,?3)
             ON CONFLICT(player_id,rune_id) DO UPDATE
             SET having_count=player_runes.having_count+excluded.having_count
             WHERE player_runes.having_count<=9223372036854775807-excluded.having_count",
            rusqlite::params![player_id, rune_id, amount],
        )
        .map_err(|e| e.to_string())?;
    if changed != 1 {
        return Err("Rune count overflow".into());
    }
    Ok(())
}

/// Adds EquipmentMaterial counts after validating the material against the real master.
pub fn grant_material(
    tx: &Transaction<'_>,
    player_id: i64,
    material_id: i64,
    amount: i64,
) -> Result<(), String> {
    if player_id <= 0 || material_id <= 0 || amount <= 0 {
        return Err("invalid equipment material reward".into());
    }
    if !equipment_material_ids(tx)?.contains_key(&material_id.to_string()) {
        return Err("equipment material ID missing from master data".into());
    }
    let player_exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
            [player_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !player_exists {
        return Err("equipment material reward owner not found".into());
    }
    let changed = tx
        .execute(
            "INSERT INTO player_equipment_materials(player_id,material_id,having_count)
             VALUES(?1,?2,?3)
             ON CONFLICT(player_id,material_id) DO UPDATE
             SET having_count=player_equipment_materials.having_count+excluded.having_count
             WHERE player_equipment_materials.having_count<=9223372036854775807-excluded.having_count",
            rusqlite::params![player_id, material_id, amount],
        )
        .map_err(|e| e.to_string())?;
    if changed != 1 {
        return Err("equipment material count overflow".into());
    }
    Ok(())
}

/// Builds RuneListFetch rows for one local player.
pub fn build_rune_list(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let fields = contracts
        .get("/api/RuneListFetch")
        .and_then(|value| value.get("fields"))
        .ok_or("missing RuneListFetch contract")?;
    let header = contract_header(fields, "header", RUNE_HEADER)?;
    let mut query = db
        .prepare(
            "SELECT rune_unique_id,rune_id,having_count FROM player_runes
             WHERE player_id=?1 ORDER BY rune_id",
        )
        .map_err(|e| e.to_string())?;
    let rows = query
        .query_map([player_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut datas = Vec::new();
    for row in rows {
        let (unique_id, rune_id, count) = row.map_err(|e| e.to_string())?;
        datas.push(Value::Array(
            [
                unique_id.to_string(),
                player_id.to_string(),
                rune_id.to_string(),
                count.to_string(),
            ]
            .into_iter()
            .map(Value::from)
            .collect(),
        ));
    }
    Ok(Value::Map(vec![
        (Value::from("header"), Value::Array(header)),
        (Value::from("datas"), Value::Array(datas)),
    ]))
}

/// Builds EquipmentMaterialListFetch rows for one local player.
pub fn build_material_list(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let fields = contracts
        .get("/api/EquipmentMaterialListFetch")
        .and_then(|value| value.get("fields"))
        .ok_or("missing equipment material contract")?;
    let header = contract_header(fields, "header", EQUIPMENT_MATERIAL_HEADER)?;
    let master_ids = equipment_material_ids(db)?;
    let mut query = db
        .prepare(
            "SELECT material_unique_id,material_id,having_count
             FROM player_equipment_materials WHERE player_id=?1 ORDER BY material_id",
        )
        .map_err(|e| e.to_string())?;
    let rows = query
        .query_map([player_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut datas = Vec::new();
    for row in rows {
        let (unique_id, material_id, count) = row.map_err(|e| e.to_string())?;
        if !master_ids.contains_key(&material_id.to_string()) {
            return Err("equipment material ID missing from master data".into());
        }
        datas.push(Value::Array(
            [
                unique_id.to_string(),
                player_id.to_string(),
                material_id.to_string(),
                count.to_string(),
            ]
            .into_iter()
            .map(Value::from)
            .collect(),
        ));
    }
    Ok(Value::Map(vec![
        (Value::from("header"), Value::Array(header)),
        (Value::from("datas"), Value::Array(datas)),
    ]))
}

/// Updates one owner's lock flag; PersonalEquipmentId packs kind above the low 32-bit equipment ID.
pub fn change_locking(
    db: &mut Connection,
    player_id: i64,
    personal_equipment_id: i64,
    locking: bool,
) -> Result<(), String> {
    if player_id <= 0 || personal_equipment_id <= 0 {
        return Err("invalid equipment owner or ID".into());
    }

    let packed_id = personal_equipment_id as u64;
    let kind = packed_id >> 32;
    let equipment_unique_id = packed_id & u32::MAX as u64;
    if !(1..=2).contains(&kind)
        || equipment_unique_id == 0
        || equipment_unique_id > i32::MAX as u64
        || packed_id != ((kind << 32) | equipment_unique_id)
    {
        return Err("invalid personal equipment ID".into());
    }

    let equipment_unique_id = equipment_unique_id.to_string();
    let kind = kind.to_string();
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let equipment_id: Option<String> = tx
        .query_row(
            "SELECT equipment_id FROM player_equipments
             WHERE player_id=?1 AND equipment_unique_id=?2",
            rusqlite::params![player_id, equipment_unique_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let equipment_id = equipment_id.ok_or("equipment not found or not owned")?;
    if equipment_kinds(&tx)?.get(&equipment_id).map(String::as_str) != Some(kind.as_str()) {
        return Err("personal equipment kind does not match master data".into());
    }

    let locking = if locking { "1" } else { "0" };
    let changed = tx
        .execute(
            "UPDATE player_equipments SET locking=?1
             WHERE player_id=?2 AND equipment_unique_id=?3",
            rusqlite::params![locking, player_id, equipment_unique_id],
        )
        .map_err(|e| e.to_string())?;
    if changed != 1 {
        return Err("equipment not found or not owned".into());
    }
    tx.commit().map_err(|e| e.to_string())
}

/// Sells owned, unlocked and unequipped items atomically and credits game money.
pub fn sell(
    db: &mut Connection,
    player_id: i64,
    personal_equipment_ids: &[i64],
    material_ids: &[i64],
    use_amounts: &[i64],
) -> Result<(), String> {
    use std::collections::HashSet;
    if player_id <= 0
        || material_ids.len() != use_amounts.len()
        || (personal_equipment_ids.is_empty() && material_ids.is_empty())
    {
        return Err("invalid equipment sale request".into());
    }
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let equipments = sale_master(
        &tx,
        "eqm",
        &["equipmentId", "equipmentKind", "equipmentSaleGroupId"],
    )?;
    let materials = sale_master(&tx, "eqmm", &["materialId", "saleGroupId"])?;
    let prices = sale_master(
        &tx,
        "eqsam",
        &[
            "equipmentSaleGroupId",
            "limitBreakCount",
            "obtainedGameMoneyCount",
        ],
    )?;
    let mut seen_equipment = HashSet::new();
    let mut seen_material = HashSet::new();
    let mut total = 0i64;
    for &packed in personal_equipment_ids {
        if packed <= 0 {
            return Err("invalid personal equipment ID".into());
        }
        let kind = (packed as u64) >> 32;
        let id = (packed as u64) & u32::MAX as u64;
        if !(1..=2).contains(&kind) || id == 0 || id > i32::MAX as u64 || !seen_equipment.insert(id)
        {
            return Err("invalid or duplicate personal equipment ID".into());
        }
        let id = id.to_string();
        let row: Option<(String, String, String, String)> = tx.query_row(
            "SELECT equipment_id,limit_break_count,locking,forging_enchant_unique_id FROM player_equipments WHERE player_id=?1 AND equipment_unique_id=?2",
            rusqlite::params![player_id, id],
            |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
        ).optional().map_err(|e| e.to_string())?;
        let (equipment_id, limit_break, locking, enchant) =
            row.ok_or("equipment not found or not owned")?;
        if locking != "0" || enchant != "0" {
            return Err("locked or enchanted equipment cannot be sold".into());
        }
        let equipped: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM player_loadouts WHERE player_id=?1 AND equipment_unique_id=?2)",
            rusqlite::params![player_id,id], |row| row.get(0),
        ).map_err(|e| e.to_string())?;
        if equipped {
            return Err("equipped item cannot be sold".into());
        }
        let matches: Vec<_> = equipments
            .iter()
            .filter(|row| row[0] == equipment_id)
            .collect();
        if matches.len() != 1 || matches[0][1] != kind.to_string() {
            return Err("equipment master mismatch".into());
        }
        let price = sale_price(&prices, &matches[0][2], &limit_break)?;
        total = total
            .checked_add(price)
            .ok_or("equipment sale total overflow")?;
        tx.execute(
            "DELETE FROM player_equipments WHERE player_id=?1 AND equipment_unique_id=?2",
            rusqlite::params![player_id, id],
        )
        .map_err(|e| e.to_string())?;
    }
    for (&material_id, &amount) in material_ids.iter().zip(use_amounts) {
        if material_id <= 0
            || amount <= 0
            || amount > i32::MAX as i64
            || !seen_material.insert(material_id)
        {
            return Err("invalid or duplicate material sale".into());
        }
        let matches: Vec<_> = materials
            .iter()
            .filter(|row| row[0] == material_id.to_string())
            .collect();
        if matches.len() != 1 {
            return Err("equipment material master mismatch".into());
        }
        let price = sale_price(&prices, &matches[0][1], "0")?;
        total = total
            .checked_add(
                price
                    .checked_mul(amount)
                    .ok_or("equipment sale total overflow")?,
            )
            .ok_or("equipment sale total overflow")?;
        let count: Option<i64> = tx.query_row(
            "SELECT having_count FROM player_equipment_materials WHERE player_id=?1 AND material_id=?2",
            rusqlite::params![player_id,material_id], |row| row.get(0),
        ).optional().map_err(|e| e.to_string())?;
        let count = count.ok_or("equipment material not owned")?;
        if count < amount {
            return Err("insufficient equipment material".into());
        }
        if count == amount {
            tx.execute(
                "DELETE FROM player_equipment_materials WHERE player_id=?1 AND material_id=?2",
                rusqlite::params![player_id, material_id],
            )
            .map_err(|e| e.to_string())?;
        } else {
            tx.execute("UPDATE player_equipment_materials SET having_count=having_count-?1 WHERE player_id=?2 AND material_id=?3",
                rusqlite::params![amount,player_id,material_id]).map_err(|e| e.to_string())?;
        }
    }
    if tx.execute(
        "UPDATE players SET game_money=game_money+?1 WHERE id=?2 AND game_money>=0 AND game_money<=?3",
        rusqlite::params![total,player_id,i64::MAX-total],
    ).map_err(|e| e.to_string())? != 1 {
        return Err("equipment sale owner not found or balance overflow".into());
    }
    tx.commit().map_err(|e| e.to_string())
}

fn sale_master(db: &Connection, name: &str, columns: &[&str]) -> Result<Vec<Vec<String>>, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [name],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let decoded = rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let records = decoded.as_array().ok_or("invalid sale master")?;
    let header = records
        .first()
        .and_then(Value::as_array)
        .ok_or("missing sale master header")?;
    let indexes = columns
        .iter()
        .map(|name| {
            header
                .iter()
                .position(|v| v.as_str() == Some(*name))
                .ok_or("missing sale master field")
        })
        .collect::<Result<Vec<_>, _>>()?;
    records
        .iter()
        .skip(1)
        .map(|record| {
            let row = record.as_array().ok_or("invalid sale master row")?;
            indexes
                .iter()
                .map(|&index| {
                    row.get(index)
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .ok_or_else(|| "invalid sale master value".to_string())
                })
                .collect()
        })
        .collect()
}

fn sale_price(prices: &[Vec<String>], group: &str, limit_break: &str) -> Result<i64, String> {
    let matches: Vec<_> = prices
        .iter()
        .filter(|row| row[0] == group && row[1] == limit_break)
        .collect();
    if matches.len() != 1 {
        return Err("equipment sale price missing or ambiguous".into());
    }
    let price: i64 = matches[0][2]
        .parse()
        .map_err(|_| "invalid equipment sale price")?;
    if price < 0 {
        return Err("invalid equipment sale price".into());
    }
    Ok(price)
}

fn equipment_material_ids(db: &Connection) -> Result<HashMap<String, ()>, String> {
    let bytes: Option<Vec<u8>> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name='eqmm'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let bytes = bytes.ok_or("missing equipment material master data")?;
    let records = rmpv::decode::read_value(&mut Cursor::new(bytes))
        .map_err(|e| e.to_string())?
        .as_array()
        .cloned()
        .ok_or("invalid equipment material master data")?;
    let header = records
        .first()
        .and_then(Value::as_array)
        .ok_or("missing equipment material master header")?;
    let material_id = header
        .iter()
        .position(|field| field.as_str() == Some("materialId"))
        .ok_or("missing equipment material ID field")?;
    let mut result = HashMap::new();
    for record in records.iter().skip(1) {
        let record = record
            .as_array()
            .ok_or("invalid equipment material master row")?;
        let id = record
            .get(material_id)
            .and_then(Value::as_str)
            .ok_or("invalid equipment material master ID")?;
        if result.insert(id.to_owned(), ()).is_some() {
            return Err("duplicate equipment material master ID".into());
        }
    }
    Ok(result)
}

fn equipment_kinds(db: &Connection) -> Result<HashMap<String, String>, String> {
    let bytes: Option<Vec<u8>> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name='eqm'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let bytes = bytes.ok_or("missing equipment master data")?;
    let records = rmpv::decode::read_value(&mut Cursor::new(bytes))
        .map_err(|e| e.to_string())?
        .as_array()
        .cloned()
        .ok_or("invalid equipment master data")?;
    let header = records
        .first()
        .and_then(Value::as_array)
        .ok_or("missing equipment master header")?;
    let equipment_id = header
        .iter()
        .position(|field| field.as_str() == Some("equipmentId"))
        .ok_or("missing equipment ID field")?;
    let equipment_kind = header
        .iter()
        .position(|field| field.as_str() == Some("equipmentKind"))
        .ok_or("missing equipment kind field")?;
    let mut result = HashMap::new();
    for record in records.iter().skip(1) {
        let record = record.as_array().ok_or("invalid equipment master row")?;
        let id = record
            .get(equipment_id)
            .and_then(Value::as_str)
            .ok_or("invalid equipment master ID")?;
        let kind = record
            .get(equipment_kind)
            .and_then(Value::as_str)
            .ok_or("invalid equipment master kind")?;
        if result.insert(id.to_owned(), kind.to_owned()).is_some() {
            return Err("duplicate equipment master ID".into());
        }
    }
    Ok(result)
}

fn contract_header(
    fields: &serde_json::Value,
    key: &str,
    expected: &[&str],
) -> Result<Vec<Value>, String> {
    let actual = fields
        .get(key)
        .and_then(|value| value.get("fields"))
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| format!("missing equipment {key}"))?;
    let names = actual
        .iter()
        .map(|field| field.as_str().ok_or("invalid equipment header field"))
        .collect::<Result<Vec<_>, _>>()?;
    if names != expected {
        return Err(format!("unexpected equipment {key}"));
    }
    Ok(names.into_iter().map(Value::from).collect())
}
