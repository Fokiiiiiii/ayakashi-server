#[path = "../src/loadout.rs"]
mod loadout;

use rmpv::{encode::write_value, Value};
use rusqlite::Connection;

fn setup() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY);
         CREATE TABLE units(
             id INTEGER PRIMARY KEY,
             player_id INTEGER NOT NULL,
             unit_id INTEGER NOT NULL,
             level INTEGER NOT NULL
         );
         CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB NOT NULL);
         CREATE TABLE player_equipments(
             player_id INTEGER NOT NULL,
             equipment_unique_id TEXT NOT NULL,
             equipment_id TEXT NOT NULL,
             equipment_level_id TEXT NOT NULL,
             experience TEXT NOT NULL,
             limit_break_count TEXT NOT NULL,
             locking TEXT NOT NULL,
             obtained_number TEXT NOT NULL,
             forging_enchant_unique_id TEXT NOT NULL,
             acquired_time TEXT NOT NULL,
             PRIMARY KEY(player_id, equipment_unique_id)
         );
         INSERT INTO players VALUES(1),(2);
         INSERT INTO units VALUES(101,1,1001,1),(102,1,1002,1),(201,2,2001,1);",
    )
    .unwrap();

    let master = Value::Array(vec![
        Value::Array(vec![
            Value::from("equipmentId"),
            Value::from("equipmentKind"),
        ]),
        Value::Array(vec![Value::from("weapon"), Value::from("1")]),
        Value::Array(vec![Value::from("armor"), Value::from("2")]),
    ]);
    let mut packed = Vec::new();
    write_value(&mut packed, &master).unwrap();
    db.execute("INSERT INTO master_cache VALUES('eqm', ?1)", [packed])
        .unwrap();
    db.execute_batch(
        "INSERT INTO player_equipments VALUES
         (1,'w1','weapon','1','0','0','0','1','0','1'),
         (1,'w2','weapon','1','0','0','0','1','0','1'),
         (1,'a1','armor','1','0','0','0','1','0','1'),
         (2,'w3','weapon','1','0','0','0','1','0','1');",
    )
    .unwrap();
    loadout::initialize_schema(&db).unwrap();
    db
}

fn equipped(db: &Connection) -> Vec<(i64, i64, String)> {
    let mut statement = db
        .prepare(
            "SELECT unit_unique_id,equipment_kind,equipment_unique_id
             FROM player_loadouts ORDER BY unit_unique_id,equipment_kind",
        )
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn replaces_only_the_requested_owned_unit_slot() {
    let mut db = setup();

    loadout::equip(&mut db, 1, 101, "w1", 1).unwrap();
    loadout::equip(&mut db, 1, 101, "w2", 1).unwrap();

    assert_eq!(equipped(&db), vec![(101, 1, "w2".to_owned())]);
}

#[test]
fn rejects_foreign_or_incompatible_equipment_without_changing_loadouts() {
    let mut db = setup();
    loadout::equip(&mut db, 1, 101, "w1", 1).unwrap();
    loadout::equip(&mut db, 1, 102, "a1", 2).unwrap();
    let before = equipped(&db);

    assert!(loadout::equip(&mut db, 1, 101, "w3", 1).is_err());
    assert!(loadout::equip(&mut db, 2, 101, "w2", 1).is_err());
    assert!(loadout::equip(&mut db, 1, 101, "a1", 1).is_err());
    assert!(loadout::equip(&mut db, 1, 102, "w1", 1).is_err());
    assert!(loadout::equip(&mut db, 0, 101, "w2", 1).is_err());
    assert!(loadout::equip(&mut db, 1, 101, "w2", 3).is_err());

    assert_eq!(equipped(&db), before);
}
