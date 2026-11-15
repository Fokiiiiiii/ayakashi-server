use ayakashi_re::{
    battle::{finish, read_adventure, start, Outcome},
    equipment,
    game::Game,
    unpack_binary,
};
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

fn roster_unit_level_experience(db: &Connection) -> (String, String) {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='max_roster_units'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let Value::Array(rows) = rmpv::decode::read_value(&mut std::io::Cursor::new(bytes)).unwrap()
    else {
        panic!("unit roster is not an array");
    };
    let fields = rows[0].as_array().unwrap();
    (
        fields[3].as_str().unwrap().to_owned(),
        fields[4].as_str().unwrap().to_owned(),
    )
}

#[test]
fn adventure_read_updates_only_adventure_progress() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE players(id INTEGER PRIMARY KEY);
        CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB);
        CREATE TABLE quest_progress(player_id INTEGER,episode_id INTEGER,status INTEGER,PRIMARY KEY(player_id,episode_id));
        INSERT INTO players VALUES (1);").unwrap();
    let episodes = master(vec![
        vec![
            Value::from("mainQuestEpisodeId"),
            Value::from("mainQuestPartKind"),
        ],
        vec![Value::from("101"), Value::from("2")],
        vec![Value::from("102"), Value::from("1")],
    ]);
    db.execute("INSERT INTO master_cache VALUES('maqem',?1)", [episodes])
        .unwrap();
    assert!(read_adventure(&mut db, 1, 102).is_err());
    read_adventure(&mut db, 1, 101).unwrap();
    read_adventure(&mut db, 1, 101).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT status FROM quest_progress WHERE episode_id=101",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        63
    );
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
            Value::from("obtainedUserExperience"),
            Value::from("obtainedUnitExperience"),
        ],
        vec![
            Value::from("201"),
            Value::from("301"),
            Value::from("4"),
            Value::from("0"),
            Value::from("0"),
        ],
        vec![
            Value::from("202"),
            Value::from("302"),
            Value::from("4"),
            Value::from("0"),
            Value::from("0"),
        ],
    ]);
    db.execute("INSERT INTO master_cache VALUES ('maqem',?1)", [episodes])
        .unwrap();
    db.execute("INSERT INTO master_cache VALUES ('maqm',?1)", [quests])
        .unwrap();
    let wave_enemies = master(vec![vec![
        Value::from("waveEnemyId"),
        Value::from("waveId"),
        Value::from("enemyId"),
    ]]);
    db.execute(
        "INSERT INTO master_cache VALUES ('waem',?1)",
        [wave_enemies],
    )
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

#[test]
fn main_start_rejects_active_event_or_raid_before_spending_ap() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE players(id INTEGER PRIMARY KEY,ap INTEGER,max_ap INTEGER,ap_updated_at INTEGER);
       CREATE TABLE parties(id INTEGER PRIMARY KEY,player_id INTEGER);
       CREATE TABLE battle_sessions(id INTEGER PRIMARY KEY,player_id INTEGER,status TEXT);
       CREATE TABLE event_quest_battle_sessions(id INTEGER PRIMARY KEY,owner_unique_id INTEGER,status TEXT);
       CREATE TABLE raid_extra_sessions(id INTEGER PRIMARY KEY,owner_id INTEGER,status TEXT);
       INSERT INTO players VALUES(1,10,20,0);
       INSERT INTO parties VALUES(1,1);
       INSERT INTO event_quest_battle_sessions VALUES(1,1,'active');").unwrap();
    assert!(start(&mut db, 1, 101, 1, 1, 1000).is_err());
    db.execute_batch("UPDATE event_quest_battle_sessions SET status='finished'; INSERT INTO raid_extra_sessions VALUES(2,1,'active');").unwrap();
    assert!(start(&mut db, 1, 101, 1, 1, 1000).is_err());
    assert_eq!(
        db.query_row("SELECT ap FROM players WHERE id=1", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        10
    );
}

