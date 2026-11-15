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
        &[
            "unitId",
            "unitRarityId",
            "potentialGroupId",
            "mindGroupId",
            "bondsBloomSettingsId",
        ],
        &[&["10001", "5", "11", "1110", "7"]],
    );
    store_master_cache(
        &db,
        "uslm",
        1,
        &["userLevelId", "needTotalExperience", "maxAp"],
        &[&["1", "0", "20"]],
    );
    store_master_cache(
        &db,
        "unrm",
        1,
        &["unitRarityId", "maxUnitLevelId"],
        &[&["5", "100"]],
    );
    store_master_cache(
        &db,
        "unlm",
        1,
        &["unitLevelId", "needTotalExperience"],
        &[&["100", "4198338"]],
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
        &[&["10001", "3"]],
    );
    store_master_cache(&db, "mdm", 1, &["mindGroupId", "grade"], &[&["1110", "6"]]);
    store_master_cache(
        &db,
        "popm",
        1,
        &["potentialGroupId", "potentialNodeId"],
        &[&["11", "901"]],
    );
    store_master_cache(
        &db,
        "bbsm",
        1,
        &["settingsId", "needExperience"],
        &[&["7", "5000000"]],
    );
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

    let first = call("/api/SortSettingsSaveInfoFetch", "sig-1", "session-1", None).unwrap();
    assert_eq!(first["data"]["encodedBinary"].as_str(), Some("AQID"));
    assert_eq!(first["data"]["ownerUniqueId"].as_str(), Some("1"));
    assert_eq!(
        first["data"]["sortSettingsSaveUniqueId"].as_str(),
        Some("1")
    );
    let second = call("/api/SortSettingsSaveInfoFetch", "sig-2", "session-2", None).unwrap();
    assert_eq!(second["data"]["encodedBinary"].as_str(), Some("CQg."));
    assert_eq!(second["data"]["ownerUniqueId"].as_str(), Some("2"));
    let empty = call("/api/SortSettingsSaveInfoFetch", "sig-3", "session-3", None).unwrap();
    assert_eq!(empty["data"]["encodedBinary"].as_str(), Some(""));
    assert_eq!(empty["data"]["ownerUniqueId"].as_str(), Some("3"));
    assert_eq!(
        empty["data"]["sortSettingsSaveUniqueId"].as_str(),
        Some("0")
    );

    assert!(call(
        "/api/SortSettingsSaveInfoUpdate",
        "sig-1",
        "session-1",
        Some(("encodedBinary", Value::from("not a binary"))),
    )
    .is_err());
    let preserved = call("/api/SortSettingsSaveInfoFetch", "sig-1", "session-1", None).unwrap();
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
    for metadata in [
        "loginSessionToken",
        "supportDataFormat",
        "platformType",
        "ipAddress",
        "fetchPolicy",
    ] {
        assert!(
            !saved_keys.contains(&metadata),
            "stored common metadata: {metadata}"
        );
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
        &[
            "unitId",
            "unitRarityId",
            "potentialGroupId",
            "mindGroupId",
            "bondsBloomSettingsId",
        ],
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

    let potential_rows = Value::Array(vec![
        Value::Array(vec![
            Value::from("9011"),
            Value::from("101"),
            Value::from("901"),
        ]),
        Value::Array(vec![
            Value::from("9012"),
            Value::from("101"),
            Value::from("902"),
        ]),
        Value::Array(vec![
            Value::from("9013"),
            Value::from("103"),
            Value::from("903"),
        ]),
    ]);
    let mut potential_bytes = Vec::new();
    write_value(&mut potential_bytes, &potential_rows).unwrap();
    inspect
        .execute(
            "INSERT INTO player_features(player_id,feature,value) VALUES(1,'max_roster_potential',?1) ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
            [potential_bytes],
        )
        .unwrap();
    let potential = fetch("/api/PotentialOpenListFetch", "sig-1", "session-1");
    assert_eq!(potential["datas"], potential_rows);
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
    let unknown = rows
        .iter()
        .find(|row| row[2].as_str() == Some("99902"))
        .unwrap();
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

    let material_master = Value::Array(vec![
        Value::Array(vec![Value::from("materialId")]),
        Value::Array(vec![Value::from("101")]),
    ]);
    let mut material_master_bytes = Vec::new();
    write_value(&mut material_master_bytes, &material_master).unwrap();
    db.execute(
        "INSERT INTO master_cache VALUES('eqmm', ?1)",
        [&material_master_bytes],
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
    inspect
        .execute(
            "INSERT INTO player_equipment_materials(player_id,material_id,having_count)
             VALUES(1,101,3),(2,101,7)",
            [],
        )
        .unwrap();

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

    for (signature, session, expected_owner, expected_count) in [
        ("sig1", "session1", "1", "3"),
        ("sig2", "session2", "2", "7"),
    ] {
        let (cipher_token, _) = game.credentials(signature).unwrap();
        let request = Value::Map(vec![(
            Value::from("loginSessionToken"),
            Value::from(session),
        )]);
        let mut request_bytes = Vec::new();
        write_value(&mut request_bytes, &request).unwrap();
        let response = game
            .dispatch_guest("/api/EquipmentMaterialListFetch", &request_bytes, signature)
            .unwrap();
        let plaintext = unpack_binary(&cipher_token, &response.body).unwrap();
        let result = read_value(&mut Cursor::new(plaintext)).unwrap();
        assert_eq!(
            result["header"].as_array().unwrap()[1].as_str(),
            Some("ownerUniqueId")
        );
        let rows = result["datas"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0][0].as_str().unwrap().parse::<i64>().unwrap() > 0);
        assert_eq!(rows[0][1].as_str(), Some(expected_owner));
        assert_eq!(rows[0][2].as_str(), Some("101"));
        assert_eq!(rows[0][3].as_str(), Some(expected_count));
    }
}

