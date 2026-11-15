#[path = "../src/event_story.rs"]
mod event_story;

use rmpv::Value;
use rusqlite::Connection;
use serde_json::json;

fn database() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys=ON;
         CREATE TABLE players(id INTEGER PRIMARY KEY);
         INSERT INTO players VALUES(11),(22);",
    )
    .unwrap();
    db.execute_batch(
        "CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB NOT NULL);",
    )
    .unwrap();
    let mut master = Vec::new();
    rmpv::encode::write_value(
        &mut master,
        &Value::Array(vec![
            Value::Array(vec![Value::from("raidEventStoryId")]),
            Value::Array(vec![Value::from("402")]),
            Value::Array(vec![Value::from("501")]),
        ]),
    )
    .unwrap();
    db.execute("INSERT INTO master_cache VALUES('raesm',?1)", [master])
        .unwrap();
    db
}

fn contract() -> serde_json::Value {
    json!({
        "/api/RaidEventStoryProgressFetch": {
            "fields": {
                "datas": { "type": "array" },
                "header": {
                    "fields": [
                        "raidEventStoryProgressUniqueId",
                        "ownerUniqueId",
                        "raidEventStoryId",
                        "clearCount"
                    ]
                }
            }
        }
    })
}

#[test]
fn fetch_is_empty_without_creating_storage_then_returns_player_scoped_persisted_rows() {
    let mut db = database();
    let empty = event_story::fetch_progress(&db, &contract(), 11).unwrap();
    assert!(empty["datas"].as_array().unwrap().is_empty());
    let exists: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='raid_event_story_progress_records'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(exists, 0);

    event_story::set_progress_count(&mut db, 11, 501, 1).unwrap();
    event_story::set_progress_count(&mut db, 11, 402, 3).unwrap();
    event_story::set_progress_count(&mut db, 22, 501, 2).unwrap();
    event_story::set_progress_count(&mut db, 11, 501, 2).unwrap();
    event_story::set_progress_count(&mut db, 11, 501, 1).unwrap();

    let result = event_story::fetch_progress(&db, &contract(), 11).unwrap();
    assert_eq!(
        result["header"]
            .as_array()
            .unwrap()
            .iter()
            .map(Value::as_str)
            .collect::<Vec<_>>(),
        vec![
            Some("raidEventStoryProgressUniqueId"),
            Some("ownerUniqueId"),
            Some("raidEventStoryId"),
            Some("clearCount"),
        ]
    );
    let rows = result["datas"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][1].as_str(), Some("11"));
    assert_eq!(rows[0][2].as_str(), Some("402"));
    assert_eq!(rows[0][3].as_str(), Some("3"));
    assert_eq!(rows[1][2].as_str(), Some("501"));
    assert_eq!(rows[1][3].as_str(), Some("2"));
    assert_eq!(
        event_story::fetch_progress(&db, &contract(), 22).unwrap()["datas"][0][3].as_str(),
        Some("2")
    );
}

#[test]
fn rejects_invalid_values_without_persisting() {
    let mut db = database();
    for (player, story, count) in [
        (0, 501, 1),
        (11, 0, 1),
        (11, i32::MAX as i64 + 1, 1),
        (11, 501, -1),
        (11, 501, i32::MAX as i64 + 1),
    ] {
        assert!(event_story::set_progress_count(&mut db, player, story, count).is_err());
    }
    assert!(
        event_story::fetch_progress(&db, &contract(), 11).unwrap()["datas"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn rejects_unknown_story_id_without_persisting() {
    let mut db = database();
    assert!(event_story::set_progress_count(&mut db, 11, 503, 1).is_err());
    assert!(
        event_story::fetch_progress(&db, &contract(), 11).unwrap()["datas"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn rejects_contract_header_mismatch() {
    let db = database();
    let mut schema = contract();
    schema["/api/RaidEventStoryProgressFetch"]["fields"]["header"]["fields"][0] = json!("wrong");
    assert!(event_story::fetch_progress(&db, &schema, 11).is_err());
}
