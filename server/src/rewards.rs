use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use std::io::Cursor;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reward {
    pub kind: i64,
    pub id: i64,
    pub amount: i64,
}

/// Standalone transaction wrapper for callers that do not already have a transaction.
pub fn grant(db: &mut Connection, player_id: i64, rewards: &[Reward]) -> Result<(), String> {
    let tx = db.transaction().map_err(|e| e.to_string())?;
    grant_in_transaction(&tx, player_id, rewards)?;
    tx.commit().map_err(|e| e.to_string())
}

/// Applies the complete reward batch within the caller's transaction.
pub fn grant_in_transaction(
    tx: &Transaction<'_>,
    player_id: i64,
    rewards: &[Reward],
) -> Result<(), String> {
    if player_id <= 0 || rewards.is_empty() {
        return Err("invalid reward grant".into());
    }
    crate::items::initialize_schema(tx)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS player_exchange_items(
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             player_id INTEGER NOT NULL REFERENCES players(id),
             exchange_item_id INTEGER NOT NULL CHECK(exchange_item_id > 0),
             having_count INTEGER NOT NULL CHECK(having_count >= 0),
             obtained_count INTEGER NOT NULL CHECK(obtained_count >= 0),
             UNIQUE(player_id,exchange_item_id)
         );
         CREATE TABLE IF NOT EXISTS player_galleries(
             gallery_unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
             player_id INTEGER NOT NULL REFERENCES players(id),
             gallery_id INTEGER NOT NULL CHECK(gallery_id > 0),
             UNIQUE(player_id,gallery_id)
         );",
    )
    .map_err(|e| e.to_string())?;
    ensure_player(tx, player_id)?;
    for reward in rewards {
        if reward.amount <= 0 {
            return Err("invalid reward amount".into());
        }
        match reward.kind {
            1 => grant_unit(tx, player_id, reward.id, reward.amount)?,
            8 => crate::items::grant_ap_potion(tx, player_id, reward.id, reward.amount)?,
            9 => crate::items::grant_bp_potion(tx, player_id, reward.id, reward.amount)?,
            11 => grant_exchange_item(tx, player_id, reward.id, reward.amount)?,
            16 => grant_limit_break_item(tx, player_id, reward.id, reward.amount)?,
            20 => grant_gallery(tx, player_id, reward.id, reward.amount)?,
            kind => return Err(format!("unsupported reward kind: {kind}")),
        }
    }
    Ok(())
}

/// Grants a local ShopGoods reward without charging its listed price.
pub fn grant_shop_goods(
    db: &mut Connection,
    player_id: i64,
    shop_goods_id: i64,
    buy_count: i64,
) -> Result<(), String> {
    if shop_goods_id <= 0 || buy_count <= 0 {
        return Err("invalid local shop reward".into());
    }
    let goods = master_record(db, "shgm", "shopGoodsId", shop_goods_id)?;
    let amount = number(&goods, "rewardAmount")?
        .checked_mul(buy_count)
        .filter(|amount| *amount > 0)
        .ok_or("invalid shop reward amount")?;
    grant(
        db,
        player_id,
        &[Reward {
            kind: number(&goods, "rewardKind")?,
            id: number(&goods, "rewardId")?,
            amount,
        }],
    )
}

pub(crate) fn unit_limit_break_is_max(
    db: &Connection,
    player_id: i64,
    unit_id: i64,
) -> Result<bool, String> {
    let saved: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature='max_roster_units'",
            [player_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(bytes) = saved {
        let values = decode_rows(bytes)?;
        let rows = values.as_array().ok_or("invalid saved unit roster")?;
        let contracts: serde_json::Value =
            serde_json::from_str(include_str!("../contracts/home.json"))
                .map_err(|e| e.to_string())?;
        let header = contracts
            .pointer("/~1api~1UnitListFetch/fields/header/fields")
            .and_then(serde_json::Value::as_array)
            .ok_or("missing unit roster contract")?;
        let unit_col = header
            .iter()
            .position(|v| v.as_str() == Some("unitId"))
            .ok_or("missing unitId")?;
        let break_col = header
            .iter()
            .position(|v| v.as_str() == Some("limitBreakCount"))
            .ok_or("missing limitBreakCount")?;
        let mut found = None;
        for row in rows {
            let fields = row.as_array().ok_or("invalid saved unit roster row")?;
            if fields.len() != header.len() {
                return Err("invalid saved unit roster row length".into());
            }
            if integer(&fields[unit_col])? == unit_id {
                if found.is_some() {
                    return Err("duplicate saved unit".into());
                }
                found = Some(integer(&fields[break_col])? >= 4);
            }
        }
        if let Some(max) = found {
            return Ok(max);
        }
    }
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM units WHERE player_id=?1 AND unit_id=?2)",
            params![player_id, unit_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if exists {
        return Err("owned unit limit break state unavailable".into());
    }
    Ok(false)
}

pub fn initialize_limit_break_items(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS player_limit_break_items(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            player_id INTEGER NOT NULL REFERENCES players(id),
            limit_break_item_id INTEGER NOT NULL CHECK(limit_break_item_id > 0),
            having_count INTEGER NOT NULL CHECK(having_count > 0),
            UNIQUE(player_id,limit_break_item_id)
        )",
    )
    .map_err(|e| e.to_string())
}