#[test]
fn shop_goods_buy_and_record_fetch_are_authenticated_encrypted_and_player_scoped() {
    use rusqlite::OpenFlags;

    let uri = "file:shop_goods_route_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            signature_id TEXT NOT NULL UNIQUE,
            cipher_token BLOB NOT NULL,
            login_session TEXT NOT NULL,
            free_stones INTEGER NOT NULL,
            game_money INTEGER NOT NULL
         );
         CREATE TABLE master_cache(
            name TEXT PRIMARY KEY,
            records_messagepack BLOB NOT NULL,
            version_code INTEGER NOT NULL
         );
         INSERT INTO players VALUES(1,'one','sig-one',zeroblob(48),'session-one',10,20);
         INSERT INTO players VALUES(2,'two','sig-two',zeroblob(48),'session-two',30,40);",
    )
    .unwrap();
    db.execute(
        "UPDATE players SET cipher_token=?1 WHERE id=1",
        [vec![1_u8; 48]],
    )
    .unwrap();
    db.execute(
        "UPDATE players SET cipher_token=?1 WHERE id=2",
        [vec![2_u8; 48]],
    )
    .unwrap();
    store_master_cache(
        &db,
        "shgm",
        1,
        &[
            "shopGoodsId",
            "rewardKind",
            "rewardId",
            "rewardAmount",
            "priceKind",
            "priceId",
            "priceAmount",
            "saleStartTime",
            "saleEndTime",
            "buyableCondition",
            "buyableCycleKind",
            "buyableLimitCount",
            "buyableTermKind",
            "buyableTermValue1",
            "buyableTermValue2",
            "limitedTimeShopConditionId",
        ],
        &[&[
            "200", "13", "0", "3", "1", "0", "500", "0", "0", "0", "0", "-1", "1", "0", "0", "0",
        ]],
    );

    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![9; 48]).unwrap();
    let (cipher_one, session_one) = game.credentials("sig-one").unwrap();
    let (cipher_two, session_two) = game.credentials("sig-two").unwrap();

    let send = |path: &str,
                signature: &str,
                session: &str,
                fields: Vec<(&str, Value)>|
     -> Result<ayakashi_re::game::GameResponse, String> {
        let mut map = vec![(Value::from("loginSessionToken"), Value::from(session))];
        map.extend(
            fields
                .into_iter()
                .map(|(key, value)| (Value::from(key), value)),
        );
        let mut request = Vec::new();
        write_value(&mut request, &Value::Map(map)).map_err(|e| e.to_string())?;
        game.dispatch_guest(path, &request, signature)
    };
    let decode = |response: &ayakashi_re::game::GameResponse, cipher: &[u8]| {
        let plaintext = unpack_binary(cipher, &response.body).unwrap();
        read_value(&mut Cursor::new(plaintext)).unwrap()
    };

    assert!(send(
        "/api/ShopGoodsBuy",
        "sig-one",
        &session_two,
        vec![
            ("shopGoodsId", Value::from(200)),
            ("buyCount", Value::from(2)),
        ],
    )
    .is_err());

    let buy = send(
        "/api/ShopGoodsBuy",
        "sig-one",
        &session_one,
        vec![
            ("shopGoodsId", Value::from(200)),
            ("buyCount", Value::from(2)),
        ],
    )
    .unwrap();
    assert_eq!(buy.content_type, "application/octet-stream");
    assert_eq!(
        decode(&buy, &cipher_one),
        Value::Map(Vec::new()),
        "ShopGoodsBuy response should be binary encrypted"
    );
    assert!(unpack_binary(&cipher_two, &buy.body).is_err());

    let balances: ((i64, i64), (i64, i64)) = (
        inspect
            .query_row(
                "SELECT free_stones,game_money FROM players WHERE id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap(),
        inspect
            .query_row(
                "SELECT free_stones,game_money FROM players WHERE id=2",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap(),
    );
    assert_eq!(balances, ((16, 20), (30, 40)));

    let records_one = send("/api/ShopBuyRecordFetch", "sig-one", &session_one, vec![]).unwrap();
    let records_one = decode(&records_one, &cipher_one);
    assert_eq!(records_one["datas"].as_array().unwrap().len(), 1);
    assert_eq!(records_one["datas"][0][1].as_str(), Some("1"));
    assert_eq!(records_one["datas"][0][2].as_str(), Some("200"));
    assert_eq!(records_one["datas"][0][3].as_str(), Some("2"));

    let records_two = send("/api/ShopBuyRecordFetch", "sig-two", &session_two, vec![]).unwrap();
    let records_two = decode(&records_two, &cipher_two);
    assert!(records_two["datas"].as_array().unwrap().is_empty());
}

#[test]
fn authenticated_legacy_updates_are_scoped_to_the_signing_player() {
    use rusqlite::OpenFlags;

    let uri = "file:authenticated_legacy_owner_scope_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            tutorial_step INTEGER NOT NULL DEFAULT 0,
            name_change_count INTEGER NOT NULL DEFAULT 0,
            owner_status INTEGER NOT NULL DEFAULT 0,
            last_played_episode INTEGER NOT NULL DEFAULT 0,
            signature_id TEXT NOT NULL UNIQUE,
            cipher_token BLOB NOT NULL,
            login_session TEXT NOT NULL,
            free_stones INTEGER NOT NULL DEFAULT 0,
            game_money INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE player_features(
            player_id INTEGER NOT NULL,
            feature TEXT NOT NULL,
            value BLOB,
            PRIMARY KEY(player_id,feature)
         );
         CREATE TABLE player_aliases(
            player_id INTEGER NOT NULL,
            alias_id INTEGER NOT NULL,
            amount INTEGER NOT NULL,
            looked INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY(player_id,alias_id)
         );
         CREATE TABLE mission_progress(
            player_id INTEGER NOT NULL,
            mission_id INTEGER NOT NULL,
            progress_rate REAL NOT NULL,
            PRIMARY KEY(player_id,mission_id)
         );
         CREATE TABLE quest_progress(
            player_id INTEGER NOT NULL,
            episode_id INTEGER NOT NULL,
            status INTEGER NOT NULL,
            PRIMARY KEY(player_id,episode_id)
         );
         CREATE TABLE master_cache(
            name TEXT PRIMARY KEY,
            records_messagepack BLOB NOT NULL,
            version_code INTEGER NOT NULL
         );
         INSERT INTO players(id,name,tutorial_step,owner_status,signature_id,cipher_token,login_session)
         VALUES(1,'one',41,1,'legacy-sig-1',zeroblob(48),'legacy-session-1');
         INSERT INTO players(id,name,tutorial_step,owner_status,signature_id,cipher_token,login_session)
         VALUES(2,'two',7,4,'legacy-sig-2',zeroblob(48),'legacy-session-2');
         INSERT INTO player_aliases(player_id,alias_id,amount) VALUES(1,900,10);
         INSERT INTO player_features(player_id,feature,value) VALUES(1,'scene_changes',X'31');
         INSERT INTO player_features(player_id,feature,value) VALUES(2,'scene_changes',X'32');
",
    )
    .unwrap();
    store_master_cache(
        &db,
        "maqem",
        1,
        &["mainQuestEpisodeId", "mainQuestPartKind"],
        &[&["9001", "2"]],
    );
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![6; 48]).unwrap();

    let send = |path: &str, fields: Vec<(&str, Value)>| {
        let mut map = vec![(
            Value::from("loginSessionToken"),
            Value::from("legacy-session-2"),
        )];
        map.extend(
            fields
                .into_iter()
                .map(|(key, value)| (Value::from(key), value)),
        );
        let mut request = Vec::new();
        write_value(&mut request, &Value::Map(map)).unwrap();
        game.dispatch_guest(path, &request, "legacy-sig-2")
    };

    send("/api/DailyCheck", vec![]).unwrap();
    send(
        "/api/AliasObtain",
        vec![
            ("aliasIds", Value::Array(vec![Value::from(900)])),
            ("addAmounts", Value::Array(vec![Value::from(2)])),
        ],
    )
    .unwrap();
    send(
        "/api/MissionSceneChangeUpdate",
        vec![("newSceneIdCsv", Value::from("3"))],
    )
    .unwrap();
    send(
        "/api/InformationVisualSkipTargetsUpdate",
        vec![("todayVisualIdCsv", Value::from("7,8"))],
    )
    .unwrap();
    send("/api/TutorialProgressUpdate", vec![]).unwrap();
    send(
        "/api/OwnerStatusUpdate",
        vec![
            ("enabledOwnerStatus", Value::from(2)),
            ("disabledOwnerStatus", Value::from(0)),
        ],
    )
    .unwrap();
    send(
        "/api/UserNameChange",
        vec![("userName", Value::from("two-new"))],
    )
    .unwrap();
    send(
        "/api/MissionProgressUpdate",
        vec![
            ("missionIds", Value::Array(vec![Value::from(77)])),
            ("progressRates", Value::Array(vec![Value::F32(0.5)])),
        ],
    )
    .unwrap();
    send("/api/ApFlowerPersonalEntry", vec![]).unwrap();
    send(
        "/api/MissionSituationSaveInfoUpdate",
        vec![("encodedBinary", Value::Binary(vec![9, 8]))],
    )
    .unwrap();
    send(
        "/api/MainQuestRead",
        vec![("mainQuestEpisodeId", Value::from(9001))],
    )
    .unwrap();
    send(
        "/api/PlayedMainQuestUpdate",
        vec![("mainQuestEpisodeId", Value::from(9001))],
    )
    .unwrap();

    let alias_amount = |player_id| {
        inspect
            .query_row(
                "SELECT amount FROM player_aliases WHERE player_id=?1 AND alias_id=900",
                [player_id],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
    };
    assert_eq!(alias_amount(1), 10);
    assert_eq!(alias_amount(2), 2);

    let scene_changes = |player_id| {
        inspect
            .query_row(
                "SELECT value FROM player_features WHERE player_id=?1 AND feature='scene_changes'",
                [player_id],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .unwrap()
    };
    assert_eq!(scene_changes(1), b"1");
    assert_eq!(scene_changes(2), b"2,3");

    let tutorial_steps: (i64, i64) = inspect
        .query_row(
            "SELECT
                (SELECT tutorial_step FROM players WHERE id=1),
                (SELECT tutorial_step FROM players WHERE id=2)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(tutorial_steps, (41, 10000));

    let owner_status: (i64, i64) = inspect
        .query_row(
            "SELECT
                (SELECT owner_status FROM players WHERE id=1),
                (SELECT owner_status FROM players WHERE id=2)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(owner_status, (1, 6));

    let names: (String, String) = inspect
        .query_row(
            "SELECT
                (SELECT name FROM players WHERE id=1),
                (SELECT name FROM players WHERE id=2)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(names, ("one".into(), "two-new".into()));

    let progress: (i64, i64) = inspect
        .query_row(
            "SELECT
                (SELECT count(*) FROM mission_progress WHERE player_id=1),
                (SELECT count(*) FROM mission_progress WHERE player_id=2)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(progress, (0, 1));

    for feature in [
        "daily_check",
        "information_skip",
        "ap_flower",
        "mission_situation",
    ] {
        let counts: (i64, i64) = inspect
            .query_row(
                "SELECT
                    (SELECT count(*) FROM player_features WHERE player_id=1 AND feature=?1),
                    (SELECT count(*) FROM player_features WHERE player_id=2 AND feature=?1)",
                [feature],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(counts, (0, 1), "feature {feature} must belong to player 2");
    }
    let situation: Vec<u8> = inspect
        .query_row(
            "SELECT value FROM player_features WHERE player_id=2 AND feature='mission_situation'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(situation, [9, 8]);

    let quest_progress: (i64, i64) = inspect
        .query_row(
            "SELECT
                (SELECT count(*) FROM quest_progress WHERE player_id=1 AND episode_id=9001),
                (SELECT count(*) FROM quest_progress WHERE player_id=2 AND episode_id=9001)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(quest_progress, (0, 1));

    let played_episode: (i64, i64) = inspect
        .query_row(
            "SELECT
                (SELECT last_played_episode FROM players WHERE id=1),
                (SELECT last_played_episode FROM players WHERE id=2)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(played_episode, (0, 9001));
}

#[test]
fn present_list_fetch_routes_to_authenticated_players_and_preserves_existing_data() {
    use ayakashi_re::game::Game;
    use rusqlite::OpenFlags;

    let uri = "file:present_list_api_owner_scope_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            signature_id TEXT NOT NULL UNIQUE,
            cipher_token BLOB NOT NULL,
            login_session TEXT NOT NULL,
            free_stones INTEGER NOT NULL DEFAULT 100,
            game_money INTEGER NOT NULL DEFAULT 100
         );
         CREATE TABLE player_features(
            player_id INTEGER NOT NULL,
            feature TEXT NOT NULL,
            value BLOB,
            PRIMARY KEY(player_id,feature)
         );
         CREATE TABLE master_cache(
            name TEXT PRIMARY KEY,
            records_messagepack BLOB NOT NULL,
            version_code INTEGER NOT NULL DEFAULT 1
         );
         INSERT INTO players VALUES(1,'one','present-sig-1',zeroblob(48),'present-session-1',100,100);
         INSERT INTO players VALUES(2,'two','present-sig-2',zeroblob(48),'present-session-2',200,200);
         INSERT INTO player_features(player_id,feature,value) VALUES(1,'preexisting',X'42');",
    )
    .unwrap();
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![4; 48]).unwrap();

    let present_table_exists: i64 = inspect
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='player_presents'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        present_table_exists, 1,
        "Game::new should initialize presents"
    );
    let preserved: Vec<u8> = inspect
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='preexisting'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(preserved, [0x42]);

    inspect
        .execute_batch(
            "INSERT INTO player_presents(
                owner_unique_id,reward_kind,reward_id,reward_amount,description,
                distribution_time,receivable_term,received_time,received_number
             ) VALUES
                (1,3,0,4,'pending one',10,100,NULL,0),
                (1,1,88,1,'history one',11,100,12,1),
                (2,2,7,3,'pending two',20,200,NULL,0);
             INSERT INTO player_present_history(present_id) SELECT present_unique_id FROM player_presents WHERE received_time IS NOT NULL;",
        )
        .unwrap();

    let call = |signature: &str, session: &str| {
        let request = Value::Map(vec![(
            Value::from("loginSessionToken"),
            Value::from(session),
        )]);
        let mut request_bytes = Vec::new();
        write_value(&mut request_bytes, &request).unwrap();
        let response = game
            .dispatch_guest("/api/PresentListFetch", &request_bytes, signature)
            .unwrap();
        let (cipher, _) = game.credentials(signature).unwrap();
        let plaintext = ayakashi_re::unpack_binary(&cipher, &response.body).unwrap();
        read_value(&mut Cursor::new(plaintext)).unwrap()
    };

    let first = call("present-sig-1", "present-session-1");
    assert_eq!(
        first["header"]
            .as_array()
            .unwrap()
            .iter()
            .map(Value::as_str)
            .collect::<Vec<_>>(),
        vec![
            Some("presentUniqueId"),
            Some("ownerUniqueId"),
            Some("rewardKind"),
            Some("rewardId"),
            Some("rewardAmount"),
            Some("description"),
            Some("distributionTime"),
            Some("receivableTerm"),
        ]
    );
    assert_eq!(first["datas"].as_array().unwrap().len(), 1);
    assert_eq!(first["datas"][0][1].as_str(), Some("1"));
    assert_eq!(first["datas"][0][5].as_str(), Some("pending one"));
    assert_eq!(first["historyHeader"].as_array().unwrap().len(), 9);
    assert_eq!(first["historyDatas"].as_array().unwrap().len(), 1);
    assert_eq!(first["historyDatas"][0][1].as_str(), Some("1"));
    assert_eq!(first["historyDatas"][0][5].as_str(), Some("history one"));

    let second = call("present-sig-2", "present-session-2");
    assert_eq!(second["datas"].as_array().unwrap().len(), 1);
    assert_eq!(second["datas"][0][1].as_str(), Some("2"));
    assert_eq!(second["datas"][0][5].as_str(), Some("pending two"));
    assert!(second["historyDatas"].as_array().unwrap().is_empty());
}

#[test]
fn party_name_change_api_scopes_updates_to_the_authenticated_player() {
    use ayakashi_re::game::Game;
    use rusqlite::OpenFlags;

    let uri = "file:party_name_change_api_owner_scope_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            signature_id TEXT NOT NULL UNIQUE,
            cipher_token BLOB NOT NULL,
            login_session TEXT NOT NULL,
            free_stones INTEGER NOT NULL DEFAULT 100,
            game_money INTEGER NOT NULL DEFAULT 100
         );
         CREATE TABLE player_features(
            player_id INTEGER NOT NULL,
            feature TEXT NOT NULL,
            value BLOB,
            PRIMARY KEY(player_id,feature)
         );
         CREATE TABLE master_cache(
            name TEXT PRIMARY KEY,
            records_messagepack BLOB NOT NULL,
            version_code INTEGER NOT NULL DEFAULT 1
         );
         CREATE TABLE parties(
            id INTEGER PRIMARY KEY,
            player_id INTEGER NOT NULL,
            name TEXT NOT NULL
         );
         INSERT INTO players VALUES(1,'one','party-sig-1',zeroblob(48),'party-session-1',100,100);
         INSERT INTO players VALUES(2,'two','party-sig-2',zeroblob(48),'party-session-2',200,200);
         INSERT INTO parties VALUES(101,1,'one party');
         INSERT INTO parties VALUES(202,2,'two party');",
    )
    .unwrap();
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![5; 48]).unwrap();

    let call = |signature: &str, session: &str, party_id: i64, name: &str| {
        let request = Value::Map(vec![
            (Value::from("loginSessionToken"), Value::from(session)),
            (Value::from("partyUniqueId"), Value::from(party_id)),
            (Value::from("name"), Value::from(name)),
        ]);
        let mut request_bytes = Vec::new();
        write_value(&mut request_bytes, &request).unwrap();
        game.dispatch_guest("/api/PartyNameChange", &request_bytes, signature)
    };

    let first = call("party-sig-1", "party-session-1", 101, "renamed one").unwrap();
    let (cipher, _) = game.credentials("party-sig-1").unwrap();
    let plaintext = ayakashi_re::unpack_binary(&cipher, &first.body).unwrap();
    assert_eq!(
        read_value(&mut Cursor::new(plaintext)).unwrap(),
        Value::Map(Vec::new())
    );

    call("party-sig-2", "party-session-2", 202, "renamed two").unwrap();
    assert!(call("party-sig-1", "party-session-1", 202, "stolen name").is_err());

    let names: Vec<(i64, i64, String)> = inspect
        .prepare("SELECT id,player_id,name FROM parties ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        names,
        [
            (101, 1, "renamed one".to_owned()),
            (202, 2, "renamed two".to_owned()),
        ]
    );
}

#[test]
fn calendar_info_fetch_api_is_authenticated_owner_scoped_and_contract_shaped() {
    use ayakashi_re::game::Game;
    use rusqlite::OpenFlags;

    let uri = "file:calendar_info_api_owner_scope_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            signature_id TEXT NOT NULL UNIQUE,
            cipher_token BLOB NOT NULL,
            login_session TEXT NOT NULL,
            free_stones INTEGER NOT NULL DEFAULT 100,
            game_money INTEGER NOT NULL DEFAULT 100
         );
         CREATE TABLE player_features(
            player_id INTEGER NOT NULL,
            feature TEXT NOT NULL,
            value BLOB,
            PRIMARY KEY(player_id,feature)
         );
         CREATE TABLE master_cache(
            name TEXT PRIMARY KEY,
            records_messagepack BLOB NOT NULL,
            version_code INTEGER NOT NULL DEFAULT 1
         );
         INSERT INTO players VALUES(1,'one','calendar-sig-1',zeroblob(48),'calendar-session-1',100,100);
         INSERT INTO players VALUES(2,'two','calendar-sig-2',zeroblob(48),'calendar-session-2',200,200);",
    )
    .unwrap();

    let previous = serde_json::json!({
        "period": -1_000_000_i64,
        "unique_id": 42_i64,
        "last_update_time": 1_i64
    });
    let previous = serde_json::to_vec(&previous).unwrap();
    for feature in ["calendar_daily_v1", "calendar_weekly_v1"] {
        db.execute(
            "INSERT INTO player_features(player_id,feature,value) VALUES(1,?1,?2)",
            rusqlite::params![feature, previous],
        )
        .unwrap();
    }

    let game = Game::new(db, vec![6; 48]).unwrap();
    let call = |path: &str, signature: &str, session: &str| -> Result<Value, String> {
        let request = Value::Map(vec![(
            Value::from("loginSessionToken"),
            Value::from(session),
        )]);
        let mut request_bytes = Vec::new();
        write_value(&mut request_bytes, &request).map_err(|error| error.to_string())?;
        let response = game.dispatch_guest(path, &request_bytes, signature)?;
        let (cipher, _) = game.credentials(signature)?;
        let plaintext =
            ayakashi_re::unpack_binary(&cipher, &response.body).map_err(str::to_owned)?;
        read_value(&mut Cursor::new(plaintext)).map_err(|error| error.to_string())
    };

    for (path, unique_key, expected_fields) in [
        (
            "/api/DailyInfoFetch",
            "dailyUniqueId",
            vec![
                "dailyUniqueId",
                "equipmentEnhancementCount",
                "expeditionReservedCount",
                "gachaBoughtCount",
                "guardianTalkBonusObtained",
                "lastUpdateTime",
                "obtainedGuildPoint",
                "ownerUniqueId",
                "specialQuestClearCount",
            ],
        ),
        (
            "/api/WeeklyInfoFetch",
            "weeklyUniqueId",
            vec![
                "equipmentEnhancementCount",
                "lastUpdateTime",
                "ownerUniqueId",
                "specialQuestClearCount",
                "weeklyUniqueId",
            ],
        ),
    ] {
        let first = call(path, "calendar-sig-1", "calendar-session-1").unwrap();
        let second = call(path, "calendar-sig-2", "calendar-session-2").unwrap();
        for (response, owner, unique_id) in [(&first, "1", "43"), (&second, "2", "1")] {
            let data = response["data"].as_map().unwrap();
            assert_eq!(
                data.iter()
                    .map(|(key, _)| key.as_str().unwrap())
                    .collect::<Vec<_>>(),
                expected_fields
            );
            assert_eq!(response["data"]["ownerUniqueId"].as_str(), Some(owner));
            assert_eq!(response["data"][unique_key].as_str(), Some(unique_id));
            assert!(response["data"]["lastUpdateTime"].as_i64().is_some());
        }
        for field in expected_fields
            .iter()
            .filter(|field| **field != "lastUpdateTime")
        {
            assert!(first["data"][*field].as_str().is_some(), "field {field}");
            assert!(second["data"][*field].as_str().is_some(), "field {field}");
        }
    }
}