#[test]
fn reward_preview_uses_quest_wave_enemy_and_drop_masters_without_awarding() {
    use ayakashi_re::battle::preview_rewards;
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB);")
        .unwrap();
    let store = |name: &str, rows: Vec<Vec<Value>>| {
        db.execute(
            "INSERT INTO master_cache VALUES(?1,?2)",
            rusqlite::params![name, master(rows)],
        )
        .unwrap();
    };
    let row = |values: &[&str]| values.iter().map(|v| Value::from(*v)).collect::<Vec<_>>();
    store(
        "maqem",
        vec![
            row(&["mainQuestEpisodeId", "beginnerMainQuestId"]),
            row(&["102", "1021"]),
        ],
    );
    store(
        "maqm",
        vec![
            row(&[
                "mainQuestId",
                "waveId",
                "obtainedUserExperience",
                "obtainedUnitExperience",
            ]),
            row(&["1021", "1101", "12", "34"]),
        ],
    );
    store(
        "waem",
        vec![
            row(&["waveEnemyId", "waveId", "enemyId"]),
            row(&["7", "1101", "10"]),
            row(&["9", "1101", "0"]),
            row(&["8", "9999", "11"]),
        ],
    );
    store(
        "enm",
        vec![row(&["enemyId", "dropGroupId"]), row(&["10", "77"])],
    );
    let mut header = row(&["dropId", "dropGroupId", "dropRate"]);
    let mut data = row(&["9", "77", "50"]);
    for i in 1..=5 {
        for prefix in [
            "dropWeight",
            "rewardKind",
            "rewardId",
            "rewardAmount",
            "treasureBoxId",
        ] {
            header.push(Value::from(format!("{prefix}{i}")));
        }
        data.extend(if i == 1 {
            row(&["10", "3", "0", "42", "2"])
        } else {
            row(&["0", "0", "0", "0", "0"])
        });
    }
    store("drm", vec![header, data]);
    let result = preview_rewards(&db, 102, 1).unwrap();
    assert_eq!(
        (
            result.wave_id,
            result.user_experience,
            result.unit_experience
        ),
        (1101, 12, 34)
    );
    assert_eq!(result.drop_candidates.len(), 1);
    let drop = &result.drop_candidates[0];
    assert_eq!(
        (drop.wave_enemy_id, drop.drop_id, drop.drop_rate),
        (7, 9, 50)
    );
    assert_eq!(
        (
            drop.slots[0].weight,
            drop.slots[0].kind,
            drop.slots[0].amount
        ),
        (10, 3, 42)
    );
    assert_eq!(drop.slots.len(), 5);
    assert!(preview_rewards(&db, 102, 4).is_err());
    db.execute("DELETE FROM master_cache WHERE name='drm'", [])
        .unwrap();
    assert!(preview_rewards(&db, 102, 1).is_err());
}

