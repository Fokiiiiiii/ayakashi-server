#[path = "../src/title_extra.rs"]
mod title_extra;

use rmpv::Value;
use rusqlite::Connection;

fn setup() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE player_features(
            player_id INTEGER NOT NULL, feature TEXT NOT NULL, value BLOB,
            PRIMARY KEY(player_id, feature)
        );
        CREATE TABLE player_title_rewards(
            player_id INTEGER NOT NULL, title_reward_unique_id INTEGER NOT NULL,
            title_reward_id INTEGER NOT NULL, PRIMARY KEY(player_id, title_reward_unique_id)
        );
        INSERT INTO player_title_rewards VALUES (1, 101, 8), (1, 102, 9), (2, 201, 8);",
    )
    .unwrap();
    db
}

fn design_request(id: i64) -> Value {
    Value::Map(vec![(Value::from("designId"), Value::from(id))])
}

#[test]
fn title_settings_change_persists_per_player_and_fetches_contract_fields() {
    let mut db = setup();
    assert_eq!(
        title_extra::settings_change(&mut db, 1, &design_request(23)).unwrap(),
        Value::Map(Vec::new())
    );
    assert_eq!(
        title_extra::settings_fetch(&db, 1).unwrap(),
        Value::Map(vec![(
            Value::from("data"),
            Value::Array(vec![Value::Array(vec![
                Value::from(1),
                Value::from(1),
                Value::from(23),
            ])]),
        )])
    );
    assert_eq!(
        title_extra::settings_fetch(&db, 2).unwrap(),
        Value::Map(vec![(
            Value::from("data"),
            Value::Array(vec![Value::Array(vec![
                Value::from(2),
                Value::from(2),
                Value::from(0),
            ])]),
        )])
    );
}

#[test]
fn invalid_title_settings_requests_preserve_the_saved_value() {
    let mut db = setup();
    title_extra::settings_change(&mut db, 1, &design_request(23)).unwrap();
    for request in [
        Value::Map(Vec::new()),
        design_request(-1),
        design_request(i32::MAX as i64 + 1),
        Value::Map(vec![
            (Value::from("designId"), Value::from(7)),
            (Value::from("designId"), Value::from(8)),
        ]),
        Value::Map(vec![(Value::from("designId"), Value::from("7"))]),
    ] {
        assert!(title_extra::settings_change(&mut db, 1, &request).is_err());
        assert_eq!(
            title_extra::settings_fetch(&db, 1).unwrap(),
            Value::Map(vec![(
                Value::from("data"),
                Value::Array(vec![Value::Array(vec![
                    Value::from(1),
                    Value::from(1),
                    Value::from(23),
                ])]),
            )])
        );
    }
}

#[test]
fn title_reward_fetch_scopes_rows_and_returns_extractor_header() {
    let db = setup();
    assert_eq!(
        title_extra::reward_info_fetch(&db, 1).unwrap(),
        Value::Map(vec![
            (
                Value::from("datas"),
                Value::Array(vec![
                    Value::Array(vec![Value::from(101), Value::from(1), Value::from(8)]),
                    Value::Array(vec![Value::from(102), Value::from(1), Value::from(9)]),
                ])
            ),
            (
                Value::from("header"),
                Value::Array(
                    ["titleRewardUniqueId", "ownerUniqueId", "titleRewardId"]
                        .into_iter()
                        .map(Value::from)
                        .collect(),
                )
            ),
        ])
    );
    let empty = Connection::open_in_memory().unwrap();
    assert_eq!(
        title_extra::reward_info_fetch(&empty, 2).unwrap(),
        Value::Map(vec![
            (Value::from("datas"), Value::Array(Vec::new())),
            (
                Value::from("header"),
                Value::Array(
                    ["titleRewardUniqueId", "ownerUniqueId", "titleRewardId"]
                        .into_iter()
                        .map(Value::from)
                        .collect(),
                )
            ),
        ])
    );
}

#[test]
fn title_endpoints_reject_invalid_players_and_corrupt_saved_selections() {
    let mut db = setup();
    assert!(title_extra::settings_fetch(&db, 0).is_err());
    assert!(title_extra::reward_info_fetch(&db, -1).is_err());
    assert!(title_extra::settings_change(&mut db, 0, &design_request(1)).is_err());
    db.execute(
        "INSERT INTO player_features VALUES (1, 'settings_title_design_id', X'FF')",
        [],
    )
    .unwrap();
    assert!(title_extra::settings_fetch(&db, 1).is_err());
}
