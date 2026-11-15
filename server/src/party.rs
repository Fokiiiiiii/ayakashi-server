use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use std::io::Cursor;

const PARTY_FEATURE_PREFIX: &str = "party:";
const PARTY_HEADER: [&str; 26] = [
    "partyUniqueId",
    "ownerUniqueId",
    "partyCategory",
    "name",
    "unitUniqueId1",
    "weaponEquipmentUniqueId1",
    "armorEquipmentUniqueId1",
    "unitUniqueId2",
    "weaponEquipmentUniqueId2",
    "armorEquipmentUniqueId2",
    "unitUniqueId3",
    "weaponEquipmentUniqueId3",
    "armorEquipmentUniqueId3",
    "unitUniqueId4",
    "weaponEquipmentUniqueId4",
    "armorEquipmentUniqueId4",
    "unitUniqueId5",
    "weaponEquipmentUniqueId5",
    "armorEquipmentUniqueId5",
    "unitUniqueId6",
    "weaponEquipmentUniqueId6",
    "armorEquipmentUniqueId6",
    "fairyUniqueId1",
    "fairyUniqueId2",
    "fairyUniqueId3",
    "beastUniqueId1",
];

fn optional_field<'a>(
    fields: &'a [(Value, Value)],
    name: &str,
) -> Result<Option<&'a Value>, String> {
    let mut values = fields
        .iter()
        .filter(|(key, _)| key.as_str() == Some(name))
        .map(|(_, value)| value);
    let value = values.next();
    if values.next().is_some() {
        return Err(format!("duplicate party field: {name}"));
    }
    Ok(value)
}

fn field<'a>(fields: &'a [(Value, Value)], name: &str) -> Result<&'a Value, String> {
    optional_field(fields, name)?.ok_or_else(|| format!("missing party field: {name}"))
}

fn integer(value: &Value, name: &str) -> Result<i64, String> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
        .filter(|value: &i64| *value >= 0)
        .ok_or_else(|| format!("invalid party field: {name}"))
}

fn int_array(
    fields: &[(Value, Value)],
    name: &str,
    expected_len: usize,
) -> Result<Vec<Value>, String> {
    let values = field(fields, name)?
        .as_array()
        .ok_or_else(|| format!("invalid party field: {name}"))?;
    if values.len() != expected_len {
        return Err(format!("invalid party field length: {name}"));
    }
    values
        .iter()
        .map(|value| integer(value, name).map(|value| Value::from(value.to_string())))
        .collect()
}

fn party_feature(id: i64) -> String {
    format!("{PARTY_FEATURE_PREFIX}{id}")
}

fn validate_owned_references(
    tx: &Transaction<'_>,
    player_id: i64,
    record: &[Value],
) -> Result<(), String> {
    for slot in 0..6 {
        let unit = integer(&record[4 + slot * 3], PARTY_HEADER[4 + slot * 3])?;
        let weapon = integer(&record[5 + slot * 3], PARTY_HEADER[5 + slot * 3])?;
        let armor = integer(&record[6 + slot * 3], PARTY_HEADER[6 + slot * 3])?;
        if unit == 0 && (weapon != 0 || armor != 0) {
            return Err("party equipment requires a unit".into());
        }
        if unit != 0
            && !tx
                .query_row(
                    "SELECT 1 FROM units WHERE id=?1 AND player_id=?2",
                    params![unit, player_id],
                    |_| Ok(()),
                )
                .optional()
                .map_err(|error| error.to_string())?
                .is_some()
        {
            return Err("party references an unowned unit".into());
        }
        for (equipment, field_name) in [
            (weapon, PARTY_HEADER[5 + slot * 3]),
            (armor, PARTY_HEADER[6 + slot * 3]),
        ] {
            if equipment != 0
                && !tx
                    .query_row(
                        "SELECT 1 FROM player_equipments WHERE equipment_unique_id=?1 AND player_id=?2",
                        params![equipment.to_string(), player_id],
                        |_| Ok(()),
                    )
                    .optional()
                    .map_err(|error| error.to_string())?
                    .is_some()
            {
                return Err(format!("party references unowned equipment: {field_name}"));
            }
        }
    }
    Ok(())
}

fn request_record(request: &Value) -> Result<(i64, Vec<Value>), String> {
    let fields = request.as_map().ok_or("invalid PartyOrganize request")?;
    for (key, _) in fields {
        let key = key.as_str().ok_or("invalid PartyOrganize field")?;
        if !matches!(
            key,
            "partyUniqueId"
                | "unitUniqueIds"
                | "weaponEquipmentUniqueIds"
                | "armorEquipmentUniqueIds"
                | "fairyUniqueIds"
                | "beastUniqueIds"
                | "platformType"
                | "ipAddress"
                | "loginSessionToken"
                | "fetchPolicy"
                | "supportDataFormat"
        ) {
            return Err(format!("unsupported PartyOrganize field: {key}"));
        }
    }
    let party_id = integer(field(fields, "partyUniqueId")?, "partyUniqueId")?;
    if party_id == 0 {
        return Err("invalid partyUniqueId".into());
    }
    let units = int_array(fields, "unitUniqueIds", 6)?;
    let weapons = int_array(fields, "weaponEquipmentUniqueIds", 6)?;
    let armors = int_array(fields, "armorEquipmentUniqueIds", 6)?;
    let fairies = int_array(fields, "fairyUniqueIds", 3)?;
    let beasts = match optional_field(fields, "beastUniqueIds")? {
        None => vec![Value::from("0")],
        Some(value) => {
            let values = value
                .as_array()
                .ok_or("invalid party field: beastUniqueIds")?;
            if values.len() > 1 {
                return Err("invalid party field length: beastUniqueIds".into());
            }
            vec![Value::from(
                values
                    .first()
                    .map(|value| integer(value, "beastUniqueIds"))
                    .transpose()?
                    .unwrap_or(0)
                    .to_string(),
            )]
        }
    };
    let mut slots = Vec::with_capacity(22);
    for slot in 0..6 {
        slots.extend([
            units[slot].clone(),
            weapons[slot].clone(),
            armors[slot].clone(),
        ]);
    }
    slots.extend(fairies);
    slots.extend(beasts);
    Ok((party_id, slots))
}

