#[allow(dead_code)]
#[allow(dead_code)]
#[path = "../src/equipment.rs"]
mod equipment;
#[path = "../src/gacha.rs"]
mod gacha;
#[allow(dead_code)]
#[path = "../src/gallery.rs"]
mod gallery;
#[path = "../src/items.rs"]
mod items;
#[path = "../src/rewards.rs"]
mod rewards;

use rmpv::Value;
use rusqlite::{params, Connection};
use std::io::Cursor;

fn pack(value: &Value) -> Vec<u8> {
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, value).unwrap();
    bytes
}

fn field<'a>(value: &'a Value, key: &str) -> &'a Value {
    &value
        .as_map()
        .unwrap()
        .iter()
        .find(|(k, _)| k.as_str() == Some(key))
        .unwrap()
        .1
}

#[test]
fn master_rows_come_from_the_database_and_reject_bad_rows() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE master_cache(name TEXT, records_messagepack BLOB)")
        .unwrap();
    let master = Value::Array(vec![
        Value::Array(vec![Value::from("gachaId"), Value::from("name")]),
        Value::Array(vec![Value::from("42"), Value::from("example")]),
    ]);
    db.execute(
        "INSERT INTO master_cache VALUES('gam', ?1)",
        [pack(&master)],
    )
    .unwrap();
    let rows = gacha::masters(&db).unwrap();
    assert_eq!(field(&rows[0], "gachaId").as_str(), Some("42"));
    db.execute(
        "UPDATE master_cache SET records_messagepack=?1",
        [pack(&Value::Array(vec![
            Value::Array(vec![Value::from("gachaId")]),
            Value::Array(vec![]),
        ]))],
    )
    .unwrap();
    assert!(gacha::masters(&db).is_err());
}

#[test]
fn progress_is_scoped_to_player_and_generated_from_contract() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE player_features(player_id INTEGER, feature TEXT, value BLOB)")
        .unwrap();
    let path = "/api/GachaPointListFetch";
    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    let rows = Value::Array(vec![Value::Map(vec![
        (Value::from("havingCount"), Value::from("9")),
        (Value::from("gachaPointId"), Value::from("3")),
        (Value::from("gachaPointUniqueId"), Value::from("7")),
    ])]);
    db.execute(
        "INSERT INTO player_features VALUES(?1, ?2, ?3)",
        params![2, "gacha_points", pack(&rows)],
    )
    .unwrap();
    let result = gacha::progress(&db, &contracts, path, 2).unwrap();
    assert_eq!(field(&result, "header").as_array().unwrap().len(), 4);
    assert_eq!(
        field(&result, "datas").as_array().unwrap()[0]
            .as_array()
            .unwrap()[1]
            .as_str(),
        Some("2")
    );
    assert!(
        field(&gacha::progress(&db, &contracts, path, 1).unwrap(), "datas")
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(gacha::progress(&db, &contracts, "/api/GachaBuy", 2).is_err());
    db.execute(
        "UPDATE player_features SET value=?1",
        [pack(&Value::Array(vec![Value::Array(vec![])]))],
    )
    .unwrap();
    assert!(gacha::progress(&db, &contracts, path, 2).is_err());
}

#[test]
#[ignore = "requires AYAKASHI_MASTER_DB"]
fn reads_real_master_without_writing() {
    let path = std::env::var("AYAKASHI_MASTER_DB").unwrap();
    let source =
        Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let rows = gacha::masters(&source).unwrap();
    assert!(!rows.is_empty());
    assert!(field(&rows[0], "gachaId").as_str().is_some());

    let mut synthetic = Connection::open_in_memory().unwrap();
    synthetic.execute_batch(
        "CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB);
         CREATE TABLE player_features(player_id INTEGER, feature TEXT, value BLOB, PRIMARY KEY(player_id,feature));
         CREATE TABLE players(id INTEGER PRIMARY KEY, game_money INTEGER NOT NULL, free_stones INTEGER NOT NULL);
         INSERT INTO players VALUES(1,500,700);
         CREATE TABLE units(id INTEGER PRIMARY KEY, player_id INTEGER, unit_id INTEGER, level INTEGER);",
    ).unwrap();
    equipment::initialize_schema(&synthetic).unwrap();
    for name in [
        "gam", "gatm", "gauem", "gaeem", "gaiem", "gaim", "unm", "eqm", "galm", "ggem",
    ] {
        let bytes: Vec<u8> = source
            .query_row(
                "SELECT records_messagepack FROM master_cache WHERE name=?1",
                [name],
                |row| row.get(0),
            )
            .unwrap();
        synthetic
            .execute(
                "INSERT INTO master_cache VALUES(?1,?2)",
                params![name, bytes],
            )
            .unwrap();
    }
    let result = gacha::buy(&mut synthetic, 1, 9999, false, 1_794_700_800).unwrap();
    assert_eq!(field(&result, "datas").as_array().unwrap().len(), 10);
    gacha::pickup_select(
        &mut synthetic,
        1,
        9999,
        &Value::Array(vec![Value::from(1)]),
        &Value::Array(vec![Value::from(30201)]),
        1_794_700_800,
    )
    .unwrap();
    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    let pickups = gacha::progress(&synthetic, &contracts, "/api/GachaPickUpFetch", 1).unwrap();
    let datas = field(&pickups, "datas").as_array().unwrap();
    assert_eq!(datas.len(), 1);
    assert_eq!(datas[0].as_array().unwrap()[5].as_str(), Some("30201"));
}

