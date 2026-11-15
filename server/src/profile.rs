use rusqlite::{params, Connection, OptionalExtension};

const COMMENT_FEATURE: &str = "profile_comment";

#[derive(Debug, PartialEq, Eq)]
pub struct Profile {
    pub user_name: String,
    pub comment: String,
    pub name_change_count: i64,
}

pub fn update(
    db: &mut Connection,
    player_id: i64,
    user_name: Option<&str>,
    comment: Option<&str>,
) -> Result<(), String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    if user_name.is_none() && comment.is_none() {
        return Err("missing profile fields".into());
    }
    if let Some(name) = user_name {
        if name.trim().is_empty() || name.chars().count() > 12 || name.chars().any(char::is_control)
        {
            return Err("invalid userName".into());
        }
    }

    let tx = db.transaction().map_err(|e| e.to_string())?;
    let exists: Option<()> = tx
        .query_row("SELECT 1 FROM players WHERE id=?1", [player_id], |_| Ok(()))
        .optional()
        .map_err(|e| e.to_string())?;
    if exists.is_none() {
        return Err("unknown player".into());
    }
    if let Some(name) = user_name {
        tx.execute(
            "UPDATE players SET name=?1, name_change_count=name_change_count+1 WHERE id=?2",
            params![name, player_id],
        )
        .map_err(|e| e.to_string())?;
    }
    if let Some(comment) = comment {
        // shortcut: the client contract gives no length limit; add a bound when RE evidence establishes one.
        tx.execute(
            "INSERT INTO player_features(player_id,feature,value) VALUES (?1,?2,?3)
             ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
            params![player_id, COMMENT_FEATURE, comment.as_bytes()],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

pub fn fetch(db: &Connection, player_id: i64) -> Result<Profile, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let profile: Option<(String, i64)> = db
        .query_row(
            "SELECT name,name_change_count FROM players WHERE id=?1",
            [player_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let (user_name, name_change_count) = profile.ok_or_else(|| "unknown player".to_string())?;
    let comment: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature=?2",
            params![player_id, COMMENT_FEATURE],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let comment = comment
        .map(String::from_utf8)
        .transpose()
        .map_err(|_| "invalid stored profile comment".to_string())?
        .unwrap_or_default();
    Ok(Profile {
        user_name,
        comment,
        name_change_count,
    })
}