#[test]
fn friends_api_routes_scope_requests_approval_lists_and_removal() {
    use ayakashi_re::game::Game;
    use rusqlite::OpenFlags;

    let uri = "file:friends_api_owner_scope_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            signature_id TEXT NOT NULL UNIQUE,
            cipher_token BLOB NOT NULL,
            login_session TEXT NOT NULL,
            free_stones INTEGER NOT NULL DEFAULT 100,
            game_money INTEGER NOT NULL DEFAULT 100
         );
         CREATE TABLE player_features(
            player_id INTEGER NOT NULL,
            feature TEXT NOT NULL,
            value BLOB,
            PRIMARY KEY(player_id,feature)
         );
         CREATE TABLE master_cache(
            name TEXT PRIMARY KEY,
            records_messagepack BLOB NOT NULL,
            version_code INTEGER NOT NULL DEFAULT 1
         );
         INSERT INTO players VALUES(1,'one','friends-sig-1',zeroblob(48),'friends-session-1',100,100);
         INSERT INTO players VALUES(2,'two','friends-sig-2',zeroblob(48),'friends-session-2',200,200);
         INSERT INTO players VALUES(3,'three','friends-sig-3',zeroblob(48),'friends-session-3',300,300);",
    )
    .unwrap();
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![7; 48]).unwrap();

    let relation_table_exists: i64 = inspect
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='friend_relations'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        relation_table_exists, 1,
        "Game::new should initialize friends"
    );

    let call = |path: &str,
                signature: &str,
                session: &str,
                fields: Vec<(&str, Value)>|
     -> Result<Value, String> {
        let mut request_fields = vec![(Value::from("loginSessionToken"), Value::from(session))];
        request_fields.extend(
            fields
                .into_iter()
                .map(|(key, value)| (Value::from(key), value)),
        );
        let mut request_bytes = Vec::new();
        write_value(&mut request_bytes, &Value::Map(request_fields))
            .map_err(|error| error.to_string())?;
        let response = game.dispatch_guest(path, &request_bytes, signature)?;
        let (cipher, _) = game.credentials(signature)?;
        let plaintext =
            ayakashi_re::unpack_binary(&cipher, &response.body).map_err(str::to_owned)?;
        read_value(&mut Cursor::new(plaintext)).map_err(|error| error.to_string())
    };
    let target = |id: i64| vec![("targetOwnerUniqueId", Value::from(id.to_string()))];

    assert_eq!(
        call(
            "/api/FriendRequest",
            "friends-sig-1",
            "friends-session-1",
            target(2),
        )
        .unwrap(),
        Value::Map(Vec::new())
    );
    let incoming = call(
        "/api/FriendListFetch",
        "friends-sig-2",
        "friends-session-2",
        Vec::new(),
    )
    .unwrap();
    assert_eq!(
        incoming["takenFriendUserDatas"]["header"],
        Value::Array(
            [
                "friendUniqueId",
                "originOwnerUniqueId",
                "targetOwnerUniqueId",
                "friendState",
            ]
            .into_iter()
            .map(Value::from)
            .collect()
        )
    );
    assert!(incoming["givenFriendUserDatas"]["datas"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(
        incoming["takenFriendUserDatas"]["datas"][0]
            .as_array()
            .unwrap(),
        &[
            Value::from("1"),
            Value::from("1"),
            Value::from("2"),
            Value::from("1"),
        ]
    );

    call(
        "/api/FriendRequestAnswer",
        "friends-sig-2",
        "friends-session-2",
        vec![
            ("targetOwnerUniqueId", Value::from("1")),
            ("answerKind", Value::from("1")),
        ],
    )
    .unwrap();
    let outgoing = call(
        "/api/FriendListFetch",
        "friends-sig-1",
        "friends-session-1",
        Vec::new(),
    )
    .unwrap();
    assert_eq!(
        outgoing["givenFriendUserDatas"]["datas"][0][3].as_str(),
        Some("3")
    );

    call(
        "/api/FriendBreak",
        "friends-sig-1",
        "friends-session-1",
        target(2),
    )
    .unwrap();
    assert!(call(
        "/api/FriendListFetch",
        "friends-sig-1",
        "friends-session-1",
        Vec::new()
    )
    .unwrap()["givenFriendUserDatas"]["datas"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(call(
        "/api/FriendListFetch",
        "friends-sig-2",
        "friends-session-2",
        Vec::new()
    )
    .unwrap()["takenFriendUserDatas"]["datas"]
        .as_array()
        .unwrap()
        .is_empty());

    call(
        "/api/FriendRequest",
        "friends-sig-1",
        "friends-session-1",
        target(3),
    )
    .unwrap();
    call(
        "/api/FriendRequestCancel",
        "friends-sig-1",
        "friends-session-1",
        target(3),
    )
    .unwrap();
    assert!(call(
        "/api/FriendListFetch",
        "friends-sig-3",
        "friends-session-3",
        Vec::new()
    )
    .unwrap()["takenFriendUserDatas"]["datas"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn potential_open_list_api_returns_saved_rows_and_keeps_missing_owner_unprovisioned() {
    use ayakashi_re::game::Game;
    use rusqlite::OpenFlags;

    let uri = "file:potential_open_list_api_owner_scope_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            signature_id TEXT NOT NULL UNIQUE,
            cipher_token BLOB NOT NULL,
            login_session TEXT NOT NULL,
            free_stones INTEGER NOT NULL DEFAULT 100,
            game_money INTEGER NOT NULL DEFAULT 100
         );
         CREATE TABLE player_features(
            player_id INTEGER NOT NULL,
            feature TEXT NOT NULL,
            value BLOB,
            PRIMARY KEY(player_id,feature)
         );
         CREATE TABLE master_cache(
            name TEXT PRIMARY KEY,
            records_messagepack BLOB NOT NULL,
            version_code INTEGER NOT NULL DEFAULT 1
         );
         INSERT INTO players VALUES(1,'one','potential-sig-1',zeroblob(48),'potential-session-1',100,100);
         INSERT INTO players VALUES(2,'two','potential-sig-2',zeroblob(48),'potential-session-2',200,200);",
    )
    .unwrap();
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![8; 48]).unwrap();

    let saved = Value::Array(vec![Value::Array(vec![
        Value::from("91"),
        Value::from("12"),
        Value::from("1001"),
    ])]);
    let mut encoded = Vec::new();
    write_value(&mut encoded, &saved).unwrap();
    inspect
        .execute(
            "INSERT INTO player_features(player_id,feature,value) VALUES(1,'max_roster_potential',?1)",
            [encoded],
        )
        .unwrap();

    let call = |signature: &str, session: &str| {
        let request = Value::Map(vec![(
            Value::from("loginSessionToken"),
            Value::from(session),
        )]);
        let mut request_bytes = Vec::new();
        write_value(&mut request_bytes, &request).unwrap();
        let response = game
            .dispatch_guest("/api/PotentialOpenListFetch", &request_bytes, signature)
            .unwrap();
        let (cipher, _) = game.credentials(signature).unwrap();
        let plaintext = ayakashi_re::unpack_binary(&cipher, &response.body).unwrap();
        read_value(&mut Cursor::new(plaintext)).unwrap()
    };

    let first = call("potential-sig-1", "potential-session-1");
    assert_eq!(
        first["header"],
        Value::Array(vec![
            Value::from("potentialOpenUniqueId"),
            Value::from("unitUniqueId"),
            Value::from("potentialNodeId"),
        ])
    );
    assert_eq!(first["datas"], saved);

    let second = call("potential-sig-2", "potential-session-2");
    assert_eq!(
        second["header"], first["header"],
        "both owners should receive the same contract header"
    );
    assert!(second["datas"].as_array().unwrap().is_empty());
    let provisioned: i64 = inspect
        .query_row(
            "SELECT count(*) FROM player_features WHERE player_id=2 AND feature='max_roster_potential'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        provisioned, 0,
        "fetch must not provision missing potential state"
    );
}

#[test]
fn comment_change_and_owner_info_are_scoped_to_authenticated_players() {
    use rusqlite::OpenFlags;

    let uri = "file:comment_api_owner_scope_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY, name TEXT NOT NULL,
             tutorial_step INTEGER NOT NULL DEFAULT 0, name_change_count INTEGER NOT NULL DEFAULT 0,
             ap INTEGER NOT NULL DEFAULT 20, max_ap INTEGER NOT NULL DEFAULT 20,
             ap_updated_at INTEGER NOT NULL DEFAULT 0, selected_background_id INTEGER NOT NULL DEFAULT 1,
             free_stones INTEGER NOT NULL DEFAULT 100, game_money INTEGER NOT NULL DEFAULT 100,
             signature_id TEXT NOT NULL UNIQUE, cipher_token BLOB NOT NULL, login_session TEXT NOT NULL);
         CREATE TABLE player_features(player_id INTEGER NOT NULL, feature TEXT NOT NULL, value BLOB,
             PRIMARY KEY(player_id, feature));
         CREATE TABLE units(id INTEGER PRIMARY KEY,player_id INTEGER,unit_id INTEGER,level INTEGER);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB,version_code INTEGER);
         INSERT INTO players(id,name,signature_id,cipher_token,login_session)
             VALUES(1,'one','comment-sig-1',zeroblob(48),'comment-session-1'),
                   (2,'two','comment-sig-2',zeroblob(48),'comment-session-2');
         UPDATE players SET ap=7, free_stones=111, game_money=222, selected_background_id=8 WHERE id=1;
         UPDATE players SET ap=13, free_stones=333, game_money=444, selected_background_id=9 WHERE id=2;
         INSERT INTO units VALUES(1,1,100,1),(2,2,100,1),(3,2,100,1);
         INSERT INTO player_features VALUES(1,'user_experience',X'30'),(2,'user_experience',X'353030');"
    ).unwrap();
    store_master_cache(
        &db,
        "uslm",
        1,
        &["userLevelId", "needTotalExperience", "maxAp"],
        &[&["1", "0", "20"], &["2", "500", "25"]],
    );
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![0; 48]).unwrap();
    inspect
        .execute("INSERT INTO player_bp(player_id,bp) VALUES(1,3),(2,8)", [])
        .unwrap();
    inspect
        .execute(
            "INSERT INTO player_galleries(player_id,gallery_id) VALUES(1,1),(2,2),(2,3)",
            [],
        )
        .unwrap();

    let call = |path: &str,
                signature: &str,
                session: &str,
                comment: Option<Value>|
     -> Result<Value, String> {
        let mut fields = vec![(Value::from("loginSessionToken"), Value::from(session))];
        if let Some(comment) = comment {
            fields.push((Value::from("comment"), comment));
        }
        let mut request = Vec::new();
        write_value(&mut request, &Value::Map(fields)).unwrap();
        let response = game.dispatch_guest(path, &request, signature)?;
        let (cipher, _) = game.credentials(signature)?;
        let plaintext = unpack_binary(&cipher, &response.body).map_err(str::to_owned)?;
        read_value(&mut Cursor::new(plaintext)).map_err(|e| e.to_string())
    };

    for (signature, session, comment) in [
        ("comment-sig-1", "comment-session-1", "first"),
        ("comment-sig-2", "comment-session-2", "二人目,hello"),
    ] {
        assert_eq!(
            call(
                "/api/UserCommentChange",
                signature,
                session,
                Some(Value::from(comment))
            )
            .unwrap(),
            Value::Map(Vec::new())
        );
    }
    for (signature, session, expected) in [
        ("comment-sig-1", "comment-session-1", "first"),
        ("comment-sig-2", "comment-session-2", "二人目,hello"),
    ] {
        let response = call("/api/OwnerInfoFetch", signature, session, None).unwrap();
        let data = &response["data"];
        assert_eq!(data["comment"].as_str(), Some(expected));
        let values = if signature == "comment-sig-1" {
            ["1", "one", "7", "3", "111", "222", "1", "1", "8", "0", "1"]
        } else {
            [
                "2", "two", "13", "8", "333", "444", "2", "2", "9", "500", "2",
            ]
        };
        for (field, expected) in [
            "ownerUniqueId",
            "userName",
            "ap",
            "bp",
            "freePaymentStoneCount",
            "gameMoneyCount",
            "havingUnitCount",
            "havingGalleryCount",
            "selectedMyPageBackgroundUniqueId",
            "userExperience",
            "userLevelId",
        ]
        .into_iter()
        .zip(values)
        {
            assert_eq!(data[field].as_str(), Some(expected), "{field}");
        }
    }
    assert!(call(
        "/api/UserCommentChange",
        "comment-sig-2",
        "comment-session-1",
        Some(Value::from("wrong"))
    )
    .is_err());
    assert!(call(
        "/api/UserCommentChange",
        "comment-sig-2",
        "comment-session-2",
        Some(Value::from(123))
    )
    .is_err());
    assert!(call(
        "/api/UserCommentChange",
        "comment-sig-2",
        "comment-session-2",
        None
    )
    .is_err());
    assert_eq!(
        call(
            "/api/OwnerInfoFetch",
            "comment-sig-2",
            "comment-session-2",
            None
        )
        .unwrap()["data"]["comment"]
            .as_str(),
        Some("二人目,hello")
    );
    call(
        "/api/UserCommentChange",
        "comment-sig-2",
        "comment-session-2",
        Some(Value::from("")),
    )
    .unwrap();
    assert_eq!(
        call(
            "/api/OwnerInfoFetch",
            "comment-sig-2",
            "comment-session-2",
            None
        )
        .unwrap()["data"]["comment"]
            .as_str(),
        Some("")
    );
    assert_eq!(
        call(
            "/api/OwnerInfoFetch",
            "comment-sig-1",
            "comment-session-1",
            None
        )
        .unwrap()["data"]["comment"]
            .as_str(),
        Some("first")
    );
    let names: Vec<(String, i64)> = inspect
        .prepare("SELECT name,name_change_count FROM players ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(names, vec![("one".into(), 0), ("two".into(), 0)]);
}

