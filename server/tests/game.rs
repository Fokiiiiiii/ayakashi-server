use ayakashi_re::{game::Game, unpack_binary, unpack_text};
use rmpv::{decode::read_value, encode::write_value, Value};
use rusqlite::Connection;
use std::io::Cursor;

fn store_master_cache(
    db: &Connection,
    name: &str,
    version: i64,
    header: &[&str],
    records: &[&[&str]],
) {
    let rows = std::iter::once(header.iter().map(|field| Value::from(*field)).collect())
        .chain(
            records
                .iter()
                .map(|row| row.iter().map(|field| Value::from(*field)).collect()),
        )
        .map(Value::Array)
        .collect();
    let mut bytes = Vec::new();
    write_value(&mut bytes, &Value::Array(rows)).unwrap();
    db.execute(
        "INSERT INTO master_cache(name,records_messagepack,version_code) VALUES(?1,?2,?3)",
        rusqlite::params![name, bytes, version],
    )
    .unwrap();
}

#[test]
fn version_response_is_generated_from_current_database() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE master_versions(master_data_type INTEGER PRIMARY KEY, version_code INTEGER NOT NULL);
                      CREATE TABLE master_data(master_data_type INTEGER PRIMARY KEY, records_messagepack BLOB NOT NULL, version_code INTEGER NOT NULL);
                      CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB,version_code INTEGER);
                      CREATE TABLE players(id INTEGER PRIMARY KEY, name TEXT NOT NULL, tutorial_step INTEGER NOT NULL DEFAULT 10000, name_change_count INTEGER NOT NULL DEFAULT 0, owner_status INTEGER NOT NULL DEFAULT 0, selected_background_id INTEGER NOT NULL DEFAULT 1, last_played_episode INTEGER NOT NULL DEFAULT 0, ap INTEGER NOT NULL DEFAULT 20, max_ap INTEGER NOT NULL DEFAULT 20, ap_updated_at INTEGER NOT NULL DEFAULT 0, signature_id TEXT NOT NULL, cipher_token BLOB NOT NULL, login_session TEXT NOT NULL);
                      CREATE TABLE player_backgrounds(id INTEGER PRIMARY KEY,player_id INTEGER,background_id INTEGER);
                      CREATE TABLE player_aliases(player_id INTEGER,alias_id INTEGER,amount INTEGER,looked INTEGER DEFAULT 0,PRIMARY KEY(player_id,alias_id));
                      CREATE TABLE player_features(player_id INTEGER,feature TEXT,value BLOB,PRIMARY KEY(player_id,feature));
                      CREATE TABLE mission_progress(player_id INTEGER,mission_id INTEGER,progress_rate REAL,PRIMARY KEY(player_id,mission_id));
                      CREATE TABLE units(id INTEGER PRIMARY KEY,player_id INTEGER,unit_id INTEGER,level INTEGER);
                      CREATE TABLE parties(id INTEGER PRIMARY KEY,player_id INTEGER,name TEXT,category INTEGER,unit_id INTEGER);
                      INSERT INTO master_versions VALUES (17, 42); INSERT INTO master_versions VALUES (1, 7);").unwrap();
    store_master_cache(
        &db,
        "unm",
        7,
        &["unitId", "unitRarityId", "potentialGroupId", "mindGroupId", "bondsBloomSettingsId"],
        &[&["10001", "5", "11", "1110", "7"]],
    );
    store_master_cache(&db, "unrm", 1, &["unitRarityId", "maxUnitLevelId"], &[&["5", "100"]]);
    store_master_cache(&db, "unlm", 1, &["unitLevelId", "needTotalExperience"], &[&["100", "4198338"]]);
    store_master_cache(&db, "reblm", 1, &["bondsLevel", "needTotalExperience"], &[&["50", "10000000"]]);
    store_master_cache(&db, "spg", 1, &["unitId", "spiritGrade"], &[&["10001", "3"]]);
    store_master_cache(&db, "mdm", 1, &["mindGroupId", "grade"], &[&["1110", "6"]]);
    store_master_cache(&db, "popm", 1, &["potentialGroupId", "potentialNodeId"], &[&["11", "901"]]);
    store_master_cache(&db, "bbsm", 1, &["settingsId", "needExperience"], &[&["7", "5000000"]]);
    let mut tutorials = Vec::new();
    write_value(
        &mut tutorials,
        &Value::Array(vec![
            Value::Array(vec![Value::from("subTutorialId")]),
            Value::Array(vec![Value::from("11")]),
            Value::Array(vec![Value::from("21")]),
        ]),
    )
    .unwrap();
    db.execute(
        "INSERT INTO master_cache(name,records_messagepack,version_code) VALUES ('sutm',?1,1)",
        [&tutorials],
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
    let scenario_report = |play_number: i64, skipped: bool| {
        Value::Map(vec![
            (Value::from("loginSessionToken"), Value::from(session)),
            (Value::from("supportDataFormat"), Value::from(2)),
            (Value::from("adventureId"), Value::from(801)),
            (Value::from("skipped"), Value::from(skipped)),
            (Value::from("playNumber"), Value::from(play_number)),
        ])
    };
    for (play_number, skipped) in [(1, true), (1, true), (2, false)] {
        let mut bytes = Vec::new();
        write_value(&mut bytes, &scenario_report(play_number, skipped)).unwrap();
        game.dispatch_guest("/api/ScenarioRead", &bytes, signature)
            .unwrap();
    }
    let mut invalid_scenario = Vec::new();
    write_value(
        &mut invalid_scenario,
        &Value::Map(vec![
            (Value::from("loginSessionToken"), Value::from(session)),
            (Value::from("supportDataFormat"), Value::from(2)),
            (Value::from("adventureId"), Value::from(801)),
            (Value::from("skipped"), Value::from(1)),
            (Value::from("playNumber"), Value::from(3)),
        ]),
    )
    .unwrap();
    assert!(game
        .dispatch_guest("/api/ScenarioRead", &invalid_scenario, signature)
        .is_err());
    let records = game
        .dispatch_guest("/api/ScenarioReadRecordFetch", &guest_bytes, signature)
        .unwrap();
    let records = read_value(&mut Cursor::new(
        unpack_binary(&guest_token, &records.body).unwrap(),
    ))
    .unwrap();
    assert_eq!(records["header"][0].as_str(), Some("recordUniqueId"));
    assert_eq!(records["datas"].as_array().unwrap().len(), 1);
    assert_eq!(records["datas"][0][1].as_str(), Some("1"));
    assert_eq!(records["datas"][0][2].as_str(), Some("801"));
    assert_eq!(records["datas"][0][3].as_str(), Some("2"));
    assert_eq!(records["datas"][0][4].as_str(), Some("1"));

    let record = game
        .dispatch_guest("/api/OwnerRecordInfoFetch", &guest_bytes, signature)
        .unwrap();
    let plain = unpack_binary(&guest_token, &record.body).unwrap();
    let record = read_value(&mut Cursor::new(plain)).unwrap();
    assert_eq!(record["data"]["tutorialStep"].as_str(), Some("10000"));
    assert_eq!(
        record["data"]["readSubTutorialIdCsv"].as_str(),
        Some("11,21")
    );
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
    assert_eq!(
        owner["data"]["freePaymentStoneCount"].as_str(),
        Some("999999999")
    );
    assert_eq!(owner["data"]["gameMoneyCount"].as_str(), Some("999999999"));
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
    let scene = Value::Map(vec![
        (Value::from("loginSessionToken"), Value::from(session)),
        (Value::from("supportDataFormat"), Value::from(2)),
        (Value::from("newSceneIdCsv"), Value::from("9,4,9")),
    ]);
    let mut scene_bytes = Vec::new();
    write_value(&mut scene_bytes, &scene).unwrap();
    game.dispatch_guest("/api/MissionSceneChangeUpdate", &scene_bytes, signature)
        .unwrap();
    let record = game
        .dispatch_guest("/api/OwnerRecordInfoFetch", &guest_bytes, signature)
        .unwrap();
    let record = read_value(&mut Cursor::new(
        unpack_binary(&guest_token, &record.body).unwrap(),
    ))
    .unwrap();
    assert_eq!(
        record["data"]["sceneChangeSceneIdCsv"].as_str(),
        Some("4,9")
    );
    assert!(game.dispatch("/api/Unimplemented", &request).is_err());
}


