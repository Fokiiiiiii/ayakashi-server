#[path = "../src/purchase.rs"]
mod purchase;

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
