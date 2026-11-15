use std::io::Cursor;

use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension, Transaction};

const UNIT_MASTER_DATA_TYPE: i64 = 1;
const UNIT_MASTER_CACHE: &str = "unm";
const USER_ICON_KIND_FEATURE: &str = "user_icon_kind";
const USER_ICON_ID_FEATURE: &str = "user_icon_id";
const BIRTHDAY_FEATURE: &str = "birthday";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct PlayerExtra {
    pub birthday: i32,
    pub user_icon_kind: i32,
    pub user_icon_id: i32,
}

pub fn dispatch(
    db: &mut Connection,
    path: &str,
    request: &Value,
    player_id: i64,
) -> Result<Option<Value>, String> {
    match path {
        "/api/UserIconChange" => {
            let kind = request["userIconKind"]
                .as_i64()
                .and_then(|value| i32::try_from(value).ok())
                .ok_or("invalid userIconKind")?;
            let id = request["userIconId"]
                .as_i64()
                .and_then(|value| i32::try_from(value).ok())
                .ok_or("invalid userIconId")?;
            change_user_icon(db, player_id, kind, id)?;
            Ok(Some(Value::Map(Vec::new())))
        }
        "/api/BirthdayRegister" => {
            let birthday = request["birthday"]
                .as_i64()
                .and_then(|value| i32::try_from(value).ok())
                .ok_or("invalid birthday")?;
            register_birthday(db, player_id, birthday)?;
            Ok(Some(Value::Map(Vec::new())))
        }
        _ => Ok(None),
    }
}

pub fn fetch(db: &Connection, player_id: i64) -> Result<PlayerExtra, String> {
    ensure_player_exists(db, player_id)?;

    let kind = read_feature_i32(db, player_id, USER_ICON_KIND_FEATURE)?;
    let id = read_feature_i32(db, player_id, USER_ICON_ID_FEATURE)?;
    let (user_icon_kind, user_icon_id) = match (kind, id) {
        (None, None) => (0, 0),
        (Some(kind), Some(id)) if (0..=7).contains(&kind) && id >= 0 => {
            if (kind == 0) != (id == 0) {
                return Err("invalid saved user icon".into());
            }
            (kind, id)
        }
        _ => return Err("invalid saved user icon".into()),
    };

    let birthday = read_feature_i32(db, player_id, BIRTHDAY_FEATURE)?.unwrap_or(0);
    if birthday != 0 {
        validate_birthday(birthday)?;
    }

    Ok(PlayerExtra {
        birthday,
        user_icon_kind,
        user_icon_id,
    })
}

pub fn change_user_icon(
    db: &mut Connection,
    player_id: i64,
    user_icon_kind: i32,
    user_icon_id: i32,
) -> Result<(), String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }

    let tx = db.transaction().map_err(|error| error.to_string())?;
    ensure_player_exists(&tx, player_id)?;

    match user_icon_kind {
        0 if user_icon_id == 0 => {}
        0 => return Err("None user icon must use ID 0".into()),
        2 if user_icon_id > 0 => {
            if !unit_master_contains(&tx, user_icon_id)? {
                return Err("unknown user icon unit".into());
            }
            let owned: Option<()> = tx
                .query_row(
                    "SELECT 1 FROM units WHERE player_id=?1 AND unit_id=?2 LIMIT 1",
                    params![player_id, user_icon_id],
                    |_| Ok(()),
                )
                .optional()
                .map_err(|error| error.to_string())?;
            if owned.is_none() {
                return Err("user icon unit is not owned".into());
            }
        }
        1 | 3 => return Err("unsupported user icon kind".into()),
        4..=7 => {
            // shortcut: variant eligibility needs unit limit-break/icon-update state; support after that state is stored.
            return Err("unsupported user icon variant".into());
        }
        2 => return Err("invalid user icon ID".into()),
        _ => return Err("invalid user icon kind".into()),
    }

    write_feature_i32(&tx, player_id, USER_ICON_KIND_FEATURE, user_icon_kind)?;
    write_feature_i32(&tx, player_id, USER_ICON_ID_FEATURE, user_icon_id)?;
    tx.commit().map_err(|error| error.to_string())
}

