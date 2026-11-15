use rmpv::Value;
use rusqlite::Connection;

#[path = "../src/harem_watch.rs"]
mod harem_watch;

fn database() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players (id INTEGER PRIMARY KEY);
         INSERT INTO players(id) VALUES (1),(2);",
    )
    .unwrap();
    db
}

fn personal_record(owner_id: i64, total_watched_count: i64) -> Value {
    Value::Map(vec![(
        Value::from("data"),
        Value::Array(vec![
            Value::from(owner_id),
            Value::from(owner_id),
            Value::from(total_watched_count),
        ]),
    )])
}

#[test]
fn watch_count_is_cumulative_and_records_are_owner_scoped() {
    let mut db = database();
    harem_watch::record_watch_done(&mut db, 1, 1).unwrap();
    harem_watch::record_watch_done(&mut db, 1, 2).unwrap();
    harem_watch::record_watch_done(&mut db, 1, 1).unwrap();
    harem_watch::record_watch_done(&mut db, 2, 1).unwrap();

    assert_eq!(
        harem_watch::fetch_personal_record(&db, 1).unwrap(),
        personal_record(1, 2)
    );
    assert_eq!(
        harem_watch::fetch_personal_record(&db, 2).unwrap(),
        personal_record(2, 1)
    );
}

#[test]
fn fetch_returns_the_single_typed_record_array_before_first_watch() {
    let db = database();
    assert_eq!(
        harem_watch::fetch_personal_record(&db, 1).unwrap(),
        personal_record(1, 0)
    );
    assert!(harem_watch::fetch_personal_record(&db, 0).is_err());
}

#[test]
fn rejects_invalid_owner_and_watch_count() {
    let mut db = database();
    assert!(harem_watch::record_watch_done(&mut db, 0, 1).is_err());
    assert!(harem_watch::record_watch_done(&mut db, 1, -1).is_err());
    assert!(harem_watch::record_watch_done(&mut db, 1, i32::MAX as i64 + 1).is_err());
}
