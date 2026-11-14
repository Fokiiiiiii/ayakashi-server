#[path = "../src/gacha.rs"]
mod gacha;

use rmpv::Value;
use rusqlite::{params, Connection};

fn pack(value: &Value) -> Vec<u8> {
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, value).unwrap();
    bytes
}

fn field<'a>(value: &'a Value, key: &str) -> &'a Value {
    &value
        .as_map()
        .unwrap()
        .iter()
        .find(|(k, _)| k.as_str() == Some(key))
        .unwrap()
        .1
}

#[test]
fn master_rows_come_from_the_database_and_reject_bad_rows() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE master_cache(name TEXT, records_messagepack BLOB)")
        .unwrap();
    let master = Value::Array(vec![
        Value::Array(vec![Value::from("gachaId"), Value::from("name")]),
        Value::Array(vec![Value::from("42"), Value::from("example")]),
    ]);
    db.execute(
        "INSERT INTO master_cache VALUES('gam', ?1)",
        [pack(&master)],
    )
    .unwrap();
    let rows = gacha::masters(&db).unwrap();
    assert_eq!(field(&rows[0], "gachaId").as_str(), Some("42"));
    db.execute(
        "UPDATE master_cache SET records_messagepack=?1",
        [pack(&Value::Array(vec![
            Value::Array(vec![Value::from("gachaId")]),
            Value::Array(vec![]),
        ]))],
    )
    .unwrap();
    assert!(gacha::masters(&db).is_err());
}

#[test]
fn progress_is_scoped_to_player_and_generated_from_contract() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE player_features(player_id INTEGER, feature TEXT, value BLOB)")
        .unwrap();
    let path = "/api/GachaPointListFetch";
    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    let rows = Value::Array(vec![Value::Map(vec![
        (Value::from("havingCount"), Value::from("9")),
        (Value::from("gachaPointId"), Value::from("3")),
        (Value::from("gachaPointUniqueId"), Value::from("7")),
    ])]);
    db.execute(
        "INSERT INTO player_features VALUES(?1, ?2, ?3)",
        params![2, "gacha_points", pack(&rows)],
    )
    .unwrap();
    let result = gacha::progress(&db, &contracts, path, 2).unwrap();
    assert_eq!(field(&result, "header").as_array().unwrap().len(), 4);
    assert_eq!(
        field(&result, "datas").as_array().unwrap()[0]
            .as_array()
            .unwrap()[1]
            .as_str(),
        Some("2")
    );
    assert!(
        field(&gacha::progress(&db, &contracts, path, 1).unwrap(), "datas")
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(gacha::progress(&db, &contracts, "/api/GachaBuy", 2).is_err());
    db.execute(
        "UPDATE player_features SET value=?1",
        [pack(&Value::Array(vec![Value::Array(vec![])]))],
    )
    .unwrap();
    assert!(gacha::progress(&db, &contracts, path, 2).is_err());
}

#[test]
#[ignore = "requires AYAKASHI_MASTER_DB"]
fn reads_real_master_without_writing() {
    let path = std::env::var("AYAKASHI_MASTER_DB").unwrap();
    let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let rows = gacha::masters(&db).unwrap();
    assert!(!rows.is_empty());
    assert!(field(&rows[0], "gachaId").as_str().is_some());
}
