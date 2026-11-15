#[path = "../src/settings.rs"]
mod settings;

use rmpv::Value;
use rusqlite::Connection;

fn database() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE player_features(player_id INTEGER NOT NULL, feature TEXT NOT NULL,
             value BLOB, PRIMARY KEY(player_id,feature));
         INSERT INTO player_features VALUES(1,'mission_situation',X'ABCD');",
    )
    .unwrap();
    db
}

fn settings_request(fields: Vec<(&str, Value)>) -> Value {
    Value::Map(
        [
            ("loginSessionToken", Value::from("test-session")),
            ("supportDataFormat", Value::from(2)),
        ]
        .into_iter()
        .map(|(key, value)| (Value::from(key), value))
        .chain(
            fields
                .into_iter()
                .map(|(key, value)| (Value::from(key), value)),
        )
        .collect(),
    )
}

fn value<'a>(response: &'a Value, map: &str, field: &str) -> &'a Value {
    &response
        .as_map()
        .unwrap()
        .iter()
        .find(|(key, _)| key.as_str() == Some(map))
        .unwrap()
        .1
        .as_map()
        .unwrap()
        .iter()
        .find(|(key, _)| key.as_str() == Some(field))
        .unwrap()
        .1
}

#[test]
fn settings_change_merges_nullable_fields_and_fetches_contract_values() {
    let mut db = database();
    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();

    settings::update(
        &mut db,
        1,
        &settings_request(vec![
            ("soundEnabled", Value::Boolean(true)),
            ("bgmVolume", Value::F32(0.75)),
            ("seVolume", Value::F64(0.5)),
            ("voiceVolume", Value::F32(0.25)),
            ("disabledAdvControlStatus", Value::from(4)),
            ("advWindowOpacity", Value::from(70)),
        ]),
    )
    .unwrap();
    settings::update(
        &mut db,
        1,
        &settings_request(vec![
            ("bgmVolume", Value::Nil),
            ("seVolume", Value::F32(0.2)),
        ]),
    )
    .unwrap();

    let response = settings::fetch(&db, &contracts, 1).unwrap();
    assert_eq!(
        value(&response, "data", "ownerUniqueId").as_str(),
        Some("1")
    );
    assert_eq!(
        value(&response, "data", "settingsUniqueId").as_str(),
        Some("1")
    );
    assert_eq!(value(&response, "data", "soundEnabled").as_str(), Some("1"));
    assert_eq!(value(&response, "data", "bgmVolume").as_str(), Some("0.75"));
    assert_eq!(value(&response, "data", "seVolume").as_str(), Some("0.2"));
    assert_eq!(
        value(&response, "data", "voiceVolume").as_str(),
        Some("0.25")
    );
    assert_eq!(
        value(&response, "data", "advWindowOpacity").as_str(),
        Some("70")
    );
    assert_eq!(
        value(&response, "data", "advControlStatus").as_str(),
        Some("4")
    );
    assert_eq!(value(&response, "data", "battleSpeed").as_str(), Some("0"));

    let unrelated: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='mission_situation'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(unrelated, vec![0xab, 0xcd]);
}

#[test]
fn invalid_and_unknown_values_fail_without_replacing_saved_settings() {
    let mut db = database();
    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    settings::update(
        &mut db,
        1,
        &settings_request(vec![("soundEnabled", Value::Boolean(true))]),
    )
    .unwrap();

    for field in [
        ("soundEnabled", Value::from("true")),
        ("autoBattleEnabled", Value::from(1)),
        ("battleSpeed", Value::Boolean(true)),
        ("bgmVolume", Value::F32(f32::NAN)),
        ("enabledBattleControlStatus", Value::from(i64::MAX)),
        ("weaponAutoSaleTarget", Value::from(1.5)),
        ("advWindowOpacity", Value::from(i64::MAX)),
        ("notASetting", Value::from(1)),
    ] {
        assert!(settings::update(&mut db, 1, &settings_request(vec![field])).is_err());
    }
    assert!(settings::update(&mut db, 0, &settings_request(Vec::new())).is_err());
    let response = settings::fetch(&db, &contracts, 1).unwrap();
    assert_eq!(value(&response, "data", "soundEnabled").as_str(), Some("1"));
    assert_eq!(value(&response, "data", "bgmVolume").as_str(), Some("0"));
}

