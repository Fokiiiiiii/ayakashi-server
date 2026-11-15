use ayakashi_re::battle::{ensure_no_active_session, fetch_session_response, next_session_id};
use rusqlite::Connection;

fn setup() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("
      CREATE TABLE battle_sessions(id INTEGER PRIMARY KEY AUTOINCREMENT,player_id INTEGER,token TEXT,episode_id INTEGER,difficulty INTEGER,party_id INTEGER,wave_id INTEGER,status TEXT,started_at INTEGER);
      CREATE TABLE event_quest_battle_sessions(id INTEGER PRIMARY KEY AUTOINCREMENT,owner_unique_id INTEGER,token TEXT,event_quest_id INTEGER,event_quest_level_id INTEGER,party_unique_id INTEGER,wave_id INTEGER,status TEXT,started_at INTEGER);
      CREATE TABLE raid_extra_sessions(id INTEGER PRIMARY KEY AUTOINCREMENT,owner_id INTEGER,boss_id INTEGER,token TEXT,party_id INTEGER,wave_id INTEGER,status TEXT,started_at INTEGER);
      CREATE TABLE raid_quest_bosses(raid_quest_boss_unique_id TEXT PRIMARY KEY,raid_quest_kind TEXT,owner_unique_id INTEGER);
      CREATE TABLE raid_boss_client_state(client_id INTEGER PRIMARY KEY,legacy_id TEXT);
      CREATE TABLE raid_session_settings(session_id INTEGER PRIMARY KEY,settings_id INTEGER);
      INSERT INTO raid_quest_bosses VALUES('old-uuid','2',1);
      INSERT INTO raid_boss_client_state VALUES(10,'old-uuid');
    ").unwrap();
    db
}

#[test]
fn fetches_each_kind_for_only_its_owner() {
    let db = setup();
    assert_eq!(
        fetch_session_response(&db, 1).unwrap()["started"].as_bool(),
        Some(false)
    );
    db.execute(
        "INSERT INTO battle_sessions VALUES(1,1,'a',12,2,3,4,'active',5)",
        [],
    )
    .unwrap();
    let main = fetch_session_response(&db, 1).unwrap();
    assert_eq!(main["data"]["battleSessionUniqueId"].as_i64(), Some(1));
    assert_eq!(main["data"]["mainQuestEpisodeId"].as_i64(), Some(12));
    assert_eq!(
        fetch_session_response(&db, 2).unwrap()["started"].as_bool(),
        Some(false)
    );
    db.execute("UPDATE battle_sessions SET status='finished'", [])
        .unwrap();
    db.execute(
        "INSERT INTO event_quest_battle_sessions VALUES(2,1,'b',14,6,3,4,'active',5)",
        [],
    )
    .unwrap();
    let event = fetch_session_response(&db, 1).unwrap();
    assert_eq!(event["data"]["eventQuestId"].as_i64(), Some(14));
    assert_eq!(event["data"]["eventQuestLevelId"].as_i64(), Some(6));
    db.execute(
        "UPDATE event_quest_battle_sessions SET status='finished'",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO raid_extra_sessions VALUES(3,1,10,'c',3,4,'active',5)",
        [],
    )
    .unwrap();
    db.execute("INSERT INTO raid_session_settings VALUES(3,2)", [])
        .unwrap();
    let raid = fetch_session_response(&db, 1).unwrap();
    assert_eq!(raid["data"]["raidQuestKind"].as_i64(), Some(2));
    assert_eq!(raid["data"]["raidQuestBossUniqueId"].as_i64(), Some(10));
    assert_eq!(raid["data"]["raidQuestBattleSettingsId"].as_i64(), Some(2));
}

