#[path = "../src/player_progress.rs"]
mod player_progress;

use player_progress::{add_experience, current_user_level, CurrentUserLevel, UserProgress};
use rusqlite::Connection;

const USER_LEVELS: &[(i64, i64)] = &[(1, 0), (2, 10), (3, 30)];

fn database() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE player_features(
            player_id INTEGER NOT NULL,
            feature TEXT NOT NULL,
            value BLOB,
            PRIMARY KEY(player_id, feature)
        );
        INSERT INTO player_features VALUES(1,'unrelated',X'0102');
        INSERT INTO player_features VALUES(2,'user_experience',X'35');",
    )
    .unwrap();
    db
}

#[test]
fn derives_levels_from_cumulative_experience_and_master_cap() {
    let mut db = database();
    let tx = db.transaction().unwrap();
    let first = add_experience(&tx, 1, 9, USER_LEVELS).unwrap();
    assert_eq!(
        first,
        UserProgress {
            experience: 9,
            level_id: 1,
            max_level_id: 3,
            leveled_up: false,
        }
    );
    let second = add_experience(&tx, 1, 21, USER_LEVELS).unwrap();
    assert_eq!(
        second,
        UserProgress {
            experience: 30,
            level_id: 3,
            max_level_id: 3,
            leveled_up: true,
        }
    );
    let capped = add_experience(&tx, 1, 15, USER_LEVELS).unwrap();
    assert_eq!(capped.level_id, 3);
    assert_eq!(capped.experience, 45);
    assert!(!capped.leveled_up);
    tx.commit().unwrap();

    let stored: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='user_experience'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored, b"45");
    let untouched: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='unrelated'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(untouched, [1, 2]);
    let other_player: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=2 AND feature='user_experience'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(other_player, b"5");
}

#[test]
fn rejects_invalid_input_master_and_overflow_without_writes() {
    let mut db = database();
    db.execute(
        "INSERT INTO player_features VALUES(1,'user_experience',?1)",
        [i64::MAX.to_string().into_bytes()],
    )
    .unwrap();

    let tx = db.transaction().unwrap();
    assert!(add_experience(&tx, 1, 1, USER_LEVELS).is_err());
    assert!(add_experience(&tx, 0, 1, USER_LEVELS).is_err());
    assert!(add_experience(&tx, 1, -1, USER_LEVELS).is_err());
    assert!(add_experience(&tx, 1, 1, &[(1, 1), (2, 10)]).is_err());
    assert!(add_experience(&tx, 1, 1, &[(1, 0), (3, 10)]).is_err());
    tx.rollback().unwrap();

    let stored: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='user_experience'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored, i64::MAX.to_string().into_bytes());
}

#[test]
fn transaction_rollback_preserves_the_previous_experience() {
    let mut db = database();
    db.execute(
        "INSERT INTO player_features VALUES(1,'user_experience',X'3130')",
        [],
    )
    .unwrap();
    {
        let tx = db.transaction().unwrap();
        add_experience(&tx, 1, 20, USER_LEVELS).unwrap();
        tx.rollback().unwrap();
    }

    let stored: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='user_experience'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored, b"10");
}

#[test]
#[ignore = "requires local data/ayakashi-private.sqlite; attached read-only"]
fn real_user_level_master_defines_the_level_500_cap() {
    use rusqlite::Connection;

    let mut db = Connection::open_in_memory().unwrap();
    let master_path = std::fs::canonicalize(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("data/ayakashi-private.sqlite"),
    )
    .unwrap();
    let master_path = master_path.to_string_lossy().replace('\\', "/");
    let master_path = master_path.strip_prefix("//?/").unwrap_or(&master_path);
    db.execute(
        "ATTACH DATABASE ?1 AS real_master",
        [format!("file:{master_path}?mode=ro")],
    )
    .unwrap();
    db.execute_batch(
        "CREATE TABLE player_features(
            player_id INTEGER NOT NULL,
            feature TEXT NOT NULL,
            value BLOB,
            PRIMARY KEY(player_id, feature)
        );
        CREATE TEMP VIEW master_cache AS SELECT * FROM real_master.master_cache;",
    )
    .unwrap();

    let master_bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM real_master.master_cache WHERE name='uslm'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let master = rmpv::decode::read_value(&mut std::io::Cursor::new(master_bytes)).unwrap();
    let rows = master.as_array().unwrap();
    let header = rows[0].as_array().unwrap();
    let column = |name: &str| {
        header
            .iter()
            .position(|value| value.as_str() == Some(name))
            .unwrap()
    };
    let level_column = column("userLevelId");
    let experience_column = column("needTotalExperience");
    let ap_column = column("maxAp");
    let number = |row: &rmpv::Value, index: usize| {
        row.as_array().unwrap()[index]
            .as_str()
            .unwrap()
            .parse::<i64>()
            .unwrap()
    };
    let user_levels: Vec<_> = rows[1..]
        .iter()
        .map(|row| (number(row, level_column), number(row, experience_column)))
        .collect();
    assert_eq!(user_levels.len(), 500);
    assert_eq!(user_levels.last(), Some(&(500, 280_091_540)));
    assert_eq!(number(rows.last().unwrap(), ap_column), 185);
    assert_eq!(
        current_user_level(&db, 1).unwrap(),
        CurrentUserLevel {
            level_id: 1,
            max_ap: 20,
        }
    );

    let tx = db.transaction().unwrap();
    let at_cap = add_experience(&tx, 1, 280_091_540, &user_levels).unwrap();
    assert_eq!(at_cap.level_id, 500);
    assert_eq!(at_cap.max_level_id, 500);
    assert!(at_cap.leveled_up);
    let above_cap = add_experience(&tx, 1, 1, &user_levels).unwrap();
    assert_eq!(above_cap.level_id, 500);
    assert_eq!(above_cap.experience, 280_091_541);
    assert!(!above_cap.leveled_up);
    assert_eq!(
        current_user_level(&tx, 1).unwrap(),
        CurrentUserLevel {
            level_id: 500,
            max_ap: 185,
        }
    );
    tx.commit().unwrap();
}
