use ayakashi_re::{
    event_battle::{fetch_progress, finish, start},
    game::Game,
    unpack_binary,
};
use rmpv::{decode::read_value, encode::write_value, Value};
use rusqlite::{Connection, OptionalExtension};
use serde_json::json;
use std::io::Cursor;

fn master(rows: &[&[&str]]) -> Vec<u8> {
    let mut encoded = Vec::new();
    let rows = rows
        .iter()
        .map(|row| Value::Array(row.iter().map(|value| Value::from(*value)).collect()))
        .collect();
    write_value(&mut encoded, &Value::Array(rows)).unwrap();
    encoded
}

fn database(quest_limit: i64, battle_limit: i64) -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(
            id INTEGER PRIMARY KEY,ap INTEGER NOT NULL,max_ap INTEGER,ap_updated_at INTEGER,
            signature_id TEXT,cipher_token BLOB,login_session TEXT,
            game_money INTEGER NOT NULL,free_stones INTEGER NOT NULL
         );
         CREATE TABLE parties(id INTEGER PRIMARY KEY,player_id INTEGER NOT NULL,unit_id INTEGER);
         CREATE TABLE units(id INTEGER PRIMARY KEY,player_id INTEGER NOT NULL,unit_id INTEGER NOT NULL,level INTEGER NOT NULL);
         CREATE TABLE player_features(player_id INTEGER NOT NULL,feature TEXT NOT NULL,value BLOB,PRIMARY KEY(player_id,feature));
         CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB NOT NULL);
         INSERT INTO players VALUES(1,10,20,0,'sig',zeroblob(48),'session',20,10);
         INSERT INTO parties VALUES(9,1,1);
         INSERT INTO units VALUES(1,1,1001,1);",
    ).unwrap();
    let mut roster = vec![Value::from("0"); 14];
    roster[0] = Value::from("1");
    roster[1] = Value::from("1");
    roster[2] = Value::from("1001");
    roster[3] = Value::from("1");
    roster[4] = Value::from("0");
    let mut roster_bytes = Vec::new();
    write_value(&mut roster_bytes, &Value::Array(vec![Value::Array(roster)])).unwrap();
    db.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(1,'max_roster_units',?1)",
        [roster_bytes],
    )
    .unwrap();

    let quest_limit = quest_limit.to_string();
    let battle_limit = battle_limit.to_string();
    let quest = master(&[
        &[
            "eventQuestId",
            "waveId",
            "eventQuestBattleGroupId",
            "eventQuestGrowthGroupId",
            "consumedAp",
            "dailyChallengeLimitCount",
            "openStartTime",
            "openEndTime",
            "obtainedUserExperience",
            "obtainedUnitExperience",
            "firstClearRewardKind",
            "firstClearRewardId",
            "firstClearRewardAmount",
        ],
        &[
            "500",
            "0",
            "700",
            "700",
            "5",
            &quest_limit,
            "0",
            "2000000000",
            "0",
            "0",
            "0",
            "0",
            "0",
        ],
    ]);
    let battle = master(&[
        &[
            "eventQuestBattleGroupId",
            "eventQuestLevelId",
            "waveId",
            "consumedAp",
            "dailyChallengeLimitCount",
            "openStartTime",
            "openEndTime",
            "obtainedUserExperience",
            "obtainedUnitExperience",
        ],
        &[
            "700",
            "1",
            "900",
            "5",
            &battle_limit,
            "0",
            "2000000000",
            "0",
            "0",
        ],
    ]);
    let growth = master(&[
        &[
            "eventQuestGrowthGroupId",
            "eventQuestLevelId",
            "eventQuestEnemyGroupId",
        ],
        &["700", "1", "300"],
    ]);
    let wave_enemies = master(&[&["waveId", "waveEnemyId", "enemyId"]]);
    let enemies = master(&[&["enemyId", "dropGroupId"]]);
    let drops = master(&[&[
        "dropId",
        "dropGroupId",
        "dropRate",
        "dropWeight1",
        "rewardKind1",
        "rewardId1",
        "rewardAmount1",
        "treasureBoxId1",
        "dropWeight2",
        "rewardKind2",
        "rewardId2",
        "rewardAmount2",
        "treasureBoxId2",
        "dropWeight3",
        "rewardKind3",
        "rewardId3",
        "rewardAmount3",
        "treasureBoxId3",
        "dropWeight4",
        "rewardKind4",
        "rewardId4",
        "rewardAmount4",
        "treasureBoxId4",
        "dropWeight5",
        "rewardKind5",
        "rewardId5",
        "rewardAmount5",
        "treasureBoxId5",
    ]]);
    let user_levels = master(&[
        &["userLevelId", "needTotalExperience"],
        &["1", "0"],
        &["2", "100"],
    ]);
    let units = master(&[&["unitId", "unitRarityId"], &["1001", "1"]]);
    let rarities = master(&[&["unitRarityId", "maxUnitLevelId"], &["1", "2"]]);
    let unit_levels = master(&[
        &["unitLevelId", "needTotalExperience"],
        &["1", "0"],
        &["2", "100"],
    ]);
    let exchange_items = master(&[&["exchangeItemId", "havingCountLimit"], &["7", "-1"]]);
    for (name, bytes) in [
        ("evqm", quest),
        ("evqbm", battle),
        ("evqgm", growth),
        ("waem", wave_enemies),
        ("enm", enemies),
        ("drm", drops),
        ("uslm", user_levels),
        ("unm", units),
        ("unrm", rarities),
        ("exim", exchange_items),
        ("unlm", unit_levels),
    ] {
        db.execute(
            "INSERT INTO master_cache VALUES(?1,?2)",
            rusqlite::params![name, bytes],
        )
        .unwrap();
    }
    db
}

