#[path = "../src/units_extra.rs"]
mod units_extra;

use rusqlite::Connection;

fn temp_database() -> (std::path::PathBuf, Connection) {
    let path = std::env::temp_dir().join(format!(
        "ayakashi-units-extra-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TABLE units (id INTEGER PRIMARY KEY, player_id INTEGER NOT NULL, unit_id INTEGER NOT NULL, level INTEGER NOT NULL DEFAULT 1);
         CREATE TABLE player_features (player_id INTEGER NOT NULL, feature TEXT NOT NULL, value BLOB, PRIMARY KEY(player_id, feature));
         INSERT INTO units(id, player_id, unit_id) VALUES (101, 1, 1001), (102, 1, 1002), (201, 2, 1001);",
    )
    .unwrap();
    (path, db)
}

#[test]
fn unit_lock_changes_are_owner_scoped_and_survive_reopen() {
    let (path, mut db) = temp_database();
    assert_eq!(
        units_extra::locked_unit_ids(&db, 1).unwrap(),
        Vec::<i64>::new()
    );

    units_extra::change_locking(&mut db, 1, 101, true).unwrap();
    units_extra::change_locking(&mut db, 1, 102, true).unwrap();
    units_extra::change_locking(&mut db, 2, 201, true).unwrap();

    assert!(units_extra::change_locking(&mut db, 1, 201, true).is_err());
    units_extra::change_locking(&mut db, 1, 101, false).unwrap();
    drop(db);

    let mut db = Connection::open(&path).unwrap();
    assert_eq!(units_extra::locked_unit_ids(&db, 1).unwrap(), vec![102]);
    assert_eq!(units_extra::locked_unit_ids(&db, 2).unwrap(), vec![201]);
    assert!(units_extra::change_locking(&mut db, 1, 0, true).is_err());
    units_extra::change_locking(&mut db, 1, 102, false).unwrap();
    assert_eq!(
        units_extra::locked_unit_ids(&db, 1).unwrap(),
        Vec::<i64>::new()
    );
    drop(db);
    std::fs::remove_file(path).unwrap();
}
