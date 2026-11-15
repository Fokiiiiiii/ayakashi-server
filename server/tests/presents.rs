pub use ayakashi_re::equipment;
#[path = "../src/presents.rs"]
mod presents;

use presents::RewardGrant;
use rmpv::Value;
use rusqlite::Connection;
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

struct TestDatabase(PathBuf);

impl TestDatabase {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        Self(std::env::temp_dir().join(format!(
            "ayakashi-presents-{}-{nonce}.sqlite",
            std::process::id()
        )))
    }

    fn open(&self) -> Connection {
        Connection::open(&self.0).unwrap()
    }
}

impl Drop for TestDatabase {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_file(format!("{}-journal", self.0.display()));
    }
}

fn setup(db: &Connection) {
    db.execute_batch(
        "CREATE TABLE players(
            id INTEGER PRIMARY KEY,
            game_money INTEGER NOT NULL,
            free_stones INTEGER NOT NULL
         );
         INSERT INTO players VALUES(1, 7, 11);
         INSERT INTO players VALUES(2, 100, 200);",
    )
    .unwrap();
    presents::initialize_schema(db).unwrap();
}

fn contracts() -> serde_json::Value {
    serde_json::from_str(include_str!("../contracts/home.json")).unwrap()
}

fn array<'a>(value: &'a Value, key: &str) -> &'a Vec<Value> {
    value
        .as_map()
        .unwrap()
        .iter()
        .find(|(field, _)| field.as_str() == Some(key))
        .unwrap()
        .1
        .as_array()
        .unwrap()
}

#[test]
fn gift_receipt_is_durable_idempotent_and_moves_from_pending_to_history() {
    let file = TestDatabase::new();
    let (stone, money) = {
        let mut db = file.open();
        setup(&db);
        let stone = presents::issue(&mut db, 1, 13, 0, 25, "welcome", 10, 30).unwrap();
        let money = presents::issue(&mut db, 1, 3, 0, 4, "maintenance", 11, 30).unwrap();

        let list = presents::build_list(&db, &contracts(), 1).unwrap();
        assert_eq!(array(&list, "datas").len(), 2);
        assert!(array(&list, "historyDatas").is_empty());
        assert_eq!(array(&list, "header").len(), 8);
        assert_eq!(array(&list, "historyHeader").len(), 9);
        (stone, money)
    };

    {
        let mut db = file.open();
        let grants = presents::receive_at(&mut db, 1, &[stone, money], 100).unwrap();
        assert_eq!(
            grants,
            [
                RewardGrant {
                    present_unique_id: stone,
                    present_history_unique_id: 1,
                    reward_kind: 13,
                    reward_id: 0,
                    amount: 25,
                },
                RewardGrant {
                    present_unique_id: money,
                    present_history_unique_id: 2,
                    reward_kind: 3,
                    reward_id: 0,
                    amount: 4,
                },
            ]
        );
        let balances: (i64, i64) = db
            .query_row(
                "SELECT free_stones, game_money FROM players WHERE id=1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(balances, (36, 11));
    }

    let db = file.open();
    assert_eq!(presents::received_count(&db, 1).unwrap(), 2);
    let list = presents::build_list(&db, &contracts(), 1).unwrap();
    assert!(array(&list, "datas").is_empty());
    assert_eq!(array(&list, "historyDatas").len(), 2);
    drop(db);

    let mut db = file.open();
    assert!(presents::receive_at(&mut db, 1, &[stone, money], 200)
        .unwrap()
        .is_empty());
    let balance: i64 = db
        .query_row("SELECT free_stones FROM players WHERE id=1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(balance, 36);
}

#[test]
fn batch_failure_rolls_back_rewards_and_receipt_state() {
    let mut db = Connection::open_in_memory().unwrap();
    setup(&db);
    let valid = presents::issue(&mut db, 1, 13, 0, 25, "valid", 10, 30).unwrap();
    let unsupported = presents::issue(&mut db, 1, 99, 1, 1, "unsupported", 10, 30).unwrap();

    assert!(presents::receive_at(&mut db, 1, &[valid, unsupported], 100).is_err());

    let state: (i64, i64) = db
        .query_row(
            "SELECT free_stones,
                (SELECT count(*) FROM player_presents WHERE received_time IS NOT NULL)
             FROM players WHERE id=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(state, (11, 0));
    let histories: i64 = db
        .query_row("SELECT count(*) FROM player_present_history", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(histories, 0);
}

#[test]
fn gift_claims_are_owner_scoped_and_request_ids_are_validated() {
    let mut db = Connection::open_in_memory().unwrap();
    setup(&db);
    let id = presents::issue(&mut db, 1, 13, 0, 5, "owner", 10, 30).unwrap();

    assert!(presents::receive_at(&mut db, 2, &[id], 100).is_err());
    assert!(presents::receive_at(&mut db, 1, &[id, id], 100).is_err());
    assert!(presents::receive_at(&mut db, 1, &[id], -1).is_err());

    let grants = presents::receive(&mut db, 1, &[id]).unwrap();
    assert_eq!(grants.len(), 1);
    let stones: i64 = db
        .query_row("SELECT free_stones FROM players WHERE id=1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(stones, 16);
    assert_eq!(presents::received_count(&db, 1).unwrap(), 1);
}

#[test]
fn present_receive_response_matches_client_wire_result() {
    let response = presents::receive_response(&[42]).unwrap();

    assert_eq!(response.as_map().unwrap().len(), 1);
    let ids = array(&response, "presentHistoryUniqueIds");
    assert_eq!(ids.as_slice(), &[Value::from(42_i32)]);
    assert!(ids[0].as_str().is_none());

    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &response).unwrap();
    let decoded = rmpv::decode::read_value(&mut std::io::Cursor::new(bytes)).unwrap();
    assert_eq!(decoded, response);

    let empty = presents::receive_response(&[]).unwrap();
    assert!(array(&empty, "presentHistoryUniqueIds").is_empty());
}

#[test]
fn present_receive_response_rejects_invalid_int32_ids() {
    assert!(presents::receive_response(&[0]).is_err());
    assert!(presents::receive_response(&[-1]).is_err());
    assert!(presents::receive_response(&[i64::from(i32::MAX) + 1]).is_err());
}

#[test]
fn history_ids_are_persisted_and_match_the_wire_response_and_list() {
    let mut db = Connection::open_in_memory().unwrap();
    setup(&db);
    let first = presents::issue(&mut db, 1, 13, 0, 1, "first", 10, 30).unwrap();
    let second = presents::issue(&mut db, 1, 13, 0, 2, "second", 10, 30).unwrap();
    let grants = presents::receive_at(&mut db, 1, &[second], 100).unwrap();
    let history_id = grants[0].present_history_unique_id;
    assert_ne!(history_id, second);
    let response = presents::receive_response(&[history_id]).unwrap();
    assert_eq!(
        array(&response, "presentHistoryUniqueIds"),
        &vec![Value::from(history_id)]
    );
    let list = presents::build_list(&db, &contracts(), 1).unwrap();
    assert_eq!(
        array(&list, "historyDatas")[0][0].as_str(),
        Some(history_id.to_string().as_str())
    );
    let next = presents::receive_at(&mut db, 1, &[first], 101).unwrap();
    assert_ne!(next[0].present_history_unique_id, history_id);
    assert!(presents::receive_at(&mut db, 1, &[second], 102)
        .unwrap()
        .is_empty());
}

#[test]
fn migration_preserves_legacy_history_and_pending_rows() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY, game_money INTEGER NOT NULL, free_stones INTEGER NOT NULL);
         INSERT INTO players VALUES(1,7,11);
         CREATE TABLE player_presents(
             present_unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
             owner_unique_id INTEGER NOT NULL REFERENCES players(id),
             reward_kind INTEGER NOT NULL, reward_id INTEGER NOT NULL,
             reward_amount INTEGER NOT NULL, description TEXT NOT NULL,
             distribution_time INTEGER NOT NULL, receivable_term INTEGER NOT NULL,
             received_time INTEGER, received_number INTEGER NOT NULL DEFAULT 0
         );
         INSERT INTO player_presents VALUES(42,1,13,0,5,'old',10,30,20,1);
         INSERT INTO player_presents VALUES(43,1,13,0,7,'pending',10,30,NULL,0);"
    ).unwrap();
    presents::initialize_schema(&db).unwrap();
    presents::initialize_schema(&db).unwrap();
    let old = presents::build_list(&db, &contracts(), 1).unwrap();
    assert_eq!(array(&old, "historyDatas")[0][0].as_str(), Some("42"));
    assert_eq!(array(&old, "datas")[0][0].as_str(), Some("43"));
    let grant = presents::receive_at(&mut db, 1, &[43], 100).unwrap();
    assert_ne!(grant[0].present_history_unique_id, 42);
    assert_eq!(presents::received_count(&db, 1).unwrap(), 2);
    let balance: i64 = db
        .query_row("SELECT free_stones FROM players WHERE id=1", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(balance, 18);
}

#[test]
fn migration_failure_preserves_original_rows_and_rolls_back_schema() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE player_presents(
            present_unique_id INTEGER PRIMARY KEY, received_time INTEGER
         );
         INSERT INTO player_presents VALUES(2147483648, 10);",
    )
    .unwrap();
    assert!(presents::initialize_schema(&db).is_err());
    let row: (i64, i64) = db
        .query_row(
            "SELECT present_unique_id, received_time FROM player_presents",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(row, (2147483648, 10));
    let table_exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='player_present_history')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!table_exists);
}

