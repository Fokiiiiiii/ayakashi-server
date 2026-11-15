use std::io::Cursor;

use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension};

const POTENTIAL_FEATURE: &str = "max_roster_potential";

/// Returns persisted PotentialOpen rows using the response shape in home.json.
pub fn potential_open_list(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }

    let header = contracts
        .get("/api/PotentialOpenListFetch")
        .and_then(|value| value.get("fields"))
        .and_then(|value| value.get("header"))
        .and_then(|value| value.get("fields"))
        .and_then(|header| header.as_array())
        .ok_or("missing PotentialOpenListFetch contract header")?;
    let header: Vec<Value> = header
        .iter()
        .map(|field| {
            field
                .as_str()
                .map(Value::from)
                .ok_or_else(|| "invalid PotentialOpenListFetch contract field".to_owned())
        })
        .collect::<Result<_, _>>()?;

    let bytes: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature=?2",
            params![player_id, POTENTIAL_FEATURE],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let rows = match bytes {
        Some(bytes) => match rmpv::decode::read_value(&mut Cursor::new(bytes))
            .map_err(|error| error.to_string())?
        {
            Value::Array(rows) => rows,
            _ => return Err("invalid saved PotentialOpen state".into()),
        },
        None => Vec::new(),
    };
    if rows.iter().any(|row| {
        row.as_array()
            .is_none_or(|fields| fields.len() != header.len())
    }) {
        return Err("saved PotentialOpen row does not match contract".into());
    }

    Ok(Value::Map(vec![
        (Value::from("header"), Value::Array(header)),
        (Value::from("datas"), Value::Array(rows)),
    ]))
}
