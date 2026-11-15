#[path = "../src/calendar_state.rs"]
mod calendar_state;

use calendar_state::dispatch;
use rmpv::Value;
use rusqlite::Connection;

fn db() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE player_features (
            player_id INTEGER NOT NULL,
            feature TEXT NOT NULL,
            value BLOB,
            PRIMARY KEY (player_id, feature)
        );",
    )
    .unwrap();
    db
}

fn contracts() -> serde_json::Value {
    serde_json::json!({
        "/api/DailyInfoFetch": {"fields": {"data": {"fields": {
            "dailyUniqueId": {"type": "numeric_string"},
            "equipmentEnhancementCount": {"type": "numeric_string"},
            "expeditionReservedCount": {"type": "numeric_string"},
            "gachaBoughtCount": {"type": "numeric_string"},
            "guardianTalkBonusObtained": {"type": "numeric_string"},
            "lastUpdateTime": {"type": "int"},
            "obtainedGuildPoint": {"type": "numeric_string"},
            "ownerUniqueId": {"type": "numeric_string"},
            "specialQuestClearCount": {"type": "numeric_string"}
        }}}},
        "/api/WeeklyInfoFetch": {"fields": {"data": {"fields": {
            "equipmentEnhancementCount": {"type": "numeric_string"},
            "lastUpdateTime": {"type": "int"},
            "ownerUniqueId": {"type": "numeric_string"},
            "specialQuestClearCount": {"type": "numeric_string"},
            "weeklyUniqueId": {"type": "numeric_string"}
        }}}}
    })
}

fn response(db: &Connection, path: &str, now: i64) -> Value {
    dispatch(db, &contracts(), path, &Value::Map(Vec::new()), 7, now)
        .unwrap()
        .unwrap()
}

#[test]
fn daily_state_persists_until_the_utc_day_changes() {
    let db = db();
    let first = response(&db, "/api/DailyInfoFetch", 86_399);
    let repeated = response(&db, "/api/DailyInfoFetch", 86_399);
    let next_day = response(&db, "/api/DailyInfoFetch", 86_400);

    assert_eq!(first["data"]["ownerUniqueId"].as_str(), Some("7"));
    assert_eq!(first["data"]["dailyUniqueId"].as_str(), Some("1"));
    assert_eq!(
        repeated["data"]["dailyUniqueId"],
        first["data"]["dailyUniqueId"]
    );
    assert_eq!(
        repeated["data"]["lastUpdateTime"],
        first["data"]["lastUpdateTime"]
    );
    assert_eq!(next_day["data"]["dailyUniqueId"].as_str(), Some("2"));
    assert_eq!(next_day["data"]["lastUpdateTime"].as_i64(), Some(86_400));
}

#[test]
fn weekly_state_rolls_over_at_monday_utc() {
    let db = db();
    let before_monday = response(&db, "/api/WeeklyInfoFetch", 345_599);
    let monday = response(&db, "/api/WeeklyInfoFetch", 345_600);

    assert_eq!(before_monday["data"]["weeklyUniqueId"].as_str(), Some("1"));
    assert_eq!(monday["data"]["weeklyUniqueId"].as_str(), Some("2"));
    assert_eq!(monday["data"]["lastUpdateTime"].as_i64(), Some(345_600));
}

#[test]
fn information_skip_update_canonicalizes_ids_and_rejects_bad_input_without_overwrite() {
    let db = db();
    let update = |csv: &str| {
        dispatch(
            &db,
            &contracts(),
            "/api/InformationVisualSkipTargetsUpdate",
            &Value::Map(vec![(Value::from("todayVisualIdCsv"), Value::from(csv))]),
            7,
            10,
        )
        .unwrap()
        .unwrap()
    };

    update("3,1,3");
    let saved: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=7 AND feature='information_skip'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(saved, b"1,3");

    assert!(dispatch(
        &db,
        &contracts(),
        "/api/InformationVisualSkipTargetsUpdate",
        &Value::Map(vec![(Value::from("todayVisualIdCsv"), Value::from("0,4"))]),
        7,
        11,
    )
    .is_err());
    let unchanged: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=7 AND feature='information_skip'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(unchanged, b"1,3");
}

#[test]
fn clock_rollback_does_not_reset_persisted_daily_state() {
    let db = db();
    let first = response(&db, "/api/DailyInfoFetch", 86_400);
    let earlier_clock = response(&db, "/api/DailyInfoFetch", 0);

    assert_eq!(
        earlier_clock["data"]["dailyUniqueId"],
        first["data"]["dailyUniqueId"]
    );
    assert_eq!(
        earlier_clock["data"]["lastUpdateTime"],
        first["data"]["lastUpdateTime"]
    );
}

#[test]
fn corrupt_calendar_state_is_reported_and_preserved() {
    let db = db();
    db.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES (7,'calendar_daily_v1',?1)",
        [b"not-json".as_slice()],
    )
    .unwrap();

    assert!(dispatch(
        &db,
        &contracts(),
        "/api/DailyInfoFetch",
        &Value::Map(Vec::new()),
        7,
        86_400,
    )
    .is_err());
    let saved: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=7 AND feature='calendar_daily_v1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(saved, b"not-json");
}

#[test]
fn changed_info_contract_is_rejected_before_database_access() {
    let db = Connection::open_in_memory().unwrap();
    let mut contract = contracts();
    contract["/api/DailyInfoFetch"]["fields"]["data"]["fields"]["newField"] =
        serde_json::json!({"type": "numeric_string"});

    let error = dispatch(
        &db,
        &contract,
        "/api/DailyInfoFetch",
        &Value::Map(Vec::new()),
        7,
        86_400,
    )
    .unwrap_err();
    assert_eq!(error, "unexpected calendar info fields");
}

#[test]
fn unrelated_paths_are_left_for_the_existing_dispatcher() {
    let db = db();
    assert!(dispatch(
        &db,
        &contracts(),
        "/api/InformationReadListFetch",
        &Value::Map(Vec::new()),
        7,
        0,
    )
    .unwrap()
    .is_none());
}
