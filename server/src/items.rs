use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension};
use std::io::Cursor;

#[derive(Clone, Copy)]
enum Potion {
    Ap,
    Bp,
}

impl Potion {
    fn master(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Ap => ("appm", "apPotionId", "recoveryAp"),
            Self::Bp => ("bppm", "bpPotionId", "recoveryBp"),
        }
    }

    fn table(self) -> &'static str {
        match self {
            Self::Ap => "player_ap_potions",
            Self::Bp => "player_bp_potions",
        }
    }

    fn header(self) -> &'static [&'static str] {
        match self {
            Self::Ap => &[
                "apPotionUniqueId",
                "ownerUniqueId",
                "apPotionId",
                "havingCount",
            ],
            Self::Bp => &[
                "bpPotionUniqueId",
                "ownerUniqueId",
                "bpPotionId",
                "havingCount",
            ],
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct UseResult {
    pub restored: i64,
    pub remaining_count: i64,
}

pub fn initialize_schema(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS player_ap_potions (
             unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
             player_id INTEGER NOT NULL REFERENCES players(id),
             potion_id INTEGER NOT NULL CHECK(potion_id > 0),
             having_count INTEGER NOT NULL CHECK(having_count > 0),
             UNIQUE(player_id, potion_id)
         );
         CREATE TABLE IF NOT EXISTS player_bp_potions (
             unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
             player_id INTEGER NOT NULL REFERENCES players(id),
             potion_id INTEGER NOT NULL CHECK(potion_id > 0),
             having_count INTEGER NOT NULL CHECK(having_count > 0),
             UNIQUE(player_id, potion_id)
         );
         CREATE TABLE IF NOT EXISTS player_bp (
             player_id INTEGER PRIMARY KEY REFERENCES players(id),
             bp INTEGER NOT NULL CHECK(bp >= 0)
         );",
    )
    .map_err(|error| error.to_string())
}

pub fn grant_ap_potion(
    db: &Connection,
    player_id: i64,
    potion_id: i64,
    amount: i64,
) -> Result<(), String> {
    grant(db, player_id, potion_id, amount, Potion::Ap)
}

pub fn grant_bp_potion(
    db: &Connection,
    player_id: i64,
    potion_id: i64,
    amount: i64,
) -> Result<(), String> {
    grant(db, player_id, potion_id, amount, Potion::Bp)
}

fn grant(
    db: &Connection,
    player_id: i64,
    potion_id: i64,
    amount: i64,
    potion: Potion,
) -> Result<(), String> {
    if player_id <= 0 || potion_id <= 0 || amount <= 0 {
        return Err("invalid potion grant".into());
    }
    master_amount(db, potion, potion_id)?;
    ensure_player(db, player_id)?;
    let sql = format!(
        "INSERT INTO {}(player_id,potion_id,having_count) VALUES(?1,?2,?3)
         ON CONFLICT(player_id,potion_id) DO UPDATE
         SET having_count=having_count+excluded.having_count
         WHERE having_count<=9223372036854775807-excluded.having_count",
        potion.table()
    );
    if db
        .execute(&sql, params![player_id, potion_id, amount])
        .map_err(|e| e.to_string())?
        != 1
    {
        return Err("potion count overflow".into());
    }
    Ok(())
}

pub fn build_ap_potion_list(db: &Connection, player_id: i64) -> Result<Value, String> {
    build_list(db, player_id, Potion::Ap)
}

pub fn build_bp_potion_list(db: &Connection, player_id: i64) -> Result<Value, String> {
    build_list(db, player_id, Potion::Bp)
}

fn build_list(db: &Connection, player_id: i64, potion: Potion) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    ensure_player(db, player_id)?;
    let sql = format!(
        "SELECT unique_id,potion_id,having_count FROM {} WHERE player_id=?1 ORDER BY potion_id",
        potion.table()
    );
    let mut statement = db.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = statement
        .query_map([player_id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    for row in rows {
        let (unique_id, potion_id, count) = row.map_err(|e| e.to_string())?;
        master_amount(db, potion, potion_id)?;
        data.push(Value::Array(vec![
            Value::from(unique_id.to_string()),
            Value::from(player_id.to_string()),
            Value::from(potion_id.to_string()),
            Value::from(count.to_string()),
        ]));
    }
    Ok(Value::Map(vec![
        (
            Value::from("header"),
            Value::Array(
                potion
                    .header()
                    .iter()
                    .map(|field| Value::from(*field))
                    .collect(),
            ),
        ),
        (Value::from("datas"), Value::Array(data)),
    ]))
}

pub fn use_ap_potion(
    db: &mut Connection,
    player_id: i64,
    potion_id: i64,
    use_count: i64,
) -> Result<UseResult, String> {
    use_potion(db, player_id, potion_id, use_count, Potion::Ap)
}

pub fn use_bp_potion(
    db: &mut Connection,
    player_id: i64,
    potion_id: i64,
    use_count: i64,
) -> Result<UseResult, String> {
    use_potion(db, player_id, potion_id, use_count, Potion::Bp)
}

fn use_potion(
    db: &mut Connection,
    player_id: i64,
    potion_id: i64,
    use_count: i64,
    potion: Potion,
) -> Result<UseResult, String> {
    if player_id <= 0 || potion_id <= 0 || use_count <= 0 {
        return Err("invalid potion use".into());
    }
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let restored = master_amount(&tx, potion, potion_id)?
        .checked_mul(use_count)
        .ok_or_else(|| "potion recovery overflow".to_string())?;
    if restored == 0 {
        return Err("potion has no supported direct recovery".into());
    }
    ensure_player(&tx, player_id)?;
    let sql = format!(
        "SELECT having_count FROM {} WHERE player_id=?1 AND potion_id=?2",
        potion.table()
    );
    let count: Option<i64> = tx
        .query_row(&sql, params![player_id, potion_id], |row| row.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    let count = count.ok_or("potion not owned")?;
    if count < use_count {
        return Err("insufficient potion count".into());
    }

    match potion {
        Potion::Ap => {
            let changed = tx
                .execute(
                    "UPDATE players SET ap=ap+?1
                     WHERE id=?2 AND ap>=0 AND ap<=?3",
                    params![restored, player_id, i64::MAX - restored],
                )
                .map_err(|e| e.to_string())?;
            if changed != 1 {
                return Err("invalid AP state".into());
            }
        }
        Potion::Bp => {
            tx.execute(
                "INSERT INTO player_bp(player_id,bp) VALUES(?1,10)
                 ON CONFLICT(player_id) DO NOTHING",
                [player_id],
            )
            .map_err(|e| e.to_string())?;
            let changed = tx
                .execute(
                    "UPDATE player_bp SET bp=bp+?1
                     WHERE player_id=?2 AND bp>=0 AND bp<=?3",
                    params![restored, player_id, i64::MAX - restored],
                )
                .map_err(|e| e.to_string())?;
            if changed != 1 {
                return Err("invalid BP state".into());
            }
        }
    }

    let remaining_count = count - use_count;
    if remaining_count == 0 {
        let sql = format!(
            "DELETE FROM {} WHERE player_id=?1 AND potion_id=?2",
            potion.table()
        );
        tx.execute(&sql, params![player_id, potion_id])
            .map_err(|e| e.to_string())?;
    } else {
        let sql = format!(
            "UPDATE {} SET having_count=?1 WHERE player_id=?2 AND potion_id=?3",
            potion.table()
        );
        tx.execute(&sql, params![remaining_count, player_id, potion_id])
            .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(UseResult {
        restored,
        remaining_count,
    })
}

pub fn current_bp(db: &Connection, player_id: i64) -> Result<i64, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    ensure_player(db, player_id)?;
    db.query_row(
        "SELECT bp FROM player_bp WHERE player_id=?1",
        [player_id],
        |row| row.get(0),
    )
    .optional()
    .map(|bp| bp.unwrap_or(10))
    .map_err(|e| e.to_string())
}

fn ensure_player(db: &Connection, player_id: i64) -> Result<(), String> {
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
            [player_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if exists {
        Ok(())
    } else {
        Err("potion owner not found".into())
    }
}

fn master_amount(db: &Connection, potion: Potion, potion_id: i64) -> Result<i64, String> {
    let (table, id_field, amount_field) = potion.master();
    let bytes: Option<Vec<u8>> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [table],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let bytes = bytes.ok_or("missing potion master data")?;
    let mut cursor = Cursor::new(bytes);
    let records = rmpv::decode::read_value(&mut cursor)
        .map_err(|e| e.to_string())?
        .as_array()
        .cloned()
        .ok_or("invalid potion master data")?;
    if cursor.position() != cursor.get_ref().len() as u64 {
        return Err("trailing potion master data".into());
    }
    let header = records
        .first()
        .and_then(Value::as_array)
        .ok_or("missing potion master header")?;
    let column = |name: &str| {
        header
            .iter()
            .position(|field| field.as_str() == Some(name))
            .ok_or_else(|| format!("missing potion master field: {name}"))
    };
    let id_index = column(id_field)?;
    let amount_index = column(amount_field)?;
    let mut found = None;
    for row in records.iter().skip(1) {
        let row = row.as_array().ok_or("invalid potion master row")?;
        let id = integer(row.get(id_index).ok_or("missing potion master ID")?)?;
        if id <= 0 {
            return Err("invalid potion master ID".into());
        }
        if id == potion_id {
            let amount = integer(row.get(amount_index).ok_or("missing potion recovery")?)?;
            if amount < 0 || found.replace(amount).is_some() {
                return Err("invalid or duplicate potion master ID".into());
            }
        }
    }
    found.ok_or_else(|| "unknown potion ID".into())
}

fn integer(value: &Value) -> Result<i64, String> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
        .ok_or_else(|| "invalid potion master integer".into())
}
