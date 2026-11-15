#[path = "../src/alias.rs"]
mod alias;

use rmpv::Value;
use rusqlite::Connection;

fn setup() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE player_aliases(
            player_id INTEGER NOT NULL,
            alias_id INTEGER NOT NULL,
            amount INTEGER NOT NULL,
            looked INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY(player_id, alias_id)
        );
        CREATE TABLE player_features(
            player_id INTEGER NOT NULL,
            feature TEXT NOT NULL,
            value BLOB,
            PRIMARY KEY(player_id, feature)
        );
        INSERT INTO player_aliases VALUES (1, 7, 2, 0), (1, 42, 1, 0), (2, 7, 5, 0);",
    )
    .unwrap();
    db
}

fn fetch_rows(db: &Connection, owner: i64) -> Vec<(i64, i64, i64)> {
    db.prepare(
        "SELECT alias_id,amount,looked FROM player_aliases WHERE player_id=?1 ORDER BY alias_id",
    )
    .unwrap()
    .query_map([owner], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

fn change_request(alias_id: i64) -> Value {
    Value::Map(vec![(Value::from("aliasUniqueId"), Value::from(alias_id))])
}

#[test]
fn alias_change_selects_for_the_authenticated_owner_without_consuming_inventory() {
    let mut db = setup();
    let result = alias::change(&mut db, 1, &change_request(42));
    assert_eq!(result.unwrap(), Value::Map(Vec::new()));
    assert_eq!(fetch_rows(&db, 1), vec![(7, 2, 0), (42, 1, 0)]);
    assert_eq!(fetch_rows(&db, 2), vec![(7, 5, 0)]);
    assert_eq!(alias::settings(&db, 1).unwrap(), (42, 1));
    assert_eq!(alias::settings(&db, 2).unwrap(), (0, 0));

    alias::change(&mut db, 2, &change_request(7)).unwrap();
    assert_eq!(alias::settings(&db, 2).unwrap(), (7, 5));
    assert_eq!(alias::settings(&db, 1).unwrap(), (42, 1));
    assert_eq!(fetch_rows(&db, 2), vec![(7, 5, 0)]);
}

#[test]
fn alias_change_fails_closed_for_unowned_aliases_and_preserves_selection() {
    let mut db = setup();
    alias::change(&mut db, 1, &change_request(7)).unwrap();
    assert!(alias::change(&mut db, 1, &change_request(99)).is_err());
    assert_eq!(alias::settings(&db, 1).unwrap(), (7, 2));
    assert_eq!(fetch_rows(&db, 1), vec![(7, 2, 0), (42, 1, 0)]);
    assert_eq!(alias::settings(&db, 2).unwrap(), (0, 0));
}

#[test]
fn alias_look_marks_only_existing_rows_for_the_authenticated_owner() {
    let mut db = setup();
    let result = alias::look(
        &mut db,
        1,
        &Value::Map(vec![(
            Value::from("aliasUniqueIds"),
            Value::Array(vec![Value::from(7), Value::from(42), Value::from(999)]),
        )]),
    );
    assert_eq!(result.unwrap(), Value::Map(Vec::new()));
    assert_eq!(fetch_rows(&db, 1), vec![(7, 2, 1), (42, 1, 1)]);
    assert_eq!(fetch_rows(&db, 2), vec![(7, 5, 0)]);
    assert_eq!(alias::settings(&db, 1).unwrap(), (0, 0));
}

#[test]
fn invalid_alias_requests_do_not_modify_inventory_or_selection() {
    let mut db = setup();
    let invalid_change = Value::Map(vec![(Value::from("aliasUniqueId"), Value::from(0))]);
    let invalid_look = Value::Map(vec![(
        Value::from("aliasUniqueIds"),
        Value::Array(vec![Value::from(7), Value::from(-1)]),
    )]);
    assert!(alias::change(&mut db, 1, &invalid_change).is_err());
    assert!(alias::look(&mut db, 1, &invalid_look).is_err());
    assert_eq!(fetch_rows(&db, 1), vec![(7, 2, 0), (42, 1, 0)]);
    assert_eq!(alias::settings(&db, 1).unwrap(), (0, 0));
}

#[test]
fn settings_fail_closed_when_saved_selection_is_corrupt_or_unavailable() {
    let db = setup();
    db.execute(
        "INSERT INTO player_features VALUES (1, 'settings_alias_id', X'FF')",
        [],
    )
    .unwrap();
    assert!(alias::settings(&db, 1).is_err());

    db.execute(
        "UPDATE player_features SET value=X'3939' WHERE player_id=1",
        [],
    )
    .unwrap();
    assert!(alias::settings(&db, 1).is_err());
}