fn free_gacha_db(limit: i64, price: i64) -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE master_cache(name TEXT, records_messagepack BLOB);
         CREATE TABLE player_features(player_id INTEGER, feature TEXT, value BLOB, PRIMARY KEY(player_id,feature));
         CREATE TABLE players(id INTEGER PRIMARY KEY, game_money INTEGER NOT NULL, free_stones INTEGER NOT NULL);
         INSERT INTO players VALUES(1,500,700);
         CREATE TABLE units(id INTEGER PRIMARY KEY, player_id INTEGER, unit_id INTEGER, level INTEGER);",
    )
    .unwrap();
    equipment::initialize_schema(&db).unwrap();
    items::initialize_schema(&db).unwrap();
    let insert_master = |name: &str, rows: Value| {
        db.execute(
            "INSERT INTO master_cache(name,records_messagepack) VALUES(?1,?2)",
            params![name, pack(&rows)],
        )
        .unwrap();
    };
    insert_master(
        "gam",
        Value::Array(vec![
            Value::Array(vec![
                Value::from("gachaId"),
                Value::from("gachaGroupId"),
                Value::from("gachaBuyKind"),
                Value::from("buyValue1"),
                Value::from("priceKind"),
                Value::from("priceId"),
                Value::from("priceAmount"),
                Value::from("gachaTicketId"),
                Value::from("gachaTicketAmount"),
                Value::from("buyableCondition"),
                Value::from("buyableCycleKind"),
                Value::from("buyableLimitCount"),
                Value::from("buyableTermKind"),
                Value::from("buyableTermValue1"),
                Value::from("buyableTermValue2"),
                Value::from("gachaTableId"),
                Value::from("tenTimesLastGachaTableId"),
                Value::from("tenTimesGachaBonusGroupId"),
                Value::from("gachaPointId"),
            ]),
            Value::Array(vec![
                Value::from("9999"),
                Value::from("9999"),
                Value::from("1"),
                Value::from("0"),
                Value::from("1"),
                Value::from("0"),
                Value::from(price.to_string()),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
                Value::from(limit.to_string()),
                Value::from("0"),
                Value::from("0"),
                Value::from("9999999999"),
                Value::from("7"),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
            ]),
        ]),
    );
    insert_master(
        "gatm",
        Value::Array(vec![
            Value::Array(vec![
                Value::from("gachaTableId"),
                Value::from("unitEmissionRate"),
                Value::from("unitStar1EmissionRate"),
                Value::from("unitStar2EmissionRate"),
                Value::from("unitStar3EmissionRate"),
                Value::from("unitStar4EmissionRate"),
                Value::from("unitStar5EmissionRate"),
                Value::from("gachaUnitEmissionGroupId"),
                Value::from("equipmentEmissionRate"),
                Value::from("equipmentStar1EmissionRate"),
                Value::from("equipmentStar2EmissionRate"),
                Value::from("equipmentStar3EmissionRate"),
                Value::from("equipmentStar4EmissionRate"),
                Value::from("equipmentStar5EmissionRate"),
                Value::from("gachaEquipmentEmissionGroupId"),
                Value::from("itemEmissionRate"),
                Value::from("gachaItemEmissionGroupId"),
                Value::from("galleryEmissionRate"),
                Value::from("galleryStar4EmissionRate"),
                Value::from("galleryStar5EmissionRate"),
                Value::from("gachaGalleryEmissionGroupId"),
            ]),
            Value::Array(vec![
                Value::from("7"),
                Value::from("10000"),
                Value::from("0"),
                Value::from("0"),
                Value::from("10000"),
                Value::from("0"),
                Value::from("0"),
                Value::from("70"),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
                Value::from("0"),
            ]),
        ]),
    );
    insert_master(
        "gauem",
        Value::Array(vec![
            Value::Array(vec![
                Value::from("gachaUnitEmissionId"),
                Value::from("gachaUnitEmissionGroupId"),
                Value::from("unitId"),
                Value::from("weight"),
                Value::from("rateUp"),
            ]),
            Value::Array(vec![
                Value::from("1"),
                Value::from("70"),
                Value::from("101"),
                Value::from("1"),
                Value::from("0"),
            ]),
        ]),
    );
    insert_master(
        "unm",
        Value::Array(vec![
            Value::Array(vec![Value::from("unitId"), Value::from("unitRarityId")]),
            Value::Array(vec![Value::from("101"), Value::from("3")]),
        ]),
    );
    for (name, id_field, amount_field) in [
        ("appm", "apPotionId", "recoveryAp"),
        ("bppm", "bpPotionId", "recoveryBp"),
    ] {
        insert_master(
            name,
            Value::Array(vec![
                Value::Array(vec![Value::from(id_field), Value::from(amount_field)]),
                Value::Array(vec![Value::from("1"), Value::from("10")]),
            ]),
        );
    }
    db
}