#[test]
fn sort_settings_update_persists_exact_payload_per_authenticated_player() {
    use rusqlite::OpenFlags;

    let uri = "file:sort_settings_save_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY, signature_id TEXT NOT NULL UNIQUE,
             cipher_token BLOB NOT NULL, login_session TEXT NOT NULL);
         CREATE TABLE player_features(player_id INTEGER NOT NULL, feature TEXT NOT NULL,
             value BLOB, PRIMARY KEY(player_id,feature));
         INSERT INTO players VALUES(1,'sig-1',zeroblob(48),'session-1');
         INSERT INTO players VALUES(2,'sig-2',zeroblob(48),'session-2');
         INSERT INTO players VALUES(3,'sig-3',zeroblob(48),'session-3');
         INSERT INTO player_features VALUES(1,'mission_situation',X'ABCD');",
    )
    .unwrap();
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let token = vec![7; 48];
    let game = Game::new(db, token.clone()).unwrap();
    let call = |path: &str, signature: &str, session: &str, extra: Option<(&str, Value)>| {
        let mut fields = vec![
            (Value::from("loginSessionToken"), Value::from(session)),
            (Value::from("supportDataFormat"), Value::from(2)),
        ];
        if let Some((key, value)) = extra {
            fields.push((Value::from(key), value));
        }
        let mut request = Vec::new();
        write_value(&mut request, &Value::Map(fields)).unwrap();
        let response = game.dispatch_guest(path, &request, signature)?;
        let (reply_token, _) = game.credentials(signature)?;
        let plaintext = unpack_binary(&reply_token, &response.body).map_err(str::to_owned)?;
        Ok::<Value, String>(read_value(&mut Cursor::new(plaintext)).unwrap())
    };

    assert_eq!(
        call(
            "/api/SortSettingsSaveInfoUpdate",
            "sig-1",
            "session-1",
            Some(("encodedBinary", Value::Binary(vec![1, 2, 3]))),
        )
        .unwrap(),
        Value::Map(Vec::new())
    );
    call(
        "/api/SortSettingsSaveInfoUpdate",
        "sig-2",
        "session-2",
        Some(("encodedBinary", Value::Binary(vec![9, 8]))),
    )
    .unwrap();

    let first = call(
        "/api/SortSettingsSaveInfoFetch",
        "sig-1",
        "session-1",
        None,
    )
    .unwrap();
    assert_eq!(first["data"]["encodedBinary"].as_str(), Some("AQID"));
    assert_eq!(first["data"]["ownerUniqueId"].as_str(), Some("1"));
    assert_eq!(first["data"]["sortSettingsSaveUniqueId"].as_str(), Some("1"));
    let second = call(
        "/api/SortSettingsSaveInfoFetch",
        "sig-2",
        "session-2",
        None,
    )
    .unwrap();
    assert_eq!(second["data"]["encodedBinary"].as_str(), Some("CQg."));
    assert_eq!(second["data"]["ownerUniqueId"].as_str(), Some("2"));
    let empty = call(
        "/api/SortSettingsSaveInfoFetch",
        "sig-3",
        "session-3",
        None,
    )
    .unwrap();
    assert_eq!(empty["data"]["encodedBinary"].as_str(), Some(""));
    assert_eq!(empty["data"]["ownerUniqueId"].as_str(), Some("3"));
    assert_eq!(empty["data"]["sortSettingsSaveUniqueId"].as_str(), Some("0"));

    assert!(call(
        "/api/SortSettingsSaveInfoUpdate",
        "sig-1",
        "session-1",
        Some(("encodedBinary", Value::from("not a binary"))),
    )
    .is_err());
    let preserved = call(
        "/api/SortSettingsSaveInfoFetch",
        "sig-1",
        "session-1",
        None,
    )
    .unwrap();
    assert_eq!(preserved["data"]["encodedBinary"].as_str(), Some("AQID"));
    let unrelated: Vec<u8> = inspect
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='mission_situation'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(unrelated, vec![0xab, 0xcd]);
}


