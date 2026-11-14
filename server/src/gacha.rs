use std::io::Cursor;

use rmpv::Value;
use rusqlite::{Connection, OptionalExtension};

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