#[test]
fn present_receive_api_enforces_owner_and_returns_history_ids() {
    use rusqlite::OpenFlags;
    let uri = "file:present_receive_api_scope_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY,name TEXT NOT NULL,free_stones INTEGER NOT NULL,
             game_money INTEGER NOT NULL,signature_id TEXT NOT NULL UNIQUE,
             cipher_token BLOB NOT NULL,login_session TEXT NOT NULL);
         INSERT INTO players VALUES(1,'one',10,20,'gift-sig-1',zeroblob(48),'gift-session-1');
         INSERT INTO players VALUES(2,'two',30,40,'gift-sig-2',zeroblob(48),'gift-session-2');"
    ).unwrap();
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![0; 48]).unwrap();
    inspect.execute_batch(
        "INSERT INTO player_presents(present_unique_id,owner_unique_id,reward_kind,reward_id,reward_amount,description,distribution_time,receivable_term)
         VALUES(101,1,13,0,5,'first',1,100),(202,2,13,0,7,'second',1,100);"
    ).unwrap();
    let call =
        |signature: &str, session: &str, kind: Value, ids: Vec<Value>| -> Result<Value, String> {
            let request = Value::Map(vec![
                (Value::from("loginSessionToken"), Value::from(session)),
                (Value::from("presentBoxKind"), kind),
                (Value::from("presentUniqueIds"), Value::Array(ids)),
            ]);
            let mut bytes = Vec::new();
            write_value(&mut bytes, &request).unwrap();
            let response = game.dispatch_guest("/api/PresentReceive", &bytes, signature)?;
            let (cipher, _) = game.credentials(signature)?;
            let plaintext = unpack_binary(&cipher, &response.body).map_err(str::to_owned)?;
            read_value(&mut Cursor::new(plaintext)).map_err(|e| e.to_string())
        };
    assert!(call(
        "gift-sig-1",
        "gift-session-1",
        Value::from(0),
        vec![Value::from(101)]
    )
    .is_err());
    assert!(call(
        "gift-sig-1",
        "gift-session-1",
        Value::from(1),
        vec![Value::from(202)]
    )
    .is_err());
    assert!(call(
        "gift-sig-1",
        "gift-session-2",
        Value::from(1),
        vec![Value::from(101)]
    )
    .is_err());
    let first = call(
        "gift-sig-1",
        "gift-session-1",
        Value::from(1),
        vec![Value::from(101)],
    )
    .unwrap();
    let history_id = first["presentHistoryUniqueIds"][0].as_i64().unwrap();
    let stored: i64 = inspect
        .query_row(
            "SELECT history_id FROM player_present_history WHERE present_id=101",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(history_id, stored);
    assert!(call(
        "gift-sig-1",
        "gift-session-1",
        Value::from(1),
        vec![Value::from(101)]
    )
    .unwrap()["presentHistoryUniqueIds"]
        .as_array()
        .unwrap()
        .is_empty());
    let second = call(
        "gift-sig-2",
        "gift-session-2",
        Value::from(1),
        vec![Value::from(202)],
    )
    .unwrap();
    assert_eq!(
        second["presentHistoryUniqueIds"].as_array().unwrap().len(),
        1
    );
    let balances: Vec<i64> = inspect
        .prepare("SELECT free_stones FROM players ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(balances, vec![15, 37]);
}

#[test]
fn equipment_sell_and_lock_change_api_respect_owner_and_inventory() {
    use rusqlite::OpenFlags;
    let uri = "file:equipment_sell_lock_api_scope_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY,name TEXT NOT NULL,free_stones INTEGER NOT NULL,
             game_money INTEGER NOT NULL,signature_id TEXT NOT NULL UNIQUE,
             cipher_token BLOB NOT NULL,login_session TEXT NOT NULL);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB NOT NULL,version_code INTEGER NOT NULL);
         CREATE TABLE player_loadouts(player_id INTEGER NOT NULL,equipment_unique_id TEXT NOT NULL);
         INSERT INTO players VALUES(1,'one',10,100,'equip-sig-1',zeroblob(48),'equip-session-1');
         INSERT INTO players VALUES(2,'two',30,200,'equip-sig-2',zeroblob(48),'equip-session-2');"
    ).unwrap();
    store_master_cache(
        &db,
        "eqm",
        1,
        &["equipmentId", "equipmentKind", "equipmentSaleGroupId"],
        &[&["1110001", "1", "1"]],
    );
    store_master_cache(
        &db,
        "eqmm",
        1,
        &["materialId", "saleGroupId"],
        &[&["201", "4"]],
    );
    store_master_cache(
        &db,
        "eqsam",
        1,
        &[
            "equipmentSaleGroupId",
            "limitBreakCount",
            "obtainedGameMoneyCount",
        ],
        &[&["1", "0", "50"], &["4", "0", "3000"]],
    );
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![0; 48]).unwrap();
    inspect.execute_batch(
        "INSERT INTO player_equipments VALUES
         (1,'1','1110001','1','0','0','0','1','0','0'),
         (1,'2','1110001','1','0','0','0','1','9','0'),
         (2,'3','1110001','1','0','0','0','1','0','0');
         INSERT INTO player_equipment_materials(player_id,material_id,having_count) VALUES(1,201,5);"
    ).unwrap();
    let call = |path: &str, fields: Vec<(&str, Value)>| -> Result<Value, String> {
        let mut map = vec![(
            Value::from("loginSessionToken"),
            Value::from("equip-session-1"),
        )];
        map.extend(fields.into_iter().map(|(key, val)| (Value::from(key), val)));
        let mut bytes = Vec::new();
        write_value(&mut bytes, &Value::Map(map)).unwrap();
        let response = game.dispatch_guest(path, &bytes, "equip-sig-1")?;
        let (cipher, _) = game.credentials("equip-sig-1")?;
        let plain = unpack_binary(&cipher, &response.body).map_err(str::to_owned)?;
        read_value(&mut Cursor::new(plain)).map_err(|e| e.to_string())
    };
    let packed = |id: i64| Value::from((1_i64 << 32) | id);
    let lock = |id, locking| {
        call(
            "/api/EquipmentLockChange",
            vec![
                ("personalEquipmentId", packed(id)),
                ("locking", Value::Boolean(locking)),
            ],
        )
    };
    let sell = |ids: Vec<Value>, materials: Vec<Value>, amounts: Vec<Value>| {
        call(
            "/api/EquipmentSell",
            vec![
                ("personalEquipmentIds", Value::Array(ids)),
                ("materialIds", Value::Array(materials)),
                ("useAmounts", Value::Array(amounts)),
            ],
        )
    };
    assert!(lock(3, true).is_err());
    assert!(call(
        "/api/EquipmentLockChange",
        vec![
            ("personalEquipmentId", packed(1)),
            ("locking", Value::from(1))
        ]
    )
    .is_err());
    lock(1, true).unwrap();
    assert!(sell(vec![packed(1)], vec![], vec![]).is_err());
    assert!(sell(vec![packed(2)], vec![], vec![]).is_err());
    assert!(sell(vec![packed(3)], vec![], vec![]).is_err());
    assert!(sell(vec![], vec![Value::from(201)], vec![]).is_err());
    lock(1, false).unwrap();
    assert_eq!(
        sell(
            vec![packed(1)],
            vec![Value::from(201)],
            vec![Value::from(2)]
        )
        .unwrap(),
        Value::Map(Vec::new())
    );
    let money: Vec<i64> = inspect
        .prepare("SELECT game_money FROM players ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(money, vec![6150, 200]);
    let remaining: i64=inspect.query_row("SELECT having_count FROM player_equipment_materials WHERE player_id=1 AND material_id=201",[],|row|row.get(0)).unwrap();
    assert_eq!(remaining, 3);
    let equipments: i64 = inspect
        .query_row(
            "SELECT count(*) FROM player_equipments WHERE equipment_unique_id IN ('2','3')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(equipments, 2);
}

#[test]
fn raid_api_start_finish_and_session_fetch_are_owner_scoped() {
    use rusqlite::OpenFlags;
    let uri = "file:raid_api_owner_scope_test?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch("CREATE TABLE players(id INTEGER PRIMARY KEY,name TEXT NOT NULL,signature_id TEXT UNIQUE NOT NULL,cipher_token BLOB NOT NULL,login_session TEXT NOT NULL,free_stones INTEGER NOT NULL,game_money INTEGER NOT NULL);
        CREATE TABLE parties(id INTEGER PRIMARY KEY,player_id INTEGER NOT NULL);
        CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB NOT NULL,version_code INTEGER NOT NULL);
        INSERT INTO players VALUES(1,'one','raid-sig-1',zeroblob(48),'raid-session-1',10,20),(2,'two','raid-sig-2',zeroblob(48),'raid-session-2',30,40);
        INSERT INTO parties VALUES(11,1),(22,2);").unwrap();
    store_master_cache(
        &db,
        "raqbm",
        1,
        &[
            "raidQuestBossId",
            "beginnerWaveId",
            "intermediateWaveId",
            "advancedWaveId",
            "rareWaveId",
            "escapeSeconds",
            "rareEscapeSeconds",
        ],
        &[&["10501", "500571", "500572", "500573", "0", "7200", "0"]],
    );
    store_master_cache(
        &db,
        "waem",
        1,
        &["waveId", "enemyId"],
        &[&["500573", "100"]],
    );
    store_master_cache(&db, "enm", 1, &["enemyId", "hp"], &[&["100", "600000"]]);
    store_master_cache(
        &db,
        "raqbsm",
        1,
        &[
            "raidQuestBattleSettingsId",
            "advancedSelfConsumedBp",
            "eventSelfConsumedBp",
        ],
        &[&["1", "3", "4"]],
    );
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![0; 48]).unwrap();
    let call = |path: &str,
                signature: &str,
                session: &str,
                fields: Vec<(&str, Value)>|
     -> Result<Value, String> {
        let mut map = vec![(Value::from("loginSessionToken"), Value::from(session))];
        map.extend(
            fields
                .into_iter()
                .map(|(key, value)| (Value::from(key), value)),
        );
        let mut bytes = Vec::new();
        write_value(&mut bytes, &Value::Map(map)).unwrap();
        let response = game.dispatch_guest(path, &bytes, signature)?;
        let (cipher, _) = game.credentials(signature)?;
        let plain = unpack_binary(&cipher, &response.body).map_err(str::to_owned)?;
        read_value(&mut Cursor::new(plain)).map_err(|e| e.to_string())
    };
    call(
        "/api/RaidQuestBossRegister",
        "raid-sig-1",
        "raid-session-1",
        vec![
            ("raidQuestKind", Value::from(1)),
            ("raidQuestBossId", Value::from(10501)),
            ("raidQuestDifficulty", Value::from(3)),
            ("appearanceNumber", Value::from(1)),
        ],
    )
    .unwrap();
    let boss: i64 = inspect
        .query_row("SELECT client_id FROM raid_boss_client_state", [], |row| {
            row.get(0)
        })
        .unwrap();
    let start = || {
        vec![
            ("raidQuestKind", Value::from(1)),
            ("raidQuestBossUniqueId", Value::from(boss)),
            ("raidQuestBattleSettingsId", Value::from(1)),
            ("partyUniqueId", Value::from(11)),
            ("harvestMemoBinary", Value::Binary(vec![])),
        ]
    };
    assert!(call(
        "/api/RaidQuestStart",
        "raid-sig-2",
        "raid-session-2",
        start()
    )
    .is_err());
    let result = call(
        "/api/RaidQuestStart",
        "raid-sig-1",
        "raid-session-1",
        start(),
    )
    .unwrap();
    let token = result["battleSessionToken"].as_str().unwrap().to_owned();
    let session = call(
        "/api/BattleSessionFetch",
        "raid-sig-1",
        "raid-session-1",
        vec![("extraFetching", Value::Boolean(false))],
    )
    .unwrap();
    assert_eq!(session["started"].as_bool(), Some(true));
    assert_eq!(
        session["data"]["battleSessionToken"].as_str(),
        Some(token.as_str())
    );
    assert_eq!(session["data"]["ownerUniqueId"].as_i64(), Some(1));
    assert_eq!(
        session["data"]["raidQuestBossUniqueId"].as_i64(),
        Some(boss)
    );
    assert_eq!(
        call(
            "/api/BattleSessionFetch",
            "raid-sig-2",
            "raid-session-2",
            vec![]
        )
        .unwrap()["started"]
            .as_bool(),
        Some(false)
    );
    assert!(call(
        "/api/RaidQuestStart",
        "raid-sig-1",
        "raid-session-1",
        start()
    )
    .is_err());
    let finish = || {
        vec![
            ("battleSessionToken", Value::from(token.as_str())),
            ("damageValue", Value::from(50)),
            ("startHp", Value::from(600000)),
            ("partyRecordBinary", Value::Binary(vec![])),
        ]
    };
    assert!(call(
        "/api/RaidQuestFinish",
        "raid-sig-2",
        "raid-session-2",
        finish()
    )
    .is_err());
    assert_eq!(
        call(
            "/api/RaidQuestFinish",
            "raid-sig-1",
            "raid-session-1",
            finish()
        )
        .unwrap(),
        Value::Map(Vec::new())
    );
    assert!(call(
        "/api/RaidQuestFinish",
        "raid-sig-1",
        "raid-session-1",
        finish()
    )
    .is_err());
    assert_eq!(
        call(
            "/api/BattleSessionFetch",
            "raid-sig-1",
            "raid-session-1",
            vec![]
        )
        .unwrap()["started"]
            .as_bool(),
        Some(false)
    );
    let hp: i64 = inspect
        .query_row(
            "SELECT remaining_hp FROM raid_boss_client_state WHERE client_id=?1",
            [boss],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(hp, 599950);
}

