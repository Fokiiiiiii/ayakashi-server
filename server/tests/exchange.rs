use ayakashi_re::exchange;
use rmpv::Value;
use rusqlite::{params, Connection};

fn setup() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY);
         INSERT INTO players(id) VALUES(1),(2);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB NOT NULL);",
    )
    .unwrap();
    exchange::initialize_schema(&db).unwrap();
    store_master(
        &db,
        "exim",
        &[
            &[
                "exchangeItemId",
                "name",
                "description",
                "guide",
                "itemIconId",
                "havingCountLimit",
                "itemListHide",
                "limitOverTruncation",
                "showingOrder",
            ],
            &["501", "Currency", "", "", "0", "-1", "0", "0", "1"],
            &["502", "Reward", "", "", "0", "-1", "0", "0", "2"],
        ],
    );
    store_goods(&db, "200", "68", "501", "3", "68", "502", "2", "-1", "0");
    db
}

fn store_goods(
    db: &Connection,
    id: &str,
    price_kind: &str,
    price_id: &str,
    price_amount: &str,
    reward_kind: &str,
    reward_id: &str,
    reward_amount: &str,
    limit: &str,
    cycle: &str,
) {
    store_master(
        db,
        "shgm",
        &[
            &[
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
            ],
            &[
                id,
                reward_kind,
                reward_id,
                reward_amount,
                price_kind,
                price_id,
                price_amount,
                "0",
                "0",
                "0",
                cycle,
                limit,
                "1",
                "0",
                "0",
                "0",
            ],
        ],
    );
}

fn store_master(db: &Connection, name: &str, rows: &[&[&str]]) {
    let rows = rows
        .iter()
        .map(|row| Value::Array(row.iter().map(|value| Value::from(*value)).collect()))
        .collect();
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &Value::Array(rows)).unwrap();
    db.execute(
        "INSERT OR REPLACE INTO master_cache(name,records_messagepack) VALUES(?1,?2)",
        params![name, bytes],
    )
    .unwrap();
}

fn balance(db: &Connection, player_id: i64, item_id: i64) -> (i64, i64) {
    db.query_row(
        "SELECT having_count,obtained_count FROM player_exchange_items
         WHERE player_id=?1 AND exchange_item_id=?2",
        params![player_id, item_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .unwrap()
}

#[test]
fn exchange_item_list_fetch_is_contract_shaped_and_player_scoped() {
    let db = setup();
    db.execute(
        "INSERT INTO player_exchange_items(player_id,exchange_item_id,having_count,obtained_count)
         VALUES(1,501,12,20),(2,501,99,100)",
        [],
    )
    .unwrap();
    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();

    let response = exchange::build(&db, &contracts, 1).unwrap();

    assert_eq!(
        response["header"]
            .as_array()
            .unwrap()
            .iter()
            .map(Value::as_str)
            .collect::<Vec<_>>(),
        vec![
            Some("exchangeItemUniqueId"),
            Some("ownerUniqueId"),
            Some("exchangeItemId"),
            Some("havingCount"),
            Some("obtainedCount"),
        ],
    );
    assert_eq!(response["datas"].as_array().unwrap().len(), 1);
    assert_eq!(response["datas"][0][1].as_str(), Some("1"));
    assert_eq!(response["datas"][0][2].as_str(), Some("501"));
    assert_eq!(response["datas"][0][3].as_str(), Some("12"));
    assert_eq!(response["datas"][0][4].as_str(), Some("20"));
}

#[test]
fn shop_goods_buy_spends_exchange_item_and_grants_reward_atomically() {
    let mut db = setup();
    db.execute(
        "INSERT INTO player_exchange_items(player_id,exchange_item_id,having_count,obtained_count)
         VALUES(1,501,10,15),(1,502,4,5)",
        [],
    )
    .unwrap();

    exchange::buy_shop_goods_at(&mut db, 1, 200, 2, 1_800_000_000).unwrap();

    assert_eq!(balance(&db, 1, 501), (4, 15));
    assert_eq!(balance(&db, 1, 502), (8, 9));
    let record: (i64, i64, i64) = db
        .query_row(
            "SELECT bought_count,last_buy_time,daily_bought_count FROM shop_buy_records
         WHERE player_id=1 AND shop_goods_id=200",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(record, (2, 1_800_000_000, 2));
}

#[test]
fn insufficient_balance_and_unsupported_exchange_leave_no_partial_writes() {
    let mut db = setup();
    db.execute(
        "INSERT INTO player_exchange_items(player_id,exchange_item_id,having_count,obtained_count)
         VALUES(1,501,5,8)",
        [],
    )
    .unwrap();

    assert!(exchange::buy_shop_goods_at(&mut db, 1, 200, 2, 1_800_000_000).is_err());
    assert_eq!(balance(&db, 1, 501), (5, 8));
    let records: i64 = db
        .query_row("SELECT COUNT(*) FROM shop_buy_records", [], |r| r.get(0))
        .unwrap();
    assert_eq!(records, 0);

    store_goods(&db, "201", "13", "0", "5", "68", "502", "1", "-1", "0");
    assert!(exchange::buy_shop_goods_at(&mut db, 1, 201, 1, 1_800_000_000).is_err());
    assert_eq!(balance(&db, 1, 501), (5, 8));
    let records_after_unsupported: i64 = db
        .query_row("SELECT COUNT(*) FROM shop_buy_records", [], |r| r.get(0))
        .unwrap();
    assert_eq!(records_after_unsupported, 0);
}

#[test]
fn equal_cost_and_reward_still_requires_owned_currency() {
    let mut empty = setup();
    store_goods(&empty, "204", "68", "501", "2", "68", "501", "2", "-1", "0");
    assert!(exchange::buy_shop_goods_at(&mut empty, 1, 204, 1, 1_800_000_000).is_err());
    let missing: i64 = empty
        .query_row("SELECT COUNT(*) FROM player_exchange_items", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(missing, 0);

    let mut db = setup();
    db.execute(
        "INSERT INTO player_exchange_items(player_id,exchange_item_id,having_count,obtained_count)
         VALUES(1,501,2,3)",
        [],
    )
    .unwrap();
    store_goods(&db, "204", "68", "501", "2", "68", "501", "2", "-1", "0");
    exchange::buy_shop_goods_at(&mut db, 1, 204, 1, 1_800_000_000).unwrap();
    assert_eq!(balance(&db, 1, 501), (2, 5));
}

#[test]
fn finite_total_purchase_limit_is_enforced_and_cycle_limits_fail_closed() {
    let mut db = setup();
    db.execute(
        "INSERT INTO player_exchange_items(player_id,exchange_item_id,having_count,obtained_count)
         VALUES(1,501,100,100)",
        [],
    )
    .unwrap();
    store_goods(&db, "202", "68", "501", "1", "68", "502", "1", "2", "0");

    exchange::buy_shop_goods_at(&mut db, 1, 202, 2, 1_800_000_000).unwrap();
    assert!(exchange::buy_shop_goods_at(&mut db, 1, 202, 1, 1_800_000_001).is_err());
    let after_limit: (i64, i64) = balance(&db, 1, 501);
    assert_eq!(after_limit, (98, 100));

    store_goods(&db, "203", "68", "501", "1", "68", "502", "1", "-1", "1");
    assert!(exchange::buy_shop_goods_at(&mut db, 1, 203, 1, 1_800_000_002).is_err());
    assert_eq!(balance(&db, 1, 501), after_limit);
}
