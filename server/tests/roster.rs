#[path = "../src/roster.rs"]
mod roster;

use rmpv::Value;
use rusqlite::{params, Connection};

fn pack(value: &Value) -> Vec<u8> {
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, value).unwrap();
    bytes
}

fn insert_master(db: &Connection, name: &str, header: &[&str], rows: &[Vec<&str>]) {
    let rows = std::iter::once(header.iter().map(|value| Value::from(*value)).collect())
        .chain(
            rows.iter()
                .map(|row| row.iter().map(|value| Value::from(*value)).collect()),
        )
        .map(Value::Array)
        .collect();
    db.execute(
        "INSERT INTO master_cache(name,records_messagepack) VALUES(?1,?2)",
        params![name, pack(&Value::Array(rows))],
    )
    .unwrap();
}

fn database() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys=ON;
         CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB);
         CREATE TABLE players(id INTEGER PRIMARY KEY);
         CREATE TABLE units(id INTEGER PRIMARY KEY, player_id INTEGER NOT NULL REFERENCES players(id), unit_id INTEGER NOT NULL, level INTEGER NOT NULL DEFAULT 1);
         CREATE TABLE player_features(player_id INTEGER NOT NULL, feature TEXT NOT NULL, value BLOB, PRIMARY KEY(player_id,feature));
         INSERT INTO players VALUES(1),(2);
         INSERT INTO units(player_id,unit_id,level) VALUES(1,10001,2),(2,10001,4);",
    )
    .unwrap();
    insert_master(
        &db,
        "unm",
        &[
            "unitId",
            "unitRarityId",
            "potentialGroupId",
            "mindGroupId",
            "bondsBloomSettingsId",
        ],
        &[
            vec!["10001", "5", "11", "1110", "7"],
            vec!["10011", "3", "22", "2220", "0"],
            vec!["10021", "5", "11", "0", "7"],
        ],
    );
    insert_master(
        &db,
        "unrm",
        &["unitRarityId", "maxUnitLevelId"],
        &[vec!["3", "80"], vec!["5", "100"]],
    );
    insert_master(
        &db,
        "unlm",
        &["unitLevelId", "needTotalExperience"],
        &[vec!["1", "0"], vec!["80", "1000"], vec!["100", "5000"]],
    );
    insert_master(
        &db,
        "reblm",
        &["bondsLevel", "needTotalExperience"],
        &[vec!["1", "0"], vec!["50", "10000000"]],
    );
    insert_master(
        &db,
        "spg",
        &["unitId", "spiritGrade"],
        &[vec!["10001", "1"], vec!["10001", "3"], vec!["10011", "2"]],
    );
    insert_master(
        &db,
        "mdm",
        &["mindGroupId", "grade"],
        &[vec!["1110", "1"], vec!["1110", "6"], vec!["2220", "4"]],
    );
    insert_master(
        &db,
        "popm",
        &["potentialGroupId", "potentialNodeId"],
        &[vec!["11", "900"], vec!["11", "901"], vec!["22", "902"]],
    );
    insert_master(
        &db,
        "bbsm",
        &["settingsId", "needExperience"],
        &[vec!["7", "5000000"]],
    );
    db
}

fn field<'a>(value: &'a Value, key: &str) -> &'a Value {
    &value
        .as_map()
        .unwrap()
        .iter()
        .find(|(name, _)| name.as_str() == Some(key))
        .unwrap()
        .1
}

#[test]
fn provisions_full_master_defined_growth_idempotently_and_per_player() {
    let mut db = database();
    assert_eq!(roster::provision(&mut db, 1).unwrap(), 2);
    assert_eq!(roster::provision(&mut db, 1).unwrap(), 0);

    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    let units = roster::build(&db, &contracts, "/api/UnitListFetch", 1).unwrap();
    let rows = field(&units, "datas").as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].as_array().unwrap()[3].as_str(), Some("100"));
    assert_eq!(rows[0].as_array().unwrap()[4].as_str(), Some("5000"));
    assert_eq!(rows[0].as_array().unwrap()[5].as_str(), Some("5")); // Assumed cap, see roster.rs.
    assert_eq!(rows[0].as_array().unwrap()[8].as_str(), Some("3"));
    assert_eq!(rows[0].as_array().unwrap()[9].as_str(), Some("50"));
    assert_eq!(rows[0].as_array().unwrap()[10].as_str(), Some("10000000"));
    assert_eq!(rows[0].as_array().unwrap()[12].as_str(), Some("6"));
    assert_eq!(rows[1].as_array().unwrap()[3].as_str(), Some("80"));
    assert_eq!(rows[1].as_array().unwrap()[8].as_str(), Some("2"));
    assert_eq!(rows[1].as_array().unwrap()[12].as_str(), Some("4"));

    let potentials = roster::build(&db, &contracts, "/api/PotentialOpenListFetch", 1).unwrap();
    let nodes: Vec<_> = field(&potentials, "datas")
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row.as_array().unwrap()[2].as_str().unwrap())
        .collect();
    assert_eq!(nodes, vec!["900", "901", "902", "900", "901"]);

    let blooms = roster::build(&db, &contracts, "/api/BondsBloomProgressFetch", 1).unwrap();
    let blooms = field(&blooms, "datas").as_array().unwrap();
    assert_eq!(blooms.len(), 2);
    assert_eq!(blooms[0].as_array().unwrap()[3].as_str(), Some("5000000"));
    assert_eq!(blooms[0].as_array().unwrap()[4].as_str(), Some("1"));
    assert!(field(
        &roster::build(&db, &contracts, "/api/PotentialOpenListFetch", 2).unwrap(),
        "datas"
    )
    .as_array()
    .unwrap()
    .is_empty());

    let other_player_level: i64 = db
        .query_row("SELECT level FROM units WHERE player_id=2", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(other_player_level, 4);
}

#[test]
fn rejects_invalid_player_malformed_master_and_unknown_endpoint_without_partial_writes() {
    let mut db = database();
    assert!(roster::provision(&mut db, 0).is_err());
    db.execute(
        "UPDATE master_cache SET records_messagepack=?1 WHERE name='unm'",
        [pack(&Value::Array(vec![
            Value::Array(vec![Value::from("unitId")]),
            Value::Array(vec![Value::from("10011")]),
        ]))],
    )
    .unwrap();
    assert!(roster::provision(&mut db, 1).is_err());
    let count: i64 = db
        .query_row("SELECT count(*) FROM units WHERE player_id=1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 1);
    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    assert!(roster::build(&db, &contracts, "/api/UnknownFetch", 1).is_err());
}
