use ayakashi_re::{game::Game, unpack_binary, unpack_text};
use rmpv::{decode::read_value, encode::write_value, Value};
use rusqlite::{Connection, OpenFlags};
use std::io::Cursor;

const MASTER_VERSION: i64 = 34;

fn setup(master_data_source: bool, name: &str) -> (Game, Connection, Vec<u8>, Vec<u8>) {
    let uri = format!("file:unlock_api_{name}?mode=memory&cache=shared");
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(&uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE master_versions(master_data_type INTEGER PRIMARY KEY, version_code INTEGER NOT NULL);
         CREATE TABLE master_data(master_data_type INTEGER PRIMARY KEY, records_messagepack BLOB NOT NULL, version_code INTEGER NOT NULL);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB, version_code INTEGER);
         CREATE TABLE players(
             id INTEGER PRIMARY KEY,
             name TEXT NOT NULL,
             tutorial_step INTEGER NOT NULL DEFAULT 10000,
             name_change_count INTEGER NOT NULL DEFAULT 0,
             owner_status INTEGER NOT NULL DEFAULT 0,
             selected_background_id INTEGER NOT NULL DEFAULT 1,
             last_played_episode INTEGER NOT NULL DEFAULT 0,
             ap INTEGER NOT NULL DEFAULT 20,
             max_ap INTEGER NOT NULL DEFAULT 20,
             ap_updated_at INTEGER NOT NULL DEFAULT 0,
             free_stones INTEGER NOT NULL DEFAULT 999999999,
             game_money INTEGER NOT NULL DEFAULT 999999999,
             signature_id TEXT NOT NULL UNIQUE,
             cipher_token BLOB NOT NULL,
             login_session TEXT NOT NULL
         );
         CREATE TABLE units(id INTEGER PRIMARY KEY, player_id INTEGER, unit_id INTEGER, level INTEGER);
         CREATE TABLE parties(id INTEGER PRIMARY KEY, player_id INTEGER, name TEXT, category INTEGER, unit_id INTEGER);
         INSERT INTO master_versions VALUES (21, 34), (17, 42);",
    )
    .unwrap();

    let original = Value::Array(vec![
        Value::Array(vec![
            "mainQuestEpisodeId".into(),
            "clearMainQuestEpisode1".into(),
            "clearMainQuestEpisode2".into(),
            "name".into(),
        ]),
        Value::Array(vec!["101".into(), "0".into(), "0".into(), "opening".into()]),
        Value::Array(vec![
            "102".into(),
            "101".into(),
            "101".into(),
            "chapter one".into(),
        ]),
    ]);
    let mut master_bytes = Vec::new();
    write_value(&mut master_bytes, &original).unwrap();
    if master_data_source {
        db.execute(
            "INSERT INTO master_data VALUES (21, ?1, ?2)",
            rusqlite::params![master_bytes, MASTER_VERSION],
        )
        .unwrap();
    } else {
        db.execute(
            "INSERT INTO master_cache VALUES ('maqem', ?1, ?2)",
            rusqlite::params![master_bytes, MASTER_VERSION],
        )
        .unwrap();
    }

    let inspect = Connection::open_with_flags(&uri, flags).unwrap();
    let token = vec![0x2a; 48];
    let game = Game::new(db, token.clone()).unwrap();
    (game, inspect, token, master_bytes)
}

fn request(value: Value) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_value(&mut bytes, &value).unwrap();
    bytes
}

fn api_value(game: &Game, token: &[u8], path: &str, request: &[u8]) -> Value {
    let response = game.dispatch(path, request).unwrap();
    let body = if path == "/api/MasterDataDownload" {
        let fields: std::collections::HashMap<String, String> =
            serde_urlencoded::from_bytes(&response.body).unwrap();
        unpack_text(token, &fields["d"], &fields["h"]).unwrap()
    } else {
        unpack_binary(token, &response.body).unwrap()
    };
    read_value(&mut Cursor::new(body)).unwrap()
}

fn assert_master_source(master_data_source: bool) {
    let case = if master_data_source {
        "master_data"
    } else {
        "master_cache"
    };
    let (game, inspect, token, original) = setup(master_data_source, case);

    let master_map: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/master-map.json")).unwrap();
    assert_eq!(master_map["21"]["cache"].as_str(), Some("maqem"));
    assert_eq!(master_map["21"]["version_match"].as_bool(), Some(true));

    let versions = api_value(
        &game,
        &token,
        "/api/MasterDataVersionCheck",
        &request(Value::Map(Vec::new())),
    );
    let versions = versions["datas"].as_array().unwrap();
    let episode_version = versions
        .iter()
        .find(|row| row[0].as_str() == Some("21"))
        .unwrap();
    assert_eq!(episode_version[1].as_str(), Some("35"));
    let other_version = versions
        .iter()
        .find(|row| row[0].as_str() == Some("17"))
        .unwrap();
    assert_eq!(other_version[1].as_str(), Some("42"));

    let downloaded = api_value(
        &game,
        &token,
        "/api/MasterDataDownload",
        &request(Value::Map(vec![(
            Value::from("masterDataType"),
            Value::from(21),
        )])),
    );
    assert_eq!(
        downloaded["records"],
        Value::Array(vec![
            Value::Array(vec![
                "mainQuestEpisodeId".into(),
                "clearMainQuestEpisode1".into(),
                "clearMainQuestEpisode2".into(),
                "name".into(),
            ]),
            Value::Array(vec!["101".into(), "0".into(), "0".into(), "opening".into()]),
            Value::Array(vec![
                "102".into(),
                "0".into(),
                "0".into(),
                "chapter one".into()
            ]),
        ])
    );

    let stored: Vec<u8> = if master_data_source {
        inspect
            .query_row(
                "SELECT records_messagepack FROM master_data WHERE master_data_type=21",
                [],
                |row| row.get(0),
            )
            .unwrap()
    } else {
        inspect
            .query_row(
                "SELECT records_messagepack FROM master_cache WHERE name='maqem'",
                [],
                |row| row.get(0),
            )
            .unwrap()
    };
    assert_eq!(stored, original);

    let stored_version: i64 = inspect
        .query_row(
            "SELECT version_code FROM master_versions WHERE master_data_type=21",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored_version, MASTER_VERSION);
}

#[test]
fn game_routes_unlock_response_for_both_master_sources_without_writing_master_data() {
    assert_master_source(true);
    assert_master_source(false);
}