#[test]
fn settings_change_fetch_routes_accept_common_metadata_and_isolate_players() {
    use rusqlite::OpenFlags;

    let uri = "file:settings_change_fetch_players_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY, signature_id TEXT NOT NULL UNIQUE,
             cipher_token BLOB NOT NULL, login_session TEXT NOT NULL);
         CREATE TABLE player_features(player_id INTEGER NOT NULL, feature TEXT NOT NULL,
             value BLOB, PRIMARY KEY(player_id,feature));
         INSERT INTO players VALUES(1,'settings-sig-1',zeroblob(48),'settings-session-1');
         INSERT INTO players VALUES(2,'settings-sig-2',zeroblob(48),'settings-session-2');",
    )
    .unwrap();
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![5; 48]).unwrap();
    let call = |path: &str, signature: &str, session: &str, settings: Vec<(&str, Value)>| {
        let mut fields = vec![
            (Value::from("loginSessionToken"), Value::from(session)),
            (Value::from("supportDataFormat"), Value::from(2)),
            (Value::from("platformType"), Value::from("1")),
            (Value::from("ipAddress"), Value::from("127.0.0.1")),
            (Value::from("fetchPolicy"), Value::from(0)),
        ];
        fields.extend(
            settings
                .into_iter()
                .map(|(key, value)| (Value::from(key), value)),
        );
        let mut request = Vec::new();
        write_value(&mut request, &Value::Map(fields)).unwrap();
        let response = game.dispatch_guest(path, &request, signature)?;
        let (reply_token, _) = game.credentials(signature)?;
        let plaintext = unpack_binary(&reply_token, &response.body).map_err(str::to_owned)?;
        Ok::<Value, String>(read_value(&mut Cursor::new(plaintext)).unwrap())
    };

    assert_eq!(
        call(
            "/api/SettingsChange",
            "settings-sig-1",
            "settings-session-1",
            vec![
                ("soundEnabled", Value::Boolean(true)),
                ("bgmVolume", Value::F32(0.75)),
                ("seVolume", Value::F32(0.5)),
                ("voiceVolume", Value::F32(0.25)),
                ("disabledAdvControlStatus", Value::from(4)),
                ("advWindowOpacity", Value::from(70)),
            ],
        )
        .unwrap(),
        Value::Map(Vec::new())
    );
    call(
        "/api/SettingsChange",
        "settings-sig-2",
        "settings-session-2",
        vec![
            ("soundEnabled", Value::Boolean(false)),
            ("bgmVolume", Value::F32(0.2)),
        ],
    )
    .unwrap();

    let first = call(
        "/api/SettingsFetch",
        "settings-sig-1",
        "settings-session-1",
        Vec::new(),
    )
    .unwrap();
    assert_eq!(first["data"]["ownerUniqueId"].as_str(), Some("1"));
    assert_eq!(first["data"]["soundEnabled"].as_str(), Some("1"));
    assert_eq!(first["data"]["bgmVolume"].as_str(), Some("0.75"));
    assert_eq!(first["data"]["seVolume"].as_str(), Some("0.5"));
    assert_eq!(first["data"]["voiceVolume"].as_str(), Some("0.25"));
    assert_eq!(first["data"]["advWindowOpacity"].as_str(), Some("70"));
    assert_eq!(first["data"]["advControlStatus"].as_str(), Some("4"));

    let second = call(
        "/api/SettingsFetch",
        "settings-sig-2",
        "settings-session-2",
        Vec::new(),
    )
    .unwrap();
    assert_eq!(second["data"]["ownerUniqueId"].as_str(), Some("2"));
    assert_eq!(second["data"]["soundEnabled"].as_str(), Some("0"));
    assert_eq!(second["data"]["bgmVolume"].as_str(), Some("0.2"));
    assert_eq!(second["data"]["seVolume"].as_str(), Some("0"));
    assert_eq!(second["data"]["voiceVolume"].as_str(), Some("0"));

    let saved: Vec<u8> = inspect
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='settings'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let saved = read_value(&mut Cursor::new(saved)).unwrap();
    let saved_keys: Vec<_> = saved
        .as_map()
        .unwrap()
        .iter()
        .map(|(key, _)| key.as_str().unwrap())
        .collect();
    for metadata in ["loginSessionToken", "supportDataFormat", "platformType", "ipAddress", "fetchPolicy"] {
        assert!(!saved_keys.contains(&metadata), "stored common metadata: {metadata}");
    }
}


