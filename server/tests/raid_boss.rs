use ayakashi_re::raid_boss;
use rmpv::{decode::read_value, encode::write_value, Value};
use rusqlite::{params, Connection};
use std::io::Cursor;

fn row(fields: &[&str]) -> Vec<Value> {
    fields.iter().map(|field| Value::from(*field)).collect()
}

fn store_master(db: &Connection, name: &str, rows: Vec<Vec<Value>>) {
    let mut bytes = Vec::new();
    write_value(
        &mut bytes,
        &Value::Array(rows.into_iter().map(Value::Array).collect()),
    )
    .unwrap();
    db.execute(
        "INSERT INTO master_cache(name,records_messagepack) VALUES (?1,?2)",
        params![name, bytes],
    )
    .unwrap();
}

fn setup() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB);
         INSERT INTO players VALUES (1),(2);",
    )
    .unwrap();
    store_master(
        &db,
        "raqbm",
        vec![
            row(&[
                "raidQuestBossId",
                "beginnerWaveId",
                "intermediateWaveId",
                "advancedWaveId",
                "rareWaveId",
                "escapeSeconds",
                "rareEscapeSeconds",
            ]),
            row(&["10501", "500571", "500572", "500573", "0", "7200", "0"]),
        ],
    );
    store_master(
        &db,
        "waem",
        vec![
            row(&["waveEnemyId", "waveId", "enemyId"]),
            row(&["50057101", "500571", "11541251"]),
            row(&["50057201", "500572", "11542251"]),
            row(&["50057301", "500573", "11543251"]),
        ],
    );
    store_master(
        &db,
        "enm",
        vec![
            row(&["enemyId", "hp"]),
            row(&["11541251", "32500"]),
            row(&["11542251", "100000"]),
            row(&["11543251", "600000"]),
        ],
    );
    db
}

fn request(boss_id: &str, difficulty: i64) -> Value {
    Value::Map(vec![
        (Value::from("raidQuestKind"), Value::from(1)),
        (Value::from("raidQuestBossId"), Value::from(boss_id)),
        (Value::from("raidQuestDifficulty"), Value::from(difficulty)),
        (Value::from("appearanceNumber"), Value::from(1)),
        (Value::from("raidEventStoryId"), Value::from(10501)),
        (Value::from("guildBattleId"), Value::from(0)),
        (Value::from("lapNumber"), Value::from(0)),
        (Value::from("turnNumber"), Value::from(0)),
        (Value::from("ipAddress"), Value::from("127.0.0.1")),
        (Value::from("loginSessionToken"), Value::from("ignored")),
        (Value::from("supportDataFormat"), Value::from(0)),
    ])
}

fn contracts() -> serde_json::Value {
    serde_json::from_str(include_str!("../contracts/home.json")).unwrap()
}

