#[path = "../src/alias.rs"]
mod alias;
#[path = "../src/equipment.rs"]
mod equipment;
#[path = "../src/gacha.rs"]
mod gacha;
#[path = "../src/guild_organize.rs"]
mod guild_organize;
#[path = "../src/home.rs"]
mod home;
#[path = "../src/items.rs"]
mod items;
#[path = "../src/mission.rs"]
mod mission;
#[path = "../src/player_progress.rs"]
mod player_progress;
#[path = "../src/rewards.rs"]
mod rewards;
use rusqlite::Connection;
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

fn setup() -> (Connection, Value) {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE players(id INTEGER PRIMARY KEY,name TEXT,tutorial_step INTEGER,ap INTEGER,max_ap INTEGER,ap_updated_at INTEGER,name_change_count INTEGER,owner_status INTEGER,selected_background_id INTEGER,last_played_episode INTEGER,free_stones INTEGER,game_money INTEGER);
        CREATE TABLE player_galleries(gallery_unique_id INTEGER PRIMARY KEY,player_id INTEGER,gallery_id INTEGER);
        CREATE TABLE player_backgrounds(id INTEGER PRIMARY KEY,player_id INTEGER,background_id INTEGER);
        CREATE TABLE player_aliases(player_id INTEGER,alias_id INTEGER,amount INTEGER,looked INTEGER,PRIMARY KEY(player_id,alias_id));
        CREATE TABLE units(id INTEGER PRIMARY KEY,player_id INTEGER,unit_id INTEGER,level INTEGER);
        CREATE TABLE parties(id INTEGER PRIMARY KEY,player_id INTEGER,name TEXT,category INTEGER,unit_id INTEGER);
        CREATE TABLE quest_progress(player_id INTEGER,episode_id INTEGER,status INTEGER,PRIMARY KEY(player_id,episode_id));
        CREATE TABLE mission_progress(player_id INTEGER,mission_id INTEGER,progress_rate REAL);
        CREATE TABLE player_features(player_id INTEGER,feature TEXT,value BLOB);
        CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB);
        INSERT INTO players VALUES(1,'test',7,4,10,0,2,3,1,0,123456,654321); INSERT INTO player_backgrounds VALUES(1,1,3);").unwrap();
    items::initialize_schema(&db).unwrap();
    let user_levels = rmpv::Value::Array(vec![
        rmpv::Value::Array(vec![
            rmpv::Value::from("userLevelId"),
            rmpv::Value::from("needTotalExperience"),
            rmpv::Value::from("maxAp"),
        ]),
        rmpv::Value::Array(vec![
            rmpv::Value::from("1"),
            rmpv::Value::from("0"),
            rmpv::Value::from("20"),
        ]),
        rmpv::Value::Array(vec![
            rmpv::Value::from("2"),
            rmpv::Value::from("500"),
            rmpv::Value::from("21"),
        ]),
        rmpv::Value::Array(vec![
            rmpv::Value::from("3"),
            rmpv::Value::from("9876"),
            rmpv::Value::from("22"),
        ]),
    ]);
    let mut user_level_bytes = Vec::new();
    rmpv::encode::write_value(&mut user_level_bytes, &user_levels).unwrap();
    db.execute(
        "INSERT INTO master_cache(name,records_messagepack) VALUES('uslm',?1)",
        [user_level_bytes],
    )
    .unwrap();
    (
        db,
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap(),
    )
}
fn field<'a>(v: &'a rmpv::Value, name: &str) -> &'a rmpv::Value {
    v.as_map()
        .unwrap()
        .iter()
        .find(|(k, _)| k.as_str() == Some(name))
        .map(|(_, v)| v)
        .unwrap()
}
#[test]
fn owner_ap_count_and_recovery_are_database_driven() {
    let (db, contracts) = setup();
    let get = || home::build(&db, &contracts, "/api/OwnerInfoFetch").unwrap();
    let v = get();
    let data = field(&v, "data");
    assert_eq!(
        field(data, "freePaymentStoneCount").as_str(),
        Some("123456")
    );
    assert_eq!(field(data, "gameMoneyCount").as_str(), Some("654321"));
    assert_eq!(field(data, "userExperience").as_str(), Some("0"));
    assert_eq!(field(data, "userLevelId").as_str(), Some("1"));
    assert_eq!(field(data, "settingsAliasId").as_str(), Some("0"));
    assert_eq!(field(data, "settingsAliasCount").as_str(), Some("0"));
    let max_ap: i64 = db
        .query_row("SELECT max_ap FROM players WHERE id=1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(max_ap, 20);
    db.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(1,'user_experience',?1)",
        [b"9876".as_slice()],
    )
    .unwrap();
    let v = get();
    assert_eq!(
        field(field(&v, "data"), "userExperience").as_str(),
        Some("9876")
    );
    assert_eq!(field(field(&v, "data"), "userLevelId").as_str(), Some("3"));
    let max_ap: i64 = db
        .query_row("SELECT max_ap FROM players WHERE id=1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(max_ap, 22);
    assert_eq!(
        field(data, "selectedMyPageBackgroundUniqueId").as_str(),
        Some("1")
    );
    let backgrounds = home::build(&db, &contracts, "/api/MyPageBackgroundListFetch").unwrap();
    assert_eq!(field(&backgrounds, "datas")[0][2].as_str(), Some("3"));
    assert_eq!(field(data, "ap").as_str(), Some("4"));
    assert_eq!(field(data, "havingUnitCount").as_str(), Some("0"));
    assert_eq!(field(data, "lastApRecoveryTime").as_i64(), Some(0));
    db.execute_batch("INSERT INTO units VALUES(11,1,55,8); INSERT INTO units VALUES(12,2,66,1);")
        .unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    db.execute(
        "UPDATE players SET ap_updated_at=?1 WHERE id=1",
        [now - 360],
    )
    .unwrap();
    let v = get();
    let data = field(&v, "data");
    assert_eq!(field(data, "ap").as_str(), Some("6"));
    assert_eq!(field(data, "lastApRecoveryTime").as_i64(), Some(now));
    assert_eq!(field(data, "havingUnitCount").as_str(), Some("1"));
    db.execute("UPDATE players SET ap=-1 WHERE id=1", [])
        .unwrap();
    assert!(get_error(&db, &contracts, "/api/OwnerInfoFetch"));
}
fn get_error(db: &Connection, contracts: &Value, path: &str) -> bool {
    home::build(db, contracts, path).is_err()
}
#[test]
fn lists_and_saved_values_use_player_data() {
    let (db, contracts) = setup();
    db.execute_batch("INSERT INTO units VALUES(11,1,55,8); INSERT INTO units VALUES(12,2,66,1); INSERT INTO parties VALUES(3,1,'party',2,11); INSERT INTO mission_progress VALUES(1,22,0.5); INSERT INTO player_features VALUES(1,'mission_situation',X'00FF');").unwrap();
    for path in [
        "/api/UnitListFetch",
        "/api/PartyListFetch",
        "/api/MissionProgressListFetch",
    ] {
        let v = home::build(&db, &contracts, path).unwrap();
        let rows = field(&v, "datas").as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].as_array().unwrap().len(),
            field(&v, "header").as_array().unwrap().len()
        );
    }
    let v = home::build(&db, &contracts, "/api/MissionSituationSaveInfoFetch").unwrap();
    assert_eq!(
        field(field(&v, "data"), "encodedBinary").as_str(),
        Some("AP8.")
    );
    assert!(get_error(&db, &contracts, "/api/AliasObtain"));
}

