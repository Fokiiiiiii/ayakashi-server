#[path = "../src/player_extra.rs"]
mod player_extra;

use player_extra::{dispatch, fetch, register_birthday};
use rmpv::Value;
use rusqlite::Connection;

fn database() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY);
         CREATE TABLE units(id INTEGER PRIMARY KEY, player_id INTEGER NOT NULL, unit_id INTEGER NOT NULL, level INTEGER NOT NULL);
         CREATE TABLE player_features(player_id INTEGER NOT NULL, feature TEXT NOT NULL, value BLOB, PRIMARY KEY(player_id,feature));
         CREATE TABLE master_versions(master_data_type INTEGER PRIMARY KEY, version_code INTEGER NOT NULL);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB NOT NULL, version_code INTEGER);
         INSERT INTO players(id) VALUES (1), (2);
         INSERT INTO units(id,player_id,unit_id,level) VALUES (1,1,10001,1), (2,2,10002,1);
         INSERT INTO master_versions(master_data_type,version_code) VALUES (1,184);",
    )
    .unwrap();
    let master = Value::Array(vec![
        Value::Array(vec![Value::from("unitId")]),
        Value::Array(vec![Value::from("10001")]),
        Value::Array(vec![Value::from("10002")]),
    ]);
    let mut encoded = Vec::new();
    rmpv::encode::write_value(&mut encoded, &master).unwrap();
    db.execute(
        "INSERT INTO master_cache(name,records_messagepack,version_code) VALUES('unm',?1,184)",
        [encoded],
    )
    .unwrap();
    db
}

#[test]
fn user_icon_change_requires_an_owned_unit_in_the_current_master() {
    let mut db = database();
    let request = Value::Map(vec![
        (Value::from("userIconKind"), Value::from(2)),
        (Value::from("userIconId"), Value::from(10001)),
    ]);

    assert_eq!(
        dispatch(&mut db, "/api/UserIconChange", &request, 1).unwrap(),
        Some(Value::Map(Vec::new()))
    );
    assert_eq!(
        fetch(&db, 1).unwrap(),
        player_extra::PlayerExtra {
            birthday: 0,
            user_icon_kind: 2,
            user_icon_id: 10001,
        }
    );
    assert!(dispatch(
        &mut db,
        "/api/UserIconChange",
        &Value::Map(vec![
            (Value::from("userIconKind"), Value::from(2)),
            (Value::from("userIconId"), Value::from(10002)),
        ]),
        1
    )
    .is_err());
    assert_eq!(fetch(&db, 1).unwrap().user_icon_id, 10001);
}

#[test]
fn user_icon_change_rejects_unknown_master_ids_and_unmodeled_kinds() {
    let mut db = database();
    for (kind, id) in [
        (2, 99999),
        (0, 10001),
        (1, 10001),
        (3, 10001),
        (4, 10001),
        (7, 10001),
    ] {
        let request = Value::Map(vec![
            (Value::from("userIconKind"), Value::from(kind)),
            (Value::from("userIconId"), Value::from(id)),
        ]);
        assert!(dispatch(&mut db, "/api/UserIconChange", &request, 1).is_err());
    }
    assert_eq!(fetch(&db, 1).unwrap().user_icon_id, 0);
}

#[test]
fn birthday_register_accepts_full_and_year_month_encodings() {
    let mut db = database();
    register_birthday(&mut db, 1, 20000229).unwrap();
    assert_eq!(fetch(&db, 1).unwrap().birthday, 20000229);
    register_birthday(&mut db, 1, 19850200).unwrap();
    assert_eq!(fetch(&db, 1).unwrap().birthday, 19850200);
}

#[test]
fn birthday_register_rejects_invalid_dates_without_overwriting_saved_value() {
    let mut db = database();
    register_birthday(&mut db, 1, 20000229).unwrap();

    for invalid in [-1, 0, 19000229, 20251301, 20250431, 1_000_000_000] {
        assert!(register_birthday(&mut db, 1, invalid).is_err());
    }
    assert_eq!(fetch(&db, 1).unwrap().birthday, 20000229);
}

#[test]
fn missing_profile_extra_state_defaults_and_unknown_endpoints_are_safe() {
    let db = database();
    assert_eq!(fetch(&db, 1).unwrap(), player_extra::PlayerExtra::default());
    db.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES (1,'user_icon_kind',?1)",
        [b"2".as_slice()],
    )
    .unwrap();
    assert!(fetch(&db, 1).is_err());
    let mut db = db;
    assert_eq!(
        dispatch(&mut db, "/api/Unmapped", &Value::Map(Vec::new()), 1).unwrap(),
        None
    );
    assert!(fetch(&db, 99).is_err());
}

#[test]
fn failed_icon_write_rolls_back_both_fields() {
    let mut db = database();
    player_extra::change_user_icon(&mut db, 1, 2, 10001).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_icon_id BEFORE INSERT ON player_features
         WHEN NEW.feature='user_icon_id'
         BEGIN SELECT RAISE(ABORT,'blocked'); END;",
    )
    .unwrap();
    assert!(player_extra::change_user_icon(&mut db, 1, 0, 0).is_err());
    let saved = fetch(&db, 1).unwrap();
    assert_eq!((saved.user_icon_kind, saved.user_icon_id), (2, 10001));
}