#[test]
fn register_creates_master_backed_state_visible_in_list() {
    let mut db = setup();
    raid_boss::register(&mut db, 1, &request("10501", 3)).unwrap();

    let response = raid_boss::fetch_list(&db, &contracts(), 1).unwrap();
    let data = response["datas"].as_array().unwrap();
    assert_eq!(data.len(), 1);
    assert_eq!(data[0][0].as_str(), Some("1"));
    assert_eq!(data[0][1].as_str(), Some("1"));
    assert_eq!(data[0][2].as_str(), Some("10501"));
    assert_eq!(data[0][3].as_str(), Some("3"));
    assert_eq!(data[0][4].as_str(), Some("1"));
    assert_eq!(data[0][6].as_str(), Some("600000"));
    assert_eq!(
        data[0][7].as_str().unwrap().parse::<i64>().unwrap()
            - data[0][5].as_str().unwrap().parse::<i64>().unwrap(),
        7200
    );
    assert_eq!(data[0][9].as_str(), Some("10501"));
    let damage_log = data[0][8].as_slice().unwrap();
    assert_eq!(
        read_value(&mut Cursor::new(damage_log)).unwrap(),
        Value::Array(Vec::new())
    );
    assert_eq!(
        raid_boss::fetch_list(&db, &contracts(), 2).unwrap()["datas"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn unresolved_boss_and_difficulty_are_rejected_without_fake_success() {
    let mut db = setup();
    assert!(raid_boss::register(&mut db, 1, &request("H501", 3)).is_err());
    assert!(raid_boss::register(&mut db, 1, &request("501", 3)).is_err());
    assert!(raid_boss::register(&mut db, 1, &request("10501", 4)).is_err());
    assert_eq!(
        raid_boss::fetch_list(&db, &contracts(), 1).unwrap()["datas"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn register_is_idempotent_and_scoped_to_each_player() {
    let mut db = setup();
    let request = request("10501", 3);

    raid_boss::register(&mut db, 1, &request).unwrap();
    raid_boss::register(&mut db, 1, &request).unwrap();
    raid_boss::register(&mut db, 2, &request).unwrap();

    assert_eq!(
        raid_boss::fetch_list(&db, &contracts(), 1).unwrap()["datas"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        raid_boss::fetch_list(&db, &contracts(), 2).unwrap()["datas"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn legacy_rows_keep_identity_and_data_across_client_id_upgrade() {
    let mut db = setup();
    raid_boss::register(&mut db, 1, &request("10501", 3)).unwrap();
    raid_boss::register(&mut db, 2, &request("10501", 3)).unwrap();
    let snapshot = |db: &Connection| -> Vec<Vec<rusqlite::types::Value>> {
        let mut stmt = db
            .prepare("SELECT * FROM raid_quest_bosses ORDER BY rowid")
            .unwrap();
        let count = stmt.column_count();
        stmt.query_map([], |row| (0..count).map(|i| row.get(i)).collect())
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let before = snapshot(&db);
    db.execute_batch("DROP TABLE raid_boss_client_state")
        .unwrap();
    raid_boss::ensure_schema(&db).unwrap();
    raid_boss::ensure_schema(&db).unwrap();
    let first = raid_boss::fetch_list(&db, &contracts(), 1).unwrap();
    let second = raid_boss::fetch_list(&db, &contracts(), 2).unwrap();
    assert_eq!(first["datas"][0][0].as_str(), Some("1"));
    assert_eq!(second["datas"][0][0].as_str(), Some("2"));
    let after = snapshot(&db);
    assert_eq!(before, after);
    db.execute(
        "UPDATE raid_boss_client_state SET remaining_hp=0 WHERE client_id=1",
        [],
    )
    .unwrap();
    assert_eq!(
        raid_boss::fetch_list(&db, &contracts(), 1).unwrap()["datas"][0][6].as_str(),
        Some("0")
    );
    assert_eq!(
        raid_boss::fetch_list(&db, &contracts(), 2).unwrap()["datas"][0][6].as_str(),
        Some("600000")
    );
}

#[test]
fn client_id_exhaustion_rolls_back_upgrade_without_touching_legacy_rows() {
    let mut db = setup();
    raid_boss::register(&mut db, 1, &request("10501", 3)).unwrap();
    let legacy_id: String = db
        .query_row(
            "SELECT raid_quest_boss_unique_id FROM raid_quest_bosses",
            [],
            |r| r.get(0),
        )
        .unwrap();
    db.execute("DELETE FROM raid_boss_client_state", [])
        .unwrap();
    db.execute(
        "UPDATE sqlite_sequence SET seq=2147483647 WHERE name='raid_boss_client_state'",
        [],
    )
    .unwrap();
    assert!(raid_boss::ensure_schema(&db).is_err());
    let preserved: String = db
        .query_row(
            "SELECT raid_quest_boss_unique_id FROM raid_quest_bosses",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(legacy_id, preserved);
    let count: i64 = db
        .query_row("SELECT count(*) FROM raid_boss_client_state", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
}

fn database_with_read_only_master() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    let master_path = std::fs::canonicalize(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("data/ayakashi-private.sqlite"),
    )
    .unwrap();
    let master_path = master_path.to_string_lossy();
    let master_path = master_path
        .strip_prefix(r"\\?\")
        .unwrap_or(&master_path)
        .replace('\\', "/");
    db.execute(
        "ATTACH DATABASE ?1 AS real_master",
        [format!("file:{master_path}?mode=ro")],
    )
    .unwrap();
    db.execute_batch(
        "CREATE TEMP VIEW master_cache AS
             SELECT name,records_messagepack FROM real_master.master_cache;
         CREATE TABLE players(id INTEGER PRIMARY KEY);
         INSERT INTO players VALUES(1);",
    )
    .unwrap();
    db
}

#[test]
#[ignore = "requires local data/ayakashi-private.sqlite; attached read-only"]
fn register_resolves_boss_state_from_real_master() {
    let mut db = database_with_read_only_master();
    raid_boss::register(&mut db, 1, &request("10501", 3)).unwrap();

    let data = &raid_boss::fetch_list(&db, &contracts(), 1).unwrap()["datas"][0];
    assert_eq!(data[2].as_str(), Some("10501"));
    assert_eq!(data[3].as_str(), Some("3"));
    assert_eq!(data[6].as_str(), Some("600000"));
    assert_eq!(
        data[7].as_str().unwrap().parse::<i64>().unwrap()
            - data[5].as_str().unwrap().parse::<i64>().unwrap(),
        7200
    );
}
