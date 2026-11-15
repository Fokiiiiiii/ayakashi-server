#[path = "../src/purchase.rs"]
mod purchase;

mod currency {
    pub use ayakashi_re::currency::{buy_in_transaction, initialize_schema};
}

use ayakashi_re::{equipment, items, rewards};
use rmpv::Value;
use rusqlite::Connection;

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
    db
}

fn row(values: &[&str]) -> Value {
    Value::Array(values.iter().map(|v| Value::from(*v)).collect())
}

fn store_master(db: &Connection, name: &str, rows: Vec<Value>) {
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &Value::Array(rows)).unwrap();
    db.execute(
        "INSERT OR REPLACE INTO master_cache(name,records_messagepack) VALUES(?1,?2)",
        rusqlite::params![name, bytes],
    )
    .unwrap();
}

fn store_goods(db: &Connection, goods: &[&str]) {
    store_master(
        db,
        "shgm",
        vec![
            row(&[
                "shopGoodsId",
                "rewardKind",
                "rewardId",
                "rewardAmount",
                "priceKind",
                "priceId",
                "priceAmount",
                "saleStartTime",
                "saleEndTime",
                "buyableCondition",
                "buyableCycleKind",
                "buyableLimitCount",
                "buyableTermKind",
                "buyableTermValue1",
                "buyableTermValue2",
                "limitedTimeShopConditionId",
            ]),
            row(goods),
        ],
    );
}

fn store_paid_payment_item(
    db: &Connection,
    payment_item_id: &str,
    money: &str,
    charged_stones: &str,
) {
    store_master(
        db,
        "paim",
        vec![
            row(&[
                "paymentItemId",
                "money",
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
            ]),
            row(&[
                payment_item_id,
                money,
                charged_stones,
                "0",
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
            ]),
        ],
    );
}

fn store_passport_masters(db: &Connection, payment_records: Vec<Value>) {
    store_master(
        db,
        "pam",
        vec![
            row(&[
                "passportId",
                "durationDays",
                "spotRewardGroupId",
                "gameBonusGroupId",
                "dailyRewardGroupId",
                "referringPassportId",
            ]),
            row(&["3", "30", "0", "2", "0", "0"]),
            row(&["4", "10", "0", "2", "0", "3"]),
        ],
    );
    let mut rows = vec![row(&["paymentItemId", "money", "grantPassportId"])];
    rows.extend(payment_records);
    store_master(db, "paim", rows);
}

