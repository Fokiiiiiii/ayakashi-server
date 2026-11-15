#[path = "../src/payment_marker.rs"]
mod payment_marker;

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
        "/api/PaymentItemMarkerFetch": {
            "type": "map",
            "fields": { "data": { "type": "array" } }
        }
    })
}

fn update_request(csv: &str) -> Value {
    Value::Map(vec![
        (Value::from("lastPaymentItemIdCsv"), Value::from(csv)),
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
        payment_marker::update(&mut db, 1, &update_request("payment-a,payment-b")).unwrap(),
        Value::Map(Vec::new())
    );
    payment_marker::update(&mut db, 2, &update_request("payment-c")).unwrap();
    payment_marker::update(&mut db, 1, &update_request("payment-d,payment-e")).unwrap();

    let first = payment_marker::fetch(&db, &contract, 1).unwrap();
    assert_eq!(
        first["data"],
        Value::Array(vec![Value::Array(vec![
            Value::from(0),
            Value::from(1),
            Value::from("payment-d,payment-e"),
        ])]),
    );

    let second = payment_marker::fetch(&db, &contract, 2).unwrap();
    assert_eq!(
        second["data"],
        Value::Array(vec![Value::Array(vec![
            Value::from(0),
            Value::from(2),
            Value::from("payment-c"),
        ])]),
    );

    let empty = payment_marker::fetch(&db, &contract, 3).unwrap();
    assert_eq!(
        empty["data"],
        Value::Array(vec![Value::Array(vec![
            Value::from(0),
            Value::from(3),
            Value::from(""),
        ])]),
    );
}

#[test]
fn update_rejects_missing_or_non_string_csv() {
    let mut db = setup();

    assert!(payment_marker::update(&mut db, 1, &Value::Map(Vec::new())).is_err());
    assert!(payment_marker::update(
        &mut db,
        1,
        &Value::Map(vec![(Value::from("lastPaymentItemIdCsv"), Value::from(7))])
    )
    .is_err());

    let count: i64 = db
        .query_row("SELECT count(*) FROM player_features", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
}
