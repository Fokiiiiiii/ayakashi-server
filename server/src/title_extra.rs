use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension};

const SETTINGS_TITLE_DESIGN_ID: &str = "settings_title_design_id";

fn request_design_id(request: &Value) -> Result<i64, String> {
    let fields = request.as_map().ok_or("invalid title settings request")?;
    let mut values = fields
        .iter()
        .filter(|(key, _)| key.as_str() == Some("designId"));
    let (_, value) = values.next().ok_or("missing designId")?;
    if values.next().is_some() {
        return Err("duplicate designId".into());
    }
    value
        .as_i64()
        .filter(|id| (0..=i32::MAX as i64).contains(id))
        .ok_or_else(|| "invalid designId".into())
}

pub fn reward_info_fetch(db: &Connection, player_id: i64) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='player_title_rewards')",
        [], |row| row.get(0),
    ).map_err(|e| e.to_string())?;
    let mut records = Vec::new();
    if exists {
        let mut statement = db
            .prepare(
                "SELECT title_reward_unique_id,title_reward_id FROM player_title_rewards
             WHERE player_id=?1 ORDER BY title_reward_unique_id",
            )
            .map_err(|e| e.to_string())?;
        for row in statement
            .query_map([player_id], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(|e| e.to_string())?
        {
            let (unique_id, reward_id) = row.map_err(|e| e.to_string())?;
            records.push(Value::Array(vec![
                Value::from(unique_id),
                Value::from(player_id),
                Value::from(reward_id),
            ]));
        }
    }
    Ok(Value::Map(vec![
        (Value::from("datas"), Value::Array(records)),
        (
            Value::from("header"),
            Value::Array(
                ["titleRewardUniqueId", "ownerUniqueId", "titleRewardId"]
                    .into_iter()
                    .map(Value::from)
                    .collect(),
            ),
        ),
    ]))
}

pub fn settings_fetch(db: &Connection, player_id: i64) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let selected: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature=?2",
            params![player_id, SETTINGS_TITLE_DESIGN_ID],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let design_id = selected
        .map(|bytes| {
            std::str::from_utf8(&bytes)
                .map_err(|_| "invalid saved title design ID")?
                .parse::<i64>()
                .ok()
                .filter(|id| (0..=i32::MAX as i64).contains(id))
                .ok_or("invalid saved title design ID")
        })
        .transpose()?
        .unwrap_or(0);
    Ok(Value::Map(vec![(
        Value::from("data"),
        Value::Array(vec![Value::Array(vec![
            Value::from(player_id),
            Value::from(player_id),
            Value::from(design_id),
        ])]),
    )]))
}

pub fn settings_change(
    db: &mut Connection,
    player_id: i64,
    request: &Value,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let design_id = request_design_id(request)?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(?1,?2,?3)
         ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
        params![
            player_id,
            SETTINGS_TITLE_DESIGN_ID,
            design_id.to_string().into_bytes()
        ],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(Value::Map(Vec::new()))
}
