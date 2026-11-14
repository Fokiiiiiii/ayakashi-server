use ayakashi_re::{game::Game, unpack_binary, unpack_text};
use rmpv::{decode::read_value, encode::write_value, Value};
use rusqlite::Connection;
use std::io::Cursor;

#[test]
fn version_response_is_generated_from_current_database() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE master_versions(master_data_type INTEGER PRIMARY KEY, version_code INTEGER NOT NULL);
                      CREATE TABLE master_data(master_data_type INTEGER PRIMARY KEY, records_messagepack BLOB NOT NULL, version_code INTEGER NOT NULL);
                      CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB,version_code INTEGER);
                      CREATE TABLE players(id INTEGER PRIMARY KEY, name TEXT NOT NULL, tutorial_step INTEGER NOT NULL DEFAULT 10000, name_change_count INTEGER NOT NULL DEFAULT 0, owner_status INTEGER NOT NULL DEFAULT 0, ap INTEGER NOT NULL DEFAULT 20, max_ap INTEGER NOT NULL DEFAULT 20, ap_updated_at INTEGER NOT NULL DEFAULT 0, signature_id TEXT NOT NULL, cipher_token BLOB NOT NULL, login_session TEXT NOT NULL);
                      CREATE TABLE player_aliases(player_id INTEGER,alias_id INTEGER,amount INTEGER,looked INTEGER DEFAULT 0,PRIMARY KEY(player_id,alias_id));
                      CREATE TABLE player_features(player_id INTEGER,feature TEXT,value BLOB,PRIMARY KEY(player_id,feature));
                      CREATE TABLE mission_progress(player_id INTEGER,mission_id INTEGER,progress_rate REAL,PRIMARY KEY(player_id,mission_id));
                      CREATE TABLE units(id INTEGER PRIMARY KEY,player_id INTEGER,unit_id INTEGER,level INTEGER);
                      CREATE TABLE parties(id INTEGER PRIMARY KEY,player_id INTEGER,name TEXT,category INTEGER,unit_id INTEGER);
                      INSERT INTO master_versions VALUES (17, 42); INSERT INTO master_versions VALUES (1, 7);").unwrap();
    let mut master = Vec::new();
    write_value(
        &mut master,
        &Value::Array(vec![
            Value::Array(vec![Value::from("unitId")]),
            Value::Array(vec![Value::from("10001")]),
        ]),
    )
    .unwrap();
    db.execute(
        "INSERT INTO master_cache(name,records_messagepack,version_code) VALUES ('unm',?1,7)",
        [&master],
    )
    .unwrap();
    let token: Vec<u8> = (0..48).collect();
    let game = Game::new(db, token.clone()).unwrap();
    let mut request = Vec::new();
    write_value(&mut request, &Value::Map(vec![])).unwrap();
    let response = game
        .dispatch("/api/MasterDataVersionCheck", &request)
        .unwrap();
    let plaintext = unpack_binary(&token, &response.body).unwrap();
    let result = read_value(&mut Cursor::new(plaintext)).unwrap();
    assert_eq!(result["datas"][1][0].as_str(), Some("17"));
    assert_eq!(result["datas"][1][1].as_str(), Some("42"));
    let mut master_request = Vec::new();
    write_value(
        &mut master_request,
        &Value::Map(vec![(Value::from("masterDataType"), Value::from(1))]),
    )
    .unwrap();
    let master_response = game
        .dispatch("/api/MasterDataDownload", &master_request)
        .unwrap();
    let master_params: std::collections::HashMap<String, String> =
        serde_urlencoded::from_bytes(&master_response.body).unwrap();
    let decoded = unpack_text(&token, &master_params["d"], &master_params["h"]).unwrap();
    let decoded = read_value(&mut Cursor::new(decoded)).unwrap();
    assert_eq!(decoded["records"][1][0].as_str(), Some("10001"));
    let startup = game.dispatch("/api/OwnerStartup", &request).unwrap();
    let params: std::collections::HashMap<String, String> =
        serde_urlencoded::from_bytes(&startup.body).unwrap();
    let plain = unpack_text(&token, &params["d"], &params["h"]).unwrap();
    let owner = read_value(&mut Cursor::new(plain)).unwrap();
    assert_eq!(owner["data"]["ownerUniqueId"].as_str(), Some("1"));
    assert_eq!(owner["data"]["cipherToken"].as_str().unwrap().len(), 96);
    let signature = owner["data"]["userSignatureId"].as_str().unwrap();
    let session = owner["data"]["loginSessionToken"].as_str().unwrap();
    let (guest_token, _) = game.credentials(signature).unwrap();
    let guest_request = Value::Map(vec![
        (Value::from("loginSessionToken"), Value::from(session)),
        (Value::from("supportDataFormat"), Value::from(2)),
    ]);
    let mut guest_bytes = Vec::new();
    write_value(&mut guest_bytes, &guest_request).unwrap();
    let record = game
        .dispatch_guest("/api/OwnerRecordInfoFetch", &guest_bytes, signature)
        .unwrap();
    let plain = unpack_binary(&guest_token, &record.body).unwrap();
    let record = read_value(&mut Cursor::new(plain)).unwrap();
    assert_eq!(record["data"]["tutorialStep"].as_str(), Some("10000"));
    let units = game
        .dispatch_guest("/api/UnitListFetch", &guest_bytes, signature)
        .unwrap();
    let plain = unpack_binary(&guest_token, &units.body).unwrap();
    let units = read_value(&mut Cursor::new(plain)).unwrap();
    assert_eq!(units["datas"].as_array().unwrap().len(), 1);
    assert!(game
        .dispatch_guest("/api/OwnerInfoFetch", &request, signature)
        .is_err());
    let update = Value::Map(vec![
        (Value::from("loginSessionToken"), Value::from(session)),
        (Value::from("supportDataFormat"), Value::from(2)),
        (Value::from("encodedBinary"), Value::Binary(vec![1, 2, 3])),
    ]);
    let mut update_bytes = Vec::new();
    write_value(&mut update_bytes, &update).unwrap();
    game.dispatch_guest(
        "/api/MissionSituationSaveInfoUpdate",
        &update_bytes,
        signature,
    )
    .unwrap();
    let saved = game
        .dispatch_guest(
            "/api/MissionSituationSaveInfoFetch",
            &guest_bytes,
            signature,
        )
        .unwrap();
    let saved = read_value(&mut Cursor::new(
        unpack_binary(&guest_token, &saved.body).unwrap(),
    ))
    .unwrap();
    assert_eq!(saved["data"]["encodedBinary"].as_str(), Some("AQID"));
    game.dispatch_guest("/api/ApFlowerPersonalEntry", &guest_bytes, signature)
        .unwrap();
    let flower = game
        .dispatch_guest("/api/ApFlowerPersonalInfoFetch", &guest_bytes, signature)
        .unwrap();
    let flower = read_value(&mut Cursor::new(
        unpack_binary(&guest_token, &flower.body).unwrap(),
    ))
    .unwrap();
    assert_eq!(flower["data"]["personalUniqueId"].as_str(), Some("1"));
    let mission = Value::Map(vec![
        (Value::from("loginSessionToken"), Value::from(session)),
        (Value::from("supportDataFormat"), Value::from(2)),
        (
            Value::from("missionIds"),
            Value::Array(vec![Value::from(42)]),
        ),
        (
            Value::from("progressRates"),
            Value::Array(vec![Value::F32(0.5)]),
        ),
    ]);
    let mut mission_bytes = Vec::new();
    write_value(&mut mission_bytes, &mission).unwrap();
    game.dispatch_guest("/api/MissionProgressUpdate", &mission_bytes, signature)
        .unwrap();
    let result = game
        .dispatch_guest("/api/MissionProgressListFetch", &guest_bytes, signature)
        .unwrap();
    let result = read_value(&mut Cursor::new(
        unpack_binary(&guest_token, &result.body).unwrap(),
    ))
    .unwrap();
    assert_eq!(result["datas"][0][2].as_str(), Some("42"));
    assert_eq!(result["datas"][0][5].as_str(), Some("0.5"));
    let rename = Value::Map(vec![
        (Value::from("loginSessionToken"), Value::from(session)),
        (Value::from("supportDataFormat"), Value::from(2)),
        (Value::from("userName"), Value::from("Local")),
    ]);
    let mut rename_bytes = Vec::new();
    write_value(&mut rename_bytes, &rename).unwrap();
    game.dispatch_guest("/api/UserNameChange", &rename_bytes, signature)
        .unwrap();
    let owner = game
        .dispatch_guest("/api/OwnerInfoFetch", &guest_bytes, signature)
        .unwrap();
    let owner = read_value(&mut Cursor::new(
        unpack_binary(&guest_token, &owner.body).unwrap(),
    ))
    .unwrap();
    assert_eq!(owner["data"]["userName"].as_str(), Some("Local"));
    let skip = Value::Map(vec![
        (Value::from("loginSessionToken"), Value::from(session)),
        (Value::from("supportDataFormat"), Value::from(2)),
        (Value::from("todayVisualIdCsv"), Value::from("1,2")),
    ]);
    let mut skip_bytes = Vec::new();
    write_value(&mut skip_bytes, &skip).unwrap();
    game.dispatch_guest(
        "/api/InformationVisualSkipTargetsUpdate",
        &skip_bytes,
        signature,
    )
    .unwrap();
    let owner = game
        .dispatch_guest("/api/OwnerRecordInfoFetch", &guest_bytes, signature)
        .unwrap();
    let owner = read_value(&mut Cursor::new(
        unpack_binary(&guest_token, &owner.body).unwrap(),
    ))
    .unwrap();
    assert_eq!(
        owner["data"]["todaySkipInformationVisualIdCsv"].as_str(),
        Some("1,2")
    );
    assert_eq!(owner["data"]["userNameChangeCount"].as_str(), Some("1"));
    let guild = game
        .dispatch_guest("/api/GuildBattlePersonalInfoFetch", &guest_bytes, signature)
        .unwrap();
    let guild = read_value(&mut Cursor::new(
        unpack_binary(&guest_token, &guild.body).unwrap(),
    ))
    .unwrap();
    assert!(guild["data"].as_array().unwrap().is_empty());
    let alias = Value::Map(vec![
        (Value::from("loginSessionToken"), Value::from(session)),
        (Value::from("supportDataFormat"), Value::from(2)),
        (Value::from("aliasIds"), Value::Array(vec![Value::from(5)])),
        (
            Value::from("addAmounts"),
            Value::Array(vec![Value::from(2)]),
        ),
    ]);
    let mut alias_bytes = Vec::new();
    write_value(&mut alias_bytes, &alias).unwrap();
    game.dispatch_guest("/api/AliasObtain", &alias_bytes, signature)
        .unwrap();
    let aliases = game
        .dispatch_guest("/api/AliasListFetch", &guest_bytes, signature)
        .unwrap();
    let aliases = read_value(&mut Cursor::new(
        unpack_binary(&guest_token, &aliases.body).unwrap(),
    ))
    .unwrap();
    assert_eq!(aliases["datas"][0][2].as_str(), Some("5"));
    assert_eq!(aliases["datas"][0][3].as_str(), Some("2"));
    assert!(game.dispatch("/api/Unimplemented", &request).is_err());
}
