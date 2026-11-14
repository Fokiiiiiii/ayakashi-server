use ayakashi_re::equipment;
use rmpv::{encode::write_value, Value};
use rusqlite::{params, Connection};

fn setup() -> (Connection, serde_json::Value) {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB NOT NULL);
         INSERT INTO players VALUES (1),(2);",
    )
    .unwrap();
    let tx = db.transaction().unwrap();
    equipment::initialize_schema(&tx).unwrap();
    equipment::initialize_schema(&tx).unwrap();
    tx.commit().unwrap();
    let master = Value::Array(vec![
        Value::Array(vec![
            Value::from("equipmentKind"),
            Value::from("equipmentId"),
            Value::from("equipmentResourceId"),
        ]),
        Value::Array(vec![
            Value::from("1"),
            Value::from("1110001"),
            Value::from("1"),
        ]),
        Value::Array(vec![
            Value::from("2"),
            Value::from("2110001"),
            Value::from("2"),
        ]),
    ]);
    let mut packed = Vec::new();
    write_value(&mut packed, &master).unwrap();
    db.execute(
        "INSERT INTO master_cache(name, records_messagepack) VALUES('eqm', ?1)",
        [packed],
    )
    .unwrap();
    let contracts = serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    (db, contracts)
}

fn field<'a>(value: &'a Value, name: &str) -> &'a Value {
    value
        .as_map()
        .unwrap()
        .iter()
        .find(|(key, _)| key.as_str() == Some(name))
        .map(|(_, value)| value)
        .unwrap()
}

fn strings(value: &Value) -> Vec<Option<&str>> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(Value::as_str)
        .collect()
}

#[test]
fn equipment_and_enchantments_are_database_driven_and_owner_scoped() {
    let (db, contracts) = setup();
    for row in [
        (1, "9001", "1110001", "1001"),
        (1, "9002", "2110001", "1002"),
        (2, "9999", "1110001", "1003"),
    ] {
        db.execute(
            "INSERT INTO player_equipments VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                row.0,
                row.1,
                row.2,
                row.3,
                "25",
                "2",
                "0",
                "1",
                "7001",
                "1700000000"
            ],
        )
        .unwrap();
    }
    for row in [
        (1, "7001", "3", "101", "102", "0", "0", "0", "1", "0"),
        (2, "7002", "4", "201", "0", "0", "0", "0", "2", "0"),
    ] {
        db.execute(
            "INSERT INTO player_enchantments VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![row.0, row.1, row.2, row.3, row.4, row.5, row.6, row.7, row.8, row.9],
        )
        .unwrap();
    }

    let response = equipment::build(&db, &contracts, 1).unwrap();
    assert_eq!(
        strings(field(&response, "header")),
        vec![
            Some("equipmentUniqueId"),
            Some("ownerUniqueId"),
            Some("equipmentId"),
            Some("equipmentLevelId"),
            Some("experience"),
            Some("limitBreakCount"),
            Some("locking"),
            Some("obtainedNumber"),
            Some("forgingEnchantUniqueId"),
            Some("acquiredTime"),
        ]
    );
    assert_eq!(
        field(&response, "weaponDatas").as_array().unwrap()[0],
        Value::Array(
            [
                "9001",
                "1",
                "1110001",
                "1001",
                "25",
                "2",
                "0",
                "1",
                "7001",
                "1700000000"
            ]
            .into_iter()
            .map(Value::from)
            .collect()
        )
    );
    assert_eq!(
        field(&response, "armorDatas").as_array().unwrap()[0],
        Value::Array(
            [
                "9002",
                "1",
                "2110001",
                "1002",
                "25",
                "2",
                "0",
                "1",
                "7001",
                "1700000000"
            ]
            .into_iter()
            .map(Value::from)
            .collect()
        )
    );
    assert_eq!(
        strings(field(&response, "enchantHeader")),
        vec![
            Some("enchantUniqueId"),
            Some("ownerUniqueId"),
            Some("recipeRarityId"),
            Some("skillId1"),
            Some("skillId2"),
            Some("skillId3"),
            Some("skillId4"),
            Some("skillId5"),
            Some("enchantableTarget"),
            Some("originRecipeTransferUniqueId"),
        ]
    );
    assert_eq!(
        field(&response, "enchantDatas").as_array().unwrap(),
        &[Value::Array(
            ["7001", "1", "3", "101", "102", "0", "0", "0", "1", "0"]
                .into_iter()
                .map(Value::from)
                .collect()
        )]
    );
}

