use ayakashi_re::tower_extra;
use rmpv::Value;
use rusqlite::{params, Connection};

fn setup() -> (Connection, serde_json::Value) {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY);
        CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB);
        INSERT INTO players VALUES(1),(2);",
    )
    .unwrap();
    let master = Value::Array(vec![
        Value::Array(
            [
                "towerQuestSeasonId",
                "towerNormalGroupId",
                "towerAnotherGroupId",
                "openStartTime",
                "openEndTime",
            ]
            .into_iter()
            .map(Value::from)
            .collect(),
        ),
        Value::Array(vec![
            Value::from("1"),
            Value::from("101"),
            Value::from("0"),
            Value::from(100),
            Value::from(200),
        ]),
    ]);
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &master).unwrap();
    db.execute("INSERT INTO master_cache VALUES('tqsm',?1)", [bytes])
        .unwrap();
    (
        db,
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap(),
    )
}

const PATH: &str = "/api/TowerQuestSeasonProgressFetch";

#[test]
fn entry_persists_season_and_fetch_is_owner_scoped() {
    let (mut db, contracts) = setup();
    assert!(
        tower_extra::progress_fetch(&db, &contracts, 1, PATH).unwrap()["datas"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    tower_extra::entry(&mut db, 1, 1, 100).unwrap();
    let result = tower_extra::progress_fetch(&db, &contracts, 1, PATH).unwrap();
    let rows = result["datas"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0],
        Value::Array(vec![
            1.into(),
            1.into(),
            1.into(),
            0.into(),
            "".into(),
            "".into(),
            "".into(),
            false.into(),
            false.into()
        ])
    );
    assert!(
        tower_extra::progress_fetch(&db, &contracts, 2, PATH).unwrap()["datas"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    db.execute(
        "UPDATE tower_season_progress SET clear_floor_count=2 WHERE owner_id=1",
        [],
    )
    .unwrap();
    tower_extra::entry(&mut db, 1, 1, 200).unwrap();
    assert_eq!(
        tower_extra::progress_fetch(&db, &contracts, 1, PATH).unwrap()["datas"][0][3],
        Value::from(2)
    );
}

#[test]
fn entry_rejects_missing_closed_and_ambiguous_master_without_creating_progress() {
    let (mut db, contracts) = setup();
    for (owner, season, now) in [
        (0, 1, 150),
        (1, 0, 150),
        (1, 1, 99),
        (1, 1, 201),
        (1, 2, 150),
        (9, 1, 150),
    ] {
        assert!(tower_extra::entry(&mut db, owner, season, now).is_err());
    }
    assert!(
        tower_extra::progress_fetch(&db, &contracts, 1, PATH).unwrap()["datas"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let master = Value::Array(vec![
        Value::Array(
            ["towerQuestSeasonId", "openStartTime", "openEndTime"]
                .into_iter()
                .map(Value::from)
                .collect(),
        ),
        Value::Array(vec![1.into(), 100.into(), 200.into()]),
        Value::Array(vec![1.into(), 100.into(), 200.into()]),
    ]);
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &master).unwrap();
    db.execute(
        "UPDATE master_cache SET records_messagepack=?1 WHERE name='tqsm'",
        params![bytes],
    )
    .unwrap();
    assert!(tower_extra::entry(&mut db, 1, 1, 150).is_err());
}

#[test]
fn unsupported_fetch_and_invalid_contract_are_rejected() {
    let (db, mut contracts) = setup();
    assert!(tower_extra::progress_fetch(&db, &contracts, 0, PATH).is_err());
    assert!(
        tower_extra::progress_fetch(&db, &contracts, 1, "/api/TowerQuestNormalProgressFetch")
            .is_err()
    );
    contracts[PATH]["fields"]["header"]["fields"][0] = serde_json::Value::from("wrong");
    assert!(tower_extra::progress_fetch(&db, &contracts, 1, PATH).is_err());
}
