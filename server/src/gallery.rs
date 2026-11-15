use std::collections::HashSet;
use std::io::Cursor;

use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension};

pub fn initialize_schema(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS player_galleries (
            gallery_unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
            player_id INTEGER NOT NULL REFERENCES players(id),
            gallery_id INTEGER NOT NULL CHECK(gallery_id > 0),
            UNIQUE(player_id, gallery_id)
        );",
    )
    .map_err(|error| error.to_string())
}

pub fn provision(db: &mut Connection, player_id: i64) -> Result<usize, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }

    let gallery_ids = gallery_ids(db)?;
    let tx = db.transaction().map_err(|error| error.to_string())?;
    let mut inserted = 0;
    {
        let mut statement = tx
            .prepare_cached(
                "INSERT INTO player_galleries(player_id,gallery_id) VALUES(?1,?2)
                 ON CONFLICT(player_id,gallery_id) DO NOTHING",
            )
            .map_err(|error| error.to_string())?;
        for gallery_id in gallery_ids {
            inserted += statement
                .execute(params![player_id, gallery_id])
                .map_err(|error| error.to_string())?;
        }
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(inserted)
}

pub fn build(db: &Connection, player_id: i64) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }

    let mut statement = db
        .prepare(
            "SELECT gallery_unique_id,gallery_id
             FROM player_galleries WHERE player_id=?1 ORDER BY gallery_unique_id",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([player_id], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(|error| error.to_string())?;
    let mut data = Vec::new();
    for row in rows {
        let (unique_id, gallery_id) = row.map_err(|error| error.to_string())?;
        data.push(Value::Array(vec![
            Value::from(unique_id.to_string()),
            Value::from(player_id.to_string()),
            Value::from(gallery_id.to_string()),
        ]));
    }
    Ok(Value::Array(data))
}

fn gallery_ids(db: &Connection) -> Result<Vec<i64>, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name='galm'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .ok_or("gallery master not found")?;
    let rows = rmpv::decode::read_value(&mut Cursor::new(bytes))
        .map_err(|error| error.to_string())?
        .as_array()
        .cloned()
        .ok_or("invalid gallery master rows")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing gallery master header")?;
    let names = header
        .iter()
        .map(|field| field.as_str().ok_or("invalid gallery master field"))
        .collect::<Result<Vec<_>, _>>()?;
    if names
        .iter()
        .enumerate()
        .any(|(index, name)| names[..index].contains(name))
    {
        return Err("duplicate gallery master field".into());
    }
    let gallery_id_index = names
        .iter()
        .position(|name| *name == "galleryId")
        .ok_or("galleryId missing from gallery master")?;

    let mut seen = HashSet::new();
    let mut gallery_ids = Vec::with_capacity(rows.len().saturating_sub(1));
    for row in rows.iter().skip(1) {
        let values = row.as_array().ok_or("invalid gallery master row")?;
        if values.len() != names.len() {
            return Err("invalid gallery master row length".into());
        }
        let value = &values[gallery_id_index];
        let gallery_id = value
            .as_i64()
            .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
            .filter(|id| *id > 0)
            .ok_or("invalid gallery master ID")?;
        if !seen.insert(gallery_id) {
            return Err("duplicate gallery master ID".into());
        }
        gallery_ids.push(gallery_id);
    }
    if gallery_ids.is_empty() {
        return Err("gallery master is empty".into());
    }
    Ok(gallery_ids)
}
