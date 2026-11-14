use ayakashi_re::battle::{finish, read_adventure, start, Outcome};
use rmpv::{encode::write_value, Value};
use rusqlite::Connection;

fn master(rows: Vec<Vec<Value>>) -> Vec<u8> {
    let mut data = Vec::new();
    write_value(
        &mut data,
        &Value::Array(rows.into_iter().map(Value::Array).collect()),
    )
    .unwrap();
    data
}

#[test]
fn adventure_read_updates_only_adventure_progress() {
    let mut db=Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE players(id INTEGER PRIMARY KEY);
        CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB);
        CREATE TABLE quest_progress(player_id INTEGER,episode_id INTEGER,status INTEGER,PRIMARY KEY(player_id,episode_id));
        INSERT INTO players VALUES (1);").unwrap();
    let episodes=master(vec![
        vec![Value::from("mainQuestEpisodeId"),Value::from("mainQuestPartKind")],
        vec![Value::from("101"),Value::from("2")],
        vec![Value::from("102"),Value::from("1")],
    ]);
    db.execute("INSERT INTO master_cache VALUES('maqem',?1)",[episodes]).unwrap();
    assert!(read_adventure(&mut db,1,102).is_err());
    read_adventure(&mut db,1,101).unwrap();
    read_adventure(&mut db,1,101).unwrap();
    assert_eq!(db.query_row("SELECT status FROM quest_progress WHERE episode_id=101",[],|r|r.get::<_,i64>(0)).unwrap(),63);
}

#[test]
fn quest_consumes_ap_refunds_failure_and_records_success_once() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE players(id INTEGER PRIMARY KEY, ap INTEGER, max_ap INTEGER, ap_updated_at INTEGER);
                      CREATE TABLE parties(id INTEGER PRIMARY KEY,player_id INTEGER);
                      CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB);
                      CREATE TABLE quest_progress(player_id INTEGER,episode_id INTEGER,status INTEGER,PRIMARY KEY(player_id,episode_id));
                      CREATE TABLE battle_sessions(id INTEGER PRIMARY KEY,player_id INTEGER,token TEXT UNIQUE,episode_id INTEGER,difficulty INTEGER,party_id INTEGER,wave_id INTEGER,ap_cost INTEGER,status TEXT,started_at INTEGER);
                      INSERT INTO players VALUES (1,10,20,1000);
                      INSERT INTO parties VALUES (1,1);").unwrap();
    let episodes = master(vec![
        vec![
            Value::from("mainQuestEpisodeId"),
            Value::from("beginnerMainQuestId"),
            Value::from("intermediateMainQuestId"),
            Value::from("advancedMainQuestId"),
        ],
        vec![
            Value::from("101"),
            Value::from("201"),
            Value::from("202"),
            Value::from("203"),
        ],
    ]);
    let quests = master(vec![
        vec![
            Value::from("mainQuestId"),
            Value::from("waveId"),
            Value::from("consumedAp"),
        ],
        vec![Value::from("201"), Value::from("301"), Value::from("4")],
        vec![Value::from("202"), Value::from("302"), Value::from("4")],
    ]);
    db.execute("INSERT INTO master_cache VALUES ('maqem',?1)", [episodes])
        .unwrap();
    db.execute("INSERT INTO master_cache VALUES ('maqm',?1)", [quests])
        .unwrap();
    assert!(start(&mut db, 1, 101, 2, 1, 1000).is_err());
    assert!(start(&mut db, 1, 101, 1, 1, 999).is_err());
    db.execute("UPDATE players SET ap=0", []).unwrap();
    assert!(start(&mut db, 1, 101, 1, 1, 1179).is_err());
    assert_eq!(
        db.query_row("SELECT ap FROM players", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    db.execute("UPDATE players SET ap=10", []).unwrap();
    db.execute_batch("CREATE TRIGGER fail_start BEFORE INSERT ON battle_sessions BEGIN SELECT RAISE(ABORT, 'test'); END;").unwrap();
    assert!(start(&mut db, 1, 101, 1, 1, 1360).is_err());
    assert_eq!(
        db.query_row("SELECT ap FROM players", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        10
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM quest_progress", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    db.execute_batch("DROP TRIGGER fail_start").unwrap();
    let first = start(&mut db, 1, 101, 1, 1, 1360).unwrap();
    assert_eq!(
        db.query_row("SELECT ap FROM players", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        8
    );
    assert!(start(&mut db, 1, 101, 1, 1, 1360).is_err());
    assert_eq!(first.wave_id, 301);
    db.execute("UPDATE players SET ap=?1", [i64::MAX]).unwrap();
    assert!(finish(&mut db, 1, &first.token, Outcome::Failure).is_err());
    assert_eq!(
        db.query_row("SELECT status FROM battle_sessions", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "active"
    );
    db.execute("UPDATE players SET ap=8", []).unwrap();
    finish(&mut db, 1, &first.token, Outcome::Failure).unwrap();
    assert_eq!(
        db.query_row("SELECT ap FROM players", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        12
    );
    assert!(finish(&mut db, 1, &first.token, Outcome::Failure).is_err());
    let second = start(&mut db, 1, 101, 1, 1, 1360).unwrap();
    finish(&mut db, 1, &second.token, Outcome::Success).unwrap();
    assert_eq!(
        db.query_row("SELECT status FROM quest_progress", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        9
    );
    assert!(start(&mut db, 1, 101, 3, 1, 1360).is_err());
    assert_eq!(
        db.query_row("SELECT ap FROM players", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        8
    );
    assert!(start(&mut db, 1, 101, 2, 1, 1360).is_ok());
}