#[test]
fn fetch_contracts_generate_empty_local_states_and_reject_writes() {
    let (db, contracts) = setup();
    let potential = home::build(&db, &contracts, "/api/PotentialOpenListFetch").unwrap();
    assert!(field(&potential, "datas").as_array().unwrap().is_empty());
    assert_eq!(field(&potential, "header").as_array().unwrap().len(), 3);
    let guild = home::build(&db, &contracts, "/api/GuildBattlePersonalInfoFetch").unwrap();
    assert!(field(&guild, "data").as_array().unwrap().is_empty());
    let mut count = 0;
    for path in contracts
        .as_object()
        .unwrap()
        .keys()
        .filter(|path| path.starts_with("/api/") && path.ends_with("Fetch"))
    {
        assert!(home::build(&db, &contracts, path).is_ok(), "{path}");
        count += 1;
    }
    assert!(count >= 100);
    for path in [
        "/api/AliasObtain",
        "/api/OwnerNameUpdate",
        "/api/UnknownFetch",
        "/api/UnknownCheck",
    ] {
        assert!(get_error(&db, &contracts, path), "{path}");
    }
}

#[test]
fn aliases_reflect_current_players_database_rows() {
    let (db, contracts) = setup();
    db.execute_batch(
        "INSERT INTO player_aliases VALUES (1, 42, 3, 1), (1, 7, 2, 0), (2, 99, 5, 1);",
    )
    .unwrap();
    let result = home::build(&db, &contracts, "/api/AliasListFetch").unwrap();
    let rows = field(&result, "datas").as_array().unwrap();
    assert_eq!(
        rows,
        &vec![
            rmpv::Value::Array(vec![
                "7".into(),
                "1".into(),
                "7".into(),
                "2".into(),
                "0".into()
            ]),
            rmpv::Value::Array(vec![
                "42".into(),
                "1".into(),
                "42".into(),
                "3".into(),
                "1".into()
            ]),
        ]
    );
    assert_eq!(field(&result, "header").as_array().unwrap().len(), 5);
}

