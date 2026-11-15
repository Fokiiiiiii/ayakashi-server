use std::io::Cursor;

use rmpv::Value;
use rusqlite::{Connection, OptionalExtension};

pub fn initialize_schema(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS player_loadouts (
            player_id INTEGER NOT NULL REFERENCES players(id),
            unit_unique_id INTEGER NOT NULL REFERENCES units(id),
            equipment_kind INTEGER NOT NULL CHECK(equipment_kind IN (1,2)),
            equipment_unique_id TEXT NOT NULL,
            PRIMARY KEY(player_id, unit_unique_id, equipment_kind),
            UNIQUE(player_id, equipment_unique_id),
            FOREIGN KEY(player_id, equipment_unique_id)
                REFERENCES player_equipments(player_id, equipment_unique_id)
        );",
    )
    .map_err(|e| e.to_string())
}

/// Replaces one unit's weapon (1) or armor (2); an item assigned elsewhere is rejected.
pub fn equip(
    db: &mut Connection,
    player_id: i64,
    unit_unique_id: i64,
    equipment_unique_id: &str,
    equipment_kind: i64,
) -> Result<(), String> {
    if player_id <= 0
        || unit_unique_id <= 0
        || equipment_unique_id.is_empty()
        || !matches!(equipment_kind, 1 | 2)
    {
        return Err("invalid loadout owner, unit, equipment, or kind".into());
    }

    let tx = db.transaction().map_err(|e| e.to_string())?;
    let owns_unit: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM units WHERE id=?1 AND player_id=?2)",
            rusqlite::params![unit_unique_id, player_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !owns_unit {
        return Err("unit not found or not owned".into());
    }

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
    let master_kind = master_equipment_kind(&tx, &equipment_id)?;
    if master_kind != equipment_kind.to_string() {
        return Err("equipment kind does not match loadout slot".into());
    }

    let equipped_elsewhere: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM player_loadouts
             WHERE player_id=?1 AND equipment_unique_id=?2
               AND (unit_unique_id!=?3 OR equipment_kind!=?4))",
            rusqlite::params![
                player_id,
                equipment_unique_id,
                unit_unique_id,
                equipment_kind
            ],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if equipped_elsewhere {
        return Err("equipment is already assigned to another unit".into());
    }

    tx.execute(
        "INSERT INTO player_loadouts(player_id,unit_unique_id,equipment_kind,equipment_unique_id)
         VALUES(?1,?2,?3,?4)
         ON CONFLICT(player_id,unit_unique_id,equipment_kind)
         DO UPDATE SET equipment_unique_id=excluded.equipment_unique_id",
        rusqlite::params![
            player_id,
            unit_unique_id,
            equipment_kind,
            equipment_unique_id
        ],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

fn master_equipment_kind(db: &Connection, equipment_unique_id: &str) -> Result<String, String> {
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
    let mut kind = None;
    for record in records.iter().skip(1) {
        let record = record.as_array().ok_or("invalid equipment master row")?;
        let id = record
            .get(equipment_id)
            .and_then(Value::as_str)
            .ok_or("invalid equipment master ID")?;
        let row_kind = record
            .get(equipment_kind)
            .and_then(Value::as_str)
            .ok_or("invalid equipment master kind")?;
        if id == equipment_unique_id {
            if kind.replace(row_kind.to_owned()).is_some() {
                return Err("duplicate equipment master ID".into());
            }
        }
    }
    kind.ok_or_else(|| "equipment ID missing from master data".into())
}