#[test]
fn tower_entry_and_season_progress_are_owner_scoped_and_other_fetches_fall_back() {
    use rusqlite::OpenFlags;

    let uri = "file:tower_entry_api_owner_scope?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY, name TEXT NOT NULL, tutorial_step INTEGER NOT NULL DEFAULT 0,
            signature_id TEXT NOT NULL UNIQUE, cipher_token BLOB NOT NULL,
            login_session TEXT NOT NULL, free_stones INTEGER NOT NULL, game_money INTEGER NOT NULL);
         CREATE TABLE player_features(player_id INTEGER NOT NULL, feature TEXT NOT NULL,
            value BLOB, PRIMARY KEY(player_id,feature));
         CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB NOT NULL,version_code INTEGER NOT NULL);
         INSERT INTO players(id,name,signature_id,cipher_token,login_session,free_stones,game_money)
            VALUES(1,'one','tower-sig-1',zeroblob(48),'tower-session-1',10,20),
                  (2,'two','tower-sig-2',zeroblob(48),'tower-session-2',30,40);",
    ).unwrap();
    store_master_cache(
        &db,
        "tqsm",
        1,
        &["towerQuestSeasonId", "openStartTime", "openEndTime"],
        &[&["1", "0", "4102444800"], &["2", "0", "1"]],
    );
    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    let fallback_paths = [
        "/api/TowerQuestProgressFetch",
        "/api/TowerQuestNormalFloorProgressFetch",
        "/api/TowerQuestNormalProgressFetch",
        "/api/TowerQuestNormalSkipFetch",
        "/api/TowerQuestAnotherBattleProgressFetch",
        "/api/TowerQuestAnotherFloorProgressFetch",
        "/api/TowerQuestAnotherProgressFetch",
    ];
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![0; 48]).unwrap();
    let call = |path: &str,
                signature: &str,
                session: &str,
                season: Option<Value>|
     -> Result<Value, String> {
        let mut fields = vec![(Value::from("loginSessionToken"), Value::from(session))];
        if let Some(season) = season {
            fields.push((Value::from("towerQuestSeasonId"), season));
        }
        let mut bytes = Vec::new();
        write_value(&mut bytes, &Value::Map(fields)).unwrap();
        let response = game.dispatch_guest(path, &bytes, signature)?;
        let (cipher, _) = game.credentials(signature)?;
        let plaintext = unpack_binary(&cipher, &response.body).map_err(str::to_owned)?;
        read_value(&mut Cursor::new(plaintext)).map_err(|e| e.to_string())
    };
    let fetch = "/api/TowerQuestSeasonProgressFetch";
    assert!(
        call(fetch, "tower-sig-1", "tower-session-1", None).unwrap()["datas"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    for invalid in [
        None,
        Some(Value::from("1")),
        Some(Value::from(0)),
        Some(Value::from(2)),
        Some(Value::from(999)),
    ] {
        assert!(call(
            "/api/TowerQuestEntry",
            "tower-sig-1",
            "tower-session-1",
            invalid
        )
        .is_err());
    }
    assert!(call(
        "/api/TowerQuestEntry",
        "tower-sig-1",
        "tower-session-2",
        Some(Value::from(1))
    )
    .is_err());
    let exists: i64 = inspect.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='tower_season_progress'",
        [], |row| row.get(0)
    ).unwrap();
    assert_eq!(exists, 0, "failed requests must not create progress");
    assert_eq!(
        call(
            "/api/TowerQuestEntry",
            "tower-sig-1",
            "tower-session-1",
            Some(Value::from(1))
        )
        .unwrap(),
        Value::Map(Vec::new())
    );
    let first = call(fetch, "tower-sig-1", "tower-session-1", None).unwrap();
    let second = call(fetch, "tower-sig-2", "tower-session-2", None).unwrap();
    let header: Vec<Value> = contracts[fetch]["fields"]["header"]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| Value::from(field.as_str().unwrap()))
        .collect();
    assert_eq!(first["header"], Value::Array(header.clone()));
    assert_eq!(second["header"], Value::Array(header));
    assert_eq!(first["datas"][0][1].as_i64(), Some(1));
    assert_eq!(first["datas"][0][2].as_i64(), Some(1));
    assert_eq!(first["datas"][0][3].as_i64(), Some(0));
    assert_eq!(first["datas"][0][7].as_bool(), Some(false));
    assert!(second["datas"].as_array().unwrap().is_empty());
    inspect
        .execute(
            "UPDATE tower_season_progress SET clear_floor_count=4 WHERE owner_id=1",
            [],
        )
        .unwrap();
    call(
        "/api/TowerQuestEntry",
        "tower-sig-1",
        "tower-session-1",
        Some(Value::from(1)),
    )
    .unwrap();
    call(
        "/api/TowerQuestEntry",
        "tower-sig-2",
        "tower-session-2",
        Some(Value::from(1)),
    )
    .unwrap();
    assert_eq!(
        call(fetch, "tower-sig-1", "tower-session-1", None).unwrap()["datas"][0][3].as_i64(),
        Some(4)
    );
    let second = call(fetch, "tower-sig-2", "tower-session-2", None).unwrap();
    assert_eq!(second["datas"][0][1].as_i64(), Some(2));
    assert_eq!(second["datas"][0][3].as_i64(), Some(0));
    for path in fallback_paths {
        let response = call(path, "tower-sig-1", "tower-session-1", None).unwrap();
        let expected: Vec<Value> = contracts[path]["fields"]["header"]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| Value::from(field.as_str().unwrap()))
            .collect();
        assert_eq!(response["header"], Value::Array(expected), "{path}");
        assert!(response["datas"].as_array().unwrap().is_empty(), "{path}");
    }
}

#[test]
fn score_fights_team_api_validates_quest_units_and_owner() {
    use rusqlite::OpenFlags;
    let uri = "file:score_fights_team_api_scope?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY,name TEXT NOT NULL,signature_id TEXT UNIQUE NOT NULL,
             cipher_token BLOB NOT NULL,login_session TEXT NOT NULL,free_stones INTEGER NOT NULL,game_money INTEGER NOT NULL);
         CREATE TABLE units(id INTEGER PRIMARY KEY,player_id INTEGER NOT NULL,unit_id INTEGER NOT NULL,level INTEGER NOT NULL);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB NOT NULL,version_code INTEGER NOT NULL);
         INSERT INTO players VALUES(1,'one','score-sig-1',zeroblob(48),'score-session-1',10,20),
                                   (2,'two','score-sig-2',zeroblob(48),'score-session-2',30,40);
         INSERT INTO units VALUES(100,1,1001,1),(101,1,1002,1),(200,2,2001,1);"
    ).unwrap();
    store_master_cache(
        &db,
        "scfbm",
        1,
        &["battleId", "questId"],
        &[&["1231", "123"], &["1232", "123"], &["4561", "456"]],
    );
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![0; 48]).unwrap();
    let call = |signature: &str,
                session: &str,
                quest: Value,
                battles: Vec<i64>,
                units: Vec<i64>|
     -> Result<Value, String> {
        let mut map = vec![
            (Value::from("loginSessionToken"), Value::from(session)),
            (Value::from("questId"), quest),
            (
                Value::from("battleIds"),
                Value::Array(battles.iter().copied().map(Value::from).collect()),
            ),
            (
                Value::from("unitUniqueIdsSet"),
                Value::Array(
                    units
                        .iter()
                        .map(|id| {
                            Value::Array(
                                [*id, 0, 0, 0, 0, 0].into_iter().map(Value::from).collect(),
                            )
                        })
                        .collect(),
                ),
            ),
            (
                Value::from("scoreKeeps"),
                Value::Array(battles.iter().map(|_| Value::Boolean(true)).collect()),
            ),
            (
                Value::from("scoreLoads"),
                Value::Array(battles.iter().map(|_| Value::Boolean(false)).collect()),
            ),
        ];
        let mut bytes = Vec::new();
        write_value(&mut bytes, &Value::Map(std::mem::take(&mut map))).unwrap();
        let response =
            game.dispatch_guest("/api/ScoreFightsTeamPartyOrganize", &bytes, signature)?;
        let (cipher, _) = game.credentials(signature)?;
        let plain = unpack_binary(&cipher, &response.body).map_err(str::to_owned)?;
        read_value(&mut Cursor::new(plain)).map_err(|e| e.to_string())
    };
    assert_eq!(
        call(
            "score-sig-1",
            "score-session-1",
            Value::from(123),
            vec![1231],
            vec![100]
        )
        .unwrap(),
        Value::Map(Vec::new())
    );
    assert_eq!(
        call(
            "score-sig-2",
            "score-session-2",
            Value::from(123),
            vec![1231],
            vec![200]
        )
        .unwrap(),
        Value::Map(Vec::new())
    );
    assert!(call(
        "score-sig-1",
        "score-session-1",
        Value::from(123),
        vec![1231],
        vec![200]
    )
    .is_err());
    assert!(call(
        "score-sig-1",
        "score-session-1",
        Value::from(123),
        vec![1231, 1232],
        vec![101, 999]
    )
    .is_err());
    assert!(call(
        "score-sig-1",
        "score-session-1",
        Value::from(456),
        vec![1231],
        vec![101]
    )
    .is_err());
    assert!(call(
        "score-sig-1",
        "score-session-1",
        Value::Nil,
        vec![1231],
        vec![101]
    )
    .is_err());
    assert!(call(
        "score-sig-1",
        "score-session-2",
        Value::from(123),
        vec![1231],
        vec![101]
    )
    .is_err());
    let rows: Vec<(i64,i64,i64,i64,bool,bool)>=inspect
        .prepare("SELECT owner_unique_id,quest_id,battle_id,unit_unique_id1,score_keep,score_load FROM score_fights_team_progress_records ORDER BY owner_unique_id")
        .unwrap().query_map([],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?)))
        .unwrap().collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(
        rows,
        vec![
            (1, 123, 1231, 100, true, false),
            (2, 123, 1231, 200, true, false)
        ]
    );
}

