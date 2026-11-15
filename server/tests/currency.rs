use ayakashi_re::currency;

use rmpv::Value;
use rusqlite::Connection;
use serde_json::Value as Schema;
use std::io::Cursor;

fn setup() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(
            id INTEGER PRIMARY KEY,
            free_stones INTEGER NOT NULL DEFAULT 10,
            game_money INTEGER NOT NULL DEFAULT 20
         );
         CREATE TABLE master_cache(
            name TEXT PRIMARY KEY,
            records_messagepack BLOB NOT NULL
         );
         INSERT INTO players(id) VALUES(1);",
    )
    .unwrap();
    currency::initialize_schema(&db).unwrap();
    db
}

fn row(values: &[&str]) -> Value {
    Value::Array(values.iter().map(|v| Value::from(*v)).collect())
}

fn store_payment_master(db: &Connection, id: &str, grant: &str, cycle: &str) {
    let rows = vec![
        row(&[
            "paymentItemId",
            "grantChargedPaymentStoneCount",
            "money",
            "grantPassportId",
            "bonusRewardKind",
            "bonusRewardId",
            "bonusRewardAmount",
            "buyableCondition",
            "buyableCycleKind",
            "buyableLimitCount",
            "buyableTermKind",
            "buyableTermValue1",
            "buyableTermValue2",
            "limitedTimeShopConditionId",
            "googlePlayReleaseProductId",
            "expirationShow",
        ]),
        row(&[
            id,
            grant,
            "120",
            "0",
            "0",
            "0",
            "0",
            "0",
            cycle,
            "2",
            "1",
            "100",
            "1000",
            "0",
            "com.example.real.product",
            "1",
        ]),
    ];
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &Value::Array(rows)).unwrap();
    db.execute(
        "INSERT OR REPLACE INTO master_cache(name,records_messagepack) VALUES('paim',?1)",
        [bytes],
    )
    .unwrap();
}

fn put_master(db: &Connection, name: &str, records: &[&[&str]]) {
    let value = Value::Array(records.iter().map(|v| row(v)).collect());
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &value).unwrap();
    db.execute(
        "INSERT OR REPLACE INTO master_cache(name,records_messagepack) VALUES(?1,?2)",
        rusqlite::params![name, bytes],
    )
    .unwrap();
}