#[test]
fn dmm_settlement_rejects_a_payment_item_without_money_price() {
    let mut db = setup();
    store_paid_payment_item(&db, "901", "0", "5");

    assert!(purchase::begin_dmm_payment_at(&mut db, 1, 901, 1_800_000_000).is_err());
    let count: i64 = db
        .query_row("SELECT COUNT(*) FROM dmm_payment_settlements", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn dmm_payment_callback_transitions_and_local_liquidation_are_idempotent() {
    let mut db = setup();
    store_paid_payment_item(&db, "900", "120", "5");

    purchase::initialize_schema(&db).unwrap();
    db.execute("INSERT INTO local_dmm_orders(payment_id,payment_item_id,price,status) VALUES('order-900',900,120,'issued')", []).unwrap();
    db.execute(
        "INSERT INTO local_dmm_order_issuers VALUES('order-900',1)",
        [],
    )
    .unwrap();
    let settlement_id = purchase::apply_dmm_receipt_at(
        &mut db,
        1,
        900,
        r#"{"paymentId":"order-900","price":120}"#,
        1_800_000_000,
    )
    .unwrap();
    assert_eq!(
        purchase::decide_dmm_payment_at(
            &mut db,
            1,
            settlement_id,
            1,
            "sdk-token-900",
            1_800_000_001,
        )
        .unwrap(),
        -1
    );
    assert_eq!(
        purchase::dmm_payment_state_at(&db, 1, "sdk-token-900").unwrap(),
        -1
    );
    assert!(purchase::liquidate_dmm_payment_at(&mut db, 1, settlement_id, 1_800_000_001).is_err());
    assert!(purchase::decide_dmm_payment_at(
        &mut db,
        1,
        settlement_id,
        2,
        "sdk-token-900",
        1_800_000_001
    )
    .is_err());
    db.execute("INSERT INTO local_dmm_orders(payment_id,payment_item_id,price,owner_id,status) VALUES('other-order',900,120,1,'completed')", []).unwrap();
    assert!(purchase::decide_dmm_payment_at(
        &mut db,
        1,
        settlement_id,
        2,
        "sdk-token-900",
        1_800_000_001
    )
    .is_err());
    db.execute(
        "UPDATE local_dmm_orders SET status='completed' WHERE payment_id='order-900'",
        [],
    )
    .unwrap();

    assert_eq!(
        purchase::decide_dmm_payment_at(
            &mut db,
            1,
            settlement_id,
            2,
            "sdk-token-900",
            1_800_000_002,
        )
        .unwrap(),
        2
    );
    let transaction_table: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM payment_item_transactions",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(transaction_table, 0);

    purchase::liquidate_dmm_payment_at(&mut db, 1, settlement_id, 1_800_000_003).unwrap();
    purchase::liquidate_dmm_payment_at(&mut db, 1, settlement_id, 1_800_000_004).unwrap();
    assert_eq!(
        purchase::dmm_payment_state_at(&db, 1, "sdk-token-900").unwrap(),
        3
    );
    assert_eq!(
        purchase::decide_dmm_payment_at(
            &mut db,
            1,
            settlement_id,
            2,
            "sdk-token-900",
            1_800_000_005,
        )
        .unwrap(),
        3
    );
    let (transactions, stones): (i64, i64) = db
        .query_row(
            "SELECT
                (SELECT COUNT(*) FROM payment_item_transactions),
                (SELECT coalesce(sum(issue_count),0) FROM charged_payment_stones)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((transactions, stones), (1, 5));

    let canceled_id = purchase::begin_dmm_payment_at(&mut db, 1, 900, 1_800_000_006).unwrap();
    assert_eq!(
        purchase::decide_dmm_payment_at(
            &mut db,
            1,
            canceled_id,
            3,
            "sdk-token-cancel",
            1_800_000_007,
        )
        .unwrap(),
        4
    );
    assert!(purchase::liquidate_dmm_payment_at(&mut db, 1, canceled_id, 1_800_000_008).is_err());
    assert!(purchase::decide_dmm_payment_at(
        &mut db,
        1,
        canceled_id,
        2,
        "sdk-token-cancel",
        1_800_000_009,
    )
    .is_err());
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM payment_item_transactions",
            [],
            |row| { row.get::<_, i64>(0) },
        )
        .unwrap(),
        1
    );
}

#[test]
fn dmm_receipt_apply_claims_once_across_owners_and_rejects_conflicts() {
    let mut db = setup();
    store_master(
        &db,
        "paim",
        vec![
            row(&["paymentItemId", "money"]),
            row(&["900", "120"]),
            row(&["901", "120"]),
        ],
    );
    purchase::initialize_schema(&db).unwrap();
    db.execute(
        "INSERT INTO local_dmm_orders(payment_id,payment_item_id,price,status)
         VALUES('sdk-order-1',900,120,'issued'),('sdk-order-2',900,120,'issued')",
        [],
    )
    .unwrap();
    db.execute_batch(
        "INSERT INTO players(id) VALUES(2);
        INSERT INTO local_dmm_order_issuers VALUES('sdk-order-1',1),('sdk-order-2',1);",
    )
    .unwrap();
    let receipt = r#"{"paymentId":"sdk-order-1","price":120}"#;
    assert!(purchase::apply_dmm_receipt_at(&mut db, 2, 900, receipt, 99).is_err());
    let first = purchase::apply_dmm_receipt_at(&mut db, 1, 900, receipt, 100).unwrap();
    assert_eq!(
        purchase::apply_dmm_receipt_at(&mut db, 1, 900, receipt, 101).unwrap(),
        first
    );
    assert!(purchase::apply_dmm_receipt_at(&mut db, 1, 901, receipt, 102).is_err());
    assert!(purchase::apply_dmm_receipt_at(&mut db, 2, 900, receipt, 103).is_err());
    assert!(purchase::apply_dmm_receipt_at(
        &mut db,
        1,
        900,
        r#"{"paymentId":"sdk-order-1","price":121}"#,
        104
    )
    .is_err());
    for invalid in [
        "",
        "{}",
        r#"{"paymentId":"","price":120}"#,
        r#"{"paymentId":"x","price":"120"}"#,
        r#"{"paymentId":"x","price":120,"price":120}"#,
        r#"{"paymentId":"unknown","price":120}"#,
    ] {
        assert!(purchase::apply_dmm_receipt_at(&mut db, 1, 900, invalid, 105).is_err());
    }

    let claim: (Option<i64>, String) = db
        .query_row(
            "SELECT owner_id,status FROM local_dmm_orders WHERE payment_id='sdk-order-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(claim, (Some(1), "claimed".into()));
    db.execute(
        "UPDATE local_dmm_orders SET status='completed' WHERE payment_id='sdk-order-1'",
        [],
    )
    .unwrap();
    assert_eq!(
        purchase::apply_dmm_receipt_at(&mut db, 1, 900, receipt, 105).unwrap(),
        first
    );
    assert!(purchase::apply_dmm_receipt_at(&mut db, 2, 900, receipt, 105).is_err());
    db.execute(
        "DELETE FROM local_dmm_order_issuers WHERE payment_id='sdk-order-1'",
        [],
    )
    .unwrap();
    assert!(purchase::apply_dmm_receipt_at(&mut db, 1, 900, receipt, 105).is_err());
    assert!(purchase::decide_dmm_payment_at(&mut db, 1, first, 2, "legacy-token", 105).is_err());
    db.execute(
        "INSERT INTO local_dmm_order_issuers VALUES('sdk-order-1',1)",
        [],
    )
    .unwrap();
    let count: i64 = db
        .query_row("SELECT count(*) FROM dmm_payment_settlements", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 1);

    let second = purchase::apply_dmm_receipt_at(
        &mut db,
        1,
        900,
        r#"{"paymentId":"sdk-order-2","price":120}"#,
        106,
    )
    .unwrap();
    assert_ne!(second, first);
    assert_eq!(
        purchase::apply_dmm_receipt_at(
            &mut db,
            1,
            900,
            r#"{"paymentId":"sdk-order-2","price":120}"#,
            107
        )
        .unwrap(),
        second
    );
    let count_after: i64 = db
        .query_row("SELECT count(*) FROM dmm_payment_settlements", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count_after, 2);
}

#[test]
fn dmm_order_claim_rolls_back_when_settlement_link_fails() {
    let mut db = setup();
    store_paid_payment_item(&db, "900", "120", "5");
    purchase::initialize_schema(&db).unwrap();
    db.execute(
        "INSERT INTO local_dmm_orders(payment_id,payment_item_id,price,status)
         VALUES('rollback-order',900,120,'issued')",
        [],
    )
    .unwrap();
    db.execute_batch(
        "CREATE TRIGGER fail_dmm_receipt BEFORE INSERT ON dmm_payment_receipts
         BEGIN SELECT RAISE(ABORT,'forced receipt-link failure'); END;",
    )
    .unwrap();

    db.execute(
        "INSERT INTO local_dmm_order_issuers VALUES('rollback-order',1)",
        [],
    )
    .unwrap();
    let receipt = r#"{"paymentId":"rollback-order","price":120}"#;
    assert!(purchase::apply_dmm_receipt_at(&mut db, 1, 900, receipt, 100).is_err());
    let claim: (Option<i64>, String) = db
        .query_row(
            "SELECT owner_id,status FROM local_dmm_orders WHERE payment_id='rollback-order'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(claim, (None, "issued".into()));
    let settlements: i64 = db
        .query_row("SELECT count(*) FROM dmm_payment_settlements", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(settlements, 0);

    db.execute_batch("DROP TRIGGER fail_dmm_receipt;").unwrap();
    assert!(purchase::apply_dmm_receipt_at(&mut db, 1, 900, receipt, 101).is_ok());
}

#[test]
fn dmm_claim_rejects_unknown_issuer_and_wrong_owner_without_mutation() {
    let mut db = setup();
    store_paid_payment_item(&db, "900", "120", "5");
    purchase::initialize_schema(&db).unwrap();
    db.execute_batch(
        "INSERT INTO players(id) VALUES(2);
         INSERT INTO local_dmm_orders VALUES
           ('legacy-issued',900,120,NULL,'issued'),
           ('legacy-claimed',900,120,1,'claimed'),
           ('owner-one',900,120,NULL,'issued');
         INSERT INTO local_dmm_order_issuers VALUES('owner-one',1);",
    )
    .unwrap();
    for (owner, payment) in [
        (1, "legacy-issued"),
        (1, "legacy-claimed"),
        (2, "owner-one"),
    ] {
        let receipt = format!(r#"{{"paymentId":"{payment}","price":120}}"#);
        assert!(purchase::apply_dmm_receipt_at(&mut db, owner, 900, &receipt, 100).is_err());
    }
    let orders: Vec<(String, Option<i64>, String)> = db
        .prepare("SELECT payment_id,owner_id,status FROM local_dmm_orders ORDER BY payment_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        orders,
        vec![
            ("legacy-claimed".into(), Some(1), "claimed".into()),
            ("legacy-issued".into(), None, "issued".into()),
            ("owner-one".into(), None, "issued".into()),
        ]
    );
    let count: i64 = db
        .query_row("SELECT count(*) FROM dmm_payment_settlements", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
    let receipt = r#"{"paymentId":"owner-one","price":120}"#;
    let settlement = purchase::apply_dmm_receipt_at(&mut db, 1, 900, receipt, 101).unwrap();
    assert_eq!(
        purchase::apply_dmm_receipt_at(&mut db, 1, 900, receipt, 102).unwrap(),
        settlement
    );
    assert!(purchase::apply_dmm_receipt_at(&mut db, 2, 900, receipt, 103).is_err());
}

#[test]
fn old_dmm_order_schema_migrates_without_losing_orders_or_settlements() {
    let db = setup();
    db.execute_batch(
        "CREATE TABLE local_dmm_orders(
            payment_id TEXT PRIMARY KEY,
            payment_item_id INTEGER NOT NULL CHECK(payment_item_id > 0),
            price INTEGER NOT NULL CHECK(price > 0),
            owner_id INTEGER REFERENCES players(id),
            status TEXT NOT NULL CHECK(status IN ('issued','claimed')),
            CHECK((status='issued' AND owner_id IS NULL) OR (status='claimed' AND owner_id IS NOT NULL))
         );
         INSERT INTO local_dmm_orders VALUES('issued',900,120,NULL,'issued'),('claimed',900,120,1,'claimed');
         CREATE TABLE dmm_payment_settlements(
            settlement_id INTEGER PRIMARY KEY AUTOINCREMENT,
            player_id INTEGER NOT NULL REFERENCES players(id),
            payment_item_id INTEGER NOT NULL CHECK(payment_item_id > 0),
            settlement_token TEXT,
            state INTEGER NOT NULL CHECK(state IN (-1,0,1,2,3,4,5)),
            created_at INTEGER NOT NULL CHECK(created_at >= 0),
            updated_at INTEGER NOT NULL CHECK(updated_at >= 0),
            UNIQUE(player_id,settlement_id), UNIQUE(player_id,settlement_token)
         );
         INSERT INTO dmm_payment_settlements VALUES(9,1,900,'token',1,100,101);"
    ).unwrap();
    purchase::initialize_schema(&db).unwrap();
    purchase::initialize_schema(&db).unwrap();
    let orders: Vec<(String,i64,i64,Option<i64>,String)> = db.prepare(
        "SELECT payment_id,payment_item_id,price,owner_id,status FROM local_dmm_orders ORDER BY payment_id"
    ).unwrap().query_map([], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?)))
        .unwrap().collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(
        orders,
        vec![
            ("claimed".into(), 900, 120, Some(1), "claimed".into()),
            ("issued".into(), 900, 120, None, "issued".into()),
        ]
    );
    let settlement: (i64,i64,i64,String,i64,i64,i64) = db.query_row(
        "SELECT settlement_id,player_id,payment_item_id,settlement_token,state,created_at,updated_at FROM dmm_payment_settlements",
        [], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?,row.get(6)?))
    ).unwrap();
    assert_eq!(settlement, (9, 1, 900, "token".into(), 1, 100, 101));
    db.execute(
        "UPDATE local_dmm_orders SET status='completed' WHERE payment_id='claimed'",
        [],
    )
    .unwrap();
    assert!(db
        .execute(
            "UPDATE local_dmm_orders SET status='completed' WHERE payment_id='issued'",
            []
        )
        .is_err());
    purchase::initialize_schema(&db).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT status FROM local_dmm_orders WHERE payment_id='claimed'",
            [],
            |row| row.get::<_, String>(0)
        )
        .unwrap(),
        "completed"
    );
}