fn grant_limit_break_item(
    tx: &Transaction<'_>,
    player_id: i64,
    item_id: i64,
    amount: i64,
) -> Result<(), String> {
    if item_id <= 0 || amount <= 0 {
        return Err("invalid limit break item reward".into());
    }
    let rows = master_rows(tx, "libim")?;
    if rows
        .iter()
        .filter(|row| number(row, "limitBreakItemId").ok() == Some(item_id))
        .count()
        != 1
    {
        return Err("limit break item not found or duplicated".into());
    }
    initialize_limit_break_items(tx)?;
    let updated = tx
        .execute(
            "INSERT INTO player_limit_break_items(player_id,limit_break_item_id,having_count)
         VALUES(?1,?2,?3)
         ON CONFLICT(player_id,limit_break_item_id) DO UPDATE SET
         having_count=having_count+excluded.having_count
         WHERE having_count<=9223372036854775807-excluded.having_count",
            params![player_id, item_id, amount],
        )
        .map_err(|e| e.to_string())?;
    if updated != 1 {
        return Err("limit break item count overflow".into());
    }
    Ok(())
}

fn grant_unit(
    tx: &Transaction<'_>,
    player_id: i64,
    unit_id: i64,
    amount: i64,
) -> Result<(), String> {
    if unit_id <= 0 {
        return Err("invalid unit reward".into());
    }
    let units = master_rows(tx, "unm")?;
    if !units
        .iter()
        .any(|row| number(row, "unitId").ok() == Some(unit_id))
    {
        return Err("unit ID missing from master data".into());
    }
    let saved: Option<Vec<u8>> = tx
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature='max_roster_units'",
            [player_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(ref bytes) = saved {
        let mut rows = match decode_rows(bytes.clone())? {
            Value::Array(rows) => rows,
            _ => return Err("invalid saved unit roster".into()),
        };
        let contracts: serde_json::Value =
            serde_json::from_str(include_str!("../contracts/home.json"))
                .map_err(|e| e.to_string())?;
        let header = contracts
            .pointer("/~1api~1UnitListFetch/fields/header/fields")
            .and_then(serde_json::Value::as_array)
            .ok_or("missing unit roster contract")?;
        let col = |name: &str| {
            header
                .iter()
                .position(|v| v.as_str() == Some(name))
                .ok_or_else(|| format!("missing unit roster field: {name}"))
        };
        let (unit_col, obtained_col) = (col("unitId")?, col("obtainedCount")?);
        for row in &mut rows {
            let Value::Array(fields) = row else {
                return Err("invalid saved unit roster row".into());
            };
            if fields.len() != header.len() {
                return Err("invalid saved unit roster row length".into());
            }
            if integer(&fields[unit_col])? == unit_id {
                fields[obtained_col] = Value::from(
                    integer(&fields[obtained_col])?
                        .checked_add(amount)
                        .ok_or("unit obtained count overflow")?
                        .to_string(),
                );
                return store_roster(tx, player_id, Value::Array(rows));
            }
        }
    }
    let owned: Option<(i64, i64)> = tx
        .query_row(
            "SELECT id,level FROM units WHERE player_id=?1 AND unit_id=?2 ORDER BY id LIMIT 1",
            params![player_id, unit_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some((unique_id, level)) = owned {
        let contracts: serde_json::Value =
            serde_json::from_str(include_str!("../contracts/home.json"))
                .map_err(|e| e.to_string())?;
        let header = contracts
            .pointer("/~1api~1UnitListFetch/fields/header/fields")
            .and_then(serde_json::Value::as_array)
            .ok_or("missing unit roster contract")?;
        let obtained = amount
            .checked_add(1)
            .ok_or("unit obtained count overflow")?;
        let row = header
            .iter()
            .map(|field| match field.as_str() {
                Some("unitUniqueId") => Ok(Value::from(unique_id.to_string())),
                Some("ownerUniqueId") => Ok(Value::from(player_id.to_string())),
                Some("unitId") => Ok(Value::from(unit_id.to_string())),
                Some("unitLevelId") => Ok(Value::from(level.to_string())),
                Some("obtainedCount") => Ok(Value::from(obtained.to_string())),
                Some("acquiredTime") => Ok(Value::from(0)),
                Some("bondsLevel") => Ok(Value::from("1")),
                Some(
                    "experience" | "limitBreakCount" | "spiritGrade" | "bondsExperience"
                    | "rebornUnitId" | "mindGrade" | "iconUpdated",
                ) => Ok(Value::from("0")),
                _ => Err("unsupported roster contract field".to_owned()),
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut rows = match saved {
            Some(bytes) => match decode_rows(bytes)? {
                Value::Array(rows) => rows,
                _ => return Err("invalid saved unit roster".into()),
            },
            None => Vec::new(),
        };
        rows.push(Value::Array(row));
        return store_roster(tx, player_id, Value::Array(rows));
    }
    if amount != 1 {
        return Err("unsupported new unit reward count".into());
    }
    tx.execute(
        "INSERT INTO units(player_id,unit_id,level) VALUES(?1,?2,1)",
        params![player_id, unit_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn store_roster(tx: &Transaction<'_>, player_id: i64, value: Value) -> Result<(), String> {
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &value).map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(?1,'max_roster_units',?2)
         ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
        params![player_id, bytes],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn grant_exchange_item(
    tx: &Transaction<'_>,
    player_id: i64,
    id: i64,
    amount: i64,
) -> Result<(), String> {
    if id <= 0 {
        return Err("invalid exchange item reward".into());
    }
    let master = master_record(tx, "exim", "exchangeItemId", id)?;
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
            [player_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !exists {
        return Err("exchange item owner not found".into());
    }
    let old: Option<(i64, i64)> = tx.query_row(
        "SELECT having_count,obtained_count FROM player_exchange_items WHERE player_id=?1 AND exchange_item_id=?2",
        params![player_id, id], |r| Ok((r.get(0)?, r.get(1)?))
    ).optional().map_err(|e| e.to_string())?;
    let (having, obtained) = old.unwrap_or((0, 0));
    let next_having = having
        .checked_add(amount)
        .ok_or("exchange item balance overflow")?;
    let next_obtained = obtained
        .checked_add(amount)
        .ok_or("exchange item obtained count overflow")?;
    let limit = number(&master, "havingCountLimit")?;
    let limit = if limit == 0 { 999_999_999 } else { limit };
    if limit >= 0 && next_having > limit {
        return Err("exchange item holding limit reached".into());
    }
    tx.execute(
        "INSERT INTO player_exchange_items(player_id,exchange_item_id,having_count,obtained_count)
         VALUES(?1,?2,?3,?4) ON CONFLICT(player_id,exchange_item_id) DO UPDATE
         SET having_count=excluded.having_count,obtained_count=excluded.obtained_count",
        params![player_id, id, next_having, next_obtained],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn grant_gallery(tx: &Transaction<'_>, player_id: i64, id: i64, amount: i64) -> Result<(), String> {
    if id <= 0 || amount != 1 {
        return Err("invalid gallery reward".into());
    }
    if !master_rows(tx, "galm")?
        .iter()
        .any(|row| number(row, "galleryId").ok() == Some(id))
    {
        return Err("gallery ID missing from master data".into());
    }
    tx.execute(
        "INSERT INTO player_galleries(player_id,gallery_id) VALUES(?1,?2)
         ON CONFLICT(player_id,gallery_id) DO NOTHING",
        params![player_id, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn ensure_player(db: &Connection, player_id: i64) -> Result<(), String> {
    let found: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
            [player_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if found {
        Ok(())
    } else {
        Err("reward owner not found".into())
    }
}

fn master_record(db: &Connection, table: &str, id_field: &str, id: i64) -> Result<Value, String> {
    master_rows(db, table)?
        .into_iter()
        .find(|row| number(row, id_field).ok() == Some(id))
        .ok_or_else(|| format!("{id_field} missing from master data"))
}

fn master_rows(db: &Connection, table: &str) -> Result<Vec<Value>, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [table],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let rows = decode_rows(bytes)?
        .as_array()
        .cloned()
        .ok_or("invalid master rows")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing master header")?;
    let mut names = Vec::with_capacity(header.len());
    for field in header {
        let name = field.as_str().ok_or("invalid master field")?;
        if names.contains(&name) {
            return Err("duplicate master field".into());
        }
        names.push(name);
    }
    let mut output = Vec::new();
    for row in rows.iter().skip(1) {
        let values = row.as_array().ok_or("invalid master row")?;
        if values.len() != names.len() {
            return Err("invalid master row length".into());
        }
        output.push(Value::Map(
            names
                .iter()
                .zip(values)
                .map(|(k, v)| (Value::from(*k), v.clone()))
                .collect(),
        ));
    }
    Ok(output)
}

fn decode_rows(bytes: Vec<u8>) -> Result<Value, String> {
    let mut cursor = Cursor::new(bytes);
    let value = rmpv::decode::read_value(&mut cursor).map_err(|e| e.to_string())?;
    if cursor.position() != cursor.get_ref().len() as u64 {
        return Err("trailing master data".into());
    }
    Ok(value)
}

fn number(row: &Value, key: &str) -> Result<i64, String> {
    row.as_map()
        .and_then(|map| {
            map.iter()
                .find(|(k, _)| k.as_str() == Some(key))
                .map(|(_, v)| v)
        })
        .ok_or_else(|| format!("missing master field: {key}"))
        .and_then(integer)
}

fn integer(value: &Value) -> Result<i64, String> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
        .ok_or("invalid master integer".into())
}