/// Updates an existing party only when it belongs to the authenticated owner.
pub fn organize(db: &mut Connection, player_id: i64, request: &Value) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let (party_id, slots) = request_record(request)?;
    let tx = db.transaction().map_err(|error| error.to_string())?;
    if !tx
        .query_row("SELECT 1 FROM players WHERE id=?1", [player_id], |_| Ok(()))
        .optional()
        .map_err(|error| error.to_string())?
        .is_some()
    {
        return Err("invalid player ID".into());
    }
    let (name, category): (String, i64) = tx
        .query_row(
            "SELECT name,category FROM parties WHERE id=?1 AND player_id=?2",
            params![party_id, player_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .ok_or("party does not belong to authenticated player")?;
    let mut record = vec![
        Value::from(party_id.to_string()),
        Value::from(player_id.to_string()),
        Value::from(category.to_string()),
        Value::from(name),
    ];
    record.extend(slots);
    validate_owned_references(&tx, player_id, &record)?;

    let first_unit = integer(&record[4], PARTY_HEADER[4])?;
    let changed = tx
        .execute(
            "UPDATE parties SET unit_id=?1 WHERE id=?2 AND player_id=?3",
            params![(first_unit != 0).then_some(first_unit), party_id, player_id],
        )
        .map_err(|error| error.to_string())?;
    if changed != 1 {
        return Err("party does not belong to authenticated player".into());
    }
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &Value::Array(record))
        .map_err(|error| error.to_string())?;
    tx.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(?1,?2,?3)
         ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
        params![player_id, party_feature(party_id), bytes],
    )
    .map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(Value::Map(Vec::new()))
}

fn legacy_record(
    id: i64,
    player_id: i64,
    name: String,
    category: i64,
    unit_id: Option<i64>,
) -> Vec<Value> {
    let mut record = vec![
        Value::from(id.to_string()),
        Value::from(player_id.to_string()),
        Value::from(category.to_string()),
        Value::from(name),
    ];
    for slot in 0..6 {
        record.push(Value::from(
            if slot == 0 { unit_id.unwrap_or(0) } else { 0 }.to_string(),
        ));
        record.push(Value::from("0"));
        record.push(Value::from("0"));
    }
    record.extend((0..4).map(|_| Value::from("0")));
    record
}

fn saved_record(
    bytes: Vec<u8>,
    id: i64,
    player_id: i64,
    name: String,
    category: i64,
    unit_id: Option<i64>,
) -> Result<Vec<Value>, String> {
    let mut cursor = Cursor::new(bytes);
    let record = match rmpv::decode::read_value(&mut cursor).map_err(|error| error.to_string())? {
        Value::Array(record) if cursor.position() as usize == cursor.get_ref().len() => record,
        _ => return Err("invalid saved party record".into()),
    };
    if record.len() != PARTY_HEADER.len()
        || integer(&record[0], "partyUniqueId")? != id
        || integer(&record[1], "ownerUniqueId")? != player_id
    {
        return Err("saved party record does not match its owner".into());
    }
    let mut record = record;
    record[0] = Value::from(id.to_string());
    record[1] = Value::from(player_id.to_string());
    record[2] = Value::from(category.to_string());
    record[3] = Value::from(name);
    record[4] = Value::from(unit_id.unwrap_or(0).to_string());
    for (index, value) in record.iter().enumerate().skip(4) {
        integer(value, PARTY_HEADER[index])?;
    }
    Ok(record)
}

/// Returns PartyListFetch rows for one owner, including full saved formations and legacy rows.
pub fn fetch(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let header = contracts
        .get("/api/PartyListFetch")
        .and_then(|contract| contract.get("fields"))
        .and_then(|fields| fields.get("header"))
        .and_then(|header| header.get("fields"))
        .and_then(serde_json::Value::as_array)
        .ok_or("missing PartyListFetch contract")?;
    if header.len() != PARTY_HEADER.len()
        || header
            .iter()
            .zip(PARTY_HEADER)
            .any(|(field, expected)| field.as_str() != Some(expected))
    {
        return Err("invalid PartyListFetch contract header".into());
    }

    let mut statement = db
        .prepare(
            "SELECT p.id,p.name,p.category,p.unit_id,f.value
             FROM parties p
             LEFT JOIN player_features f
               ON f.player_id=p.player_id AND f.feature='party:' || CAST(p.id AS TEXT)
             WHERE p.player_id=?1 ORDER BY p.id",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([player_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, Option<Vec<u8>>>(4)?,
            ))
        })
        .map_err(|error| error.to_string())?;
    let mut data = Vec::new();
    for row in rows {
        let (id, name, category, unit_id, saved) = row.map_err(|error| error.to_string())?;
        let record = match saved {
            Some(bytes) => saved_record(bytes, id, player_id, name, category, unit_id)?,
            None => legacy_record(id, player_id, name, category, unit_id),
        };
        data.push(Value::Array(record));
    }
    Ok(Value::Map(vec![
        (
            Value::from("header"),
            Value::Array(
                PARTY_HEADER
                    .iter()
                    .map(|field| Value::from(*field))
                    .collect(),
            ),
        ),
        (Value::from("datas"), Value::Array(data)),
    ]))
}