#[test]
fn guild_chat_apis_round_trip_and_isolate_owners_and_guilds() {
    use rusqlite::OpenFlags;
    let uri = "file:guild_chat_api_scope?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY,name TEXT NOT NULL,signature_id TEXT UNIQUE NOT NULL,
             cipher_token BLOB NOT NULL,login_session TEXT NOT NULL,free_stones INTEGER NOT NULL,game_money INTEGER NOT NULL);
         CREATE TABLE guild_memberships(owner_id INTEGER PRIMARY KEY,guild_id INTEGER NOT NULL);
         INSERT INTO players VALUES
             (1,'one','chat-sig-1',zeroblob(48),'chat-session-1',10,20),
             (2,'two','chat-sig-2',zeroblob(48),'chat-session-2',30,40),
             (3,'three','chat-sig-3',zeroblob(48),'chat-session-3',50,60);
         INSERT INTO guild_memberships VALUES(1,10),(2,10),(3,20);",
    ).unwrap();
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![0; 48]).unwrap();
    let call = |path: &str,
                player: i64,
                session: &str,
                fields: Vec<(&str, Value)>|
     -> Result<Value, String> {
        let signature = format!("chat-sig-{player}");
        let mut values = vec![(Value::from("loginSessionToken"), Value::from(session))];
        values.extend(
            fields
                .into_iter()
                .map(|(key, value)| (Value::from(key), value)),
        );
        let mut bytes = Vec::new();
        write_value(&mut bytes, &Value::Map(values)).unwrap();
        let response = game.dispatch_guest(path, &bytes, &signature)?;
        let (cipher, _) = game.credentials(&signature)?;
        let plain = unpack_binary(&cipher, &response.body).map_err(str::to_owned)?;
        read_value(&mut Cursor::new(plain)).map_err(|e| e.to_string())
    };
    let request = |token: &str| vec![("chatSessionToken", Value::from(token))];
    assert_eq!(
        call("/api/ChatSessionFetch", 1, "chat-session-1", vec![]).unwrap()["started"].as_bool(),
        Some(false)
    );
    let start1 = call("/api/GuildChatStart", 1, "chat-session-1", vec![]).unwrap();
    let token1 = start1["chatSessionToken"].as_str().unwrap().to_owned();
    let start2 = call("/api/GuildChatStart", 2, "chat-session-2", vec![]).unwrap();
    let token2 = start2["chatSessionToken"].as_str().unwrap().to_owned();
    let start3 = call("/api/GuildChatStart", 3, "chat-session-3", vec![]).unwrap();
    let token3 = start3["chatSessionToken"].as_str().unwrap().to_owned();

    let active = call("/api/ChatSessionFetch", 1, "chat-session-1", vec![]).unwrap();
    assert_eq!(active["started"].as_bool(), Some(true));
    assert_eq!(active["data"]["ownerUniqueId"].as_i64(), Some(1));
    assert_eq!(active["data"]["guildUniqueId"].as_i64(), Some(10));
    assert_eq!(
        active["data"]["chatSessionToken"].as_str(),
        Some(token1.as_str())
    );
    assert!(call("/api/GuildChatStart", 1, "chat-session-2", vec![]).is_err());

    let comment = |token: &str, number: i64, text: &str| {
        vec![
            ("chatSessionToken", Value::from(token)),
            ("sessionSpeechNumber", Value::from(number)),
            ("comment", Value::from(text)),
        ]
    };
    assert!(call(
        "/api/GuildChatCommentPost",
        2,
        "chat-session-2",
        comment(&token1, 1, "forged")
    )
    .is_err());
    call(
        "/api/GuildChatCommentPost",
        1,
        "chat-session-1",
        comment(&token1, 1, "hello"),
    )
    .unwrap();
    call(
        "/api/GuildChatStampPost",
        1,
        "chat-session-1",
        vec![
            ("chatSessionToken", Value::from(token1.as_str())),
            ("sessionSpeechNumber", Value::from(2)),
            ("chatStampId", Value::from(7)),
        ],
    )
    .unwrap();
    call(
        "/api/GuildChatCommentPost",
        2,
        "chat-session-2",
        comment(&token2, 1, "reply"),
    )
    .unwrap();
    call(
        "/api/GuildChatCommentPost",
        3,
        "chat-session-3",
        comment(&token3, 1, "other guild"),
    )
    .unwrap();
    let first = call(
        "/api/GuildChatMessageListFetch",
        2,
        "chat-session-2",
        vec![],
    )
    .unwrap();
    assert_eq!(
        first["header"],
        Value::Array(
            [
                "chatMessageUniqueId",
                "originOwnerUniqueId",
                "chatTargetUniqueId",
                "comment",
                "chatStampId",
                "sentTime"
            ]
            .into_iter()
            .map(Value::from)
            .collect()
        )
    );
    let rows = first["datas"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0][3].as_str(), Some("hello"));
    assert_eq!(rows[1][4].as_i64(), Some(7));
    assert_eq!(rows[2][3].as_str(), Some("reply"));
    let foreign = call(
        "/api/GuildChatMessageListFetch",
        3,
        "chat-session-3",
        vec![],
    )
    .unwrap();
    assert_eq!(foreign["datas"].as_array().unwrap().len(), 1);
    assert_eq!(foreign["datas"][0][3].as_str(), Some("other guild"));

    let id = rows[0][0].as_i64().unwrap();
    call(
        "/api/GuildChatMessageDelete",
        2,
        "chat-session-2",
        vec![
            ("chatSessionToken", Value::from(token2.as_str())),
            ("chatMessageUniqueId", Value::from(id)),
        ],
    )
    .unwrap();
    assert_eq!(
        call(
            "/api/GuildChatMessageListFetch",
            1,
            "chat-session-1",
            vec![]
        )
        .unwrap()["datas"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    call(
        "/api/GuildChatMessageDelete",
        1,
        "chat-session-1",
        vec![
            ("chatSessionToken", Value::from(token1.as_str())),
            ("chatMessageUniqueId", Value::from(id)),
        ],
    )
    .unwrap();
    call("/api/GuildChatRead", 2, "chat-session-2", request(&token2)).unwrap();
    let read: i64 = inspect
        .query_row(
            "SELECT last_message_id FROM guild_chat_reads WHERE owner_id=2 AND guild_id=10",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(read, rows[2][0].as_i64().unwrap());
    assert!(call(
        "/api/GuildChatFinish",
        2,
        "chat-session-2",
        request(&token1)
    )
    .is_err());
    call(
        "/api/GuildChatFinish",
        1,
        "chat-session-1",
        request(&token1),
    )
    .unwrap();
    assert_eq!(
        call("/api/ChatSessionFetch", 1, "chat-session-1", vec![]).unwrap()["started"].as_bool(),
        Some(false)
    );
    assert_eq!(
        call("/api/ChatSessionFetch", 2, "chat-session-2", vec![]).unwrap()["started"].as_bool(),
        Some(true)
    );
    assert!(call(
        "/api/GuildChatCommentPost",
        1,
        "chat-session-1",
        comment(&token1, 3, "after finish")
    )
    .is_err());
}

#[test]
fn raid_relief_request_api_checks_owner_kind_and_boss_state() {
    use rusqlite::{params, OpenFlags};
    let uri = "file:raid_relief_request_api_scope?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY,name TEXT NOT NULL,signature_id TEXT UNIQUE NOT NULL,
            cipher_token BLOB NOT NULL,login_session TEXT NOT NULL,free_stones INTEGER NOT NULL,game_money INTEGER NOT NULL);
         INSERT INTO players VALUES
            (1,'one','relief-sig-1',zeroblob(48),'relief-session-1',10,20),
            (2,'two','relief-sig-2',zeroblob(48),'relief-session-2',30,40);"
    ).unwrap();
    ayakashi_re::raid_boss::ensure_schema(&db).unwrap();
    for (id, owner, kind, escape) in [
        ("relief-one", 1, "1", 4102444800_i64),
        ("relief-two", 2, "1", 4102444800),
        ("relief-expired", 1, "1", 1),
    ] {
        db.execute(
            "INSERT INTO raid_quest_bosses(
                raid_quest_boss_unique_id,owner_unique_id,raid_quest_kind,raid_quest_boss_id,
                raid_quest_difficulty,raid_quest_boss_state,appearance_number,appearance_time,
                remaining_hp,escape_time,damage_log_binary,appeared_raid_event_story_id,
                appeared_guild_battle_boss_id,guild_battle_id,lap_number,turn_number,reward_receive_log_binary
             ) VALUES(?1,?2,?3,10501,1,1,CASE WHEN ?1='relief-expired' THEN 2 ELSE 1 END,0,100,?4,?5,0,0,0,0,0,?5)",
            params![id,owner,kind,escape,vec![0x90u8]],
        ).unwrap();
    }
    ayakashi_re::raid_boss::ensure_schema(&db).unwrap();
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![0; 48]).unwrap();
    let client_id = |id: &str| -> i64 {
        inspect
            .query_row(
                "SELECT client_id FROM raid_boss_client_state WHERE legacy_id=?1",
                [id],
                |row| row.get(0),
            )
            .unwrap()
    };
    let call =
        |signature: &str, session: &str, kind: Value, boss: Value| -> Result<Value, String> {
            let request = Value::Map(vec![
                (Value::from("loginSessionToken"), Value::from(session)),
                (Value::from("raidQuestKind"), kind),
                (Value::from("raidQuestBossUniqueId"), boss),
            ]);
            let mut bytes = Vec::new();
            write_value(&mut bytes, &request).unwrap();
            let response = game.dispatch_guest("/api/RaidQuestReliefRequest", &bytes, signature)?;
            let (cipher, _) = game.credentials(signature)?;
            let plain = unpack_binary(&cipher, &response.body).map_err(str::to_owned)?;
            read_value(&mut Cursor::new(plain)).map_err(|e| e.to_string())
        };
    let first = client_id("relief-one");
    let second = client_id("relief-two");
    let expired = client_id("relief-expired");
    assert!(call(
        "relief-sig-2",
        "relief-session-2",
        Value::from(1),
        Value::from(first)
    )
    .is_err());
    assert!(call(
        "relief-sig-1",
        "relief-session-1",
        Value::from(2),
        Value::from(first)
    )
    .is_err());
    assert!(call(
        "relief-sig-1",
        "relief-session-1",
        Value::from(1),
        Value::from(expired)
    )
    .is_err());
    assert!(call(
        "relief-sig-1",
        "relief-session-1",
        Value::from(0),
        Value::from(first)
    )
    .is_err());
    assert!(call(
        "relief-sig-1",
        "relief-session-2",
        Value::from(1),
        Value::from(first)
    )
    .is_err());
    assert_eq!(
        call(
            "relief-sig-1",
            "relief-session-1",
            Value::from(1),
            Value::from(first)
        )
        .unwrap(),
        Value::Map(Vec::new())
    );
    assert_eq!(
        call(
            "relief-sig-2",
            "relief-session-2",
            Value::from(1),
            Value::from(second)
        )
        .unwrap(),
        Value::Map(Vec::new())
    );
    let counts: Vec<(String,i64,i64)> = inspect.prepare(
        "SELECT raid_quest_boss_unique_id,relief_request_count,last_relief_request_time FROM raid_quest_bosses ORDER BY raid_quest_boss_unique_id"
    ).unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))
        .unwrap().collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(counts[0], ("relief-expired".to_owned(), 0, 0));
    assert_eq!(counts[1].1, 1);
    assert_eq!(counts[2].1, 1);
    assert!(counts[1].2 > 0 && counts[2].2 > 0);
}

