pub use ayakashi_re::equipment;
#[path = "../src/mission.rs"]
mod mission;
use mission::RewardGrant;
use rmpv::{encode::write_value, Value};
use rusqlite::Connection;

fn master(records: &[(i64, i64, i64, i64)]) -> Vec<u8> {
    let mut rows = vec![Value::Array(
        ["missionId", "rewardKind", "rewardId", "rewardAmount"]
            .into_iter()
            .map(Value::from)
            .collect(),
    )];
    rows.extend(records.iter().map(|(mission_id, kind, reward_id, amount)| {
        Value::Array(
            [mission_id, kind, reward_id, amount]
                .into_iter()
                .map(|value| Value::from(value.to_string()))
                .collect(),
        )
    }));
    let mut bytes = Vec::new();
    write_value(&mut bytes, &Value::Array(rows)).unwrap();
    bytes
}

fn setup(records: &[(i64, i64, i64, i64)], progress: &[(i64, f64)]) -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys=ON;
         CREATE TABLE players(
             id INTEGER PRIMARY KEY,
             game_money INTEGER NOT NULL,
             free_stones INTEGER NOT NULL
         );
         INSERT INTO players VALUES(1, 7, 11);
         CREATE TABLE mission_progress(
             player_id INTEGER NOT NULL,
             mission_id INTEGER NOT NULL,
             progress_rate REAL NOT NULL,
             PRIMARY KEY(player_id, mission_id)
         );
         CREATE TABLE player_backgrounds(
             id INTEGER PRIMARY KEY,
             player_id INTEGER NOT NULL REFERENCES players(id),
             background_id INTEGER NOT NULL
         );
         INSERT INTO player_backgrounds VALUES(1, 1, 3);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB);",
    )
    .unwrap();
    db.execute(
        "INSERT INTO master_cache(name, records_messagepack) VALUES('mim', ?1)",
        [master(records)],
    )
    .unwrap();
    let mut background_master = Vec::new();
    write_value(
        &mut background_master,
        &Value::Array(vec![
            Value::Array(
                ["myPageBackgroundId", "name", "pageBgmId", "resourceId"]
                    .into_iter()
                    .map(Value::from)
                    .collect(),
            ),
            Value::Array(
                ["54", "Tutorial", "0", "54"]
                    .into_iter()
                    .map(Value::from)
                    .collect(),
            ),
        ]),
    )
    .unwrap();
    db.execute(
        "INSERT INTO master_cache(name, records_messagepack) VALUES('mypbgm', ?1)",
        [background_master],
    )
    .unwrap();
    for (mission_id, rate) in progress {
        db.execute(
            "INSERT INTO mission_progress VALUES(1, ?1, ?2)",
            (mission_id, rate),
        )
        .unwrap();
    }
    db
}

#[test]
fn completed_mission_grants_master_reward_once_and_records_receipt() {
    let mut db = setup(&[(42, 13, 0, 25)], &[(42, 1.0)]);

    let granted = mission::receive(&mut db, 1, &[42]).unwrap();
    assert_eq!(
        granted,
        [RewardGrant {
            mission_id: 42,
            reward_kind: 13,
            reward_id: 0,
            amount: 25,
        }]
    );
    assert!(mission::reward_received(&db, 1, 42).unwrap());

    assert!(mission::receive(&mut db, 1, &[42]).unwrap().is_empty());
    let stones: i64 = db
        .query_row("SELECT free_stones FROM players WHERE id=1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(stones, 36);
}

#[test]
fn mypage_background_mission_reward_grants_owned_background_once() {
    let mut db = setup(&[(42, 14, 54, 1)], &[(42, 1.0)]);

    mission::receive(&mut db, 1, &[42]).unwrap();
    let count: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM player_backgrounds
             WHERE player_id=1 AND background_id=54",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);

    assert!(mission::receive(&mut db, 1, &[42]).unwrap().is_empty());
    let after_repeat: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM player_backgrounds
             WHERE player_id=1 AND background_id=54",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(after_repeat, count);
}

#[test]
fn unsupported_reward_rolls_back_prior_currency_and_background_grants_and_receipts() {
    let mut db = setup(
        &[(42, 13, 0, 25), (43, 14, 54, 1), (44, 99, 0, 1)],
        &[(42, 1.0), (43, 1.0), (44, 1.0)],
    );

    assert!(mission::receive(&mut db, 1, &[42, 43, 44]).is_err());

    let stones: i64 = db
        .query_row("SELECT free_stones FROM players WHERE id=1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(stones, 11);
    let background_count: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM player_backgrounds WHERE player_id=1 AND background_id=54",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(background_count, 0);
    for mission_id in [42, 43, 44] {
        assert!(!mission::reward_received(&db, 1, mission_id).unwrap());
    }
}

#[test]
fn incomplete_mission_is_not_marked_received() {
    let mut db = setup(&[(42, 13, 0, 25)], &[(42, 0.5)]);

    assert!(mission::receive(&mut db, 1, &[42]).is_err());

    let stones: i64 = db
        .query_row("SELECT free_stones FROM players WHERE id=1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(stones, 11);
    assert!(!mission::reward_received(&db, 1, 42).unwrap());
}