fn install_reward_masters(db: &Connection, drop_kind: i64) {
    let quest = master(&[
        &[
            "eventQuestId",
            "waveId",
            "eventQuestBattleGroupId",
            "eventQuestGrowthGroupId",
            "consumedAp",
            "dailyChallengeLimitCount",
            "openStartTime",
            "openEndTime",
            "obtainedUserExperience",
            "obtainedUnitExperience",
            "firstClearRewardKind",
            "firstClearRewardId",
            "firstClearRewardAmount",
        ],
        &[
            "500",
            "0",
            "700",
            "700",
            "5",
            "-1",
            "0",
            "2000000000",
            "0",
            "0",
            "13",
            "0",
            "7",
        ],
    ]);
    let battle = master(&[
        &[
            "eventQuestBattleGroupId",
            "eventQuestLevelId",
            "waveId",
            "consumedAp",
            "dailyChallengeLimitCount",
            "openStartTime",
            "openEndTime",
            "obtainedUserExperience",
            "obtainedUnitExperience",
        ],
        &["700", "1", "900", "5", "-1", "0", "2000000000", "40", "15"],
    ]);
    db.execute(
        "UPDATE master_cache SET records_messagepack=?1 WHERE name='evqm'",
        [quest],
    )
    .unwrap();
    db.execute(
        "UPDATE master_cache SET records_messagepack=?1 WHERE name='evqbm'",
        [battle],
    )
    .unwrap();
    db.execute(
        "UPDATE master_cache SET records_messagepack=?1 WHERE name='waem'",
        [master(&[
            &["waveId", "waveEnemyId", "enemyId"],
            &["900", "1", "100"],
            &["900", "2", "0"],
        ])],
    )
    .unwrap();
    db.execute(
        "UPDATE master_cache SET records_messagepack=?1 WHERE name='enm'",
        [master(&[&["enemyId", "dropGroupId"], &["100", "8"]])],
    )
    .unwrap();

    let mut header = vec![
        "dropId".to_owned(),
        "dropGroupId".to_owned(),
        "dropRate".to_owned(),
    ];
    let mut row = vec!["1".to_owned(), "8".to_owned(), "10000".to_owned()];
    for i in 1..=5 {
        header.push(format!("dropWeight{i}"));
        row.push(if i == 1 { "100" } else { "0" }.to_owned());
    }
    for i in 1..=5 {
        header.push(format!("rewardKind{i}"));
        row.push(if i == 1 {
            drop_kind.to_string()
        } else {
            "0".to_owned()
        });
    }
    for i in 1..=5 {
        header.push(format!("rewardId{i}"));
        row.push(if i == 1 && drop_kind == 11 { "7" } else { "0" }.to_owned());
    }
    for i in 1..=5 {
        header.push(format!("rewardAmount{i}"));
        row.push(if i == 1 { "3" } else { "0" }.to_owned());
    }
    for i in 1..=5 {
        header.push(format!("treasureBoxId{i}"));
        row.push("0".to_owned());
    }
    let header_refs: Vec<&str> = header.iter().map(String::as_str).collect();
    let row_refs: Vec<&str> = row.iter().map(String::as_str).collect();
    db.execute(
        "UPDATE master_cache SET records_messagepack=?1 WHERE name='drm'",
        [master(&[&header_refs, &row_refs])],
    )
    .unwrap();
}

