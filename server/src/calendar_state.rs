use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeSet;

const DAY_SECONDS: i64 = 86_400;
const MAX_INFORMATION_CSV_BYTES: usize = 8_192;

// shortcut: IDs increment per player because the capture confirms the field type, not its allocation scheme.
#[derive(Clone, Copy)]
struct PeriodState {
    period: i64,
    unique_id: i64,
    last_update_time: i64,
}

pub fn dispatch(
    db: &Connection,
    contracts: &serde_json::Value,
    path: &str,
    request: &Value,
    player_id: i64,
    now: i64,
) -> Result<Option<Value>, String> {
    match path {
        "/api/DailyInfoFetch" => {
            if player_id <= 0 || now < 0 {
                return Err("invalid calendar state input".into());
            }
            validate_info_contract(
                contracts,
                path,
                &[
                    ("dailyUniqueId", "numeric_string"),
                    ("equipmentEnhancementCount", "numeric_string"),
                    ("expeditionReservedCount", "numeric_string"),
                    ("gachaBoughtCount", "numeric_string"),
                    ("guardianTalkBonusObtained", "numeric_string"),
                    ("lastUpdateTime", "int"),
                    ("obtainedGuildPoint", "numeric_string"),
                    ("ownerUniqueId", "numeric_string"),
                    ("specialQuestClearCount", "numeric_string"),
                ],
            )?;
            // shortcut: daily reset is assumed to be 00:00 UTC; confirm the game's reset zone before live use.
            let state = period_state(
                db,
                player_id,
                "calendar_daily_v1",
                now.div_euclid(DAY_SECONDS),
                now,
            )?;
            Ok(Some(daily_response(player_id, state)))
        }
        "/api/WeeklyInfoFetch" => {
            if player_id <= 0 || now < 0 {
                return Err("invalid calendar state input".into());
            }
            validate_info_contract(
                contracts,
                path,
                &[
                    ("equipmentEnhancementCount", "numeric_string"),
                    ("lastUpdateTime", "int"),
                    ("ownerUniqueId", "numeric_string"),
                    ("specialQuestClearCount", "numeric_string"),
                    ("weeklyUniqueId", "numeric_string"),
                ],
            )?;
            // shortcut: Monday 00:00 UTC is assumed; confirm the game's reset zone before live use.
            let week = (now.div_euclid(DAY_SECONDS) + 3).div_euclid(7);
            let state = period_state(db, player_id, "calendar_weekly_v1", week, now)?;
            Ok(Some(weekly_response(player_id, state)))
        }
        "/api/InformationVisualSkipTargetsUpdate" => {
            if player_id <= 0 {
                return Err("invalid player ID".into());
            }
            let csv = request["todayVisualIdCsv"]
                .as_str()
                .ok_or("missing todayVisualIdCsv")?;
            if csv.len() > MAX_INFORMATION_CSV_BYTES {
                return Err("information visual list too large".into());
            }
            let mut ids = BTreeSet::new();
            if !csv.is_empty() {
                for item in csv.split(',') {
                    let id = item
                        .parse::<i64>()
                        .ok()
                        .filter(|id| *id > 0)
                        .ok_or("invalid information visual ID")?;
                    ids.insert(id);
                }
            }
            let canonical = ids
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(",");
            db.execute(
                "INSERT INTO player_features(player_id,feature,value) VALUES (?1,'information_skip',?2) ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
                params![player_id, canonical.as_bytes()],
            )
            .map_err(|e| e.to_string())?;
            Ok(Some(Value::Map(Vec::new())))
        }
        _ => Ok(None),
    }
}

fn validate_info_contract(
    contracts: &serde_json::Value,
    path: &str,
    expected: &[(&str, &str)],
) -> Result<(), String> {
    let fields = contracts
        .get(path)
        .and_then(|schema| schema.get("fields"))
        .and_then(|fields| fields.get("data"))
        .and_then(|data| data.get("fields"))
        .and_then(serde_json::Value::as_object)
        .ok_or("missing calendar info contract")?;
    if fields.len() != expected.len() {
        return Err("unexpected calendar info fields".into());
    }
    for (name, expected_type) in expected {
        if fields
            .get(*name)
            .and_then(|field| field.get("type"))
            .and_then(serde_json::Value::as_str)
            != Some(*expected_type)
        {
            return Err(format!("invalid calendar info field: {name}"));
        }
    }
    Ok(())
}

fn period_state(
    db: &Connection,
    player_id: i64,
    feature: &str,
    period: i64,
    now: i64,
) -> Result<PeriodState, String> {
    let saved: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature=?2",
            params![player_id, feature],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let previous = saved
        .as_deref()
        .map(|bytes| {
            let json: serde_json::Value =
                serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
            let state = PeriodState {
                period: json["period"].as_i64().ok_or("invalid calendar period")?,
                unique_id: json["unique_id"]
                    .as_i64()
                    .filter(|id| *id > 0)
                    .ok_or("invalid calendar unique ID")?,
                last_update_time: json["last_update_time"]
                    .as_i64()
                    .filter(|time| *time >= 0)
                    .ok_or("invalid calendar update time")?,
            };
            Ok::<_, String>(state)
        })
        .transpose()?;

    let next = match previous {
        Some(old) if period > old.period => PeriodState {
            period,
            unique_id: old
                .unique_id
                .checked_add(1)
                .ok_or("calendar unique ID overflow")?,
            last_update_time: now,
        },
        Some(old) => old,
        None => PeriodState {
            period,
            unique_id: 1,
            last_update_time: now,
        },
    };
    if previous.map(|old| old.period) != Some(next.period) {
        let encoded = serde_json::to_vec(&serde_json::json!({
            "period": next.period,
            "unique_id": next.unique_id,
            "last_update_time": next.last_update_time,
        }))
        .map_err(|error| error.to_string())?;
        db.execute(
            "INSERT INTO player_features(player_id,feature,value) VALUES (?1,?2,?3) ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
            params![player_id, feature, encoded],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(next)
}

// shortcut: action endpoints are not connected, so daily and weekly usage counters remain zero.
fn daily_response(player_id: i64, state: PeriodState) -> Value {
    let owner = player_id.to_string();
    let count = "0";
    Value::Map(vec![(
        Value::from("data"),
        Value::Map(vec![
            (
                Value::from("dailyUniqueId"),
                Value::from(state.unique_id.to_string()),
            ),
            (Value::from("equipmentEnhancementCount"), Value::from(count)),
            (Value::from("expeditionReservedCount"), Value::from(count)),
            (Value::from("gachaBoughtCount"), Value::from(count)),
            (Value::from("guardianTalkBonusObtained"), Value::from(count)),
            (
                Value::from("lastUpdateTime"),
                Value::from(state.last_update_time),
            ),
            (Value::from("obtainedGuildPoint"), Value::from(count)),
            (Value::from("ownerUniqueId"), Value::from(owner)),
            (Value::from("specialQuestClearCount"), Value::from(count)),
        ]),
    )])
}

fn weekly_response(player_id: i64, state: PeriodState) -> Value {
    let owner = player_id.to_string();
    let count = "0";
    Value::Map(vec![(
        Value::from("data"),
        Value::Map(vec![
            (Value::from("equipmentEnhancementCount"), Value::from(count)),
            (
                Value::from("lastUpdateTime"),
                Value::from(state.last_update_time),
            ),
            (Value::from("ownerUniqueId"), Value::from(owner)),
            (Value::from("specialQuestClearCount"), Value::from(count)),
            (
                Value::from("weeklyUniqueId"),
                Value::from(state.unique_id.to_string()),
            ),
        ]),
    )])
}