#[test]
fn authenticated_roster_fetch_keeps_unknown_and_duplicate_units() {
    use rusqlite::OpenFlags;

    let uri = "file:authenticated_roster_units_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB, version_code INTEGER);
         CREATE TABLE players(id INTEGER PRIMARY KEY, signature_id TEXT NOT NULL UNIQUE, cipher_token BLOB NOT NULL, login_session TEXT NOT NULL);
         CREATE TABLE player_features(player_id INTEGER, feature TEXT, value BLOB, PRIMARY KEY(player_id, feature));
         CREATE TABLE units(id INTEGER PRIMARY KEY, player_id INTEGER NOT NULL, unit_id INTEGER NOT NULL, level INTEGER NOT NULL);
         INSERT INTO players VALUES(1, 'sig-1', zeroblob(48), 'session-1');
         INSERT INTO players VALUES(2, 'sig-2', zeroblob(48), 'session-2');
         INSERT INTO units VALUES(101, 1, 10001, 1), (102, 1, 99901, 9), (103, 1, 10001, 4);
         INSERT INTO units VALUES(201, 2, 10001, 5), (202, 2, 99902, 7), (203, 2, 10001, 6);",
    )
    .unwrap();
    store_master_cache(
        &db,
        "unm",
        1,
        &["unitId", "unitRarityId", "potentialGroupId", "mindGroupId", "bondsBloomSettingsId"],
        &[
            &["10001", "5", "11", "1110", "7"],
            &["10002", "3", "22", "2220", "0"],
        ],
    );
    store_master_cache(
        &db,
        "unrm",
        1,
        &["unitRarityId", "maxUnitLevelId"],
        &[&["3", "80"], &["5", "100"]],
    );
    store_master_cache(
        &db,
        "unlm",
        1,
        &["unitLevelId", "needTotalExperience"],
        &[&["80", "2000000"], &["100", "4198338"]],
    );
    store_master_cache(
        &db,
        "reblm",
        1,
        &["bondsLevel", "needTotalExperience"],
        &[&["50", "10000000"]],
    );
    store_master_cache(
        &db,
        "spg",
        1,
        &["unitId", "spiritGrade"],
        &[&["10001", "1"], &["10001", "3"], &["10002", "2"]],
    );
    store_master_cache(
        &db,
        "mdm",
        1,
        &["mindGroupId", "grade"],
        &[&["1110", "6"], &["2220", "4"]],
    );
    store_master_cache(
        &db,
        "popm",
        1,
        &["potentialGroupId", "potentialNodeId"],
        &[&["11", "901"], &["11", "902"], &["22", "903"]],
    );
    store_master_cache(
        &db,
        "bbsm",
        1,
        &["settingsId", "needExperience"],
        &[&["7", "5000000"]],
    );

    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let token = vec![0; 48];
    let game = Game::new(db, token.clone()).unwrap();
    let fetch = |path: &str, signature: &str, session: &str| {
        let request = Value::Map(vec![
            (Value::from("loginSessionToken"), Value::from(session)),
            (Value::from("supportDataFormat"), Value::from(2)),
        ]);
        let mut bytes = Vec::new();
        write_value(&mut bytes, &request).unwrap();
        let response = game.dispatch_guest(path, &bytes, signature).unwrap();
        let plaintext = unpack_binary(&token, &response.body).unwrap();
        read_value(&mut Cursor::new(plaintext)).unwrap()
    };

    let player_one = fetch("/api/UnitListFetch", "sig-1", "session-1");
    let rows = player_one["datas"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    let owned_of = |unit_id: &str| {
        rows.iter()
            .filter(|row| row[2].as_str() == Some(unit_id))
            .collect::<Vec<_>>()
    };
    let duplicates = owned_of("10001");
    assert_eq!(duplicates.len(), 2);
    for row in duplicates {
        assert_eq!(row[1].as_str(), Some("1"));
        assert_eq!(row[3].as_str(), Some("100"));
        assert_eq!(row[5].as_str(), Some("5"));
        assert_eq!(row[8].as_str(), Some("3"));
        assert_eq!(row[9].as_str(), Some("50"));
        assert_eq!(row[12].as_str(), Some("6"));
    }
    let unknown = owned_of("99901");
    assert_eq!(unknown.len(), 1);
    assert_eq!(unknown[0][0].as_str(), Some("102"));
    assert_eq!(unknown[0][1].as_str(), Some("1"));
    assert_eq!(unknown[0][3].as_str(), Some("9"));
    let other_player_level: i64 = inspect
        .query_row("SELECT level FROM units WHERE id=201", [], |row| row.get(0))
        .unwrap();
    assert_eq!(other_player_level, 5);

    let potential = fetch("/api/PotentialOpenListFetch", "sig-1", "session-1");
    assert_eq!(potential["datas"].as_array().unwrap().len(), 3);
    let bloom = fetch("/api/BondsBloomProgressFetch", "sig-2", "session-2");
    assert_eq!(bloom["datas"].as_array().unwrap().len(), 1);
    assert_eq!(bloom["datas"][0][1].as_str(), Some("2"));
    assert_eq!(bloom["datas"][0][3].as_str(), Some("5000000"));

    let player_two = fetch("/api/UnitListFetch", "sig-2", "session-2");
    let rows = player_two["datas"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(
        rows.iter()
            .filter(|row| row[2].as_str() == Some("10001"))
            .count(),
        2
    );
    let unknown = rows.iter().find(|row| row[2].as_str() == Some("99902")).unwrap();
    assert_eq!(unknown[0].as_str(), Some("202"));
    assert_eq!(unknown[1].as_str(), Some("2"));
    assert_eq!(unknown[3].as_str(), Some("7"));
}

#[test]
fn existing_database_migration_preserves_player_values_and_adds_missing_schema() {
    use rusqlite::OpenFlags;

    let uri = "file:scenario_migration_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY, name TEXT NOT NULL, free_stones INTEGER NOT NULL DEFAULT 0);
         INSERT INTO players VALUES (7, 'saved player', 123);",
    )
    .unwrap();
    let inspect = Connection::open_with_flags(uri, flags).unwrap();

    let game = Game::new(db, vec![0; 48]).unwrap();
    drop(game);
    let db = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![0; 48]).unwrap();
    drop(game);

    let player: (String, i64, i64) = inspect
        .query_row(
            "SELECT name,free_stones,game_money FROM players WHERE id=7",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(player, ("saved player".into(), 123, 999999999));
    let table_exists: i64 = inspect
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='scenario_read_records'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(table_exists, 1);
}

