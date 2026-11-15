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
    let material_master = Value::Array(vec![
        Value::Array(vec![
            Value::from("materialId"),
            Value::from("resourceId"),
            Value::from("equipmentKind"),
            Value::from("detailKind"),
            Value::from("materialKind"),
        ]),
        Value::Array(vec![
            Value::from("101"),
            Value::from("319"),
            Value::from("1"),
            Value::from("0"),
            Value::from("4"),
        ]),
        Value::Array(vec![
            Value::from("201"),
            Value::from("90"),
            Value::from("1"),
            Value::from("0"),
            Value::from("3"),
        ]),
    ]);
    let mut packed = Vec::new();
    write_value(&mut packed, &material_master).unwrap();
    db.execute(
        "INSERT INTO master_cache(name, records_messagepack) VALUES('eqmm', ?1)",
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

#[test]
fn equipment_and_rune_rewards_are_saved_and_fetchable_per_player() {
    let (mut db, contracts) = setup();
    db.execute(
        "INSERT INTO player_equipments VALUES(2,'9001','2110001','1001','0','0','0','1','0','100')",
        [],
    )
    .unwrap();
    let tx = db.transaction().unwrap();
    equipment::grant_equipment(&tx, 1, 1110001, 2).unwrap();
    equipment::grant_equipment(&tx, 2, 2110001, 1).unwrap();
    equipment::grant_rune(&tx, 1, 501, 2).unwrap();
    equipment::grant_rune(&tx, 1, 501, 3).unwrap();
    equipment::grant_rune(&tx, 2, 501, 7).unwrap();
    tx.commit().unwrap();

    let equipment = equipment::build(&db, &contracts, 1).unwrap();
    let weapons = field(&equipment, "weaponDatas").as_array().unwrap();
    assert_eq!(weapons.len(), 2);
    assert_ne!(weapons[0][0], weapons[1][0]);
    assert!(weapons
        .iter()
        .all(|row| row[0].as_str().unwrap().parse::<i64>().unwrap() > 9001));
    assert!(weapons.iter().all(|row| row[2].as_str() == Some("1110001")));
    let mut equipment_ids = db
        .prepare(
            "SELECT equipment_unique_id FROM player_equipments WHERE equipment_unique_id!='9001'",
        )
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    equipment_ids.sort_unstable();
    assert_eq!(equipment_ids.len(), 3);
    assert!(equipment_ids.windows(2).all(|pair| pair[0] != pair[1]));

    let runes = equipment::build_rune_list(&db, &contracts, 1).unwrap();
    assert_eq!(
        strings(field(&runes, "header")),
        vec![
            Some("runeUniqueId"),
            Some("ownerUniqueId"),
            Some("runeId"),
            Some("havingCount")
        ]
    );
    assert_eq!(
        field(&runes, "datas").as_array().unwrap(),
        &[Value::Array(
            ["1", "1", "501", "5"]
                .into_iter()
                .map(Value::from)
                .collect()
        )]
    );
    let other_player = equipment::build_rune_list(&db, &contracts, 2).unwrap();
    assert_eq!(
        field(&other_player, "datas").as_array().unwrap()[0][3].as_str(),
        Some("7")
    );
}

#[test]
fn equipment_materials_are_master_validated_and_owner_scoped() {
    let (mut db, contracts) = setup();
    let tx = db.transaction().unwrap();
    equipment::grant_material(&tx, 1, 101, 3).unwrap();
    equipment::grant_material(&tx, 1, 101, 2).unwrap();
    equipment::grant_material(&tx, 2, 101, 7).unwrap();
    assert!(equipment::grant_material(&tx, 1, 999_999, 1).is_err());
    assert!(equipment::grant_material(&tx, 1, 101, i64::MAX).is_err());
    tx.commit().unwrap();

    let materials = equipment::build_material_list(&db, &contracts, 1).unwrap();
    assert_eq!(
        strings(field(&materials, "header")),
        vec![
            Some("materialUniqueId"),
            Some("ownerUniqueId"),
            Some("materialId"),
            Some("havingCount"),
        ]
    );
    assert_eq!(
        field(&materials, "datas").as_array().unwrap(),
        &[Value::Array(
            ["1", "1", "101", "5"]
                .into_iter()
                .map(Value::from)
                .collect()
        )]
    );
    let other_player = equipment::build_material_list(&db, &contracts, 2).unwrap();
    assert_eq!(
        field(&other_player, "datas").as_array().unwrap()[0][3].as_str(),
        Some("7")
    );
}

#[test]
fn equipment_material_list_rejects_invalid_owner_contract_and_master_rows() {
    let (db, mut contracts) = setup();
    assert!(equipment::build_material_list(&db, &contracts, 0).is_err());
    contracts["/api/EquipmentMaterialListFetch"]["fields"]["header"]["fields"][0] =
        serde_json::Value::String("wrong".into());
    assert!(equipment::build_material_list(&db, &contracts, 1).is_err());

    let (db, contracts) = setup();
    db.execute(
        "INSERT INTO player_equipment_materials(player_id,material_id,having_count)
         VALUES(1,999999,1)",
        [],
    )
    .unwrap();
    assert!(equipment::build_material_list(&db, &contracts, 1).is_err());
}

#[test]
fn invalid_equipment_and_rune_rewards_are_rejected_without_partial_writes() {
    let (mut db, _) = setup();
    let tx = db.transaction().unwrap();
    assert!(equipment::grant_equipment(&tx, 0, 1110001, 1).is_err());
    assert!(equipment::grant_equipment(&tx, 1, 0, 1).is_err());
    assert!(equipment::grant_equipment(&tx, 1, 1110001, 0).is_err());
    assert!(equipment::grant_rune(&tx, 1, 0, 1).is_err());
    assert!(equipment::grant_rune(&tx, 1, 501, 0).is_err());
    assert!(equipment::grant_rune(&tx, 99, 501, 1).is_err());
    tx.commit().unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM player_equipments", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM player_runes", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn rune_reward_overflow_does_not_change_the_aggregate() {
    let (mut db, _) = setup();
    let tx = db.transaction().unwrap();
    equipment::grant_rune(&tx, 1, 501, i64::MAX).unwrap();
    assert!(equipment::grant_rune(&tx, 1, 501, 1).is_err());
    assert_eq!(
        tx.query_row(
            "SELECT having_count FROM player_runes WHERE player_id=1 AND rune_id=501",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        i64::MAX
    );
}
