use ayakashi_re::{battle, items};
use rmpv::{encode::write_value, Value};
use rusqlite::{params, Connection};

#[path = "../src/raid_boss.rs"]
mod raid_boss;
#[path = "../src/raid_extra.rs"]
mod raid_extra;

fn store(db: &Connection, name: &str, rows: &[&[&str]]) {
    let value = Value::Array(
        rows.iter()
            .map(|r| Value::Array(r.iter().map(|v| Value::from(*v)).collect()))
            .collect(),
    );
    let mut bytes = Vec::new();
    write_value(&mut bytes, &value).unwrap();
    db.execute(
        "INSERT INTO master_cache VALUES(?1,?2)",
        params![name, bytes],
    )
    .unwrap();
}

fn setup() -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY);
      CREATE TABLE parties(id INTEGER PRIMARY KEY,player_id INTEGER);
      CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB);
      INSERT INTO players VALUES(1),(2);
      INSERT INTO parties VALUES(11,1),(22,2);",
    )
    .unwrap();
    store(
        &db,
        "raqbm",
        &[
            &[
                "raidQuestBossId",
                "beginnerWaveId",
                "intermediateWaveId",
                "advancedWaveId",
                "rareWaveId",
                "escapeSeconds",
                "rareEscapeSeconds",
            ],
            &["10501", "500571", "500572", "500573", "0", "7200", "0"],
        ],
    );
    store(&db, "waem", &[&["waveId", "enemyId"], &["500573", "100"]]);
    store(&db, "enm", &[&["enemyId", "hp"], &["100", "600000"]]);
    store(
        &db,
        "raqbsm",
        &[
            &[
                "raidQuestBattleSettingsId",
                "advancedSelfConsumedBp",
                "eventSelfConsumedBp",
            ],
            &["1", "3", "4"],
        ],
    );
    let request = Value::Map(vec![
        (Value::from("raidQuestKind"), Value::from(1)),
        (Value::from("raidQuestBossId"), Value::from(10501)),
        (Value::from("raidQuestDifficulty"), Value::from(3)),
        (Value::from("appearanceNumber"), Value::from(1)),
    ]);
    raid_boss::register(&mut db, 1, &request).unwrap();
    db
}

fn start_request(boss: i64, party: i64) -> Value {
    Value::Map(vec![
        (Value::from("raidQuestKind"), Value::from(1)),
        (Value::from("raidQuestBossUniqueId"), Value::from(boss)),
        (Value::from("raidQuestBattleSettingsId"), Value::from(1)),
        (Value::from("partyUniqueId"), Value::from(party)),
    ])
}
fn finish_request(token: &str, damage: i64) -> Value {
    Value::Map(vec![
        (Value::from("battleSessionToken"), Value::from(token)),
        (Value::from("damageValue"), Value::from(damage)),
        (Value::from("startHp"), Value::from(600000)),
    ])
}

#[test]
fn start_and_finish_are_owner_scoped_and_do_not_apply_damage_twice() {
    let mut db = setup();
    assert!(raid_extra::start(&mut db, 2, &start_request(1, 22), 1).is_err());
    assert!(raid_extra::start(&mut db, 1, &start_request(1, 22), 1).is_err());
    let started = raid_extra::start(&mut db, 1, &start_request(1, 11), 1).unwrap();
    assert_eq!(
        (
            started.id,
            started.wave_id,
            started.party_id,
            started.started_at
        ),
        (1, 500573, 11, 1)
    );
    assert_eq!(items::current_bp(&db, 1).unwrap(), 7);
    let fetched = battle::fetch_session_response(&db, 1).unwrap();
    assert_eq!(
        fetched["data"]["battleSessionUniqueId"].as_i64(),
        Some(started.id)
    );
    assert_eq!(
        fetched["data"]["raidQuestBattleSettingsId"].as_i64(),
        Some(1)
    );
    assert_eq!(
        fetched["data"]["battleSessionToken"].as_str(),
        Some(started.token.as_str())
    );
    assert!(raid_extra::start(&mut db, 1, &start_request(1, 11), 1).is_err());
    assert_eq!(items::current_bp(&db, 1).unwrap(), 7);
    let finish = finish_request(&started.token, 700000);
    assert!(raid_extra::finish(&mut db, 2, &finish).is_err());
    raid_extra::finish(&mut db, 1, &finish).unwrap();
    assert!(raid_extra::finish(&mut db, 1, &finish).is_err());
    let (hp,state):(i64,i64)=db.query_row("SELECT s.remaining_hp,b.raid_quest_boss_state FROM raid_boss_client_state s JOIN raid_quest_bosses b ON b.raid_quest_boss_unique_id=s.legacy_id WHERE s.client_id=1",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!((hp, state), (0, 2));
    assert!(raid_extra::receive_reward(&mut db, 1, &Value::Map(vec![])).is_err());
}

#[test]
fn changed_hp_and_insufficient_bp_roll_back() {
    let mut db = setup();
    items::initialize_schema(&db).unwrap();
    db.execute("INSERT INTO player_bp VALUES(1,2)", []).unwrap();
    assert!(raid_extra::start(&mut db, 1, &start_request(1, 11), 1).is_err());
    assert_eq!(items::current_bp(&db, 1).unwrap(), 2);
    db.execute("UPDATE player_bp SET bp=10 WHERE player_id=1", [])
        .unwrap();
    let started = raid_extra::start(&mut db, 1, &start_request(1, 11), 1).unwrap();
    db.execute(
        "UPDATE raid_boss_client_state SET remaining_hp=500000 WHERE client_id=1",
        [],
    )
    .unwrap();
    assert!(raid_extra::finish(&mut db, 1, &finish_request(&started.token, 100)).is_err());
    let (hp,status):(i64,String)=db.query_row("SELECT s.remaining_hp,e.status FROM raid_boss_client_state s JOIN raid_extra_sessions e ON e.boss_id=s.client_id",[],|r| Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!((hp, status), (500000, "active".to_owned()));
}

#[test]
fn raid_start_rejects_existing_main_or_event_without_spending_bp() {
    let mut db = setup();
    items::initialize_schema(&db).unwrap();
    db.execute_batch("CREATE TABLE battle_sessions(id INTEGER PRIMARY KEY,player_id INTEGER,status TEXT);
        CREATE TABLE event_quest_battle_sessions(id INTEGER PRIMARY KEY,owner_unique_id INTEGER,status TEXT);
        INSERT INTO battle_sessions VALUES(1,1,'active');").unwrap();
    assert!(raid_extra::start(&mut db, 1, &start_request(1, 11), 1).is_err());
    assert_eq!(items::current_bp(&db, 1).unwrap(), 10);
    db.execute_batch("UPDATE battle_sessions SET status='finished'; INSERT INTO event_quest_battle_sessions VALUES(2,1,'active');").unwrap();
    assert!(raid_extra::start(&mut db, 1, &start_request(1, 11), 1).is_err());
    assert_eq!(items::current_bp(&db, 1).unwrap(), 10);
}