#[test]
fn scenario_routes_scope_records_to_the_authenticated_player() {
    use rusqlite::OpenFlags;

    let uri = "file:scenario_route_players_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY,signature_id TEXT UNIQUE,cipher_token BLOB,login_session TEXT);
         INSERT INTO players VALUES(1,'sig1',zeroblob(48),'session1');
         INSERT INTO players VALUES(2,'sig2',zeroblob(48),'session2');",
    )
    .unwrap();
    let game = Game::new(db, vec![0; 48]).unwrap();

    for (signature, session, skipped) in [("sig1", "session1", false), ("sig2", "session2", true)] {
        let request = Value::Map(vec![
            (Value::from("loginSessionToken"), Value::from(session)),
            (Value::from("supportDataFormat"), Value::from(2)),
            (Value::from("adventureId"), Value::from(801)),
            (Value::from("skipped"), Value::from(skipped)),
            (Value::from("playNumber"), Value::from(1)),
        ]);
        let mut bytes = Vec::new();
        write_value(&mut bytes, &request).unwrap();
        game.dispatch_guest("/api/ScenarioRead", &bytes, signature)
            .unwrap();
    }

    for (signature, session, expected_skip_count) in
        [("sig1", "session1", "0"), ("sig2", "session2", "1")]
    {
        let (token, _) = game.credentials(signature).unwrap();
        let request = Value::Map(vec![
            (Value::from("loginSessionToken"), Value::from(session)),
            (Value::from("supportDataFormat"), Value::from(2)),
        ]);
        let mut bytes = Vec::new();
        write_value(&mut bytes, &request).unwrap();
        let response = game
            .dispatch_guest("/api/ScenarioReadRecordFetch", &bytes, signature)
            .unwrap();
        let records = read_value(&mut Cursor::new(
            unpack_binary(&token, &response.body).unwrap(),
        ))
        .unwrap();
        assert_eq!(records["datas"].as_array().unwrap().len(), 1);
        assert_eq!(
            records["datas"][0][1].as_str(),
            Some(if signature == "sig1" { "1" } else { "2" })
        );
        assert_eq!(records["datas"][0][4].as_str(), Some(expected_skip_count));
    }
}

