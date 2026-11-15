#[path = "../src/shop_marker.rs"]
mod shop_marker;

use rmpv::Value;
use rusqlite::Connection;

fn setup() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE player_features (
            player_id INTEGER NOT NULL,
            feature TEXT NOT NULL,
            value BLOB,
            PRIMARY KEY(player_id, feature)
        );",
    )
    .unwrap();
    db
}

fn fetch_contract() -> serde_json::Value {
    serde_json::json!({
        "/api/ShopGoodsMarkerFetch": {
            "type": "map",
            "fields": { "data": { "type": "array" } }
        }
    })
}

fn update_request(csv: &str) -> Value {
    Value::Map(vec![
        (Value::from("lastShopGoodsIdCsv"), Value::from(csv)),
        (Value::from("platformType"), Value::from("1")),
        (Value::from("ipAddress"), Value::from("127.0.0.1")),
        (Value::from("loginSessionToken"), Value::from("session")),
        (Value::from("fetchPolicy"), Value::from(0)),
        (Value::from("supportDataFormat"), Value::from(2)),
    ])
}

#[test]
fn update_and_fetch_persist_csv_per_player() {
    let mut db = setup();
    let contract = fetch_contract();

    assert_eq!(
        shop_marker::update(&mut db, 1, &update_request("goods-a,goods-b")).unwrap(),
        Value::Map(Vec::new())
    );
    shop_marker::update(&mut db, 2, &update_request("goods-c")).unwrap();
    shop_marker::update(&mut db, 1, &update_request("goods-d,goods-e")).unwrap();

    assert_eq!(
        shop_marker::fetch(&db, &contract, 1).unwrap()["data"],
        Value::Array(vec![Value::Array(vec![
            Value::from(0),
            Value::from(1),
            Value::from("goods-d,goods-e"),
        ])]),
    );
    assert_eq!(
        shop_marker::fetch(&db, &contract, 2).unwrap()["data"],
        Value::Array(vec![Value::Array(vec![
            Value::from(0),
            Value::from(2),
            Value::from("goods-c"),
        ])]),
    );
    assert_eq!(
        shop_marker::fetch(&db, &contract, 3).unwrap()["data"],
        Value::Array(vec![Value::Array(vec![
            Value::from(0),
            Value::from(3),
            Value::from(""),
        ])]),
    );
}

#[test]
fn update_rejects_missing_non_string_and_unknown_fields_without_writing() {
    let mut db = setup();

    assert!(shop_marker::update(&mut db, 1, &Value::Map(Vec::new())).is_err());
    assert!(shop_marker::update(
        &mut db,
        1,
        &Value::Map(vec![(Value::from("lastShopGoodsIdCsv"), Value::from(7))])
    )
    .is_err());
    assert!(shop_marker::update(
        &mut db,
        1,
        &Value::Map(vec![
            (Value::from("lastShopGoodsIdCsv"), Value::from("goods-a")),
            (Value::from("unknown"), Value::from("value")),
        ])
    )
    .is_err());

    let count: i64 = db
        .query_row("SELECT count(*) FROM player_features", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn fetch_requires_the_shop_marker_array_contract() {
    let db = setup();
    let mut contract = fetch_contract();
    contract["/api/ShopGoodsMarkerFetch"]["fields"]["data"]["type"] = serde_json::json!("map");

    assert!(shop_marker::fetch(&db, &contract, 1).is_err());
}
