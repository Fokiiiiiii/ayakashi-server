#[path = "../src/growth_extra.rs"]
mod growth_extra;

use rmpv::Value;
use rusqlite::{params, Connection};

fn pack(value: &Value) -> Vec<u8> {
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, value).unwrap();
    bytes
}

fn setup() -> (Connection, serde_json::Value) {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE player_features(player_id INTEGER NOT NULL, feature TEXT NOT NULL, value BLOB, PRIMARY KEY(player_id,feature));",
    )
    .unwrap();
    let contracts = serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    (db, contracts)
}

fn field<'a>(value: &'a Value, key: &str) -> &'a Value {
    &value
        .as_map()
        .unwrap()
        .iter()
        .find(|(name, _)| name.as_str() == Some(key))
        .unwrap()
        .1
}

#[test]
fn returns_persisted_contract_shaped_rows_per_player() {
    let (db, contracts) = setup();
    db.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(?1,?2,?3)",
        params![
            7,
            "max_roster_potential",
            pack(&Value::Array(vec![Value::Array(vec![
                Value::from("91"),
                Value::from("12"),
                Value::from("1001"),
            ])]))
        ],
    )
    .unwrap();

    let response = growth_extra::potential_open_list(&db, &contracts, 7).unwrap();
    assert_eq!(
        field(&response, "header"),
        &Value::Array(vec![
            Value::from("potentialOpenUniqueId"),
            Value::from("unitUniqueId"),
            Value::from("potentialNodeId"),
        ])
    );
    assert_eq!(
        field(&response, "datas"),
        &Value::Array(vec![Value::Array(vec![
            Value::from("91"),
            Value::from("12"),
            Value::from("1001"),
        ])])
    );
    assert!(field(
        &growth_extra::potential_open_list(&db, &contracts, 8).unwrap(),
        "datas"
    )
    .as_array()
    .unwrap()
    .is_empty());
}

#[test]
fn rejects_invalid_player_contract_and_saved_rows() {
    let (db, contracts) = setup();
    assert!(growth_extra::potential_open_list(&db, &contracts, 0).is_err());

    db.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(?1,?2,?3)",
        params![
            7,
            "max_roster_potential",
            pack(&Value::Array(vec![Value::Array(vec![Value::from(
                "short"
            )])]))
        ],
    )
    .unwrap();
    assert!(growth_extra::potential_open_list(&db, &contracts, 7).is_err());
}
