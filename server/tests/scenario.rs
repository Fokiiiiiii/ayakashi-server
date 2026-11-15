#[path = "../src/scenario.rs"]
mod scenario;

use rmpv::Value;
use rusqlite::Connection;
use serde_json::json;

fn database() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys=ON;
         CREATE TABLE players(id INTEGER PRIMARY KEY);
         INSERT INTO players VALUES(11),(22);
         CREATE TABLE scenario_read_records (
            record_unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
            owner_unique_id INTEGER NOT NULL,
            adventure_id INTEGER NOT NULL,
            play_count INTEGER NOT NULL CHECK(play_count >= 0),
            skip_count INTEGER NOT NULL CHECK(skip_count >= 0),
            last_read_time INTEGER NOT NULL,
            UNIQUE(owner_unique_id, adventure_id)
        );",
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
            Value::Array(vec![Value::from("haremId")]),
            Value::Array(vec![Value::from("100011")]),
            Value::Array(vec![Value::from("100012")]),
        ]),
    )
    .unwrap();
    db.execute("INSERT INTO master_cache VALUES('ham',?1)", [master])
        .unwrap();
    db
}

fn contract() -> serde_json::Value {
    json!({
        "/api/ScenarioReadRecordFetch": {
            "fields": {
                "header": {
                    "fields": [
                        "recordUniqueId",
                        "ownerUniqueId",
                        "adventureId",
                        "playCount",
                        "skipCount",
                        "lastReadTime"
                    ]
                }
            }
        }
    })
}

fn harem_contract() -> serde_json::Value {
    json!({
        "/api/HaremBrowseListFetch": {
            "fields": {
                "datas": { "type": "array" },
                "header": {
                    "fields": [
                        "haremBrowseUniqueId",
                        "ownerUniqueId",
                        "haremId",
                        "browseCount"
                    ]
                }
            }
        }
    })
}

#[test]
fn persists_per_player_records_and_fetches_typed_rows() {
    let mut db = database();
    scenario::record_read(&mut db, 11, 801, false, 1).unwrap();
    scenario::record_read(&mut db, 11, 802, true, 1).unwrap();
    scenario::record_read(&mut db, 22, 801, true, 2).unwrap();

    let first = scenario::fetch_records(&db, &contract(), 11).unwrap();
    let header = first["header"].as_array().unwrap();
    assert_eq!(header[0].as_str(), Some("recordUniqueId"));
    assert_eq!(first["datas"].as_array().unwrap().len(), 2);
    let row = &first["datas"][1];
    assert_eq!(row.as_array().unwrap().len(), 6);
    assert_eq!(row[1].as_str(), Some("11"));
    assert_eq!(row[2].as_str(), Some("802"));
    assert_eq!(row[3].as_str(), Some("1"));
    assert_eq!(row[4].as_str(), Some("1"));
    assert!(row[5].as_i64().is_some());
    assert!(row[5].as_i64().unwrap() > 0);

    let second = scenario::fetch_records(&db, &contract(), 22).unwrap();
    assert_eq!(second["datas"].as_array().unwrap().len(), 1);
    assert_eq!(second["datas"][0][2].as_str(), Some("801"));
}

#[test]
fn duplicate_and_out_of_order_reports_do_not_double_count() {
    let mut db = database();
    scenario::record_read(&mut db, 11, 801, true, 2).unwrap();
    scenario::record_read(&mut db, 11, 801, true, 2).unwrap();
    scenario::record_read(&mut db, 11, 801, true, 1).unwrap();
    scenario::record_read(&mut db, 11, 801, false, 3).unwrap();

    let row = scenario::fetch_records(&db, &contract(), 11).unwrap()["datas"][0].clone();
    assert_eq!(row[3].as_str(), Some("3"));
    assert_eq!(row[4].as_str(), Some("1"));
}

#[test]
fn rejects_invalid_bounds_without_writing() {
    let mut db = database();
    for (player, adventure, play_number) in [
        (0, 801, 1),
        (11, 0, 1),
        (11, i32::MAX as i64 + 1, 1),
        (11, 801, 0),
        (11, 801, i32::MAX as i64 + 1),
    ] {
        assert!(scenario::record_read(&mut db, player, adventure, false, play_number).is_err());
    }
    assert!(
        scenario::fetch_records(&db, &contract(), 11).unwrap()["datas"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn accepts_i32_max_adventure_and_play_number() {
    let mut db = database();
    scenario::record_read(&mut db, 11, i32::MAX as i64, false, i32::MAX as i64).unwrap();
    let row = scenario::fetch_records(&db, &contract(), 11).unwrap()["datas"][0].clone();
    assert_eq!(row[2].as_str(), Some("2147483647"));
    assert_eq!(row[3].as_str(), Some("2147483647"));
}

#[test]
fn rejects_contract_header_mismatch() {
    let db = database();
    let mut schema = contract();
    schema["/api/ScenarioReadRecordFetch"]["fields"]["header"]["fields"][0] = json!("wrong");
    assert!(scenario::fetch_records(&db, &schema, 11).is_err());
}

#[test]
fn harem_browse_persists_per_player_and_ignores_retries_and_old_numbers() {
    let mut db = database();
    let empty = scenario::fetch_harem_browse_records(&db, &harem_contract(), 11).unwrap();
    assert!(empty["datas"].as_array().unwrap().is_empty());
    let table_count: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='harem_browse_records'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(table_count, 0);

    for number in [2, 2, 1, 3] {
        scenario::record_harem_browse(&mut db, 11, 100011, number).unwrap();
    }
    scenario::record_harem_browse(&mut db, 11, 100012, 0).unwrap();
    scenario::record_harem_browse(&mut db, 22, 100011, 2).unwrap();

    assert!(scenario::record_harem_browse(&mut db, 11, 0, 1).is_err());
    assert!(scenario::record_harem_browse(&mut db, 11, 501, 1).is_err());
    assert!(scenario::record_harem_browse(&mut db, 11, 100011, -1).is_err());
    assert!(scenario::record_harem_browse(&mut db, 11, 100011, i32::MAX as i64 + 1).is_err());

    let first = scenario::fetch_harem_browse_records(&db, &harem_contract(), 11).unwrap();
    assert_eq!(
        first["header"]
            .as_array()
            .unwrap()
            .iter()
            .map(Value::as_str)
            .collect::<Vec<_>>(),
        vec![
            Some("haremBrowseUniqueId"),
            Some("ownerUniqueId"),
            Some("haremId"),
            Some("browseCount"),
        ]
    );
    let rows = first["datas"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][1].as_str(), Some("11"));
    assert_eq!(rows[0][2].as_str(), Some("100011"));
    assert_eq!(rows[0][3].as_str(), Some("3"));
    assert_eq!(rows[1][2].as_str(), Some("100012"));
    assert_eq!(rows[1][3].as_str(), Some("0"));
    assert!(rows[0][0].as_str().unwrap().parse::<i64>().unwrap() > 0);

    let second = scenario::fetch_harem_browse_records(&db, &harem_contract(), 22).unwrap();
    assert_eq!(second["datas"].as_array().unwrap().len(), 1);
    assert_eq!(second["datas"][0][2].as_str(), Some("100011"));
    assert_eq!(second["datas"][0][3].as_str(), Some("2"));
}

#[test]
fn harem_browse_fetch_rejects_contract_header_mismatch() {
    let db = database();
    let mut schema = harem_contract();
    schema["/api/HaremBrowseListFetch"]["fields"]["header"]["fields"][0] = json!("unexpected");
    assert!(scenario::fetch_harem_browse_records(&db, &schema, 11).is_err());
}
