use ayakashi_re::{raid_boss, raid_relief};
use rmpv::Value;
use rusqlite::{params, Connection};

fn setup() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY);
         INSERT INTO players VALUES (1),(2);",
    )
    .unwrap();
    raid_boss::ensure_schema(&db).unwrap();
    for (id, owner, kind, boss_id, state, hp, escape) in [
        ("boss-a", 1, "1", 10501, 1, 100, 300),
        ("boss-b", 2, "1", 10501, 1, 100, 300),
        ("boss-c", 1, "2", 10501, 1, 100, 300),
        ("boss-d", 1, "1", 10502, 2, 100, 300),
        ("boss-e", 1, "1", 10503, 1, 100, 300),
    ] {
        db.execute(
            "INSERT INTO raid_quest_bosses(
                raid_quest_boss_unique_id,owner_unique_id,raid_quest_kind,
                raid_quest_boss_id,raid_quest_difficulty,raid_quest_boss_state,
                appearance_number,appearance_time,remaining_hp,escape_time,
                damage_log_binary,appeared_raid_event_story_id,
                appeared_guild_battle_boss_id,guild_battle_id,lap_number,
                turn_number,reward_receive_log_binary
             ) VALUES (?1,?2,?3,?4,1,?5,1,100,?6,?7,?8,0,0,0,0,0,?8)",
            params![id, owner, kind, boss_id, state, hp, escape, vec![0x90u8]],
        )
        .unwrap();
    }
    raid_boss::ensure_schema(&db).unwrap();
    db.execute(
        "UPDATE raid_boss_client_state SET remaining_hp=0 WHERE legacy_id=?1",
        ["boss-e"],
    )
    .unwrap();
    db
}

fn request(kind: i64, boss_id: i64) -> Value {
    Value::Map(vec![
        (Value::from("raidQuestKind"), Value::from(kind)),
        (Value::from("raidQuestBossUniqueId"), Value::from(boss_id)),
    ])
}

fn counts(db: &Connection, legacy_id: &str) -> (i64, i64) {
    db.query_row(
        "SELECT relief_request_count,last_relief_request_time
         FROM raid_quest_bosses WHERE raid_quest_boss_unique_id=?1",
        [legacy_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .unwrap()
}

#[test]
fn request_persists_incremented_count_and_server_time() {
    let mut db = setup();
    assert_eq!(
        raid_relief::request(&mut db, 1, &request(1, 1), 120).unwrap(),
        Value::Map(Vec::new())
    );
    assert_eq!(counts(&db, "boss-a"), (1, 120));
    raid_relief::request(&mut db, 1, &request(1, 1), 130).unwrap();
    assert_eq!(counts(&db, "boss-a"), (2, 130));
}

#[test]
fn request_requires_owned_matching_active_unexpired_boss() {
    let mut db = setup();
    for (owner, kind, boss_id, now) in [
        (2, 1, 1, 120),
        (1, 2, 1, 120),
        (1, 1, 4, 120),
        (1, 1, 5, 120),
        (1, 1, 1, 300),
    ] {
        assert!(
            raid_relief::request(&mut db, owner, &request(kind, boss_id), now).is_err(),
            "accepted owner={owner}, kind={kind}, boss={boss_id}, now={now}"
        );
    }
    assert_eq!(counts(&db, "boss-a"), (0, 0));
    assert_eq!(counts(&db, "boss-b"), (0, 0));
    assert_eq!(counts(&db, "boss-c"), (0, 0));
}

#[test]
fn invalid_and_overflowing_requests_do_not_change_state() {
    let mut db = setup();
    assert!(raid_relief::request(&mut db, 1, &request(0, 1), 120).is_err());
    assert!(raid_relief::request(&mut db, 1, &request(1, i32::MAX as i64 + 1), 120).is_err());
    assert!(raid_relief::request(&mut db, 1, &request(1, 1), -1).is_err());
    db.execute(
        "UPDATE raid_quest_bosses SET relief_request_count=?1
         WHERE raid_quest_boss_unique_id='boss-a'",
        [i32::MAX],
    )
    .unwrap();
    assert!(raid_relief::request(&mut db, 1, &request(1, 1), 120).is_err());
    assert_eq!(counts(&db, "boss-a"), (i32::MAX as i64, 0));
}