fn contracts() -> serde_json::Value {
    json!({
        "/api/EventQuestProgressFetch": {
            "fields": {
                "header": { "fields": [
                    "eventQuestProgressUniqueId","ownerUniqueId","eventQuestId","clearCount",
                    "dailyChallengeCount","dailyExLevelClearCount","lastChallengedLevelId","levelClearCountCsv"
                ]}
            }
        }
    })
}

#[test]
fn event_battle_failure_refunds_and_success_records_progress_once() {
    let mut db = database(-1, -1);
    let failed = start(&mut db, 1, 500, 1, 9, 1000).unwrap();
    assert_eq!(failed.wave_id, 900);
    assert_eq!(
        db.query_row("SELECT ap FROM players WHERE id=1", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        5
    );
    finish(&mut db, 1, &failed.token, false).unwrap();
    assert_eq!(
        db.query_row("SELECT ap FROM players WHERE id=1", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        10
    );
    assert!(finish(&mut db, 1, &failed.token, false).is_err());

    let succeeded = start(&mut db, 1, 500, 1, 9, 1001).unwrap();
    finish(&mut db, 1, &succeeded.token, true).unwrap();
    assert!(finish(&mut db, 1, &succeeded.token, true).is_err());
    assert_eq!(
        db.query_row("SELECT ap FROM players WHERE id=1", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        5
    );

    let response = fetch_progress(&db, &contracts(), 1, 1001).unwrap();
    let data = response["datas"].as_array().unwrap();
    assert_eq!(data.len(), 1);
    assert_eq!(data[0][2].as_str(), Some("500"));
    assert_eq!(data[0][3].as_str(), Some("1"));
    assert_eq!(data[0][4].as_str(), Some("2"));
    assert_eq!(data[0][6].as_str(), Some("1"));
    assert_eq!(data[0][7].as_str(), Some("1"));
}

#[test]
fn event_battle_daily_limit_resets_at_utc_day_boundary() {
    let mut db = database(1, 1);
    let started = start(&mut db, 1, 500, 1, 9, 1000).unwrap();
    finish(&mut db, 1, &started.token, false).unwrap();
    assert!(start(&mut db, 1, 500, 1, 9, 1001).is_err());

    let before_reset = fetch_progress(&db, &contracts(), 1, 86_400).unwrap();
    assert_eq!(before_reset["datas"][0][4].as_str(), Some("0"));
    let next_day = start(&mut db, 1, 500, 1, 9, 86_400).unwrap();
    assert_eq!(
        db.query_row("SELECT ap FROM players WHERE id=1", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        5
    );
    finish(&mut db, 1, &next_day.token, false).unwrap();
}

#[test]
fn invalid_or_foreign_finish_does_not_change_player_state() {
    let mut db = database(-1, -1);
    let started = start(&mut db, 1, 500, 1, 9, 1000).unwrap();
    assert!(finish(&mut db, 2, &started.token, false).is_err());
    assert_eq!(
        db.query_row("SELECT ap FROM players WHERE id=1", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        5
    );
    let count: i64 = db
        .query_row(
            "SELECT count(*) FROM event_quest_battle_sessions WHERE status='active'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn event_quest_start_rejects_an_active_main_quest_battle() {
    let mut db = database(-1, -1);
    db.execute_batch(
        "CREATE TABLE battle_sessions(player_id INTEGER, status TEXT);
         INSERT INTO battle_sessions VALUES(1,'active');",
    )
    .unwrap();
    assert!(start(&mut db, 1, 500, 1, 9, 1000).is_err());
    assert_eq!(
        db.query_row("SELECT ap FROM players WHERE id=1", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        10
    );
}

#[test]
fn event_start_rejects_active_raid_without_spending_ap() {
    let mut db = database(0, 0);
    db.execute_batch(
        "CREATE TABLE raid_extra_sessions(id INTEGER PRIMARY KEY, owner_id INTEGER, status TEXT);
                      INSERT INTO raid_extra_sessions VALUES(1,1,'active');",
    )
    .unwrap();
    assert!(ayakashi_re::event_battle::start(&mut db, 1, 500, 1, 9, 100).is_err());
    let ap: i64 = db
        .query_row("SELECT ap FROM players WHERE id=1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ap, 10);
}

#[test]
fn event_quest_without_battle_group_uses_growth_and_quest_wave() {
    let mut db = database(-1, -1);
    let quest = master(&[
        &[
            "eventQuestId",
            "waveId",
            "eventQuestBattleGroupId",
            "eventQuestGrowthGroupId",
            "consumedAp",
            "dailyChallengeLimitCount",
            "openStartTime",
            "openEndTime",
        ],
        &["500", "901", "0", "700", "5", "-1", "0", "2000000000"],
    ]);
    db.execute(
        "UPDATE master_cache SET records_messagepack=?1 WHERE name='evqm'",
        [quest],
    )
    .unwrap();
    let started = start(&mut db, 1, 500, 1, 9, 1000).unwrap();
    assert_eq!(started.wave_id, 901);
    finish(&mut db, 1, &started.token, false).unwrap();
}

fn stored_unit_experience(db: &Connection) -> String {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='max_roster_units'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let roster = read_value(&mut Cursor::new(bytes)).unwrap();
    roster[0][4].as_str().unwrap().to_owned()
}

#[test]
fn event_success_grants_master_xp_first_clear_and_wave_drops_atomically_once() {
    let mut db = database(-1, -1);
    install_reward_masters(&db, 13);

    let first = start(&mut db, 1, 500, 1, 9, 1000).unwrap();
    finish(&mut db, 1, &first.token, true).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='user_experience'",
            [],
            |row| row.get::<_, Vec<u8>>(0),
        )
        .unwrap(),
        b"40".to_vec(),
    );
    assert_eq!(stored_unit_experience(&db), "15");
    assert_eq!(
        db.query_row("SELECT free_stones FROM players WHERE id=1", [], |row| row
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        20,
    );

    let second = start(&mut db, 1, 500, 1, 9, 1001).unwrap();
    finish(&mut db, 1, &second.token, true).unwrap();
    assert!(finish(&mut db, 1, &second.token, true).is_err());
    assert_eq!(
        db.query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='user_experience'",
            [],
            |row| row.get::<_, Vec<u8>>(0),
        )
        .unwrap(),
        b"80".to_vec(),
    );
    assert_eq!(stored_unit_experience(&db), "30");
    assert_eq!(
        db.query_row("SELECT free_stones FROM players WHERE id=1", [], |row| row
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        23,
    );
    assert_eq!(
        db.query_row(
            "SELECT clear_count FROM event_quest_progress_records WHERE owner_unique_id=1 AND event_quest_id=500",
            [],
            |row| row.get::<_, i64>(0),
        ).unwrap(),
        2,
    );
}

#[test]
fn event_wave_exchange_drop_uses_shared_transactional_reward_grant() {
    let mut db = database(-1, -1);
    install_reward_masters(&db, 11);
    let started = start(&mut db, 1, 500, 1, 9, 1000).unwrap();

    finish(&mut db, 1, &started.token, true).unwrap();
    let counts: (i64, i64) = db
        .query_row(
            "SELECT having_count,obtained_count FROM player_exchange_items
         WHERE player_id=1 AND exchange_item_id=7",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(counts, (3, 3));
}

#[test]
fn unsupported_wave_reward_rolls_back_all_success_state() {
    let mut db = database(-1, -1);
    install_reward_masters(&db, 15);
    let started = start(&mut db, 1, 500, 1, 9, 1000).unwrap();

    assert!(finish(&mut db, 1, &started.token, true).is_err());
    let experience: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='user_experience'",
            [],
            |row| row.get(0),
        )
        .optional()
        .unwrap();
    assert_eq!(experience, None);
    assert_eq!(stored_unit_experience(&db), "0");
    assert_eq!(
        db.query_row("SELECT free_stones FROM players WHERE id=1", [], |row| row
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        10,
    );
    assert_eq!(
        db.query_row(
            "SELECT clear_count FROM event_quest_progress_records WHERE owner_unique_id=1 AND event_quest_id=500",
            [],
            |row| row.get::<_, i64>(0),
        ).unwrap(),
        0,
    );
    assert_eq!(
        db.query_row(
            "SELECT status FROM event_quest_battle_sessions WHERE token=?1",
            [&started.token],
            |row| row.get::<_, String>(0),
        )
        .unwrap(),
        "active",
    );
}

#[test]
fn event_quest_routes_start_succeed_fail_and_progress_fetch() {
    let game = Game::new(database(-1, -1), vec![0; 48]).unwrap();
    let call = |path: &str, fields: Vec<(&str, Value)>| -> Result<Value, String> {
        let mut map = vec![(Value::from("loginSessionToken"), Value::from("session"))];
        map.extend(
            fields
                .into_iter()
                .map(|(key, value)| (Value::from(key), value)),
        );
        let mut input = Vec::new();
        write_value(&mut input, &Value::Map(map)).map_err(|e| e.to_string())?;
        let response = game.dispatch_guest(path, &input, "sig")?;
        let plaintext = unpack_binary(&[0; 48], &response.body).map_err(|e| e.to_string())?;
        read_value(&mut Cursor::new(plaintext)).map_err(|e| e.to_string())
    };

    let response = call(
        "/api/EventQuestStart",
        vec![
            ("eventQuestId", 500.into()),
            ("eventQuestLevelId", 1.into()),
            ("partyUniqueId", 9.into()),
        ],
    )
    .unwrap();
    let token = response["battleSessionToken"].as_str().unwrap().to_owned();
    assert_eq!(response["waveId"].as_i64(), Some(900));
    assert_eq!(
        call(
            "/api/MainQuestStart",
            vec![
                ("mainQuestEpisodeId", 101.into()),
                ("mainQuestDifficulty", 1.into()),
                ("partyUniqueId", 9.into()),
            ],
        )
        .unwrap_err(),
        "battle already active"
    );
    call(
        "/api/EventQuestSucceed",
        vec![("battleSessionToken", token.into())],
    )
    .unwrap();

    let progress = call("/api/EventQuestProgressFetch", vec![]).unwrap();
    assert_eq!(progress["datas"][0][2].as_str(), Some("500"));
    assert_eq!(progress["datas"][0][3].as_str(), Some("1"));

    let response = call(
        "/api/EventQuestStart",
        vec![
            ("eventQuestId", 500.into()),
            ("eventQuestLevelId", 1.into()),
            ("partyUniqueId", 9.into()),
        ],
    )
    .unwrap();
    let token = response["battleSessionToken"].as_str().unwrap().to_owned();
    call(
        "/api/EventQuestFail",
        vec![("battleSessionToken", token.into())],
    )
    .unwrap();
}