#[test]
fn invalid_owner_and_mismatched_contract_are_rejected() {
    let (db, mut contracts) = setup();
    assert!(equipment::build(&db, &contracts, 0).is_err());
    contracts["/api/EquipmentListFetch"]["fields"]["header"]["fields"][0] =
        serde_json::Value::String("wrong".into());
    assert!(equipment::build(&db, &contracts, 1).is_err());
}

#[test]
fn missing_or_unsupported_equipment_master_rows_fail_closed() {
    let (db, contracts) = setup();
    db.execute(
        "INSERT INTO player_equipments VALUES(1,'9001','missing','1001','0','0','0','1','0','0')",
        [],
    )
    .unwrap();
    assert!(equipment::build(&db, &contracts, 1).is_err());

    let (db, contracts) = setup();
    let master = Value::Array(vec![
        Value::Array(vec![
            Value::from("equipmentId"),
            Value::from("equipmentKind"),
        ]),
        Value::Array(vec![Value::from("9990001"), Value::from("3")]),
    ]);
    let mut packed = Vec::new();
    write_value(&mut packed, &master).unwrap();
    db.execute(
        "UPDATE master_cache SET records_messagepack=?1 WHERE name='eqm'",
        [packed],
    )
    .unwrap();
    db.execute(
        "INSERT INTO player_equipments VALUES(1,'9001','9990001','1001','0','0','0','1','0','0')",
        [],
    )
    .unwrap();
    assert!(equipment::build(&db, &contracts, 1).is_err());
}

#[test]
fn initialized_schema_builds_empty_contract_response() {
    let (db, contracts) = setup();
    let response = equipment::build(&db, &contracts, 1).unwrap();

    assert_eq!(
        response
            .as_map()
            .unwrap()
            .iter()
            .map(|(key, _)| key.as_str().unwrap())
            .collect::<Vec<_>>(),
        vec![
            "header",
            "weaponDatas",
            "armorDatas",
            "enchantHeader",
            "enchantDatas",
        ]
    );
    assert_eq!(field(&response, "header").as_array().unwrap().len(), 10);
    assert_eq!(
        field(&response, "enchantHeader").as_array().unwrap().len(),
        10
    );
    for key in ["weaponDatas", "armorDatas", "enchantDatas"] {
        assert!(field(&response, key).as_array().unwrap().is_empty());
    }
}

#[test]
fn lock_change_decodes_personal_id_and_only_updates_owned_equipment() {
    let (mut db, contracts) = setup();
    for (player, equipment_id) in [(1, "1110001"), (2, "2110001")] {
        db.execute(
            "INSERT INTO player_equipments VALUES(?1,'9001',?2,'1','0','0','0','1','0','100')",
            params![player, equipment_id],
        )
        .unwrap();
    }

    let weapon_personal_id = (1_i64 << 32) | 9001;
    let armor_personal_id = (2_i64 << 32) | 9001;
    equipment::change_locking(&mut db, 1, weapon_personal_id, true).unwrap();
    assert!(equipment::change_locking(&mut db, 1, armor_personal_id, false).is_err());
    assert!(equipment::change_locking(&mut db, 2, weapon_personal_id, true).is_err());

    let player_one = equipment::build(&db, &contracts, 1).unwrap();
    assert_eq!(
        field(&player_one, "weaponDatas").as_array().unwrap()[0][6].as_str(),
        Some("1")
    );
    let player_two = equipment::build(&db, &contracts, 2).unwrap();
    assert_eq!(
        field(&player_two, "armorDatas").as_array().unwrap()[0][6].as_str(),
        Some("0")
    );

    equipment::change_locking(&mut db, 2, armor_personal_id, true).unwrap();
    let player_two = equipment::build(&db, &contracts, 2).unwrap();
    assert_eq!(
        field(&player_two, "armorDatas").as_array().unwrap()[0][6].as_str(),
        Some("1")
    );
    assert!(equipment::change_locking(&mut db, 0, weapon_personal_id, false).is_err());
    assert!(equipment::change_locking(&mut db, 1, 0, false).is_err());
    assert!(equipment::change_locking(&mut db, 1, (3_i64 << 32) | 9001, false).is_err());
    assert!(equipment::change_locking(
        &mut db,
        1,
        (1_i64 << 32) | (i64::from(i32::MAX) + 1),
        false
    )
    .is_err());
}