#[test]
fn dmm_liquidation_rolls_back_grant_when_settlement_update_fails() {
    let mut db = setup();
    store_paid_payment_item(&db, "900", "120", "5");
    purchase::initialize_schema(&db).unwrap();
    db.execute_batch(
        "INSERT INTO dmm_payment_settlements(player_id,payment_item_id,state,created_at,updated_at)
         VALUES(1,900,2,100,100);
         CREATE TRIGGER fail_liquidation BEFORE UPDATE OF state ON dmm_payment_settlements
         WHEN NEW.state=3 BEGIN SELECT RAISE(ABORT,'forced settlement failure'); END;",
    )
    .unwrap();
    assert!(purchase::liquidate_dmm_payment_at(&mut db, 1, 1, 1_800_000_000).is_err());
    let counts: (i64, i64, i64) = db
        .query_row(
            "SELECT (SELECT count(*) FROM payment_item_transactions),
                (SELECT count(*) FROM charged_payment_stones),
                (SELECT state FROM dmm_payment_settlements WHERE settlement_id=1)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(counts, (0, 0, 2));
    db.execute_batch("DROP TRIGGER fail_liquidation").unwrap();
    purchase::liquidate_dmm_payment_at(&mut db, 1, 1, 1_800_000_001).unwrap();
    purchase::liquidate_dmm_payment_at(&mut db, 1, 1, 1_800_000_002).unwrap();
    let counts: (i64, i64, i64) = db
        .query_row(
            "SELECT (SELECT count(*) FROM payment_item_transactions),
                (SELECT count(*) FROM charged_payment_stones),
                (SELECT state FROM dmm_payment_settlements WHERE settlement_id=1)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(counts, (1, 1, 3));
}

#[test]
fn shop_purchase_grants_master_reward_without_charging_real_money_and_records_it() {
    let mut db = setup();
    store_goods(
        &db,
        &[
            "200", "3", "0", "4", "1", "0", "500", "0", "0", "0", "0", "-1", "1", "0", "0", "0",
        ],
    );

    purchase::buy_shop_goods_at(&mut db, 1, 200, 2, 1_800_000_000).unwrap();

    let (stones, money): (i64, i64) = db
        .query_row(
            "SELECT free_stones,game_money FROM players WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((stones, money), (10, 28));

    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    let records = purchase::shop_buy_records(&db, &contracts, 1).unwrap();
    assert_eq!(records["datas"][0][1].as_str(), Some("1"));
    assert_eq!(records["datas"][0][2].as_str(), Some("200"));
    assert_eq!(records["datas"][0][3].as_str(), Some("2"));
    assert_eq!(records["datas"][0][5].as_str(), Some("2"));
}

#[test]
fn item_pack_rewards_are_resolved_from_master_rows() {
    let mut db = setup();
    store_goods(
        &db,
        &[
            "201", "7", "90", "1", "1", "0", "500", "0", "0", "0", "0", "-1", "1", "0", "0", "0",
        ],
    );
    store_master(
        &db,
        "itpm",
        vec![
            row(&["itemPackId", "itemPackContentsGroupId"]),
            row(&["90", "901"]),
        ],
    );
    store_master(
        &db,
        "itpcm",
        vec![
            row(&[
                "itemPackContentsGroupId",
                "itemPackContentsId",
                "rewardKind",
                "rewardId",
                "rewardAmount",
                "isBonusItem",
            ]),
            row(&["901", "1", "13", "0", "3", "0"]),
        ],
    );

    purchase::buy_shop_goods_at(&mut db, 1, 201, 2, 1_800_000_000).unwrap();

    let stones: i64 = db
        .query_row("SELECT free_stones FROM players WHERE id=1", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(stones, 16);
}

#[test]
fn unsupported_rewards_and_exceeded_limits_fail_without_partial_writes() {
    let mut db = setup();
    store_goods(
        &db,
        &[
            "202", "1", "70", "1", "1", "0", "500", "0", "0", "0", "0", "-1", "1", "0", "0", "0",
        ],
    );
    assert!(purchase::buy_shop_goods_at(&mut db, 1, 202, 1, 1_800_000_000).is_err());
    let count: i64 = db
        .query_row("SELECT COUNT(*) FROM shop_buy_records", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 0);

    store_goods(
        &db,
        &[
            "203", "13", "0", "1", "1", "0", "500", "0", "0", "0", "0", "1", "1", "0", "0", "0",
        ],
    );
    purchase::buy_shop_goods_at(&mut db, 1, 203, 1, 1_800_000_000).unwrap();
    let before: i64 = db
        .query_row("SELECT free_stones FROM players WHERE id=1", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(purchase::buy_shop_goods_at(&mut db, 1, 203, 1, 1_800_000_001).is_err());
    let after: i64 = db
        .query_row("SELECT free_stones FROM players WHERE id=1", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(after, before);
    let records = purchase::shop_buy_records(
        &db,
        &serde_json::from_str(include_str!("../contracts/home.json")).unwrap(),
        1,
    )
    .unwrap();
    assert_eq!(records["datas"].as_array().unwrap().len(), 1);
}

#[test]
fn passport_free_liquidation_uses_master_variant_and_is_idempotent() {
    let mut db = setup();
    store_passport_masters(&db, vec![row(&["10003", "500", "3"])]);
    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    let now = 1_800_000_000;

    purchase::liquidate_passport_free_at(&mut db, 1, now).unwrap();
    let records = purchase::passport_records(&db, &contracts, 1).unwrap();
    assert_eq!(records["datas"].as_array().unwrap().len(), 1);
    let passport = &records["datas"][0];
    assert_eq!(passport[0].as_str(), Some("1"));
    assert_eq!(passport[1].as_str(), Some("1"));
    assert_eq!(passport[2].as_str(), Some("4"));
    assert_eq!(passport[3].as_str(), Some("10"));
    assert_eq!(passport[4].as_str(), Some("1800000000"));
    assert_eq!(passport[5].as_str(), Some("1800000000"));
    assert_eq!(passport[6].as_str(), Some("1800864000"));
    assert_eq!(passport[7].as_str(), Some("0"));
    assert_eq!(passport[8].as_str(), Some("0"));
    assert_eq!(passport[9].as_str(), Some("1800000000"));
    assert_eq!(passport[10].as_str(), Some("0"));

    purchase::liquidate_passport_free_at(&mut db, 1, now + 60).unwrap();
    let records = purchase::passport_records(&db, &contracts, 1).unwrap();
    assert_eq!(records["datas"].as_array().unwrap().len(), 1);
    assert_eq!(records["datas"][0][4].as_str(), Some("1800000000"));

    let balances: (i64, i64) = db
        .query_row(
            "SELECT free_stones,game_money FROM players WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(balances, (10, 20));
    let paid_money: i64 = db
        .query_row(
            "SELECT paid_money FROM passport_free_records WHERE player_id=1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(paid_money, 0);
}

#[test]
fn passport_free_liquidation_fails_closed_when_master_marks_candidate_paid() {
    let mut db = setup();
    store_passport_masters(
        &db,
        vec![row(&["10003", "500", "3"]), row(&["10004", "100", "4"])],
    );

    assert!(purchase::liquidate_passport_free_at(&mut db, 1, 1_800_000_000).is_err());
    let records: i64 = db
        .query_row("SELECT COUNT(*) FROM passport_free_records", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(records, 0);
    let (stones, money): (i64, i64) = db
        .query_row(
            "SELECT free_stones,game_money FROM players WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((stones, money), (10, 20));
}

#[test]
fn passport_free_liquidation_rejects_unknown_owner_even_without_foreign_keys() {
    let mut db = setup();
    store_passport_masters(&db, vec![row(&["10003", "500", "3"])]);
    assert!(purchase::liquidate_passport_free_at(&mut db, 2, 1_800_000_000).is_err());
    let count: i64 = db
        .query_row("SELECT COUNT(*) FROM passport_free_records", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn passport_free_records_are_scoped_to_owner() {
    let mut db = setup();
    db.execute("INSERT INTO players(id) VALUES(2)", []).unwrap();
    store_passport_masters(&db, vec![row(&["10003", "500", "3"])]);
    purchase::liquidate_passport_free_at(&mut db, 1, 1_800_000_000).unwrap();
    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    assert!(
        purchase::passport_records(&db, &contracts, 2).unwrap()["datas"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}
