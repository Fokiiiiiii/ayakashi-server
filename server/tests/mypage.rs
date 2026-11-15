#[path = "../src/mypage.rs"]
mod mypage;

use rmpv::Value;
use rusqlite::Connection;

fn setup() -> (Connection, serde_json::Value) {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE player_features(
             player_id INTEGER NOT NULL,
             feature TEXT NOT NULL,
             value BLOB NOT NULL,
             PRIMARY KEY(player_id, feature)
         );",
    )
    .unwrap();
    let contracts = serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    (db, contracts)
}

fn field<'a>(value: &'a Value, name: &str) -> &'a Value {
    value
        .as_map()
        .unwrap()
        .iter()
        .find(|(key, _)| key.as_str() == Some(name))
        .map(|(_, value)| value)
        .unwrap()
}

fn organize_request(units: [i32; 6], patterns: [i32; 6], flags: Value) -> Value {
    Value::Map(vec![
        (
            Value::from("unitUniqueIds"),
            Value::Array(units.into_iter().map(Value::from).collect()),
        ),
        (
            Value::from("standingPatternNumbers"),
            Value::Array(patterns.into_iter().map(Value::from).collect()),
        ),
        (Value::from("extraFlags"), flags),
    ])
}

fn expected_record(player_id: i64, units: [i32; 6], patterns: [i32; 6], flags: i32) -> Value {
    Value::Array(
        [
            vec![Value::from(0), Value::from(player_id)],
            units.into_iter().map(Value::from).collect(),
            patterns.into_iter().map(Value::from).collect(),
            vec![Value::from(flags)],
        ]
        .concat(),
    )
}

#[test]
fn fetch_emits_default_userdata_as_one_flat_wire_array() {
    let (db, contracts) = setup();
    let response = mypage::fetch(&db, &contracts, 11).unwrap();
    let data = field(&response, "data");
    assert_eq!(
        data,
        &expected_record(11, [0; 6], [0; 6], 0),
        "UserData writer order: party id, owner id, six unit ids, six patterns, flags"
    );
}

#[test]
fn organize_round_trips_flat_userdata_per_owner_and_keeps_nullable_flags() {
    let (mut db, contracts) = setup();
    let units = [101, 202, 303, 404, 505, 606];
    let patterns = [0, 1, 2, 3, 4, 5];
    let other_units = [901, 902, 903, 904, 905, 906];
    let other_patterns = [6, 7, 8, 9, 10, 11];

    mypage::organize(
        &mut db,
        11,
        &organize_request(units, patterns, Value::from(65)),
    )
    .unwrap();
    mypage::organize(
        &mut db,
        22,
        &organize_request(other_units, other_patterns, Value::from(2)),
    )
    .unwrap();
    mypage::organize(&mut db, 11, &organize_request([7; 6], [8; 6], Value::Nil)).unwrap();

    assert_eq!(
        field(&mypage::fetch(&db, &contracts, 11).unwrap(), "data"),
        &expected_record(11, [7; 6], [8; 6], 65)
    );
    assert_eq!(
        field(&mypage::fetch(&db, &contracts, 22).unwrap(), "data"),
        &expected_record(22, other_units, other_patterns, 2)
    );
}

#[test]
fn invalid_wire_types_or_slot_counts_do_not_overwrite_saved_userdata() {
    let (mut db, contracts) = setup();
    let original_units = [101, 102, 103, 104, 105, 106];
    let original_patterns = [1, 2, 3, 4, 5, 6];
    mypage::organize(
        &mut db,
        11,
        &organize_request(original_units, original_patterns, Value::from(32)),
    )
    .unwrap();

    let mut invalid = organize_request(original_units, original_patterns, Value::from(1));
    let Value::Map(fields) = &mut invalid else {
        unreachable!()
    };
    fields[0].1 = Value::Array(vec![Value::from(101)]);
    assert!(mypage::organize(&mut db, 11, &invalid).is_err());

    assert_eq!(
        field(&mypage::fetch(&db, &contracts, 11).unwrap(), "data"),
        &expected_record(11, original_units, original_patterns, 32)
    );
}

#[test]
fn fetch_rejects_invalid_player_ids() {
    let (db, contracts) = setup();
    assert!(mypage::fetch(&db, &contracts, 0).is_err());
}