#[test]
fn payment_inventory_fetches_use_authenticated_owner() {
    use rusqlite::OpenFlags;
    let uri = "file:payment_inventory_api_scope?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY,name TEXT NOT NULL,signature_id TEXT UNIQUE NOT NULL,
          cipher_token BLOB NOT NULL,login_session TEXT NOT NULL,free_stones INTEGER NOT NULL,game_money INTEGER NOT NULL);
         INSERT INTO players VALUES
          (1,'one','pay-sig-1',zeroblob(48),'pay-session-1',10,20),
          (2,'two','pay-sig-2',zeroblob(48),'pay-session-2',30,40);"
    ).unwrap();
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![0; 48]).unwrap();
    inspect.execute_batch(
        "INSERT INTO charged_payment_stones(player_id,payment_item_id,issue_count,remaining_count,issue_time)
          VALUES(1,901,5,5,100),(2,902,7,7,200);
         INSERT INTO payment_item_buy_records(player_id,payment_item_id,bought_count,last_buy_time,
           daily_bought_count,daily_key,weekly_bought_count,weekly_key,monthly_bought_count,monthly_key)
          VALUES(1,901,1,100,1,0,1,0,1,0),(2,902,2,200,2,0,2,0,2,0);"
    ).unwrap();
    let call = |path: &str, signature: &str, session: &str| -> Result<Value, String> {
        let request = Value::Map(vec![(
            Value::from("loginSessionToken"),
            Value::from(session),
        )]);
        let mut bytes = Vec::new();
        write_value(&mut bytes, &request).unwrap();
        let response = game.dispatch_guest(path, &bytes, signature)?;
        let (cipher, _) = game.credentials(signature)?;
        let plain = unpack_binary(&cipher, &response.body).map_err(str::to_owned)?;
        read_value(&mut Cursor::new(plain)).map_err(|e| e.to_string())
    };
    for path in [
        "/api/ChargedPaymentStoneListFetch",
        "/api/PaymentItemBuyRecordFetch",
    ] {
        let first = call(path, "pay-sig-1", "pay-session-1").unwrap();
        let second = call(path, "pay-sig-2", "pay-session-2").unwrap();
        assert_eq!(first["datas"].as_array().unwrap().len(), 1);
        assert_eq!(second["datas"].as_array().unwrap().len(), 1);
        assert_eq!(first["datas"][0][1].as_str(), Some("1"));
        assert_eq!(first["datas"][0][2].as_str(), Some("901"));
        assert_eq!(second["datas"][0][1].as_str(), Some("2"));
        assert_eq!(second["datas"][0][2].as_str(), Some("902"));
        assert!(call(path, "pay-sig-1", "pay-session-2").is_err());
    }
}