#[test]
fn battle_wire_tracks_ap_and_rejects_duplicate_finishes() {
    use rusqlite::OpenFlags;
    let uri = "file:battle_wire_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch("CREATE TABLE players(id INTEGER PRIMARY KEY,ap INTEGER,max_ap INTEGER,ap_updated_at INTEGER,signature_id TEXT,cipher_token BLOB,login_session TEXT);
        CREATE TABLE parties(id INTEGER PRIMARY KEY,player_id INTEGER);
        CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB);
        CREATE TABLE quest_progress(player_id INTEGER,episode_id INTEGER,status INTEGER,PRIMARY KEY(player_id,episode_id));
        CREATE TABLE battle_sessions(id INTEGER PRIMARY KEY,player_id INTEGER,token TEXT UNIQUE,episode_id INTEGER,difficulty INTEGER,party_id INTEGER,wave_id INTEGER,ap_cost INTEGER,status TEXT,started_at INTEGER);
        INSERT INTO players VALUES(1,10,20,0,'sig',zeroblob(48),'session'); INSERT INTO parties VALUES(1,1);").unwrap();
    for (name, rows) in [
        (
            "maqem",
            vec![
                vec!["mainQuestEpisodeId", "beginnerMainQuestId"],
                vec!["101", "201"],
            ],
        ),
        (
            "maqm",
            vec![
                vec!["mainQuestId", "waveId", "consumedAp"],
                vec!["201", "301", "4"],
            ],
        ),
    ] {
        let data = Value::Array(
            rows.into_iter()
                .map(|row| Value::Array(row.into_iter().map(Value::from).collect()))
                .collect(),
        );
        let mut bytes = Vec::new();
        write_value(&mut bytes, &data).unwrap();
        db.execute(
            "INSERT INTO master_cache VALUES(?1,?2)",
            rusqlite::params![name, bytes],
        )
        .unwrap();
    }
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![0; 48]).unwrap();
    let call = |path: &str, fields: Vec<(&str, Value)>| -> Result<Value, String> {
        let mut map = vec![(Value::from("loginSessionToken"), Value::from("session"))];
        map.extend(fields.into_iter().map(|(k, v)| (Value::from(k), v)));
        let mut input = Vec::new();
        write_value(&mut input, &Value::Map(map)).unwrap();
        let response = game.dispatch_guest(path, &input, "sig")?;
        let plain = unpack_binary(&[0; 48], &response.body).unwrap();
        Ok(read_value(&mut Cursor::new(plain)).unwrap())
    };
    let ap = || {
        inspect
            .query_row("SELECT ap FROM players WHERE id=1", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
    };
    let start = || {
        call(
            "/api/MainQuestStart",
            vec![
                ("mainQuestEpisodeId", 101.into()),
                ("mainQuestDifficulty", 1.into()),
                ("partyUniqueId", 1.into()),
            ],
        )
    };
    assert!(!call("/api/BattleSessionFetch", vec![]).unwrap()["started"]
        .as_bool()
        .unwrap());
    assert!(call("/api/MainQuestStart", vec![]).is_err());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    inspect
        .execute("UPDATE players SET ap=8, ap_updated_at=?1", [now - 370])
        .unwrap();
    start().unwrap();
    assert_eq!(ap(), 6);
    assert!(start().is_err());
    assert_eq!(ap(), 6);
    assert!(call(
        "/api/BattleSessionFetch",
        vec![("extraFetching", true.into())]
    )
    .is_err());
    let session = call("/api/BattleSessionFetch", vec![]).unwrap();
    assert_eq!(session["started"].as_bool(), Some(true));
    assert_eq!(session["data"]["waveId"].as_i64(), Some(301));
    assert_eq!(session["data"]["battleRuleId"].as_i64(), Some(1));
    assert_eq!(session["data"]["partyUniqueId"].as_i64(), Some(1));
    assert_eq!(session["data"]["partyEntryJson"].as_str(), Some(""));
    let token = session["data"]["battleSessionToken"].as_str().unwrap();
    assert!(call(
        "/api/MainQuestFail",
        vec![("battleSessionToken", "wrong".into())]
    )
    .is_err());
    call(
        "/api/MainQuestFail",
        vec![("battleSessionToken", token.into())],
    )
    .unwrap();
    assert_eq!(ap(), 10);
    assert!(call(
        "/api/MainQuestFail",
        vec![("battleSessionToken", token.into())]
    )
    .is_err());
    assert_eq!(ap(), 10);
    start().unwrap();
    assert_eq!(ap(), 6);
    let session = call("/api/BattleSessionFetch", vec![]).unwrap();
    let token = session["data"]["battleSessionToken"].as_str().unwrap();
    assert!(call(
        "/api/MainQuestSucceed",
        vec![
            ("battleSessionToken", token.into()),
            ("dropBonusBinary", Value::Binary(vec![1]))
        ]
    )
    .is_err());
    assert!(call(
        "/api/MainQuestSucceed",
        vec![("battleSessionToken", token.into())]
    )
    .is_err());
    assert_eq!(ap(), 6);
    assert_eq!(
        inspect
            .query_row("SELECT status FROM quest_progress", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        call("/api/BattleSessionFetch", vec![]).unwrap()["started"].as_bool(),
        Some(true)
    );
    call(
        "/api/MainQuestFail",
        vec![("battleSessionToken", token.into())],
    )
    .unwrap();
    assert_eq!(ap(), 10);
}

#[test]
fn equipment_list_fetch_routes_to_authenticated_players() {
    use rusqlite::{params, OpenFlags};

    let uri = "file:equipment_list_fetch_players_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB NOT NULL);
         CREATE TABLE players(id INTEGER PRIMARY KEY, signature_id TEXT NOT NULL UNIQUE,
             cipher_token BLOB NOT NULL, login_session TEXT NOT NULL);
         INSERT INTO players VALUES(1,'sig1',zeroblob(48),'session1');
         INSERT INTO players VALUES(2,'sig2',zeroblob(48),'session2');",
    )
    .unwrap();

    let master = Value::Array(vec![
        Value::Array(vec![
            Value::from("equipmentId"),
            Value::from("equipmentKind"),
        ]),
        Value::Array(vec![Value::from("101"), Value::from("1")]),
        Value::Array(vec![Value::from("201"), Value::from("2")]),
    ]);
    let mut master_bytes = Vec::new();
    write_value(&mut master_bytes, &master).unwrap();
    db.execute(
        "INSERT INTO master_cache VALUES('eqm', ?1)",
        [&master_bytes],
    )
    .unwrap();

    let game = Game::new(db, vec![0; 48]).unwrap();
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    for table in ["player_equipments", "player_enchantments"] {
        let exists: i64 = inspect
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name=?1",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(exists, 1, "migration should create {table}");
    }

    for (player, unique_id, equipment_id) in [(1, "equipment-1", "101"), (2, "equipment-2", "201")]
    {
        inspect
            .execute(
                "INSERT INTO player_equipments VALUES(?1,?2,?3,'1','0','0','0','1','0','100')",
                params![player, unique_id, equipment_id],
            )
            .unwrap();
    }
    for (player, unique_id, skill_id) in [(1, "enchant-1", "501"), (2, "enchant-2", "601")] {
        inspect
            .execute(
                "INSERT INTO player_enchantments VALUES(?1,?2,'2',?3,'0','0','0','0','1','0')",
                params![player, unique_id, skill_id],
            )
            .unwrap();
    }

    for (signature, session, expected_owner, equipment_id, enchant_id, is_weapon) in [
        ("sig1", "session1", "1", "equipment-1", "enchant-1", true),
        ("sig2", "session2", "2", "equipment-2", "enchant-2", false),
    ] {
        let (cipher_token, _) = game.credentials(signature).unwrap();
        let request = Value::Map(vec![
            (Value::from("loginSessionToken"), Value::from(session)),
            (Value::from("supportDataFormat"), Value::from(2)),
        ]);
        let mut request_bytes = Vec::new();
        write_value(&mut request_bytes, &request).unwrap();
        let response = game
            .dispatch_guest("/api/EquipmentListFetch", &request_bytes, signature)
            .unwrap();
        let plaintext = unpack_binary(&cipher_token, &response.body).unwrap();
        let result = read_value(&mut Cursor::new(plaintext)).unwrap();

        let equipment_rows = if is_weapon {
            assert!(result["armorDatas"].as_array().unwrap().is_empty());
            result["weaponDatas"].as_array().unwrap()
        } else {
            assert!(result["weaponDatas"].as_array().unwrap().is_empty());
            result["armorDatas"].as_array().unwrap()
        };
        assert_eq!(equipment_rows.len(), 1);
        assert_eq!(equipment_rows[0][0].as_str(), Some(equipment_id));
        assert_eq!(equipment_rows[0][1].as_str(), Some(expected_owner));
        assert_eq!(result["enchantDatas"].as_array().unwrap().len(), 1);
        assert_eq!(result["enchantDatas"][0][0].as_str(), Some(enchant_id));
        assert_eq!(result["enchantDatas"][0][1].as_str(), Some(expected_owner));
    }
}
