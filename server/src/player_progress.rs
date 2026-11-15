use rusqlite::{Connection, OptionalExtension, Transaction};

#[derive(Debug, PartialEq, Eq)]
pub struct UserProgress {
    pub experience: i64,
    pub level_id: i64,
    pub max_level_id: i64,
    pub leveled_up: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct CurrentUserLevel {
    pub level_id: i64,
    pub max_ap: i64,
}

/// Adds user experience and derives the level from UserLevel master thresholds.
/// The caller owns the transaction so this update commits or rolls back with its reward.
pub fn add_experience(
    tx: &Transaction<'_>,
    player_id: i64,
    gained_experience: i64,
    user_levels: &[(i64, i64)],
) -> Result<UserProgress, String> {
    if gained_experience < 0 {
        return Err("negative user experience gain".into());
    }
    let current_experience = stored_user_experience(tx, player_id)?;
    validate_user_levels(user_levels)?;

    let experience = current_experience
        .checked_add(gained_experience)
        .ok_or_else(|| "user experience overflow".to_string())?;
    let level_id = level_for_experience(experience, user_levels);
    let previous_level_id = level_for_experience(current_experience, user_levels);
    tx.execute(
        "INSERT INTO player_features(player_id,feature,value)
         VALUES(?1,'user_experience',?2)
         ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
        rusqlite::params![player_id, experience.to_string().into_bytes()],
    )
    .map_err(|error| error.to_string())?;

    Ok(UserProgress {
        experience,
        level_id,
        max_level_id: user_levels.last().unwrap().0,
        leveled_up: level_id > previous_level_id,
    })
}

/// Reads stored user experience and the read-only UserLevel master to resolve the current level.
pub fn current_user_level(db: &Connection, player_id: i64) -> Result<CurrentUserLevel, String> {
    let experience = stored_user_experience(db, player_id)?;
    let master = read_user_level_master(db)?;
    master
        .iter()
        .take_while(|(_, required_experience, _)| *required_experience <= experience)
        .last()
        .map(|(level_id, _, max_ap)| CurrentUserLevel {
            level_id: *level_id,
            max_ap: *max_ap,
        })
        .ok_or_else(|| "UserLevel master has no level for stored experience".into())
}

fn validate_user_levels(user_levels: &[(i64, i64)]) -> Result<(), String> {
    if user_levels.first() != Some(&(1, 0)) {
        return Err("UserLevel master must start at level 1 with zero experience".into());
    }
    if user_levels
        .windows(2)
        .any(|pair| pair[0].0.checked_add(1) != Some(pair[1].0) || pair[1].1 <= pair[0].1)
    {
        return Err("UserLevel master ids and experience thresholds must increase".into());
    }
    Ok(())
}

fn level_for_experience(experience: i64, user_levels: &[(i64, i64)]) -> i64 {
    user_levels
        .iter()
        .take_while(|(_, threshold)| *threshold <= experience)
        .last()
        .map_or(1, |(level_id, _)| *level_id)
}

fn stored_user_experience(db: &Connection, player_id: i64) -> Result<i64, String> {
    if player_id <= 0 {
        return Err("invalid player id".into());
    }
    let bytes: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature='user_experience'",
            [player_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let experience = match bytes {
        None => 0,
        Some(bytes) => std::str::from_utf8(&bytes)
            .map_err(|error| format!("invalid stored user experience: {error}"))?
            .parse::<i64>()
            .map_err(|error| format!("invalid stored user experience: {error}"))?,
    };
    if experience < 0 {
        return Err("negative stored user experience".into());
    }
    Ok(experience)
}

fn read_user_level_master(db: &Connection) -> Result<Vec<(i64, i64, i64)>, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name='uslm'",
            [],
            |row| row.get(0),
        )
        .map_err(|error| format!("failed to read UserLevel master: {error}"))?;
    let value = rmpv::decode::read_value(&mut std::io::Cursor::new(bytes))
        .map_err(|error| format!("invalid UserLevel master: {error}"))?;
    let rows = value
        .as_array()
        .ok_or_else(|| "invalid UserLevel master rows".to_string())?;
    let header = rows
        .first()
        .and_then(rmpv::Value::as_array)
        .ok_or_else(|| "invalid UserLevel master header".to_string())?;
    let column = |name: &str| {
        header
            .iter()
            .position(|value| value.as_str() == Some(name))
            .ok_or_else(|| format!("UserLevel master is missing {name}"))
    };
    let level_id = column("userLevelId")?;
    let required_experience = column("needTotalExperience")?;
    let max_ap = column("maxAp")?;
    let mut levels = Vec::with_capacity(rows.len().saturating_sub(1));
    for row in rows.iter().skip(1) {
        let level_id_value = messagepack_integer(row, level_id)?;
        let experience_value = messagepack_integer(row, required_experience)?;
        let max_ap_value = messagepack_integer(row, max_ap)?;
        if max_ap_value < 0 {
            return Err("UserLevel master has negative maxAp".into());
        }
        levels.push((level_id_value, experience_value, max_ap_value));
    }
    validate_user_levels(
        &levels
            .iter()
            .map(|(level_id, experience, _)| (*level_id, *experience))
            .collect::<Vec<_>>(),
    )?;
    Ok(levels)
}

fn messagepack_integer(row: &rmpv::Value, index: usize) -> Result<i64, String> {
    let value = row
        .as_array()
        .and_then(|values| values.get(index))
        .ok_or_else(|| "invalid UserLevel master row".to_string())?;
    value
        .as_i64()
        .or_else(|| value.as_str()?.parse::<i64>().ok())
        .ok_or_else(|| "invalid integer in UserLevel master".into())
}
