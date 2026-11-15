use std::io::Cursor;

use rmpv::Value;
use rusqlite::{Connection, OptionalExtension};

const PARTY_FEATURE: &str = "mypage_party";
const PARTY_SLOT_COUNT: usize = 6;
const PARTY_RECORD_LENGTH: usize = 15;

fn request_field<'a>(
    fields: &'a [(Value, Value)],
    name: &str,
) -> Result<Option<&'a Value>, String> {
    let mut found = fields
        .iter()
        .filter(|(key, _)| key.as_str() == Some(name))
        .map(|(_, value)| value);
    let value = found.next();
    if found.next().is_some() {
        return Err(format!("duplicate {name}"));
    }
    Ok(value)
}

fn int_slots<const N: usize>(value: Option<&Value>, name: &str) -> Result<[i32; N], String> {
    let values = value
        .and_then(Value::as_array)
        .ok_or_else(|| format!("invalid {name}"))?;
    let slots: Vec<i32> = values
        .iter()
        .map(|value| {
            value
                .as_i64()
                .and_then(|value| i32::try_from(value).ok())
                .ok_or_else(|| format!("invalid {name} value"))
        })
        .collect::<Result<_, _>>()?;
    slots
        .try_into()
        .map_err(|_| format!("invalid {name} length"))
}

fn party_request(
    request: &Value,
) -> Result<
    (
        [i32; PARTY_SLOT_COUNT],
        [i32; PARTY_SLOT_COUNT],
        Option<i32>,
    ),
    String,
> {
    let fields = request
        .as_map()
        .ok_or("invalid MyPagePartyOrganize request")?;
    for (key, _) in fields {
        let key = key.as_str().ok_or("invalid MyPagePartyOrganize field")?;
        if !matches!(
            key,
            "unitUniqueIds"
                | "standingPatternNumbers"
                | "extraFlags"
                | "loginSessionToken"
                | "supportDataFormat"
                | "platformType"
                | "ipAddress"
                | "fetchPolicy"
        ) {
            return Err(format!("unsupported MyPagePartyOrganize field: {key}"));
        }
    }
    let units = int_slots(request_field(fields, "unitUniqueIds")?, "unitUniqueIds")?;
    let patterns = int_slots(
        request_field(fields, "standingPatternNumbers")?,
        "standingPatternNumbers",
    )?;
    let extra_flags = match request_field(fields, "extraFlags")? {
        None | Some(Value::Nil) => None,
        Some(value) => Some(
            value
                .as_i64()
                .and_then(|value| i32::try_from(value).ok())
                .ok_or("invalid extraFlags")?,
        ),
    };
    Ok((units, patterns, extra_flags))
}

fn stored_record(bytes: Vec<u8>, player_id: i64) -> Result<Vec<Value>, String> {
    let record = rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let fields = record
        .as_array()
        .ok_or("invalid saved MyPagePartyUserData")?;
    if fields.len() != PARTY_RECORD_LENGTH
        || fields[0].as_i64() != Some(0)
        || fields[1].as_i64() != Some(player_id)
        || fields[2..].iter().any(|value| {
            value
                .as_i64()
                .and_then(|value| i32::try_from(value).ok())
                .is_none()
        })
    {
        return Err("invalid saved MyPagePartyUserData".into());
    }
    Ok(fields.clone())
}

fn current_flags(db: &Connection, player_id: i64) -> Result<i32, String> {
    let saved: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature=?2",
            rusqlite::params![player_id, PARTY_FEATURE],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    match saved {
        Some(bytes) => stored_record(bytes, player_id)?[14]
            .as_i64()
            .and_then(|value| i32::try_from(value).ok())
            .ok_or_else(|| "invalid saved MyPagePartyUserData extraFlags".into()),
        None => Ok(0),
    }
}

fn make_record(
    player_id: i64,
    units: [i32; PARTY_SLOT_COUNT],
    patterns: [i32; PARTY_SLOT_COUNT],
    extra_flags: i32,
) -> Vec<Value> {
    [
        vec![Value::from(0), Value::from(player_id)],
        units.into_iter().map(Value::from).collect(),
        patterns.into_iter().map(Value::from).collect(),
        vec![Value::from(extra_flags)],
    ]
    .concat()
}

/// Saves one MyPagePartyUserData row under the authenticated owner's ID.
pub fn organize(db: &mut Connection, player_id: i64, request: &Value) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let (units, patterns, requested_flags) = party_request(request)?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let extra_flags = match requested_flags {
        Some(value) => value,
        None => current_flags(&tx, player_id)?,
    };
    let record = make_record(player_id, units, patterns, extra_flags);
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &Value::Array(record)).map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(?1,?2,?3)
         ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
        rusqlite::params![player_id, PARTY_FEATURE, bytes],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(Value::Map(Vec::new()))
}

/// Returns the flat MessagePack array written for the single MyPagePartyUserData row.
pub fn fetch(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    if contracts
        .get("/api/MyPagePartyInfoFetch")
        .and_then(|contract| contract.get("fields"))
        .and_then(|fields| fields.get("data"))
        .and_then(|data| data.get("type"))
        .and_then(serde_json::Value::as_str)
        != Some("array")
    {
        return Err("missing MyPagePartyInfoFetch contract".into());
    }
    let saved: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature=?2",
            rusqlite::params![player_id, PARTY_FEATURE],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let data = match saved {
        Some(bytes) => stored_record(bytes, player_id)?,
        None => make_record(player_id, [0; PARTY_SLOT_COUNT], [0; PARTY_SLOT_COUNT], 0),
    };
    Ok(Value::Map(vec![(Value::from("data"), Value::Array(data))]))
}