#[test]
fn main_quest_progress_returns_only_current_players_rows() {
    let (db, contracts) = setup();
    let get = || home::build(&db, &contracts, "/api/MainQuestProgressFetch").unwrap();
    let empty = get();
    assert!(field(&empty, "episodeDatas").as_array().unwrap().is_empty());
    let header = field(&empty, "episodeHeader").as_array().unwrap();
    assert_eq!(
        header
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect::<Vec<_>>(),
        vec![
            "mainQuestEpisodeProgressUniqueId",
            "ownerUniqueId",
            "mainQuestEpisodeId",
            "mainQuestProgressStatus"
        ]
    );
    db.execute_batch("INSERT INTO quest_progress VALUES (1, 9, 3), (1, 2, 1), (2, 4, 7);")
        .unwrap();
    let response = get();
    assert_eq!(
        field(&response, "episodeDatas").as_array().unwrap(),
        &vec![
            rmpv::Value::Array(vec!["2".into(), "1".into(), "2".into(), "1".into()]),
            rmpv::Value::Array(vec!["9".into(), "1".into(), "9".into(), "3".into()]),
        ]
    );
    db.execute(
        "UPDATE quest_progress SET status=7 WHERE player_id=1 AND episode_id=9",
        [],
    )
    .unwrap();
    let updated = get();
    assert_eq!(
        field(&updated, "episodeDatas").as_array().unwrap()[1]
            .as_array()
            .unwrap()[3]
            .as_str(),
        Some("7")
    );
    db.execute_batch("DROP TABLE quest_progress").unwrap();
    assert!(home::build(&db, &contracts, "/api/MainQuestProgressFetch").is_err());
}

#[test]
fn generated_fetch_values_match_contract_types() {
    fn check(spec: &Value, actual: &rmpv::Value) {
        match spec["type"].as_str().unwrap() {
            "map" => {
                let fields = spec["fields"].as_object().unwrap();
                assert_eq!(actual.as_map().unwrap().len(), fields.len());
                for (name, child) in fields {
                    check(child, field(actual, name));
                }
            }
            "header" => {
                let expected = spec["fields"].as_array().unwrap();
                let actual = actual.as_array().unwrap();
                assert_eq!(actual.len(), expected.len());
                for (a, b) in actual.iter().zip(expected) {
                    assert_eq!(a.as_str(), b.as_str());
                }
            }
            "array" => assert!(actual.is_array()),
            "numeric_string" => assert!(actual.as_str().unwrap().parse::<f64>().is_ok()),
            "string" => assert!(actual.is_str()),
            "int" => assert!(matches!(actual, rmpv::Value::Integer(_))),
            "float" => assert!(matches!(actual, rmpv::Value::F32(_) | rmpv::Value::F64(_))),
            "bool" => assert!(actual.is_bool()),
            "binary" => assert!(actual.is_bin()),
            "nil" => assert!(actual.is_nil()),
            other => panic!("unknown contract type {other}"),
        }
    }
    let (db, mut contracts) = setup();
    for (path, schema) in contracts
        .as_object()
        .unwrap()
        .iter()
        .filter(|(path, _)| path.starts_with("/api/") && path.ends_with("Fetch"))
    {
        check(schema, &home::build(&db, &contracts, path).unwrap());
    }
    for path in [
        "/api/ExampleCheck",
        "/api/ExampleUpdate",
        "/api/ExampleObtain",
    ] {
        contracts[path] = serde_json::json!({"type":"map", "fields":{}});
        assert!(get_error(&db, &contracts, path));
    }
}
