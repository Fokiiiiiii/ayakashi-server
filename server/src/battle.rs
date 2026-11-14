use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension};
use std::io::Cursor;
use uuid::Uuid;

pub struct StartedBattle {
    pub token: String,
    pub wave_id: i64,
}

#[derive(Clone, Copy)]
pub enum Outcome {
    Success,
    Failure,
}

fn integer(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|v| v.parse().ok()))
}

fn record(
    db: &Connection,
    name: &str,
    id_field: &str,
    id: i64,
) -> Result<Vec<(String, Value)>, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [name],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let value = rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let rows = value.as_array().ok_or("invalid master rows")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing master header")?;
    let index = header
        .iter()
        .position(|x| x.as_str() == Some(id_field))
        .ok_or("missing master ID")?;
    for row in rows.iter().skip(1).filter_map(Value::as_array) {
        if row.get(index).and_then(integer) == Some(id) {
            if row.len() != header.len() {
                return Err("invalid master row".into());
            }
            return header
                .iter()
                .zip(row)
                .map(|(k, v)| {
                    Ok((
                        k.as_str().ok_or("invalid master field")?.to_owned(),
                        v.clone(),
                    ))
                })
                .collect();
        }
    }
    Err("master record not found".into())
}

fn field(row: &[(String, Value)], name: &str) -> Result<i64, String> {
    row.iter()
        .find(|(key, _)| key == name)
        .and_then(|(_, value)| integer(value))
        .ok_or_else(|| format!("invalid master field: {name}"))
}

pub fn start(
    db: &mut Connection,
    player: i64,
    episode: i64,
    difficulty: i64,
    party: i64,
    now: i64,
) -> Result<StartedBattle, String> {
    if now < 0 {
        return Err("invalid time".into());
    }
    let (quest_field, tried) = match difficulty {
        1 => ("beginnerMainQuestId", 1),
        2 => ("intermediateMainQuestId", 2),
        3 => ("advancedMainQuestId", 4),
        _ => return Err("unsupported difficulty".into()),
    };
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM parties WHERE id=?1 AND player_id=?2)",
            params![party, player],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !exists {
        return Err("party not found".into());
    }
    let active: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM battle_sessions WHERE player_id=?1 AND status='active')",
            [player],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if active {
        return Err("battle already active".into());
    }
    let progress: i64 = tx
        .query_row(
            "SELECT status FROM quest_progress WHERE player_id=?1 AND episode_id=?2",
            params![player, episode],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or(0);
    if difficulty > 1 && progress & 8 == 0 {
        return Err("beginner quest not cleared".into());
    }
    let episode_data = record(&tx, "maqem", "mainQuestEpisodeId", episode)?;
    let quest_id = field(&episode_data, quest_field)?;
    if quest_id <= 0 {
        return Err("quest not available".into());
    }
    let quest = record(&tx, "maqm", "mainQuestId", quest_id)?;
    let cost = field(&quest, "consumedAp")?;
    let wave = field(&quest, "waveId")?;
    if cost < 0 || wave <= 0 {
        return Err("invalid quest master".into());
    }
    let (ap, max_ap, updated): (i64, i64, i64) = tx
        .query_row(
            "SELECT ap,max_ap,ap_updated_at FROM players WHERE id=?1",
            [player],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|e| e.to_string())?;
    if ap < 0 || max_ap < 0 || updated < 0 {
        return Err("invalid player AP".into());
    }
    if updated > now {
        return Err("invalid player AP time".into());
    }
    let elapsed = now - updated;
    let restored = if ap < max_ap && updated != 0 {
        (elapsed / 180).min(max_ap - ap)
    } else {
        0
    };
    let available = ap.checked_add(restored).ok_or("AP overflow")?;
    if available < cost {
        return Err("insufficient AP".into());
    }
    let next_update = if updated == 0 || available >= max_ap {
        now
    } else {
        updated.saturating_add(restored * 180)
    };
    tx.execute(
        "UPDATE players SET ap=?1,ap_updated_at=?2 WHERE id=?3",
        params![available - cost, next_update, player],
    )
    .map_err(|e| e.to_string())?;
    tx.execute("INSERT INTO quest_progress(player_id,episode_id,status) VALUES (?1,?2,?3) ON CONFLICT(player_id,episode_id) DO UPDATE SET status=status | excluded.status",params![player,episode,tried]).map_err(|e|e.to_string())?;
    let token = Uuid::new_v4().to_string();
    tx.execute("INSERT INTO battle_sessions(player_id,token,episode_id,difficulty,party_id,wave_id,ap_cost,status,started_at) VALUES (?1,?2,?3,?4,?5,?6,?7,'active',?8)",params![player,token,episode,difficulty,party,wave,cost,now]).map_err(|e|e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(StartedBattle {
        token,
        wave_id: wave,
    })
}

pub fn read_adventure(db: &mut Connection, player: i64, episode: i64) -> Result<(), String> {
    let tx=db.transaction().map_err(|e|e.to_string())?;
    let data=record(&tx,"maqem","mainQuestEpisodeId",episode)?;
    if field(&data,"mainQuestPartKind")? != 2 { return Err("episode is not an adventure".into()); }
    let exists: bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",[player],|r|r.get(0)).map_err(|e|e.to_string())?;
    if !exists { return Err("player not found".into()); }
    tx.execute("INSERT INTO quest_progress(player_id,episode_id,status) VALUES (?1,?2,63) ON CONFLICT(player_id,episode_id) DO UPDATE SET status=status | 63",params![player,episode]).map_err(|e|e.to_string())?;
    tx.commit().map_err(|e|e.to_string())?;
    Ok(())
}

pub fn finish(
    db: &mut Connection,
    player: i64,
    token: &str,
    outcome: Outcome,
) -> Result<(), String> {
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let (episode,difficulty,cost): (i64,i64,i64)=tx.query_row("SELECT episode_id,difficulty,ap_cost FROM battle_sessions WHERE player_id=?1 AND token=?2 AND status='active'",params![player,token],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional().map_err(|e|e.to_string())?.ok_or("active battle not found")?;
    let status = match outcome {
        Outcome::Success => "succeeded",
        Outcome::Failure => "failed",
    };
    tx.execute(
        "UPDATE battle_sessions SET status=?1 WHERE player_id=?2 AND token=?3 AND status='active'",
        params![status, player, token],
    )
    .map_err(|e| e.to_string())?;
    match outcome {
        Outcome::Failure => {
            let changed = tx
                .execute(
                    "UPDATE players SET ap=ap+?1 WHERE id=?2 AND ap>=0 AND ?1>=0 AND ap<=?3",
                    params![cost, player, i64::MAX.saturating_sub(cost)],
                )
                .map_err(|e| e.to_string())?;
            if changed != 1 {
                return Err("invalid AP refund".into());
            }
        }
        Outcome::Success => {
            let cleared = match difficulty {
                1 => 8,
                2 => 16,
                3 => 32,
                _ => return Err("unsupported difficulty".into()),
            };
            tx.execute(
                "UPDATE quest_progress SET status=status | ?1 WHERE player_id=?2 AND episode_id=?3",
                params![cleared, player, episode],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}
