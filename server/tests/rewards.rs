#[path = "../src/items.rs"]
mod items;
#[path = "../src/rewards.rs"]
mod rewards;

use rewards::{grant, grant_shop_goods, Reward};
use rmpv::Value;
use rusqlite::Connection;

fn master(db: &Connection, name: &str, header: &[&str], rows: &[&[&str]]) {
    let values = std::iter::once(header)
        .chain(rows.iter().copied())
        .map(|row| Value::Array(row.iter().map(|v| Value::from(*v)).collect()))
        .collect();
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &Value::Array(values)).unwrap();
    db.execute(
        "INSERT INTO master_cache(name,records_messagepack) VALUES(?1,?2)",
        rusqlite::params![name, bytes],
    )
    .unwrap();
}

fn database() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY, ap INTEGER NOT NULL DEFAULT 0, game_money INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB NOT NULL);
         CREATE TABLE units(id INTEGER PRIMARY KEY AUTOINCREMENT, player_id INTEGER NOT NULL, unit_id INTEGER NOT NULL, level INTEGER NOT NULL, UNIQUE(player_id,unit_id));
         CREATE TABLE player_features(player_id INTEGER NOT NULL, feature TEXT NOT NULL, value BLOB NOT NULL, PRIMARY KEY(player_id,feature));
         INSERT INTO players(id) VALUES(1);",
    ).unwrap();
    master(&db, "unm", &["unitId"], &[&["101"]]);
    master(
        &db,
        "exim",
        &["exchangeItemId", "havingCountLimit"],
        &[&["201", "999"]],
    );
    master(&db, "galm", &["galleryId"], &[&["301"]]);
    master(
        &db,
        "appm",
        &["apPotionId", "recoveryAp"],
        &[&["401", "10"]],
    );
    master(
        &db,
        "bppm",
        &["bpPotionId", "recoveryBp"],
        &[&["501", "10"]],
    );
    master(
        &db,
        "shgm",
        &[
            "shopGoodsId",
            "rewardKind",
            "rewardId",
            "rewardAmount",
            "priceKind",
            "priceId",
            "priceAmount",
        ],
        &[&["601", "11", "201", "3", "68", "999", "100000"]],
    );
    db
}

#[test]
fn limit_break_item_is_granted_and_failures_roll_back() {
    let mut db = database();
    master(&db, "libim", &["limitBreakItemId"], &[&["65"]]);
    grant(
        &mut db,
        1,
        &[Reward {
            kind: 16,
            id: 65,
            amount: 1,
        }],
    )
    .unwrap();
    let count: i64 = db.query_row(
        "SELECT having_count FROM player_limit_break_items WHERE player_id=1 AND limit_break_item_id=65",
        [], |r| r.get(0),
    ).unwrap();
    assert_eq!(count, 1);
    assert!(grant(
        &mut db,
        1,
        &[
            Reward {
                kind: 16,
                id: 65,
                amount: 1
            },
            Reward {
                kind: 16,
                id: 999,
                amount: 1
            },
        ]
    )
    .is_err());
    let count: i64 = db.query_row(
        "SELECT having_count FROM player_limit_break_items WHERE player_id=1 AND limit_break_item_id=65",
        [], |r| r.get(0),
    ).unwrap();
    assert_eq!(count, 1);
}

#[test]
fn duplicate_owned_unit_without_saved_roster_increments_obtained_count() {
    let mut db = database();
    db.execute(
        "INSERT INTO units(id,player_id,unit_id,level) VALUES(77,1,101,5)",
        [],
    )
    .unwrap();
    rewards::grant(
        &mut db,
        1,
        &[rewards::Reward {
            kind: 1,
            id: 101,
            amount: 2,
        }],
    )
    .unwrap();
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='max_roster_units'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let value = rmpv::decode::read_value(&mut std::io::Cursor::new(bytes)).unwrap();
    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    let header = contracts["/api/UnitListFetch"]["fields"]["header"]["fields"]
        .as_array()
        .unwrap();
    let column = |name: &str| {
        header
            .iter()
            .position(|v| v.as_str() == Some(name))
            .unwrap()
    };
    let rows = value.as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let row = rows[0].as_array().unwrap();
    assert_eq!(row[column("unitUniqueId")].as_str(), Some("77"));
    assert_eq!(row[column("unitLevelId")].as_str(), Some("5"));
    assert_eq!(row[column("obtainedCount")].as_str(), Some("3"));
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM units WHERE player_id=1 AND unit_id=101",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    rewards::grant(
        &mut db,
        1,
        &[rewards::Reward {
            kind: 1,
            id: 101,
            amount: 1,
        }],
    )
    .unwrap();
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='max_roster_units'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let value = rmpv::decode::read_value(&mut std::io::Cursor::new(bytes)).unwrap();
    assert_eq!(
        value.as_array().unwrap()[0].as_array().unwrap()[column("obtainedCount")].as_str(),
        Some("4")
    );
    assert!(rewards::grant(
        &mut db,
        1,
        &[
            rewards::Reward {
                kind: 1,
                id: 101,
                amount: 1
            },
            rewards::Reward {
                kind: 99,
                id: 1,
                amount: 1
            }
        ]
    )
    .is_err());
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=1 AND feature='max_roster_units'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let value = rmpv::decode::read_value(&mut std::io::Cursor::new(bytes)).unwrap();
    assert_eq!(
        value.as_array().unwrap()[0].as_array().unwrap()[column("obtainedCount")].as_str(),
        Some("4")
    );
}

