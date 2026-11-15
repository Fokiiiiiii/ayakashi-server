#[path = "../src/items.rs"]
mod items;
use items::UseResult;
use rmpv::Value;
use rusqlite::{params, Connection};

fn row(fields: &[&str]) -> Value {
    Value::Array(fields.iter().map(|field| Value::from(*field)).collect())
}

fn put_master(db: &Connection, name: &str, rows: Vec<Value>) {
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &Value::Array(rows)).unwrap();
    db.execute(
        "INSERT INTO master_cache(name,records_messagepack) VALUES(?1,?2)",
        params![name, bytes],
    )
    .unwrap();
}

fn setup() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY, ap INTEGER NOT NULL);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB NOT NULL);
         INSERT INTO players VALUES(1,35),(2,0);",
    )
    .unwrap();
    put_master(
        &db,
        "appm",
        vec![
            row(&[
                "apPotionId",
                "name",
                "recoveryAp",
                "maxApPlus",
                "limitApPlus",
            ]),
            row(&["1", "small", "20", "0", "0"]),
            row(&["2", "large", "100", "0", "0"]),
            row(&["4", "temporary", "0", "9999", "9999"]),
        ],
    );
    put_master(
        &db,
        "bppm",
        vec![
            row(&[
                "bpPotionId",
                "name",
                "recoveryBp",
                "maxBpPlus",
                "limitBpPlus",
            ]),
            row(&["1", "small", "10", "0", "0"]),
        ],
    );
    items::initialize_schema(&db).unwrap();
    db
}

#[test]
fn potion_lists_use_client_headers_and_owner_scoped_persistent_counts() {
    let db = setup();
    items::grant_ap_potion(&db, 1, 1, 3).unwrap();
    items::grant_ap_potion(&db, 2, 2, 1).unwrap();
    items::grant_bp_potion(&db, 1, 1, 2).unwrap();

    let ap = items::build_ap_potion_list(&db, 1).unwrap();
    let ap_map = ap.as_map().unwrap();
    assert_eq!(
        ap_map[0].1.as_array().unwrap(),
        &[
            "apPotionUniqueId",
            "ownerUniqueId",
            "apPotionId",
            "havingCount"
        ]
        .iter()
        .map(|field| Value::from(*field))
        .collect::<Vec<_>>()
    );
    let ap_rows = ap_map[1].1.as_array().unwrap();
    assert_eq!(ap_rows.len(), 1);
    assert_eq!(ap_rows[0].as_array().unwrap()[1], Value::from("1"));
    assert_eq!(ap_rows[0].as_array().unwrap()[2], Value::from("1"));
    assert_eq!(ap_rows[0].as_array().unwrap()[3], Value::from("3"));

    let bp = items::build_bp_potion_list(&db, 1).unwrap();
    assert_eq!(
        bp["datas"].as_array().unwrap()[0].as_array().unwrap()[3],
        Value::from("2")
    );
    assert_eq!(
        items::build_ap_potion_list(&db, 2).unwrap()["datas"]
            .as_array()
            .unwrap()[0]
            .as_array()
            .unwrap()[3],
        Value::from("1")
    );
}

#[test]
fn using_potions_persists_recovery_and_remaining_count() {
    let mut db = setup();
    items::grant_ap_potion(&db, 1, 1, 3).unwrap();
    items::grant_bp_potion(&db, 1, 1, 2).unwrap();

    assert_eq!(
        items::use_ap_potion(&mut db, 1, 1, 2).unwrap(),
        UseResult {
            restored: 40,
            remaining_count: 1
        }
    );
    let ap: i64 = db
        .query_row("SELECT ap FROM players WHERE id=1", [], |row| row.get(0))
        .unwrap();
    assert_eq!(ap, 75);
    assert_eq!(
        items::build_ap_potion_list(&db, 1).unwrap()["datas"]
            .as_array()
            .unwrap()[0]
            .as_array()
            .unwrap()[3],
        Value::from("1")
    );

    assert_eq!(
        items::use_bp_potion(&mut db, 1, 1, 2).unwrap(),
        UseResult {
            restored: 20,
            remaining_count: 0
        }
    );
    assert_eq!(items::current_bp(&db, 1).unwrap(), 30);
    assert!(items::build_bp_potion_list(&db, 1).unwrap()["datas"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn failed_use_and_invalid_grants_do_not_change_player_state() {
    let mut db = setup();
    items::grant_ap_potion(&db, 1, 1, 1).unwrap();
    assert!(items::use_ap_potion(&mut db, 1, 1, 2).is_err());
    assert!(items::use_ap_potion(&mut db, 1, 999, 1).is_err());
    assert!(items::use_ap_potion(&mut db, 1, 1, 0).is_err());
    assert!(items::grant_ap_potion(&db, 1, 999, 1).is_err());
    items::grant_ap_potion(&db, 1, 4, 1).unwrap();
    assert!(items::use_ap_potion(&mut db, 1, 4, 1).is_err());

    let ap: i64 = db
        .query_row("SELECT ap FROM players WHERE id=1", [], |row| row.get(0))
        .unwrap();
    let count: i64 = db
        .query_row(
            "SELECT having_count FROM player_ap_potions WHERE player_id=1 AND potion_id=1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!((ap, count), (35, 1));
    let special_count: i64 = db
        .query_row(
            "SELECT having_count FROM player_ap_potions WHERE player_id=1 AND potion_id=4",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(special_count, 1);
}

#[test]
fn malformed_master_and_unknown_owner_fail_closed() {
    let db = setup();
    assert!(items::grant_ap_potion(&db, 99, 1, 1).is_err());
    assert!(items::build_ap_potion_list(&db, -1).is_err());

    let mut malformed = Vec::new();
    rmpv::encode::write_value(
        &mut malformed,
        &Value::Array(vec![row(&["wrong", "header"])]),
    )
    .unwrap();
    db.execute(
        "UPDATE master_cache SET records_messagepack=?1 WHERE name='appm'",
        [malformed],
    )
    .unwrap();
    assert!(items::grant_ap_potion(&db, 1, 1, 1).is_err());
}