#[test]
fn detects_legacy_collisions_and_multiple_active_sessions() {
    let db = setup();
    db.execute(
        "INSERT INTO battle_sessions VALUES(1,1,'a',12,2,3,4,'active',5)",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO event_quest_battle_sessions VALUES(1,2,'b',14,6,3,4,'finished',5)",
        [],
    )
    .unwrap();
    assert!(fetch_session_response(&db, 1).is_err());
    db.execute(
        "UPDATE event_quest_battle_sessions SET id=2,owner_unique_id=1,status='active'",
        [],
    )
    .unwrap();
    assert!(fetch_session_response(&db, 1).is_err());
    assert!(ensure_no_active_session(&db, 1).is_err());
    assert!(ensure_no_active_session(&db, 2).is_ok());
}

#[test]
fn legacy_raid_requires_settings_and_matching_boss_owner() {
    let db = setup();
    db.execute(
        "INSERT INTO raid_extra_sessions VALUES(3,1,10,'c',3,4,'active',5)",
        [],
    )
    .unwrap();
    assert!(fetch_session_response(&db, 1).is_err());
    db.execute("INSERT INTO raid_session_settings VALUES(3,2)", [])
        .unwrap();
    db.execute("UPDATE raid_quest_bosses SET owner_unique_id=2", [])
        .unwrap();
    assert!(fetch_session_response(&db, 1).is_err());
}

#[test]
fn allocator_accounts_for_all_kinds_and_deleted_autoincrement_ids() {
    let db = setup();
    db.execute(
        "INSERT INTO event_quest_battle_sessions VALUES(9,1,'b',14,6,3,4,'finished',5)",
        [],
    )
    .unwrap();
    db.execute("DELETE FROM event_quest_battle_sessions", [])
        .unwrap();
    db.execute(
        "INSERT INTO raid_extra_sessions VALUES(11,1,10,'c',3,4,'finished',5)",
        [],
    )
    .unwrap();
    assert_eq!(next_session_id(&db).unwrap(), 12);
    assert_eq!(next_session_id(&db).unwrap(), 13);
    db.execute(
        "INSERT INTO battle_sessions VALUES(2147483647,1,'a',12,2,3,4,'finished',5)",
        [],
    )
    .unwrap();
    assert!(next_session_id(&db).is_err());
}

#[test]
fn concurrent_starts_cannot_allocate_or_activate_twice() {
    use rusqlite::{OpenFlags, TransactionBehavior};
    use std::sync::{Arc, Barrier};
    let uri = format!(
        "file:raid-session-{}?mode=memory&cache=shared",
        uuid::Uuid::new_v4()
    );
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_SHARED_CACHE;
    let keeper = Connection::open_with_flags(&uri, flags).unwrap();
    keeper.execute_batch("CREATE TABLE battle_sessions(id INTEGER PRIMARY KEY,player_id INTEGER,status TEXT);
                          CREATE TABLE event_quest_battle_sessions(id INTEGER PRIMARY KEY,owner_unique_id INTEGER,status TEXT);").unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let mut workers = Vec::new();
    for (table, owner_column) in [
        ("battle_sessions", "player_id"),
        ("event_quest_battle_sessions", "owner_unique_id"),
    ] {
        let mut db = Connection::open_with_flags(&uri, flags).unwrap();
        let barrier = barrier.clone();
        workers.push(std::thread::spawn(move || -> Result<(), String> {
            barrier.wait();
            let tx = db
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|e| e.to_string())?;
            ensure_no_active_session(&tx, 1)?;
            let id = next_session_id(&tx)?;
            tx.execute(
                &format!("INSERT INTO {table}(id,{owner_column},status) VALUES(?1,1,'active')"),
                [id],
            )
            .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())
        }));
    }
    let results: Vec<_> = workers.into_iter().map(|w| w.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    let count:i64=keeper.query_row("SELECT (SELECT count(*) FROM battle_sessions WHERE status='active')+(SELECT count(*) FROM event_quest_battle_sessions WHERE status='active')",[],|r|r.get(0)).unwrap();
    assert_eq!(count, 1);
}