#[test]
fn free_buy_rolls_from_master_and_persists_only_purchase_progress() {
    let mut db = free_gacha_db(0, 0);
    let result = gacha::buy(&mut db, 1, 9999, false, 1000).unwrap();
    assert!(field(&result, "bonuses").as_array().unwrap().is_empty());
    let rewards = field(&result, "datas").as_array().unwrap();
    assert_eq!(rewards.len(), 1);
    assert_eq!(field(&rewards[0], "rewardKind").as_i64(), Some(1));
    assert_eq!(field(&rewards[0], "rewardId").as_i64(), Some(101));
    assert_eq!(field(&rewards[0], "rewardStatus").as_i64(), Some(1));
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM units WHERE player_id=1 AND unit_id=101",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );

    let duplicate = gacha::buy(&mut db, 1, 9999, false, 1001).unwrap();
    assert_eq!(
        field(
            &field(&duplicate, "datas").as_array().unwrap()[0],
            "rewardStatus"
        )
        .as_i64(),
        Some(64)
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM units WHERE player_id=1 AND unit_id=101",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );

    let state: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='gacha_buy_records'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let records = rmpv::decode::read_value(&mut Cursor::new(state)).unwrap();
    assert_eq!(
        field(&records.as_array().unwrap()[0], "boughtCount").as_str(),
        Some("2")
    );
}

#[test]
fn ten_draw_response_matches_client_wire_contract() {
    let mut db = free_gacha_db(0, 0);
    set_master_value(&db, "gam", "gachaBuyKind", 2);
    let result = gacha::buy(&mut db, 1, 9999, false, 1000).unwrap();
    let decoded = rmpv::decode::read_value(&mut Cursor::new(pack(&result))).unwrap();
    let rows = field(&decoded, "datas").as_array().unwrap();
    assert_eq!(rows.len(), 10);
    for row in rows {
        assert_eq!(field(row, "rewardKind").as_i64(), Some(1));
        assert_eq!(field(row, "rewardId").as_i64(), Some(101));
        assert_eq!(field(row, "rewardAmount").as_i64(), Some(1));
        assert!(matches!(field(row, "rewardStatus").as_i64(), Some(1 | 64)));
    }
    assert!(field(&decoded, "bonuses").as_array().unwrap().is_empty());
}

#[test]
fn gacha_monthly_limit_resets_at_calendar_month_boundary() {
    let mut db = free_gacha_db(1, 0);
    set_master_value(&db, "gam", "buyableCycleKind", 3);

    assert!(gacha::buy(&mut db, 1, 9999, false, 1_738_367_999).is_ok());
    assert!(gacha::buy(&mut db, 1, 9999, false, 1_738_368_000).is_ok());
}

#[test]
fn unlimited_gacha_limit_and_any_times_use_master_draw_count() {
    let mut unlimited = free_gacha_db(-1, 0);
    gacha::buy(&mut unlimited, 1, 9999, false, 1000).unwrap();
    gacha::buy(&mut unlimited, 1, 9999, false, 1001).unwrap();

    let mut any_times = free_gacha_db(0, 0);
    set_master_value(&any_times, "gam", "gachaBuyKind", 3);
    set_master_value(&any_times, "gam", "buyValue1", 3);
    let result = gacha::buy(&mut any_times, 1, 9999, false, 1000).unwrap();
    assert_eq!(field(&result, "datas").as_array().unwrap().len(), 3);

    let mut invalid_any_times = free_gacha_db(0, 0);
    set_master_value(&invalid_any_times, "gam", "gachaBuyKind", 3);
    assert_eq!(
        gacha::buy(&mut invalid_any_times, 1, 9999, false, 1000).unwrap_err(),
        "invalid gacha draw count"
    );
}

#[test]
fn local_prices_are_free_and_master_limits_use_player_period_state() {
    let mut local_price = free_gacha_db(0, 10);
    set_master_value(&local_price, "gam", "priceKind", 6);
    set_master_value(&local_price, "gam", "priceId", 777);
    set_master_value(&local_price, "gam", "gachaTicketId", 416);
    set_master_value(&local_price, "gam", "gachaTicketAmount", 1);
    let before: (i64, i64) = local_price
        .query_row(
            "SELECT game_money,free_stones FROM players WHERE id=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    gacha::buy(&mut local_price, 1, 9999, true, 1000).unwrap();
    let after: (i64, i64) = local_price
        .query_row(
            "SELECT game_money,free_stones FROM players WHERE id=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(after, before);
    assert_eq!(
        local_price
            .query_row(
                "SELECT count(*) FROM player_features WHERE feature='gacha_tickets'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );

    let mut limited = free_gacha_db(1, 0);
    set_master_value(&limited, "gam", "buyableCycleKind", 1);
    gacha::buy(&mut limited, 1, 9999, false, 1000).unwrap();
    assert!(gacha::buy(&mut limited, 1, 9999, false, 1001).is_err());
    gacha::buy(&mut limited, 1, 9999, false, 86_500).unwrap();
}

fn store_master(db: &Connection, name: &str, value: &Value) {
    db.execute("DELETE FROM master_cache WHERE name=?1", [name])
        .unwrap();
    db.execute(
        "INSERT INTO master_cache(name,records_messagepack) VALUES(?1,?2)",
        params![name, pack(value)],
    )
    .unwrap();
}

fn set_master_value(db: &Connection, cache: &str, field: &str, value: i64) {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [cache],
            |row| row.get(0),
        )
        .unwrap();
    let mut records = match rmpv::decode::read_value(&mut Cursor::new(bytes)).unwrap() {
        Value::Array(records) => records,
        _ => panic!("synthetic master rows"),
    };
    let header = records[0].as_array().unwrap();
    let index = header
        .iter()
        .position(|name| name.as_str() == Some(field))
        .unwrap();
    let Value::Array(row) = &mut records[1] else {
        panic!("synthetic master row")
    };
    row[index] = Value::from(value.to_string());
    store_master(db, cache, &Value::Array(records));
}

fn item_table(table_id: &str, item_rate: &str, item_group: &str) -> Value {
    let header = [
        "gachaTableId",
        "unitEmissionRate",
        "unitStar1EmissionRate",
        "unitStar2EmissionRate",
        "unitStar3EmissionRate",
        "unitStar4EmissionRate",
        "unitStar5EmissionRate",
        "gachaUnitEmissionGroupId",
        "equipmentEmissionRate",
        "equipmentStar1EmissionRate",
        "equipmentStar2EmissionRate",
        "equipmentStar3EmissionRate",
        "equipmentStar4EmissionRate",
        "equipmentStar5EmissionRate",
        "gachaEquipmentEmissionGroupId",
        "itemEmissionRate",
        "gachaItemEmissionGroupId",
        "galleryEmissionRate",
        "galleryStar4EmissionRate",
        "galleryStar5EmissionRate",
        "gachaGalleryEmissionGroupId",
    ];
    let values = [
        table_id, "0", "0", "0", "0", "0", "0", "0", "0", "0", "0", "0", "0", "0", "0", item_rate,
        item_group, "0", "0", "0", "0",
    ];
    Value::Array(vec![
        Value::Array(header.iter().map(|v| Value::from(*v)).collect()),
        Value::Array(values.iter().map(|v| Value::from(*v)).collect()),
    ])
}

fn set_item_reward(db: &Connection, kind: i64, reward_id: i64, amount: i64) {
    store_master(db, "gatm", &item_table("7", "10000", "80"));
    store_master(
        db,
        "gaiem",
        &Value::Array(vec![
            Value::Array(
                [
                    "gachaItemEmissionId",
                    "gachaItemEmissionGroupId",
                    "gachaItemId",
                    "weight",
                    "rateUp",
                ]
                .iter()
                .map(|v| Value::from(*v))
                .collect(),
            ),
            Value::Array(
                ["1", "80", "901", "1", "0"]
                    .iter()
                    .map(|v| Value::from(*v))
                    .collect(),
            ),
        ]),
    );
    store_master(
        db,
        "gaim",
        &Value::Array(vec![
            Value::Array(
                [
                    "gachaItemId",
                    "name",
                    "rewardKind",
                    "rewardId",
                    "rewardAmount",
                ]
                .iter()
                .map(|v| Value::from(*v))
                .collect(),
            ),
            Value::Array(vec![
                Value::from("901"),
                Value::from("synthetic"),
                Value::from(kind),
                Value::from(reward_id),
                Value::from(amount),
            ]),
        ]),
    );
    if kind == 2 {
        store_master(
            db,
            "eqm",
            &Value::Array(vec![
                Value::Array(
                    ["equipmentId", "equipmentKind"]
                        .iter()
                        .map(|v| Value::from(*v))
                        .collect(),
                ),
                Value::Array(vec![Value::from(reward_id.to_string()), Value::from("1")]),
            ]),
        );
    }
}

#[test]
fn exchange_item_grant_is_atomic_and_limit_prevents_second_purchase() {
    let mut db = free_gacha_db(1, 0);
    set_item_reward(&db, 11, 301, 50);
    set_master_value(&db, "gam", "gachaBuyKind", 2);
    set_master_value(&db, "gam", "tenTimesGachaBonusGroupId", 50);
    set_master_value(&db, "gam", "gachaPointId", 5);
    store_master(
        &db,
        "exim",
        &Value::Array(vec![
            Value::Array(vec![
                Value::from("exchangeItemId"),
                Value::from("havingCountLimit"),
            ]),
            Value::Array(vec![Value::from("301"), Value::from("0")]),
        ]),
    );
    store_master(
        &db,
        "gabm",
        &Value::Array(vec![
            Value::Array(
                [
                    "gachaBonusGroupId",
                    "buyCount",
                    "isRandom",
                    "rewardKind",
                    "rewardId",
                    "rewardAmount",
                ]
                .iter()
                .map(|v| Value::from(*v))
                .collect(),
            ),
            Value::Array(
                ["50", "10", "0", "99", "1", "1"]
                    .iter()
                    .map(|v| Value::from(*v))
                    .collect(),
            ),
        ]),
    );
    db.execute_batch("CREATE TABLE player_exchange_items(id INTEGER PRIMARY KEY, player_id INTEGER NOT NULL, exchange_item_id INTEGER NOT NULL, having_count INTEGER NOT NULL, obtained_count INTEGER NOT NULL, UNIQUE(player_id, exchange_item_id)); INSERT INTO player_exchange_items VALUES(1, 1, 301, 25, 40);").unwrap();

    assert!(gacha::buy(&mut db, 1, 9999, false, 1000).is_err());
    let counts = || {
        db.query_row("SELECT having_count, obtained_count FROM player_exchange_items WHERE player_id=1 AND exchange_item_id=301", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).unwrap()
    };
    assert_eq!(counts(), (25, 40));
    assert_eq!(db.query_row("SELECT count(*) FROM player_features WHERE feature IN ('gacha_points','gacha_buy_records')", [], |r| r.get::<_, i64>(0)).unwrap(), 0);

    set_master_value(&db, "gabm", "rewardKind", 11);
    set_master_value(&db, "gabm", "rewardId", 301);
    set_master_value(&db, "gabm", "rewardAmount", 2);
    let result = gacha::buy(&mut db, 1, 9999, false, 1000).unwrap();
    assert_eq!(field(&result, "datas").as_array().unwrap().len(), 10);
    assert_eq!(field(&result, "bonuses").as_array().unwrap().len(), 1);
    assert_eq!(db.query_row("SELECT having_count, obtained_count FROM player_exchange_items WHERE player_id=1 AND exchange_item_id=301", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).unwrap(), (527, 542));
    assert!(gacha::buy(&mut db, 1, 9999, false, 1001).is_err());
    assert_eq!(db.query_row("SELECT having_count, obtained_count FROM player_exchange_items WHERE player_id=1 AND exchange_item_id=301", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).unwrap(), (527, 542));
}

#[test]
#[ignore = "requires AYAKASHI_MASTER_DB (read only)"]
fn real_exchange_item_gacha_reward_is_granted_once_per_draw() {
    let path = std::env::var("AYAKASHI_MASTER_DB").unwrap();
    let source =
        Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut db = free_gacha_db(0, 0);
    set_item_reward(&db, 11, 301, 50);
    for name in ["gaim", "exim"] {
        let bytes: Vec<u8> = source
            .query_row(
                "SELECT records_messagepack FROM master_cache WHERE name=?1",
                [name],
                |r| r.get(0),
            )
            .unwrap();
        db.execute(
            "UPDATE master_cache SET records_messagepack=?2 WHERE name=?1",
            params![name, bytes.clone()],
        )
        .unwrap();
        db.execute("INSERT INTO master_cache(name,records_messagepack) SELECT ?1,?2 WHERE NOT EXISTS (SELECT 1 FROM master_cache WHERE name=?1)", params![name, bytes]).unwrap();
    }
    set_master_value(&db, "gaiem", "gachaItemId", 146);
    let result = gacha::buy(&mut db, 1, 9999, false, 1000).unwrap();
    let row = &field(&result, "datas").as_array().unwrap()[0];
    assert_eq!(
        (
            field(row, "rewardKind").as_i64(),
            field(row, "rewardId").as_i64(),
            field(row, "rewardAmount").as_i64()
        ),
        (Some(11), Some(301), Some(50))
    );
    assert_eq!(db.query_row("SELECT having_count,obtained_count FROM player_exchange_items WHERE player_id=1 AND exchange_item_id=301", [], |r| Ok((r.get::<_,i64>(0)?, r.get::<_,i64>(1)?))).unwrap(), (50,50));
}

#[test]
fn gacha_item_rewards_are_granted_to_their_existing_player_inventories() {
    let mut equipment_db = free_gacha_db(0, 0);
    set_item_reward(&equipment_db, 2, 202, 1);
    let result = gacha::buy(&mut equipment_db, 1, 9999, false, 1000).unwrap();
    assert_eq!(
        field(
            &field(&result, "datas").as_array().unwrap()[0],
            "rewardStatus"
        )
        .as_i64(),
        Some(1)
    );
    assert_eq!(
        equipment_db
            .query_row(
                "SELECT count(*) FROM player_equipments WHERE player_id=1 AND equipment_id='202'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );

    let mut rune_db = free_gacha_db(0, 0);
    set_item_reward(&rune_db, 5, 111, 2);
    gacha::buy(&mut rune_db, 1, 9999, false, 1000).unwrap();
    assert_eq!(
        rune_db
            .query_row(
                "SELECT having_count FROM player_runes WHERE player_id=1 AND rune_id=111",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        2
    );

    for (kind, column) in [(3, "game_money"), (13, "free_stones")] {
        let mut db = free_gacha_db(0, 0);
        set_item_reward(&db, kind, 0, 25);
        gacha::buy(&mut db, 1, 9999, false, 1000).unwrap();
        let value: i64 = db
            .query_row(
                &format!("SELECT {column} FROM players WHERE id=1"),
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(value, if kind == 3 { 525 } else { 725 });
    }

    let mut ticket_db = free_gacha_db(0, 0);
    set_item_reward(&ticket_db, 10, 416, 3);
    gacha::buy(&mut ticket_db, 1, 9999, false, 1000).unwrap();
    let ticket: Vec<u8> = ticket_db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='gacha_tickets'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let tickets = rmpv::decode::read_value(&mut Cursor::new(ticket)).unwrap();
    assert_eq!(
        field(&tickets.as_array().unwrap()[0], "havingCount").as_str(),
        Some("3")
    );
}

#[test]
fn gallery_reward_grants_once_and_reports_duplicate() {
    let mut db = free_gacha_db(0, 0);
    gallery::initialize_schema(&db).unwrap();
    set_item_reward(&db, 20, 601, 1);
    store_master(
        &db,
        "galm",
        &Value::Array(vec![
            Value::Array(vec![Value::from("galleryId")]),
            Value::Array(vec![Value::from("601")]),
        ]),
    );
    for expected in [1, 64] {
        let result = gacha::buy(&mut db, 1, 9999, false, 1000).unwrap();
        let reward = &field(&result, "datas").as_array().unwrap()[0];
        assert_eq!(field(reward, "rewardStatus").as_i64(), Some(expected));
    }
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM player_galleries WHERE player_id=1 AND gallery_id=601",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
}

#[test]
fn invalid_gallery_master_rolls_back_purchase() {
    for ids in [vec![602], vec![601, 601]] {
        let mut db = free_gacha_db(0, 0);
        gallery::initialize_schema(&db).unwrap();
        set_item_reward(&db, 20, 601, 1);
        let mut rows = vec![Value::Array(vec![Value::from("galleryId")])];
        rows.extend(
            ids.into_iter()
                .map(|id| Value::Array(vec![Value::from(id)])),
        );
        store_master(&db, "galm", &Value::Array(rows));
        assert!(gacha::buy(&mut db, 1, 9999, false, 1000).is_err());
        assert_eq!(
            db.query_row("SELECT count(*) FROM player_galleries", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM player_features WHERE feature='gacha_buy_records'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
    }
}

#[test]
fn gallery_emission_rolls_back_when_bonus_grant_fails() {
    let mut db = free_gacha_db(0, 0);
    gallery::initialize_schema(&db).unwrap();
    set_master_value(&db, "gam", "gachaBuyKind", 2);
    set_master_value(&db, "gam", "tenTimesGachaBonusGroupId", 50);
    set_master_value(&db, "gatm", "unitEmissionRate", 0);
    set_master_value(&db, "gatm", "galleryEmissionRate", 10000);
    set_master_value(&db, "gatm", "galleryStar4EmissionRate", 10000);
    set_master_value(&db, "gatm", "gachaGalleryEmissionGroupId", 90);
    store_master(
        &db,
        "galm",
        &Value::Array(vec![
            Value::Array(vec![Value::from("galleryId"), Value::from("rarityId")]),
            Value::Array(vec![Value::from("601"), Value::from("4")]),
        ]),
    );
    store_master(
        &db,
        "ggem",
        &Value::Array(vec![
            Value::Array(vec![
                Value::from("gachaGalleryEmissionGroupId"),
                Value::from("galleryId"),
                Value::from("weight"),
            ]),
            Value::Array(vec![
                Value::from("90"),
                Value::from("601"),
                Value::from("1"),
            ]),
        ]),
    );
    set_master_value(&db, "gam", "tenTimesGachaBonusGroupId", 0);
    let result = gacha::buy(&mut db, 1, 9999, false, 1000).unwrap();
    let rewards = field(&result, "datas").as_array().unwrap();
    assert_eq!(rewards.len(), 10);
    assert_eq!(field(&rewards[0], "rewardStatus").as_i64(), Some(1));
    assert!(rewards[1..]
        .iter()
        .all(|reward| field(reward, "rewardStatus").as_i64() == Some(64)));
    assert_eq!(
        db.query_row("SELECT count(*) FROM player_galleries", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    db.execute("DELETE FROM player_galleries", []).unwrap();
    db.execute(
        "DELETE FROM player_features WHERE feature='gacha_buy_records'",
        [],
    )
    .unwrap();
    set_master_value(&db, "gam", "tenTimesGachaBonusGroupId", 50);
    store_master(
        &db,
        "gabm",
        &Value::Array(vec![
            Value::Array(
                [
                    "gachaBonusGroupId",
                    "buyCount",
                    "isRandom",
                    "rewardKind",
                    "rewardId",
                    "rewardAmount",
                ]
                .iter()
                .map(|v| Value::from(*v))
                .collect(),
            ),
            Value::Array(
                ["50", "10", "0", "99", "1", "1"]
                    .iter()
                    .map(|v| Value::from(*v))
                    .collect(),
            ),
        ]),
    );
    assert!(gacha::buy(&mut db, 1, 9999, false, 1000).is_err());
    assert_eq!(
        db.query_row("SELECT count(*) FROM player_galleries", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM player_features WHERE feature='gacha_buy_records'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[test]
fn duplicate_unit_updates_count_without_adding_or_overwriting_a_unit() {
    let mut db = free_gacha_db(0, 0);
    db.execute("INSERT INTO units VALUES(77,1,101,5)", [])
        .unwrap();
    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    let header = contracts["/api/UnitListFetch"]["fields"]["header"]["fields"]
        .as_array()
        .unwrap();
    let unit_row = header
        .iter()
        .map(|name| match name.as_str().unwrap() {
            "unitUniqueId" => Value::from("77"),
            "ownerUniqueId" => Value::from("1"),
            "unitId" => Value::from("101"),
            "obtainedCount" => Value::from("1"),
            _ => Value::from("0"),
        })
        .collect::<Vec<_>>();
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &Value::Array(vec![Value::Array(unit_row)])).unwrap();
    db.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(1,'max_roster_units',?1)",
        [bytes],
    )
    .unwrap();

    let result = gacha::buy(&mut db, 1, 9999, false, 1000).unwrap();
    assert_eq!(
        field(
            &field(&result, "datas").as_array().unwrap()[0],
            "rewardStatus"
        )
        .as_i64(),
        Some(64)
    );
    let unit: (i64, i64) = db
        .query_row(
            "SELECT count(*), max(level) FROM units WHERE player_id=1 AND unit_id=101",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(unit, (1, 5));

    let state: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='max_roster_units'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let roster = rmpv::decode::read_value(&mut Cursor::new(state)).unwrap();
    let obtained_index = header
        .iter()
        .position(|field| field.as_str() == Some("obtainedCount"))
        .unwrap();
    assert_eq!(
        roster.as_array().unwrap()[0].as_array().unwrap()[obtained_index].as_str(),
        Some("2")
    );
}

#[test]
fn gacha_point_id_grants_one_point_per_draw() {
    let mut db = free_gacha_db(0, 0);
    set_master_value(&db, "gam", "gachaPointId", 45);
    set_master_value(&db, "gam", "gachaBuyKind", 2);
    gacha::buy(&mut db, 1, 9999, false, 1000).unwrap();
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='gacha_points'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let points = rmpv::decode::read_value(&mut Cursor::new(bytes)).unwrap();
    assert_eq!(
        field(&points.as_array().unwrap()[0], "gachaPointId").as_str(),
        Some("45")
    );
    assert_eq!(
        field(&points.as_array().unwrap()[0], "havingCount").as_str(),
        Some("10")
    );
}

#[test]
fn potion_rewards_use_the_existing_ap_and_bp_grant_helpers() {
    for (kind, table) in [(8, "player_ap_potions"), (9, "player_bp_potions")] {
        let mut db = free_gacha_db(0, 0);
        set_item_reward(&db, kind, 1, 2);
        gacha::buy(&mut db, 1, 9999, false, 1000).unwrap();
        let count: i64 = db
            .query_row(
                &format!("SELECT having_count FROM {table} WHERE player_id=1 AND potion_id=1"),
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 2);
    }
}

#[test]
fn pickup_select_persists_parallel_targets_and_fetches_contract_rows() {
    let mut db = free_gacha_db(0, 0);
    let target_kinds = Value::Array(vec![Value::from(1)]);
    let target_ids = Value::Array(vec![Value::from(101)]);
    let response =
        gacha::pickup_select(&mut db, 1, 9999, &target_kinds, &target_ids, 1234).unwrap();
    assert!(response.as_map().unwrap().is_empty());

    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    let fetched = gacha::progress(&db, &contracts, "/api/GachaPickUpFetch", 1).unwrap();
    let data = field(&fetched, "datas").as_array().unwrap();
    assert_eq!(data.len(), 1);
    assert_eq!(field(&fetched, "header").as_array().unwrap().len(), 7);
    assert_eq!(data[0].as_array().unwrap()[2].as_str(), Some("9999"));
    assert_eq!(data[0].as_array().unwrap()[3].as_str(), Some("9999"));
    assert_eq!(data[0].as_array().unwrap()[4].as_str(), Some("1"));
    assert_eq!(data[0].as_array().unwrap()[5].as_str(), Some("101"));
    assert_eq!(data[0].as_array().unwrap()[6].as_str(), Some("1234"));
    assert!(field(
        &gacha::progress(&db, &contracts, "/api/GachaPickUpFetch", 2).unwrap(),
        "datas"
    )
    .as_array()
    .unwrap()
    .is_empty());

    gacha::pickup_select(
        &mut db,
        1,
        9999,
        &Value::Array(Vec::new()),
        &Value::Array(Vec::new()),
        1235,
    )
    .unwrap();
    assert!(field(
        &gacha::progress(&db, &contracts, "/api/GachaPickUpFetch", 1).unwrap(),
        "datas"
    )
    .as_array()
    .unwrap()
    .is_empty());
}

#[test]
fn pickup_select_rejects_mismatched_duplicate_and_unemitted_targets_without_state_changes() {
    let mut db = free_gacha_db(0, 0);
    assert!(gacha::pickup_select(
        &mut db,
        1,
        9999,
        &Value::Array(vec![Value::from(1)]),
        &Value::Array(Vec::new()),
        1000
    )
    .is_err());
    assert!(gacha::pickup_select(
        &mut db,
        1,
        9999,
        &Value::Array(vec![Value::from(1), Value::from(1)]),
        &Value::Array(vec![Value::from(101), Value::from(101)]),
        1000
    )
    .is_err());
    assert!(gacha::pickup_select(
        &mut db,
        1,
        9999,
        &Value::Array(vec![Value::from(2)]),
        &Value::Array(vec![Value::from(999)]),
        1000
    )
    .is_err());
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM player_features WHERE feature='gacha_pickups'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[test]
fn unsupported_reward_rolls_back_prior_draws_and_purchase_state() {
    let mut db = free_gacha_db(0, 0);
    let old_tables = {
        let bytes: Vec<u8> = db
            .query_row(
                "SELECT records_messagepack FROM master_cache WHERE name='gatm'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        rmpv::decode::read_value(&mut Cursor::new(bytes)).unwrap()
    };
    let Value::Array(mut tables) = old_tables else {
        panic!("synthetic table rows")
    };
    let table_header = tables.remove(0);
    let current_unit_table = tables.remove(0);

    set_item_reward(&db, 99, 1, 1);
    let item_table = item_table("8", "10000", "80").as_array().unwrap()[1].clone();
    store_master(
        &db,
        "gatm",
        &Value::Array(vec![table_header, current_unit_table, item_table]),
    );

    let mut gacha = {
        let bytes: Vec<u8> = db
            .query_row(
                "SELECT records_messagepack FROM master_cache WHERE name='gam'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        match rmpv::decode::read_value(&mut Cursor::new(bytes)).unwrap() {
            Value::Array(rows) => rows,
            _ => panic!("synthetic gacha master rows"),
        }
    };
    let fields = gacha[0]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    let Value::Array(row) = &mut gacha[1] else {
        panic!("synthetic gacha master row")
    };
    row[fields.iter().position(|v| v == "gachaBuyKind").unwrap()] = Value::from("2");
    row[fields
        .iter()
        .position(|v| v == "tenTimesLastGachaTableId")
        .unwrap()] = Value::from("8");
    store_master(&db, "gam", &Value::Array(gacha));

    assert!(gacha::buy(&mut db, 1, 9999, false, 1000).is_err());
    assert_eq!(
        db.query_row("SELECT count(*) FROM units WHERE player_id=1", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(db.query_row("SELECT count(*) FROM player_features WHERE player_id=1 AND feature='gacha_buy_records'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}