pub fn register_birthday(db: &mut Connection, player_id: i64, birthday: i32) -> Result<(), String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    validate_birthday(birthday)?;

    let tx = db.transaction().map_err(|error| error.to_string())?;
    ensure_player_exists(&tx, player_id)?;
    // shortcut: RE identifies registration but not whether later registrations may replace it; retain valid updates.
    write_feature_i32(&tx, player_id, BIRTHDAY_FEATURE, birthday)?;
    tx.commit().map_err(|error| error.to_string())
}

fn validate_birthday(raw: i32) -> Result<(), String> {
    if !(1..=999_999_999).contains(&raw) {
        return Err("invalid birthday".into());
    }
    let year = raw / 10_000;
    let month = (raw / 100) % 100;
    let day = raw % 100;
    if !(1..=99_999).contains(&year) || !(1..=12).contains(&month) || day > 31 {
        return Err("invalid birthday".into());
    }
    if day == 0 {
        return Ok(());
    }

    let leap_year = year % 400 == 0 || (year % 4 == 0 && year % 100 != 0);
    let days_in_month = match month {
        2 if leap_year => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if day > days_in_month {
        return Err("invalid birthday".into());
    }
    Ok(())
}

fn unit_master_contains(db: &Connection, unit_id: i32) -> Result<bool, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT c.records_messagepack
             FROM master_cache c
             JOIN master_versions v
               ON v.master_data_type=?1 AND v.version_code=c.version_code
             WHERE c.name=?2",
            params![UNIT_MASTER_DATA_TYPE, UNIT_MASTER_CACHE],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .ok_or("Unit master is unavailable")?;

    let mut cursor = Cursor::new(bytes.as_slice());
    let master = rmpv::decode::read_value(&mut cursor).map_err(|error| error.to_string())?;
    if cursor.position() != bytes.len() as u64 {
        return Err("invalid Unit master data".into());
    }
    let records = master.as_array().ok_or("invalid Unit master data")?;
    let header = records
        .first()
        .and_then(Value::as_array)
        .ok_or("missing Unit master header")?;
    let unit_id_index = header
        .iter()
        .position(|field| field.as_str() == Some("unitId"))
        .ok_or("missing unitId in Unit master")?;

    for record in records.iter().skip(1) {
        let fields = record.as_array().ok_or("invalid Unit master row")?;
        if fields.len() != header.len() {
            return Err("invalid Unit master row".into());
        }
        let id = fields[unit_id_index]
            .as_str()
            .ok_or("invalid unitId in Unit master")?
            .parse::<i32>()
            .map_err(|error| error.to_string())?;
        if id == unit_id {
            return Ok(true);
        }
    }
    Ok(false)
}

fn ensure_player_exists(db: &Connection, player_id: i64) -> Result<(), String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let exists: Option<()> = db
        .query_row("SELECT 1 FROM players WHERE id=?1", [player_id], |_| Ok(()))
        .optional()
        .map_err(|error| error.to_string())?;
    if exists.is_none() {
        return Err("unknown player".into());
    }
    Ok(())
}

fn read_feature_i32(db: &Connection, player_id: i64, feature: &str) -> Result<Option<i32>, String> {
    let saved: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature=?2",
            params![player_id, feature],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    saved
        .map(|bytes| {
            let text = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
            text.parse::<i32>().map_err(|error| error.to_string())
        })
        .transpose()
}

fn write_feature_i32(
    tx: &Transaction<'_>,
    player_id: i64,
    feature: &str,
    value: i32,
) -> Result<(), String> {
    tx.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES (?1,?2,?3)
         ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
        params![player_id, feature, value.to_string().into_bytes()],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}