#[test]
fn settings_are_scoped_and_nullable_only_updates_do_not_create_a_record() {
    let mut db = database();
    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    settings::update(
        &mut db,
        1,
        &settings_request(vec![("soundEnabled", Value::Boolean(false))]),
    )
    .unwrap();
    settings::update(
        &mut db,
        2,
        &settings_request(vec![("bgmVolume", Value::Nil)]),
    )
    .unwrap();

    let one = settings::fetch(&db, &contracts, 1).unwrap();
    let two = settings::fetch(&db, &contracts, 2).unwrap();
    assert_eq!(value(&one, "data", "soundEnabled").as_str(), Some("0"));
    assert_eq!(value(&two, "data", "soundEnabled").as_str(), Some("0"));
    assert_eq!(value(&one, "data", "settingsUniqueId").as_str(), Some("1"));
    assert_eq!(value(&two, "data", "settingsUniqueId").as_str(), Some("0"));
}

#[test]
fn settings_change_accepts_client_option_parameter_fields_and_fetches_contract_values() {
    let mut db = database();
    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    let client_fields = vec![
        ("soundEnabled", Value::Boolean(true)),
        ("bgmVolume", Value::F32(0.75)),
        ("seVolume", Value::F64(0.5)),
        ("voiceVolume", Value::F32(0.25)),
        ("battleSpeed", Value::from(2)),
        ("autoBattleEnabled", Value::Boolean(true)),
        ("cutinPlayEnabled", Value::Boolean(false)),
        ("myPageBrokenEnabled", Value::Boolean(true)),
        ("potentialMultiOpenEnabled", Value::Boolean(false)),
        ("enabledBattleControlStatus", Value::from(3)),
        ("disabledBattleControlStatus", Value::from(4)),
        ("weaponAutoSaleTarget", Value::from(1)),
        ("armorAutoSaleTarget", Value::from(2)),
        ("analyzedRecipeAutoSaleTarget", Value::from(3)),
        ("enabledAdvControlStatus", Value::from(5)),
        ("disabledAdvControlStatus", Value::from(6)),
        ("advWindowOpacity", Value::from(70)),
    ];
    settings::update(&mut db, 1, &settings_request(client_fields.clone())).unwrap();

    let saved_bytes: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='settings'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let mut saved_reader = saved_bytes.as_slice();
    let saved = rmpv::decode::read_value(&mut saved_reader).unwrap();
    let saved = saved.as_map().unwrap();
    assert_eq!(saved.len(), client_fields.len());
    for (name, expected) in &client_fields {
        assert_eq!(
            saved
                .iter()
                .find(|(key, _)| key.as_str() == Some(name))
                .map(|(_, value)| value),
            Some(expected),
            "{name}"
        );
    }

    let response = settings::fetch(&db, &contracts, 1).unwrap();
    for (field, expected) in [
        ("soundEnabled", "1"),
        ("bgmVolume", "0.75"),
        ("seVolume", "0.5"),
        ("voiceVolume", "0.25"),
        ("battleSpeed", "2"),
        ("autoBattleEnabled", "1"),
        ("cutinPlayEnabled", "0"),
        ("myPageBrokenEnabled", "1"),
        ("potentialMultiOpenEnabled", "0"),
        ("battleControlStatus", "4"),
        ("advControlStatus", "6"),
        ("weaponAutoSaleTarget", "1"),
        ("armorAutoSaleTarget", "2"),
        ("analyzedRecipeAutoSaleTarget", "3"),
        ("advWindowOpacity", "70"),
    ] {
        assert_eq!(
            value(&response, "data", field).as_str(),
            Some(expected),
            "{field}"
        );
    }
}