fn passport_fixture(db: &Connection) {
    db.execute_batch("CREATE TABLE units(id INTEGER PRIMARY KEY,player_id INTEGER,unit_id INTEGER,level INTEGER);
        CREATE TABLE player_features(player_id INTEGER,feature TEXT,value BLOB,PRIMARY KEY(player_id,feature));").unwrap();
    put_master(
        db,
        "paim",
        &[
            &[
                "paymentItemId",
                "grantChargedPaymentStoneCount",
                "grantPassportId",
                "bonusRewardKind",
                "bonusRewardId",
                "bonusRewardAmount",
                "buyableCondition",
                "buyableCycleKind",
                "buyableLimitCount",
                "buyableTermKind",
                "buyableTermValue1",
                "buyableTermValue2",
                "limitedTimeShopConditionId",
            ],
            &[
                "10002",
                "10000",
                "2",
                "0",
                "0",
                "0",
                "0",
                "0",
                "-1",
                "1",
                "0",
                "9999999999",
                "0",
            ],
        ],
    );
    put_master(
        db,
        "pam",
        &[
            &[
                "passportId",
                "durationDays",
                "spotRewardGroupId",
                "dailyRewardGroupId",
                "gameBonusGroupId",
            ],
            &["2", "30", "21", "22", "0"],
        ],
    );
    put_master(
        db,
        "parm",
        &[
            &[
                "passportRewardId",
                "passportRewardGroupId",
                "rewardKind",
                "rewardId",
                "rewardAmount",
                "limitBreakMaxItemKind",
            ],
            &["211", "21", "13", "0", "3000", "0"],
            &["212", "21", "1", "30421121", "1", "0"],
            &["221", "22", "13", "0", "200", "0"],
            &["222", "22", "8", "3", "1", "0"],
        ],
    );
    put_master(db, "unm", &[&["unitId"], &["30421121"]]);
    put_master(db, "appm", &[&["apPotionId", "recoveryAp"], &["3", "100"]]);
}

#[test]
fn passport_10002_purchase_and_daily_claim_are_atomic_and_idempotent() {
    let mut db = setup();
    passport_fixture(&db);
    let now = 1_800_000_000;
    currency::buy_at(&mut db, 1, 10002, 1, "passport", now).unwrap();
    currency::buy_at(&mut db, 1, 10002, 1, "passport", now).unwrap();
    let state: (i64,i64,i64,i64,i64) = db.query_row(
        "SELECT free_stones,(SELECT sum(issue_count) FROM charged_payment_stones),
        (SELECT count(*) FROM units),(SELECT active_end_time-active_start_time FROM passport_free_records),
        (SELECT count(*) FROM payment_item_transactions) FROM players WHERE id=1",
        [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap();
    assert_eq!(state, (3010, 10000, 1, 30 * 86400, 1));

    currency::claim_passport_daily_at(&mut db, 1, 1, now).unwrap();
    currency::claim_passport_daily_at(&mut db, 1, 1, now + 1).unwrap();
    assert!(currency::claim_passport_daily_at(&mut db, 2, 1, now + 1).is_err());
    assert!(currency::claim_passport_daily_at(&mut db, 1, 1, now + 30 * 86400).is_err());
    let state: (i64, i64, i64) = db
        .query_row(
            "SELECT free_stones,(SELECT having_count FROM player_ap_potions WHERE potion_id=3),
        (SELECT daily_reward_granted_days FROM passport_free_records WHERE id=1)
        FROM players WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(state, (3210, 1, 1));

    db.execute("DELETE FROM master_cache WHERE name='appm'", [])
        .unwrap();
    assert!(currency::claim_passport_daily_at(&mut db, 1, 1, now + 86400).is_err());
    let state: (i64, i64, i64) = db
        .query_row(
            "SELECT free_stones,(SELECT count(*) FROM passport_daily_claims),
        (SELECT daily_reward_granted_days FROM passport_free_records WHERE id=1)
        FROM players WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(state, (3210, 1, 1));
    put_master(&db, "appm", &[&["apPotionId", "recoveryAp"], &["3", "100"]]);
    currency::claim_passport_daily_at(&mut db, 1, 1, now + 86400).unwrap();
    let state: (i64, i64, i64) = db
        .query_row(
            "SELECT free_stones,(SELECT having_count FROM player_ap_potions WHERE potion_id=3),
         (SELECT daily_reward_granted_days FROM passport_free_records WHERE id=1)
         FROM players WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(state, (3410, 2, 2));
}

#[test]
fn passport_max_unit_gets_alternative_and_owner_scoped_list() {
    let mut db = setup();
    passport_fixture(&db);
    put_master(
        &db,
        "parm",
        &[
            &[
                "passportRewardId",
                "passportRewardGroupId",
                "rewardKind",
                "rewardId",
                "rewardAmount",
                "limitBreakMaxItemKind",
                "limitBreakMaxItemId",
                "limitBreakMaxItemAmount",
            ],
            &["211", "21", "13", "0", "3000", "0", "0", "0"],
            &["212", "21", "1", "30421121", "1", "16", "65", "1"],
        ],
    );
    put_master(&db, "libim", &[&["limitBreakItemId"], &["65"]]);
    let contract = contracts();
    let header = contract["/api/UnitListFetch"]["fields"]["header"]["fields"]
        .as_array()
        .unwrap();
    let fields = header
        .iter()
        .map(|v| match v.as_str().unwrap() {
            "unitId" => Value::from("30421121"),
            "limitBreakCount" => Value::from("5"),
            _ => Value::from("0"),
        })
        .collect();
    let mut encoded = Vec::new();
    rmpv::encode::write_value(&mut encoded, &Value::Array(vec![Value::Array(fields)])).unwrap();
    db.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(1,'max_roster_units',?1)",
        [encoded],
    )
    .unwrap();
    db.execute("INSERT INTO players(id) VALUES(2)", []).unwrap();
    currency::buy_at(&mut db, 1, 10002, 1, "max-passport", 1_800_000_000).unwrap();
    currency::buy_at(&mut db, 1, 10002, 1, "max-passport", 1_800_000_001).unwrap();
    let one = currency::build(&db, &contract, "/api/LimitBreakItemListFetch", 1).unwrap();
    assert_eq!(one["datas"][0][1].as_str(), Some("1"));
    assert_eq!(one["datas"][0][2].as_str(), Some("65"));
    assert_eq!(one["datas"][0][3].as_str(), Some("1"));
    let two = currency::build(&db, &contract, "/api/LimitBreakItemListFetch", 2).unwrap();
    assert!(two["datas"].as_array().unwrap().is_empty());
    let (stones, count): (i64,i64) = db.query_row(
        "SELECT free_stones,(SELECT count(*) FROM payment_item_transactions) FROM players WHERE id=1",
        [], |r| Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!((stones, count), (3010, 1));
}

#[test]
fn passport_purchase_rolls_back_if_spot_reward_cannot_be_granted() {
    let mut db = setup();
    passport_fixture(&db);
    db.execute("DELETE FROM master_cache WHERE name='unm'", [])
        .unwrap();
    assert!(currency::buy_at(&mut db, 1, 10002, 1, "bad-passport", 1_800_000_000).is_err());
    let state: (i64, i64, i64) = db
        .query_row(
            "SELECT free_stones,(SELECT count(*) FROM charged_payment_stones),
        (SELECT count(*) FROM payment_item_transactions) FROM players WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(state, (10, 0, 0));
}

fn contracts() -> Schema {
    serde_json::from_str(include_str!("../contracts/home.json")).unwrap()
}

#[test]
fn free_currency_display_is_separate_from_paid_stone_lots() {
    let db = setup();
    db.execute("UPDATE players SET free_stones=37 WHERE id=1", [])
        .unwrap();

    assert_eq!(currency::free_payment_stone_count(&db, 1).unwrap(), "37");
    let response =
        currency::build(&db, &contracts(), "/api/ChargedPaymentStoneListFetch", 1).unwrap();
    assert!(response["datas"].as_array().unwrap().is_empty());
}

#[test]
fn real_product_id_is_granted_locally_and_transaction_state_is_persisted() {
    let mut db = setup();
    store_payment_master(&db, "7", "120", "0");

    currency::buy_at(&mut db, 1, 7, 2, "request-7", 500).unwrap();

    let (free, money, paid, charged_money, owner, state, expires_at, expiry_state): (
        i64,
        i64,
        i64,
        i64,
        i64,
        String,
        Option<i64>,
        String,
    ) = db
        .query_row(
            "SELECT p.free_stones,p.game_money,
                    (SELECT sum(remaining_count) FROM charged_payment_stones WHERE player_id=1),
                    (SELECT sum(paid_money) FROM charged_payment_stones WHERE player_id=1),
                    (SELECT player_id FROM payment_item_transactions WHERE request_key='request-7'),
                    (SELECT state FROM payment_item_transactions WHERE request_key='request-7'),
                    (SELECT expires_at FROM payment_item_transactions WHERE request_key='request-7'),
                    (SELECT expiry_state FROM payment_item_transactions WHERE request_key='request-7')
             FROM players p WHERE p.id=1",
            [],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            },
        )
        .unwrap();
    assert_eq!((free, money, paid, charged_money), (10, 20, 240, 0));
    assert_eq!(
        (owner, state.as_str(), expires_at, expiry_state.as_str()),
        (1, "granted", None, "unknown")
    );

    let charged =
        currency::build(&db, &contracts(), "/api/ChargedPaymentStoneListFetch", 1).unwrap();
    let lot = charged["datas"].as_array().unwrap().first().unwrap();
    assert_eq!(lot[1].as_str(), Some("1"));
    assert_eq!(lot[2].as_str(), Some("7"));
    assert_eq!(lot[3].as_str(), Some("240"));
    assert_eq!(lot[4].as_str(), Some("240"));
    assert_eq!(lot[7].as_str(), Some("0"));
}

#[test]
fn duplicate_request_key_is_idempotent_and_cannot_change_purchase() {
    let mut db = setup();
    store_payment_master(&db, "7", "120", "0");

    currency::buy_at(&mut db, 1, 7, 1, "retry-key", 500).unwrap();
    currency::buy_at(&mut db, 1, 7, 1, "retry-key", 500).unwrap();
    assert!(currency::buy_at(&mut db, 1, 7, 2, "retry-key", 500).is_err());

    let (lots, transactions, amount): (i64, i64, i64) = db
        .query_row(
            "SELECT (SELECT count(*) FROM charged_payment_stones),
                    (SELECT count(*) FROM payment_item_transactions),
                    (SELECT sum(remaining_count) FROM charged_payment_stones)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((lots, transactions, amount), (1, 1, 120));
}

#[test]
fn unavailable_master_term_is_rejected_without_partial_grants() {
    let mut db = setup();
    store_payment_master(&db, "9", "500", "0");

    assert!(currency::buy_at(&mut db, 1, 9, 1, "expired-key", 1_001).is_err());
    let (lots, transactions): (i64, i64) = db
        .query_row(
            "SELECT (SELECT count(*) FROM charged_payment_stones),
                    (SELECT count(*) FROM payment_item_transactions)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((lots, transactions), (0, 0));
}

#[test]
fn master_purchase_limit_rejects_without_a_second_grant() {
    let mut db = setup();
    store_payment_master(&db, "10", "500", "0");

    currency::buy_at(&mut db, 1, 10, 2, "first-order", 500).unwrap();
    assert!(currency::buy_at(&mut db, 1, 10, 1, "second-order", 501).is_err());

    let (lots, records, count): (i64, i64, i64) = db
        .query_row(
            "SELECT (SELECT count(*) FROM charged_payment_stones),
                    (SELECT count(*) FROM payment_item_buy_records),
                    (SELECT bought_count FROM payment_item_buy_records WHERE player_id=1 AND payment_item_id=10)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((lots, records, count), (1, 1, 2));
}

#[test]
fn monthly_master_cycle_counts_within_the_same_month() {
    let mut db = setup();
    store_payment_master(&db, "11", "50", "3");

    currency::buy_at(&mut db, 1, 11, 1, "month-order-1", 500).unwrap();
    currency::buy_at(&mut db, 1, 11, 1, "month-order-2", 501).unwrap();
    assert!(currency::buy_at(&mut db, 1, 11, 1, "month-order-3", 502).is_err());

    let (lots, amount, monthly): (i64, i64, i64) = db
        .query_row(
            "SELECT (SELECT count(*) FROM charged_payment_stones),
                    (SELECT sum(remaining_count) FROM charged_payment_stones),
                    (SELECT monthly_bought_count FROM payment_item_buy_records
                     WHERE player_id=1 AND payment_item_id=11)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((lots, amount, monthly), (2, 100, 2));
}

fn readonly_master_db() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    let master_path = std::fs::canonicalize(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("data/ayakashi-private.sqlite"),
    )
    .unwrap();
    let master_path = master_path.to_string_lossy();
    let master_path = master_path
        .strip_prefix(r"\\?\")
        .unwrap_or(&master_path)
        .replace('\\', "/");
    let master_uri = format!("file:{master_path}?mode=ro");
    db.execute("ATTACH DATABASE ?1 AS real_master", [master_uri])
        .unwrap();
    db.execute_batch(
        "CREATE TEMP VIEW master_cache AS SELECT * FROM real_master.master_cache;
         CREATE TABLE players(
            id INTEGER PRIMARY KEY,
            free_stones INTEGER NOT NULL DEFAULT 10,
            game_money INTEGER NOT NULL DEFAULT 20
         );
         INSERT INTO players(id) VALUES(1);
         PRAGMA foreign_keys=ON;",
    )
    .unwrap();
    currency::initialize_schema(&db).unwrap();
    db
}

fn master_number(row: &[Value], header: &[String], field: &str) -> i64 {
    let value = &row[header.iter().position(|name| name == field).unwrap()];
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|v| v.parse().ok()))
        .unwrap()
}

fn master_text<'a>(row: &'a [Value], header: &[String], field: &str) -> &'a str {
    row[header.iter().position(|name| name == field).unwrap()]
        .as_str()
        .unwrap()
}

#[test]
fn readonly_real_passport_master_grants_max_unit_alternative_once() {
    let mut db = readonly_master_db();
    db.execute_batch(
        "CREATE TABLE units(id INTEGER PRIMARY KEY,player_id INTEGER,unit_id INTEGER,level INTEGER);
         CREATE TABLE player_features(player_id INTEGER,feature TEXT,value BLOB,PRIMARY KEY(player_id,feature));
         INSERT INTO players(id) VALUES(2);",
    ).unwrap();
    let contract = contracts();
    let header = contract["/api/UnitListFetch"]["fields"]["header"]["fields"]
        .as_array()
        .unwrap();
    let fields = header
        .iter()
        .map(|v| match v.as_str().unwrap() {
            "unitId" => Value::from("30421121"),
            "limitBreakCount" => Value::from("5"),
            _ => Value::from("0"),
        })
        .collect();
    let mut encoded = Vec::new();
    rmpv::encode::write_value(&mut encoded, &Value::Array(vec![Value::Array(fields)])).unwrap();
    db.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(1,'max_roster_units',?1)",
        [encoded],
    )
    .unwrap();

    currency::buy_at(&mut db, 1, 10002, 1, "readonly-passport", 1_800_000_000).unwrap();
    currency::buy_at(&mut db, 1, 10002, 1, "readonly-passport", 1_800_000_001).unwrap();
    let values: (i64,i64,i64,i64,i64,i64,i64) = db.query_row(
        "SELECT free_stones,
         (SELECT sum(issue_count) FROM charged_payment_stones),
         (SELECT having_count FROM player_limit_break_items WHERE player_id=1 AND limit_break_item_id=65),
         (SELECT active_end_time-active_start_time FROM passport_free_records WHERE player_id=1),
         (SELECT game_bonus_group_id FROM passport_game_bonus_groups),
         (SELECT count(*) FROM payment_item_transactions),
         (SELECT count(*) FROM payment_item_buy_records) FROM players WHERE id=1",
        [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?)),
    ).unwrap();
    assert_eq!(values, (3010, 10000, 1, 30 * 86400, 2, 1, 1));
    let passports = ayakashi_re::purchase::passport_records(&db, &contract, 1).unwrap();
    assert_eq!(passports["datas"][0][2].as_str(), Some("2"));
    assert_eq!(passports["datas"][0][6].as_str(), Some("1802592000"));
    let other = ayakashi_re::purchase::passport_records(&db, &contract, 2).unwrap();
    assert!(other["datas"].as_array().unwrap().is_empty());
    let items = currency::build(&db, &contract, "/api/LimitBreakItemListFetch", 2).unwrap();
    assert!(items["datas"].as_array().unwrap().is_empty());
}

#[test]
fn readonly_real_passport_reward_failure_rolls_back_everything() {
    let mut db = readonly_master_db();
    db.execute_batch(
        "CREATE TABLE units(id INTEGER PRIMARY KEY,player_id INTEGER,unit_id INTEGER,level INTEGER);
         CREATE TABLE player_features(player_id INTEGER,feature TEXT,value BLOB,PRIMARY KEY(player_id,feature));
         CREATE TRIGGER reject_unit BEFORE INSERT ON units BEGIN SELECT RAISE(ABORT,'test reward failure'); END;",
    ).unwrap();
    let error =
        currency::buy_at(&mut db, 1, 10002, 1, "readonly-rollback", 1_800_000_000).unwrap_err();
    assert!(error.contains("test reward failure"), "{error}");
    let values: (i64, i64, i64, i64) = db
        .query_row(
            "SELECT free_stones,(SELECT count(*) FROM charged_payment_stones),
         (SELECT count(*) FROM payment_item_transactions),
         (SELECT count(*) FROM payment_item_buy_records) FROM players WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(values, (10, 0, 0, 0));
    let tables: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table'
         AND name IN ('passport_free_records','passport_game_bonus_groups')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tables, 0);
}

#[test]
fn readonly_real_master_currency_bonus_matches_owned_balance() {
    let mut db = readonly_master_db();
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name='paim'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let records = rmpv::decode::read_value(&mut Cursor::new(bytes))
        .unwrap()
        .as_array()
        .unwrap()
        .clone();
    let header: Vec<String> = records[0]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap();
    let (item_id, grant, bonus) = records
        .iter()
        .skip(1)
        .filter_map(Value::as_array)
        .find_map(|row| {
            let grant = master_number(row, &header, "grantChargedPaymentStoneCount");
            let bonus = master_number(row, &header, "bonusRewardAmount");
            let release_product = [
                "dmmReleaseProductId",
                "googlePlayReleaseProductId",
                "appStoreReleaseProductId",
            ]
            .iter()
            .any(|field| !master_text(row, &header, field).is_empty());
            (grant > 0
                && bonus > 0
                && release_product
                && master_number(row, &header, "grantPassportId") == 0
                && master_number(row, &header, "bonusRewardKind") == 13
                && master_number(row, &header, "buyableCondition") == 0
                && master_number(row, &header, "buyableCycleKind") == 0
                && master_number(row, &header, "limitedTimeShopConditionId") == 0
                && master_number(row, &header, "buyableTermKind") == 1
                && master_number(row, &header, "buyableTermValue1") <= now
                && now <= master_number(row, &header, "buyableTermValue2"))
            .then(|| (master_number(row, &header, "paymentItemId"), grant, bonus))
        })
        .expect("read-only master must contain an active real product with a free-stone bonus");

    currency::buy_at(&mut db, 1, item_id, 1, "readonly-master-bonus", now).unwrap();

    let (free, paid, state): (i64, i64, String) = db
        .query_row(
            "SELECT free_stones,
                    (SELECT sum(remaining_count) FROM charged_payment_stones WHERE player_id=1),
                    (SELECT extra_reward_state FROM payment_item_transactions WHERE player_id=1)
             FROM players WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((free, paid, state.as_str()), (10 + bonus, grant, "granted"));
}

#[test]
fn schema_migration_preserves_existing_paid_stone_rows() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY);
         INSERT INTO players(id) VALUES(1);
         CREATE TABLE charged_payment_stones(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            player_id INTEGER NOT NULL REFERENCES players(id),
            payment_item_id INTEGER NOT NULL,
            issue_count INTEGER NOT NULL,
            remaining_count INTEGER NOT NULL,
            issue_time INTEGER NOT NULL,
            last_consumed_time INTEGER NOT NULL DEFAULT 0,
            paid_money INTEGER NOT NULL DEFAULT 0 CHECK(paid_money = 0)
         );
         INSERT INTO charged_payment_stones
            (player_id,payment_item_id,issue_count,remaining_count,issue_time)
         VALUES(1,7,120,100,500);",
    )
    .unwrap();

    currency::initialize_schema(&db).unwrap();

    let columns: std::collections::HashSet<String> = {
        let mut statement = db
            .prepare("PRAGMA table_info(charged_payment_stones)")
            .unwrap();
        statement
            .query_map([], |row| row.get(1))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert!(columns.contains("transaction_id"));
    assert!(columns.contains("expires_at"));
    let preserved: (i64, i64, Option<i64>, Option<i64>) = db
        .query_row(
            "SELECT issue_count,remaining_count,transaction_id,expires_at
             FROM charged_payment_stones WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(preserved, (120, 100, None, None));
}