#[test]
fn history_id_exhaustion_does_not_grant_the_reward() {
    let mut db = Connection::open_in_memory().unwrap();
    setup(&db);
    let id = presents::issue(&mut db, 1, 13, 0, 5, "pending", 10, 30).unwrap();
    db.execute(
        "UPDATE sqlite_sequence SET seq=2147483647 WHERE name='player_present_history'",
        [],
    )
    .unwrap();
    assert!(presents::receive_at(&mut db, 1, &[id], 100).is_err());
    let state: (i64, Option<i64>, i64) = db
        .query_row(
            "SELECT free_stones, received_time,
           (SELECT count(*) FROM player_present_history)
         FROM players JOIN player_presents ON players.id=player_presents.owner_unique_id
         WHERE players.id=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(state, (11, None, 0));
}

#[test]
#[ignore = "requires local data/ayakashi-private.sqlite; attached read-only"]
fn equipment_present_reward_uses_read_only_real_master() {
    let mut db = Connection::open_in_memory().unwrap();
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
    db.execute_batch("CREATE TEMP VIEW master_cache AS SELECT * FROM real_master.master_cache;")
        .unwrap();
    setup(&db);

    let id = presents::issue(&mut db, 1, 2, 1_110_001, 1, "equipment", 10, 30).unwrap();
    let grants = presents::receive_at(&mut db, 1, &[id], 100).unwrap();

    assert_eq!(grants.len(), 1);
    let equipment_id: String = db
        .query_row(
            "SELECT equipment_id FROM player_equipments WHERE player_id=1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(equipment_id, "1110001");
}