#[test]
fn grants_supported_kinds_and_repeat_calls_add_without_replaying_saved_results() {
    let mut db = database();
    let rewards = [
        Reward {
            kind: 1,
            id: 101,
            amount: 1,
        },
        Reward {
            kind: 11,
            id: 201,
            amount: 4,
        },
        Reward {
            kind: 20,
            id: 301,
            amount: 1,
        },
        Reward {
            kind: 8,
            id: 401,
            amount: 2,
        },
        Reward {
            kind: 9,
            id: 501,
            amount: 3,
        },
    ];
    grant(&mut db, 1, &rewards).unwrap();
    grant(
        &mut db,
        1,
        &[Reward {
            kind: 11,
            id: 201,
            amount: 2,
        }],
    )
    .unwrap();
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM units WHERE player_id=1 AND unit_id=101",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    assert_eq!(db.query_row("SELECT having_count FROM player_exchange_items WHERE player_id=1 AND exchange_item_id=201", [], |r| r.get::<_, i64>(0)).unwrap(), 6);
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM player_galleries WHERE player_id=1 AND gallery_id=301",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    assert_eq!(
        db.query_row(
            "SELECT having_count FROM player_ap_potions WHERE player_id=1 AND potion_id=401",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        2
    );
    assert_eq!(
        db.query_row(
            "SELECT having_count FROM player_bp_potions WHERE player_id=1 AND potion_id=501",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        3
    );
}

#[test]
fn local_shop_reward_uses_shgm_and_does_not_charge_its_price() {
    let mut db = database();
    grant_shop_goods(&mut db, 1, 601, 2).unwrap();
    assert_eq!(db.query_row("SELECT having_count FROM player_exchange_items WHERE player_id=1 AND exchange_item_id=201", [], |r| r.get::<_, i64>(0)).unwrap(), 6);
    assert_eq!(
        db.query_row("SELECT game_money FROM players WHERE id=1", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn unknown_kind_rolls_back_prior_grants_and_keeps_existing_ownership() {
    let mut db = database();
    grant(
        &mut db,
        1,
        &[Reward {
            kind: 11,
            id: 201,
            amount: 5,
        }],
    )
    .unwrap();
    let result = grant(
        &mut db,
        1,
        &[
            Reward {
                kind: 11,
                id: 201,
                amount: 2,
            },
            Reward {
                kind: 8,
                id: 401,
                amount: 1,
            },
            Reward {
                kind: 999,
                id: 1,
                amount: 1,
            },
        ],
    );
    assert!(result.is_err());
    assert_eq!(db.query_row("SELECT having_count FROM player_exchange_items WHERE player_id=1 AND exchange_item_id=201", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM player_ap_potions WHERE player_id=1",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[test]
fn caller_rollback_reverts_all_grants_and_other_transaction_changes() {
    let mut db = database();
    items::initialize_schema(&db).unwrap();
    db.execute_batch(
        "CREATE TABLE player_exchange_items(
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             player_id INTEGER NOT NULL REFERENCES players(id),
             exchange_item_id INTEGER NOT NULL,
             having_count INTEGER NOT NULL,
             obtained_count INTEGER NOT NULL,
             UNIQUE(player_id,exchange_item_id)
         );
         CREATE TABLE player_galleries(
             gallery_unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
             player_id INTEGER NOT NULL REFERENCES players(id),
             gallery_id INTEGER NOT NULL,
             UNIQUE(player_id,gallery_id)
         );",
    )
    .unwrap();

    let tx = db.transaction().unwrap();
    tx.execute("UPDATE players SET game_money=123 WHERE id=1", [])
        .unwrap();
    rewards::grant_in_transaction(
        &tx,
        1,
        &[
            Reward {
                kind: 1,
                id: 101,
                amount: 1,
            },
            Reward {
                kind: 11,
                id: 201,
                amount: 4,
            },
            Reward {
                kind: 20,
                id: 301,
                amount: 1,
            },
            Reward {
                kind: 8,
                id: 401,
                amount: 2,
            },
            Reward {
                kind: 9,
                id: 501,
                amount: 3,
            },
        ],
    )
    .unwrap();
    tx.rollback().unwrap();

    assert_eq!(
        db.query_row("SELECT game_money FROM players WHERE id=1", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    for table in [
        "units",
        "player_exchange_items",
        "player_galleries",
        "player_ap_potions",
        "player_bp_potions",
    ] {
        let count: i64 = db
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0, "rollback left rows in {table}");
    }
}