#[test]
fn payment_settlement_apply_api_claims_an_issued_order_once() {
    use rusqlite::OpenFlags;
    let uri = "file:payment_settlement_apply_api_scope?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY,name TEXT NOT NULL,signature_id TEXT UNIQUE NOT NULL,
          cipher_token BLOB NOT NULL,login_session TEXT NOT NULL,free_stones INTEGER NOT NULL,game_money INTEGER NOT NULL);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB NOT NULL,version_code INTEGER NOT NULL);
         INSERT INTO players VALUES
          (1,'one','apply-sig-1',zeroblob(48),'apply-session-1',10,20),
          (2,'two','apply-sig-2',zeroblob(48),'apply-session-2',30,40);"
    ).unwrap();
    store_master_cache(
        &db,
        "paim",
        1,
        &["paymentItemId", "money"],
        &[&["900", "120"]],
    );
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![0; 48]).unwrap();
    inspect
        .execute(
            "INSERT INTO local_dmm_orders(payment_id,payment_item_id,price,status)
         VALUES('sdk-order',900,120,'issued')",
            [],
        )
        .unwrap();
    inspect
        .execute(
            "INSERT INTO local_dmm_order_issuers VALUES('sdk-order',1)",
            [],
        )
        .unwrap();
    let call =
        |signature: &str, session: &str, item_id: i64, receipt: Value| -> Result<Value, String> {
            let request = Value::Map(vec![
                (Value::from("loginSessionToken"), Value::from(session)),
                (Value::from("paymentItemId"), Value::from(item_id)),
                (Value::from("receipt"), receipt),
            ]);
            let mut bytes = Vec::new();
            write_value(&mut bytes, &request).unwrap();
            let response =
                game.dispatch_guest("/api/PaymentItemSettlementApply", &bytes, signature)?;
            let (cipher, _) = game.credentials(signature)?;
            let plain = unpack_binary(&cipher, &response.body).map_err(str::to_owned)?;
            read_value(&mut Cursor::new(plain)).map_err(|e| e.to_string())
        };
    let receipt = Value::from(r#"{"paymentId":"sdk-order","price":120}"#);
    assert!(call("apply-sig-2", "apply-session-2", 900, receipt.clone()).is_err());
    let unchanged: (Option<i64>, String) = inspect
        .query_row(
            "SELECT owner_id,status FROM local_dmm_orders WHERE payment_id='sdk-order'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(unchanged, (None, "issued".into()));
    inspect
        .execute(
            "INSERT INTO local_dmm_orders VALUES('legacy-order',900,120,NULL,'issued')",
            [],
        )
        .unwrap();
    assert!(call(
        "apply-sig-1",
        "apply-session-1",
        900,
        Value::from(r#"{"paymentId":"legacy-order","price":120}"#)
    )
    .is_err());
    let legacy: (Option<i64>, String) = inspect
        .query_row(
            "SELECT owner_id,status FROM local_dmm_orders WHERE payment_id='legacy-order'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(legacy, (None, "issued".into()));
    assert!(call("apply-sig-1", "apply-session-2", 900, receipt.clone()).is_err());
    assert!(call("apply-sig-1", "apply-session-1", 900, Value::from(1)).is_err());
    assert!(call("apply-sig-1", "apply-session-1", 901, receipt.clone()).is_err());
    assert!(call(
        "apply-sig-1",
        "apply-session-1",
        900,
        Value::from(r#"{"paymentId":"sdk-order","price":121}"#)
    )
    .is_err());
    assert_eq!(
        call("apply-sig-1", "apply-session-1", 900, receipt.clone()).unwrap(),
        Value::Map(Vec::new())
    );
    assert_eq!(
        call("apply-sig-1", "apply-session-1", 900, receipt.clone()).unwrap(),
        Value::Map(Vec::new())
    );
    assert!(call("apply-sig-2", "apply-session-2", 900, receipt).is_err());

    let records: Vec<(i64,i64,i64)> = inspect.prepare(
        "SELECT player_id,payment_item_id,state FROM dmm_payment_settlements ORDER BY player_id"
    ).unwrap().query_map([],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap()
        .collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(records, vec![(1, 900, 1)]);
    let order: (Option<i64>, String) = inspect
        .query_row(
            "SELECT owner_id,status FROM local_dmm_orders WHERE payment_id='sdk-order'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(order, (Some(1), "claimed".into()));
    let balances: Vec<i64> = inspect
        .prepare("SELECT free_stones FROM players ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(balances, vec![10, 30]);
}

#[test]
fn payment_decide_refer_and_liquidate_are_owner_scoped_and_atomic() {
    use rusqlite::OpenFlags;
    let uri = "file:payment_flow_api_atomic?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY,name TEXT NOT NULL,signature_id TEXT UNIQUE NOT NULL,
         cipher_token BLOB NOT NULL,login_session TEXT NOT NULL,free_stones INTEGER NOT NULL,game_money INTEGER NOT NULL);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB NOT NULL,version_code INTEGER NOT NULL);
         INSERT INTO players VALUES(1,'one','flow-1',zeroblob(48),'session-1',10,20),
         (2,'two','flow-2',zeroblob(48),'session-2',10,20);"
    ).unwrap();
    store_master_cache(
        &db,
        "paim",
        1,
        &[
            "paymentItemId",
            "money",
            "grantChargedPaymentStoneCount",
            "grantPassportId",
            "bonusRewardKind",
            "bonusRewardId",
            "bonusRewardAmount",
            "buyableCondition",
            "buyableCycleKind",
            "buyableLimitCount",
            "buyableTermKind",
            "buyableTermValue1",
            "buyableTermValue2",
            "limitedTimeShopConditionId",
        ],
        &[&[
            "900",
            "120",
            "5",
            "0",
            "0",
            "0",
            "0",
            "0",
            "0",
            "-1",
            "1",
            "0",
            "9999999999",
            "0",
        ]],
    );
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![0; 48]).unwrap();
    inspect
        .execute(
            "INSERT INTO local_dmm_orders VALUES('flow-order',900,120,NULL,'issued')",
            [],
        )
        .unwrap();
    inspect
        .execute(
            "INSERT INTO local_dmm_order_issuers VALUES('flow-order',1)",
            [],
        )
        .unwrap();
    let call = |path: &str, owner: i64, mut fields: Vec<(Value, Value)>| -> Result<Value, String> {
        fields.push((
            Value::from("loginSessionToken"),
            Value::from(format!("session-{owner}")),
        ));
        let mut bytes = Vec::new();
        write_value(&mut bytes, &Value::Map(fields)).unwrap();
        let signature = format!("flow-{owner}");
        let response = game.dispatch_guest(path, &bytes, &signature)?;
        let (cipher, _) = game.credentials(&signature)?;
        let plain = unpack_binary(&cipher, &response.body).map_err(str::to_owned)?;
        read_value(&mut Cursor::new(plain)).map_err(|e| e.to_string())
    };
    let apply = vec![
        (Value::from("paymentItemId"), Value::from(900)),
        (
            Value::from("receipt"),
            Value::from(r#"{"paymentId":"flow-order","price":120}"#),
        ),
    ];
    call("/api/PaymentItemSettlementApply", 1, apply).unwrap();
    let id: i64 = inspect
        .query_row(
            "SELECT settlement_id FROM dmm_payment_settlements",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let list = call("/api/UnliquidatedPaymentItemListFetch", 1, vec![]).unwrap();
    let row = list["datas"][0].as_array().unwrap();
    assert_eq!(row.len(), 8);
    assert_eq!(row[0].as_str(), Some(id.to_string().as_str()));
    assert_eq!(row[1].as_str(), Some("1"));
    assert_eq!(row[2].as_str(), Some("900"));
    assert_eq!(row[3].as_str(), Some(""));
    assert_eq!(row[4].as_str(), Some("1"));
    assert_eq!(row[6].as_str(), Some("0"));
    assert_eq!(row[7].as_str(), Some("0"));
    assert!(
        call("/api/UnliquidatedPaymentItemListFetch", 2, vec![]).unwrap()["datas"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let decide = vec![
        (
            Value::from("paymentItemSettlementUniqueId"),
            Value::from(id),
        ),
        (Value::from("dmmPaymentStatus"), Value::from(2)),
        (Value::from("settlementToken"), Value::from("flow-token")),
    ];
    let liquidate = vec![(
        Value::from("paymentItemSettlementUniqueId"),
        Value::from(id),
    )];
    assert!(call("/api/PaymentItemPaidDecide", 1, decide.clone()).is_err());
    assert!(call("/api/PaymentItemLiquidate", 1, liquidate.clone()).is_err());
    inspect
        .execute(
            "INSERT INTO local_dmm_orders VALUES('other-order',900,120,1,'completed')",
            [],
        )
        .unwrap();
    assert!(call("/api/PaymentItemPaidDecide", 1, decide.clone()).is_err());
    inspect
        .execute(
            "UPDATE local_dmm_orders SET status='completed' WHERE payment_id='flow-order'",
            [],
        )
        .unwrap();
    assert!(call("/api/PaymentItemPaidDecide", 2, decide.clone()).is_err());
    call("/api/PaymentItemPaidDecide", 1, decide.clone()).unwrap();
    call("/api/PaymentItemPaidDecide", 1, decide).unwrap();
    let state = call(
        "/api/PaymentItemSettlementStateRefer",
        1,
        vec![(Value::from("settlementToken"), Value::from("flow-token"))],
    )
    .unwrap();
    assert_eq!(state["state"].as_i64(), Some(2));
    let list = call("/api/UnliquidatedPaymentItemListFetch", 1, vec![]).unwrap();
    let row = list["datas"][0].as_array().unwrap();
    assert_eq!(row[3].as_str(), Some("flow-token"));
    assert_eq!(row[4].as_str(), Some("2"));
    assert!(row[6].as_str().unwrap().parse::<i64>().unwrap() > 0);
    assert!(call(
        "/api/PaymentItemSettlementStateRefer",
        2,
        vec![(Value::from("settlementToken"), Value::from("flow-token"))]
    )
    .is_err());
    assert!(call("/api/PaymentItemLiquidate", 2, liquidate.clone()).is_err());
    inspect.execute_batch("CREATE TRIGGER fail_flow BEFORE UPDATE OF state ON dmm_payment_settlements WHEN NEW.state=3 BEGIN SELECT RAISE(ABORT,'forced'); END;").unwrap();
    assert!(call("/api/PaymentItemLiquidate", 1, liquidate.clone()).is_err());
    let count: i64 = inspect
        .query_row("SELECT count(*) FROM charged_payment_stones", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
    inspect.execute_batch("DROP TRIGGER fail_flow").unwrap();
    let result = call("/api/PaymentItemLiquidate", 1, liquidate.clone()).unwrap();
    assert_eq!(result["chargedPaymentStoneCount"].as_i64(), Some(5));
    assert_eq!(result["passportId"].as_i64(), Some(0));
    assert_eq!(result["bonus"]["rewardKind"].as_i64(), Some(0));
    assert_eq!(result["bonus"]["rewardId"].as_i64(), Some(0));
    assert_eq!(result["bonus"]["rewardAmount"].as_i64(), Some(0));
    assert_eq!(result["bonus"]["rewardStatus"].as_i64(), Some(0));
    assert_eq!(
        result,
        call("/api/PaymentItemLiquidate", 1, liquidate).unwrap()
    );
    let count: i64 = inspect
        .query_row("SELECT count(*) FROM charged_payment_stones", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(count, 1);
    let state = call(
        "/api/PaymentItemSettlementStateRefer",
        1,
        vec![(Value::from("settlementToken"), Value::from("flow-token"))],
    )
    .unwrap();
    assert_eq!(state["state"].as_i64(), Some(3));
    assert!(
        call("/api/UnliquidatedPaymentItemListFetch", 1, vec![]).unwrap()["datas"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[allow(dead_code)]
mod payment_sdk_test_adapter {
    include!("../src/bin/sdk-server.rs");

    pub struct TestSdk(Arc<SdkState>);

    impl TestSdk {
        pub fn new(database: Connection) -> Self {
            Self(Arc::new(SdkState {
                sdk: Sdk::new(Connection::open_in_memory().unwrap()).unwrap(),
                client: reqwest::Client::new(),
                database: Arc::new(Mutex::new(database)),
            }))
        }

        pub async fn issue(&self) -> String {
            let mut headers = HeaderMap::new();
            headers.insert("x-local-original-host", "osapi.dmm.com".parse().unwrap());
            headers.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
            let response = handle(
                State(self.0.clone()), Method::POST,
                OriginalUri(axum::http::Uri::from_static(DMM_PAYMENT_PATH)),
                headers,
                Bytes::from_static(br#"{"paymentItems":[{"itemId":"integration-product","quantity":1,"unitPrice":120}]}"#),
            ).await;
            assert_eq!(response.status(), StatusCode::CREATED);
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            let json: Value = serde_json::from_slice(&body).unwrap();
            json["entry"]["paymentId"].as_str().unwrap().to_owned()
        }

        pub async fn callback(&self, method: Method, payment_id: &str) -> StatusCode {
            let mut headers = HeaderMap::new();
            headers.insert("x-local-original-host", "game.ayarabu.com".parse().unwrap());
            let uri = format!("{DMM_CALLBACK_PATH}?paymentId={payment_id}")
                .parse()
                .unwrap();
            handle(
                State(self.0.clone()),
                method,
                OriginalUri(uri),
                headers,
                Bytes::new(),
            )
            .await
            .status()
        }
    }
}

#[tokio::test]
async fn sdk_issue_claim_callback_paid_and_liquidate_share_one_order() {
    use axum::http::{Method, StatusCode};
    use rusqlite::OpenFlags;
    let uri = "file:sdk_game_capability_integration?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY,name TEXT NOT NULL,signature_id TEXT UNIQUE NOT NULL,
         cipher_token BLOB NOT NULL,login_session TEXT NOT NULL,free_stones INTEGER NOT NULL,game_money INTEGER NOT NULL);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB NOT NULL,version_code INTEGER NOT NULL);
         INSERT INTO players VALUES(1,'one','cap-1',zeroblob(48),'cap-session-1',10,20);"
    ).unwrap();
    store_master_cache(
        &db,
        "paim",
        1,
        &[
            "paymentItemId",
            "money",
            "dmmReleaseProductId",
            "grantChargedPaymentStoneCount",
            "grantPassportId",
            "bonusRewardKind",
            "bonusRewardId",
            "bonusRewardAmount",
            "buyableCondition",
            "buyableCycleKind",
            "buyableLimitCount",
            "buyableTermKind",
            "buyableTermValue1",
            "buyableTermValue2",
            "limitedTimeShopConditionId",
        ],
        &[&[
            "900",
            "120",
            "integration-product",
            "5",
            "0",
            "0",
            "0",
            "0",
            "0",
            "0",
            "-1",
            "1",
            "0",
            "9999999999",
            "0",
        ]],
    );
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let sdk =
        payment_sdk_test_adapter::TestSdk::new(Connection::open_with_flags(uri, flags).unwrap());
    let game = Game::new(db, vec![0; 48]).unwrap();
    let call = |path: &str, owner: i64, mut fields: Vec<(Value, Value)>| -> Result<Value, String> {
        fields.push((
            Value::from("loginSessionToken"),
            Value::from(format!("cap-session-{owner}")),
        ));
        let mut bytes = Vec::new();
        write_value(&mut bytes, &Value::Map(fields)).unwrap();
        let signature = format!("cap-{owner}");
        let response = game.dispatch_guest(path, &bytes, &signature)?;
        let (cipher, _) = game.credentials(&signature)?;
        let plain = unpack_binary(&cipher, &response.body).map_err(str::to_owned)?;
        read_value(&mut Cursor::new(plain)).map_err(|e| e.to_string())
    };
    let payment_id = sdk.issue().await;
    let issuer: i64 = inspect
        .query_row(
            "SELECT owner_id FROM local_dmm_order_issuers WHERE payment_id=?1",
            [&payment_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(issuer, 1);
    inspect
        .execute(
            "INSERT INTO players VALUES(2,'two','cap-2',zeroblob(48),'cap-session-2',10,20)",
            [],
        )
        .unwrap();
    let uuid = uuid::Uuid::parse_str(&payment_id).unwrap();
    assert_eq!(uuid.get_version_num(), 4);
    let apply = vec![
        (Value::from("paymentItemId"), Value::from(900)),
        (
            Value::from("receipt"),
            Value::from(format!(r#"{{"paymentId":"{payment_id}","price":120}}"#)),
        ),
    ];
    assert!(call("/api/PaymentItemSettlementApply", 2, apply.clone()).is_err());
    let order: (Option<i64>, String) = inspect
        .query_row(
            "SELECT owner_id,status FROM local_dmm_orders WHERE payment_id=?1",
            [&payment_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(order, (None, "issued".into()));
    call("/api/PaymentItemSettlementApply", 1, apply.clone()).unwrap();
    assert!(call("/api/PaymentItemSettlementApply", 2, apply.clone()).is_err());
    call("/api/PaymentItemSettlementApply", 1, apply).unwrap();
    let id: i64 = inspect
        .query_row(
            "SELECT settlement_id FROM dmm_payment_settlements",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let decide = vec![
        (
            Value::from("paymentItemSettlementUniqueId"),
            Value::from(id),
        ),
        (Value::from("dmmPaymentStatus"), Value::from(2)),
        (
            Value::from("settlementToken"),
            Value::from(format!("local:{payment_id}")),
        ),
    ];
    let liquidate = vec![(
        Value::from("paymentItemSettlementUniqueId"),
        Value::from(id),
    )];
    assert!(call("/api/PaymentItemPaidDecide", 1, decide.clone()).is_err());
    assert_eq!(sdk.callback(Method::GET, &payment_id).await, StatusCode::OK);
    assert_eq!(
        sdk.callback(Method::POST, &payment_id).await,
        StatusCode::OK
    );
    assert_eq!(
        sdk.callback(Method::POST, &payment_id).await,
        StatusCode::OK
    );
    let status: String = inspect
        .query_row(
            "SELECT status FROM local_dmm_orders WHERE payment_id=?1",
            [&payment_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "completed");
    assert!(call("/api/PaymentItemPaidDecide", 2, decide.clone()).is_err());
    call("/api/PaymentItemPaidDecide", 1, decide.clone()).unwrap();
    call("/api/PaymentItemPaidDecide", 1, decide).unwrap();
    assert!(call("/api/PaymentItemLiquidate", 2, liquidate.clone()).is_err());
    let result = call("/api/PaymentItemLiquidate", 1, liquidate.clone()).unwrap();
    assert_eq!(result["chargedPaymentStoneCount"].as_i64(), Some(5));
    assert_eq!(
        result,
        call("/api/PaymentItemLiquidate", 1, liquidate).unwrap()
    );
    let counts:(i64,i64)=inspect.query_row(
        "SELECT (SELECT count(*) FROM dmm_payment_settlements),(SELECT count(*) FROM charged_payment_stones)",
        [],|r|Ok((r.get(0)?,r.get(1)?))
    ).unwrap();
    assert_eq!(counts, (1, 1));
    inspect
        .execute("DELETE FROM players WHERE id=2", [])
        .unwrap();

    let early_id = sdk.issue().await;
    assert_eq!(
        sdk.callback(Method::POST, &early_id).await,
        StatusCode::ACCEPTED
    );
    let early_status: String = inspect
        .query_row(
            "SELECT status FROM local_dmm_orders WHERE payment_id=?1",
            [&early_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(early_status, "issued");
    let early_apply = vec![
        (Value::from("paymentItemId"), Value::from(900)),
        (
            Value::from("receipt"),
            Value::from(format!(r#"{{"paymentId":"{early_id}","price":120}}"#)),
        ),
    ];
    call("/api/PaymentItemSettlementApply", 1, early_apply).unwrap();
    let early_status: String = inspect
        .query_row(
            "SELECT status FROM local_dmm_orders WHERE payment_id=?1",
            [&early_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(early_status, "claimed");
    let early_settlement: i64 = inspect
        .query_row(
            "SELECT max(settlement_id) FROM dmm_payment_settlements",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let early_decide = vec![
        (
            Value::from("paymentItemSettlementUniqueId"),
            Value::from(early_settlement),
        ),
        (Value::from("dmmPaymentStatus"), Value::from(2)),
        (Value::from("settlementToken"), Value::from("early-token")),
    ];
    assert!(call("/api/PaymentItemPaidDecide", 1, early_decide).is_err());
    assert_eq!(
        sdk.callback(Method::POST, "not-a-uuid").await,
        StatusCode::BAD_REQUEST
    );
}

#[test]
fn unliquidated_payment_list_filters_states_and_owner() {
    use rusqlite::OpenFlags;
    let uri = "file:unliquidated_payment_list_states?mode=memory&cache=shared";
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY,name TEXT NOT NULL,signature_id TEXT UNIQUE NOT NULL,
         cipher_token BLOB NOT NULL,login_session TEXT NOT NULL,free_stones INTEGER NOT NULL,game_money INTEGER NOT NULL);
         INSERT INTO players VALUES(1,'one','list-1',zeroblob(48),'session-1',0,0),
          (2,'two','list-2',zeroblob(48),'session-2',0,0);"
    ).unwrap();
    let inspect = Connection::open_with_flags(uri, flags).unwrap();
    let game = Game::new(db, vec![0; 48]).unwrap();
    inspect.execute_batch(
        "INSERT INTO dmm_payment_settlements(settlement_id,player_id,payment_item_id,settlement_token,state,created_at,updated_at)
         VALUES(1,1,901,'wait',-1,100,110),(2,1,902,NULL,1,200,210),
               (3,1,903,'paid',2,300,310),(4,1,904,'done',3,400,410),
               (5,1,905,'cancel',4,500,510),(6,1,906,'expired',5,600,610),
               (7,2,907,'other',2,700,710);"
    ).unwrap();
    let call = |owner: i64| -> Value {
        let request = Value::Map(vec![(
            Value::from("loginSessionToken"),
            Value::from(format!("session-{owner}")),
        )]);
        let mut bytes = Vec::new();
        write_value(&mut bytes, &request).unwrap();
        let signature = format!("list-{owner}");
        let response = game
            .dispatch_guest("/api/UnliquidatedPaymentItemListFetch", &bytes, &signature)
            .unwrap();
        let (cipher, _) = game.credentials(&signature).unwrap();
        let plain = unpack_binary(&cipher, &response.body).unwrap();
        read_value(&mut Cursor::new(plain)).unwrap()
    };
    let first = call(1);
    let header = first["header"].as_array().unwrap();
    assert_eq!(
        header
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect::<Vec<_>>(),
        vec![
            "paymentItemSettlementUniqueId",
            "ownerUniqueId",
            "paymentItemId",
            "settlementToken",
            "paymentItemSettlementState",
            "orderedTime",
            "paidTime",
            "liquidatedTime"
        ]
    );
    let data = first["datas"].as_array().unwrap();
    assert_eq!(data.len(), 3);
    let rows: Vec<Vec<&str>> = data
        .iter()
        .map(|row| {
            row.as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect()
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            vec!["1", "1", "901", "wait", "-1", "100", "0", "0"],
            vec!["2", "1", "902", "", "1", "200", "0", "0"],
            vec!["3", "1", "903", "paid", "2", "300", "310", "0"],
        ]
    );
    let second = call(2);
    assert_eq!(second["datas"].as_array().unwrap().len(), 1);
    assert_eq!(second["datas"][0][0].as_str(), Some("7"));
}