#[test]
fn successful_finish_rolls_back_when_progress_missing_and_grants_master_rewards_once() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY, ap INTEGER, max_ap INTEGER, ap_updated_at INTEGER, free_stones INTEGER, game_money INTEGER, signature_id TEXT NOT NULL, cipher_token BLOB NOT NULL, login_session TEXT NOT NULL);
         CREATE TABLE parties(id INTEGER PRIMARY KEY,player_id INTEGER);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB);
         CREATE TABLE quest_progress(player_id INTEGER,episode_id INTEGER,status INTEGER,PRIMARY KEY(player_id,episode_id));
         CREATE TABLE battle_sessions(id INTEGER PRIMARY KEY,player_id INTEGER,token TEXT UNIQUE,episode_id INTEGER,difficulty INTEGER,party_id INTEGER,wave_id INTEGER,ap_cost INTEGER,status TEXT,started_at INTEGER);
         CREATE TABLE player_battle_rewards(id INTEGER PRIMARY KEY,battle_session_id INTEGER,player_id INTEGER,reward_type TEXT,reward_kind INTEGER,reward_id INTEGER,amount INTEGER,treasure_box_id INTEGER);
         CREATE TABLE units(id INTEGER PRIMARY KEY,player_id INTEGER,unit_id INTEGER,level INTEGER);
         CREATE TABLE player_features(player_id INTEGER,feature TEXT,value BLOB,PRIMARY KEY(player_id,feature));
         ALTER TABLE parties ADD COLUMN unit_id INTEGER;
         INSERT INTO players VALUES(1,10,20,1000,5,10,'sig1',zeroblob(48),'session1'),(2,10,20,1000,5,10,'sig2',zeroblob(48),'session2');
         INSERT INTO parties VALUES(1,1,100);
         INSERT INTO units VALUES(100,1,501,2);",
    )
    .unwrap();
    equipment::initialize_schema(&db).unwrap();
    let row = |values: &[&str]| {
        values
            .iter()
            .map(|value| Value::from(*value))
            .collect::<Vec<_>>()
    };
    let store = |name: &str, rows: Vec<Vec<Value>>| {
        db.execute(
            "INSERT INTO master_cache VALUES(?1,?2)",
            rusqlite::params![name, master(rows)],
        )
        .unwrap();
    };
    store(
        "eqm",
        vec![
            row(&["equipmentKind", "equipmentId"]),
            row(&["1", "1110001"]),
        ],
    );
    store(
        "maqem",
        vec![
            row(&["mainQuestEpisodeId", "beginnerMainQuestId"]),
            row(&["101", "201"]),
        ],
    );
    store(
        "maqm",
        vec![
            row(&[
                "mainQuestId",
                "waveId",
                "consumedAp",
                "obtainedUserExperience",
                "obtainedUnitExperience",
            ]),
            row(&["201", "301", "4", "12", "34"]),
        ],
    );
    store(
        "waem",
        vec![
            row(&["waveEnemyId", "waveId", "enemyId"]),
            row(&["7", "301", "10"]),
        ],
    );
    store(
        "enm",
        vec![row(&["enemyId", "dropGroupId"]), row(&["10", "77"])],
    );
    store(
        "unm",
        vec![row(&["unitId", "unitRarityId"]), row(&["501", "1"])],
    );
    store(
        "unrm",
        vec![row(&["unitRarityId", "maxUnitLevelId"]), row(&["1", "3"])],
    );
    store(
        "unlm",
        vec![
            row(&["unitLevelId", "needTotalExperience"]),
            row(&["1", "0"]),
            row(&["2", "4"]),
            row(&["3", "12"]),
        ],
    );
    let unit = Value::Array(vec![Value::Array(vec![
        Value::from("100"),
        Value::from("1"),
        Value::from("501"),
        Value::from("2"),
        Value::from("4"),
        Value::from("0"),
        Value::from("0"),
        Value::from("1"),
        Value::from("0"),
        Value::from("1"),
        Value::from("0"),
        Value::from("0"),
        Value::from("0"),
        Value::from("0"),
    ])]);
    let mut unit_bytes = Vec::new();
    rmpv::encode::write_value(&mut unit_bytes, &unit).unwrap();
    db.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(1,'max_roster_units',?1)",
        [unit_bytes],
    )
    .unwrap();

    let mut drop_header = row(&["dropId", "dropGroupId", "dropRate"]);
    let mut drop = row(&["9", "77", "10000"]);
    for i in 1..=5 {
        for prefix in [
            "dropWeight",
            "rewardKind",
            "rewardId",
            "rewardAmount",
            "treasureBoxId",
        ] {
            drop_header.push(Value::from(format!("{prefix}{i}")));
        }
        drop.extend(if i == 1 {
            row(&["10000", "7", "2", "1", "2"])
        } else {
            row(&["0", "0", "0", "0", "0"])
        });
    }
    store("drm", vec![drop_header, drop]);
    store(
        "itpm",
        vec![
            row(&["itemPackId", "itemPackContentsGroupId"]),
            row(&["2", "77"]),
        ],
    );
    store(
        "itpcm",
        vec![
            row(&[
                "itemPackContentsId",
                "itemPackContentsGroupId",
                "rewardKind",
                "rewardId",
                "rewardAmount",
                "isBonusItem",
            ]),
            row(&["2001", "77", "3", "0", "42", "0"]),
            row(&["2002", "77", "13", "0", "7", "1"]),
            row(&["2003", "77", "5", "111", "2", "0"]),
            row(&["2004", "77", "2", "1110001", "2", "0"]),
            row(&["2005", "77", "99", "1", "1", "0"]),
        ],
    );

    let started = start(&mut db, 1, 101, 1, 1, 1000).unwrap();
    assert!(finish(&mut db, 1, &started.token, Outcome::Success).is_err());
    assert_eq!(
        db.query_row("SELECT status FROM battle_sessions", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "active"
    );
    assert_eq!(
        db.query_row("SELECT status FROM quest_progress", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        db.query_row("SELECT free_stones,game_money FROM players", [], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
        })
        .unwrap(),
        (5, 10)
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM player_runes", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM player_equipments", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(roster_unit_level_experience(&db), ("2".into(), "4".into()));
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM player_features WHERE player_id=1 AND feature='user_experience'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        0
    );

    let unit_experience_only = master(vec![
        row(&[
            "mainQuestId",
            "waveId",
            "consumedAp",
            "obtainedUserExperience",
            "obtainedUnitExperience",
        ]),
        row(&["201", "301", "4", "0", "16"]),
    ]);
    db.execute(
        "UPDATE master_cache SET records_messagepack=?1 WHERE name='maqm'",
        [unit_experience_only],
    )
    .unwrap();
    assert!(finish(&mut db, 1, &started.token, Outcome::Success).is_err());
    assert_eq!(
        db.query_row("SELECT status FROM battle_sessions", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "active"
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM player_battle_rewards", [], |row| row
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        0
    );
    assert_eq!(
        db.query_row("SELECT free_stones,game_money FROM players", [], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
        })
        .unwrap(),
        (5, 10)
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM player_runes", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM player_equipments", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(roster_unit_level_experience(&db), ("2".into(), "4".into()));
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM player_features WHERE player_id=1 AND feature='user_experience'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        0
    );

    let supported_contents = master(vec![
        row(&[
            "itemPackContentsId",
            "itemPackContentsGroupId",
            "rewardKind",
            "rewardId",
            "rewardAmount",
            "isBonusItem",
        ]),
        row(&["2001", "77", "3", "0", "42", "0"]),
        row(&["2002", "77", "13", "0", "7", "1"]),
        row(&["2003", "77", "5", "111", "2", "0"]),
        row(&["2004", "77", "2", "1110001", "2", "0"]),
    ]);
    db.execute(
        "UPDATE master_cache SET records_messagepack=?1 WHERE name='itpcm'",
        [supported_contents],
    )
    .unwrap();
    let battle_rewards = master(vec![
        row(&[
            "mainQuestId",
            "waveId",
            "consumedAp",
            "obtainedUserExperience",
            "obtainedUnitExperience",
        ]),
        row(&["201", "301", "4", "12", "16"]),
    ]);
    db.execute(
        "UPDATE master_cache SET records_messagepack=?1 WHERE name='maqm'",
        [battle_rewards],
    )
    .unwrap();
    db.execute(
        "DELETE FROM quest_progress WHERE player_id=1 AND episode_id=101",
        [],
    )
    .unwrap();
    assert_eq!(
        finish(&mut db, 1, &started.token, Outcome::Success).unwrap_err(),
        "quest progress missing"
    );
    assert_eq!(
        db.query_row("SELECT status FROM battle_sessions", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "active"
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM player_battle_rewards", [], |row| row
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        0
    );
    assert_eq!(
        db.query_row(
            "SELECT free_stones,game_money FROM players WHERE id=1",
            [],
            |row| { Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)) }
        )
        .unwrap(),
        (5, 10)
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM player_runes WHERE player_id=1",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM player_equipments WHERE player_id=1",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    assert_eq!(roster_unit_level_experience(&db), ("2".into(), "4".into()));
    assert_eq!(
        db.query_row("SELECT level FROM units WHERE id=100", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM player_features WHERE player_id=1 AND feature='user_experience'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        0
    );
    db.execute(
        "INSERT INTO quest_progress(player_id,episode_id,status) VALUES(1,101,1)",
        [],
    )
    .unwrap();

    finish(&mut db, 1, &started.token, Outcome::Success).unwrap();
    let rewards = {
        let mut statement = db
            .prepare("SELECT reward_type,reward_kind,reward_id,amount,treasure_box_id FROM player_battle_rewards ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    assert_eq!(
        rewards,
        vec![
            ("user_experience".into(), 0, 0, 12, 0),
            ("unit_experience".into(), 0, 0, 8, 0),
            ("drop".into(), 3, 0, 42, 2),
            ("drop".into(), 13, 0, 7, 2),
            ("drop".into(), 5, 111, 2, 2),
            ("drop".into(), 2, 1110001, 2, 2),
        ]
    );

    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM player_equipments WHERE player_id=1 AND equipment_id='1110001'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        2
    );
    assert_eq!(
        db.query_row(
            "SELECT having_count FROM player_runes WHERE player_id=1 AND rune_id=111",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        2
    );
    let tx = db.transaction().unwrap();
    equipment::grant_rune(&tx, 2, 222, 9).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        db.query_row("SELECT status FROM quest_progress", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        9
    );
    assert_eq!(
        db.query_row("SELECT free_stones,game_money FROM players", [], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
        })
        .unwrap(),
        (12, 52)
    );
    assert_eq!(roster_unit_level_experience(&db), ("3".into(), "12".into()));
    assert_eq!(
        db.query_row("SELECT level FROM units WHERE id=100", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        3
    );
    assert!(finish(&mut db, 1, &started.token, Outcome::Success).is_err());
    assert_eq!(
        db.query_row("SELECT count(*) FROM player_battle_rewards", [], |row| row
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        6
    );

    let second = start(&mut db, 1, 101, 1, 1, 1000).unwrap();
    finish(&mut db, 1, &second.token, Outcome::Success).unwrap();
    assert_eq!(roster_unit_level_experience(&db), ("3".into(), "12".into()));
    assert_eq!(
        db.query_row("SELECT level FROM units WHERE id=100", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        3
    );
    assert_eq!(
        db.query_row("SELECT free_stones,game_money FROM players", [], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
        })
        .unwrap(),
        (19, 94)
    );
    assert_eq!(
        db.query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='user_experience'",
            [],
            |row| row.get::<_, Vec<u8>>(0),
        )
        .unwrap(),
        b"24"
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM player_battle_rewards", [], |row| row
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        11
    );

    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM player_equipments WHERE player_id=1 AND equipment_id='1110001'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        4
    );
    assert_eq!(
        db.query_row(
            "SELECT having_count FROM player_runes WHERE player_id=1 AND rune_id=111",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        4
    );
    let game = Game::new(db, vec![0; 48]).unwrap();
    for (signature, session, owner_id, rune_id, count) in [
        ("sig1", "session1", "1", "111", "4"),
        ("sig2", "session2", "2", "222", "9"),
    ] {
        let (cipher_token, _) = game.credentials(signature).unwrap();
        let request = Value::Map(vec![
            (Value::from("loginSessionToken"), Value::from(session)),
            (Value::from("supportDataFormat"), Value::from(2)),
        ]);
        let mut request_bytes = Vec::new();
        write_value(&mut request_bytes, &request).unwrap();
        let response = game
            .dispatch_guest("/api/RuneListFetch", &request_bytes, signature)
            .unwrap();
        let plaintext = unpack_binary(&cipher_token, &response.body).unwrap();
        let result = rmpv::decode::read_value(&mut std::io::Cursor::new(plaintext)).unwrap();
        let datas = result["datas"].as_array().unwrap();
        assert_eq!(datas.len(), 1);
        assert_eq!(datas[0][1].as_str(), Some(owner_id));
        assert_eq!(datas[0][2].as_str(), Some(rune_id));
        assert_eq!(datas[0][3].as_str(), Some(count));
    }
}
