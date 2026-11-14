use ayakashi_re::{equipment, roster};
use rusqlite::{Connection, OpenFlags};

fn database_with_read_only_master() -> Connection {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(":memory:", flags).unwrap();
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
         CREATE TABLE players(id INTEGER PRIMARY KEY);
         CREATE TABLE units(
             id INTEGER PRIMARY KEY,
             player_id INTEGER NOT NULL REFERENCES players(id),
             unit_id INTEGER NOT NULL,
             level INTEGER NOT NULL DEFAULT 1
         );
         CREATE TABLE player_features(
             player_id INTEGER NOT NULL,
             feature TEXT NOT NULL,
             value BLOB,
             PRIMARY KEY(player_id, feature)
         );
         INSERT INTO players VALUES(1);
         PRAGMA foreign_keys=ON;",
    )
    .unwrap();
    db
}

#[test]
#[ignore = "requires local data/ayakashi-private.sqlite; attached read-only"]
fn real_master_drives_roster_and_equipment_for_synthetic_player() {
    let mut db = database_with_read_only_master();
    let inserted_units = roster::provision(&mut db, 1).unwrap();
    assert!(inserted_units > 0);

    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    let roster = roster::build(&db, &contracts, "/api/UnitListFetch", 1).unwrap();
    let units = roster["datas"].as_array().unwrap();
    assert!(!units.is_empty());
    assert!(units
        .iter()
        .all(|row| row.as_array().unwrap()[1].as_str() == Some("1")));

    equipment::initialize_schema(&db).unwrap();
    db.execute(
        "INSERT INTO player_equipments(
            player_id,equipment_unique_id,equipment_id,equipment_level_id,experience,
            limit_break_count,locking,obtained_number,forging_enchant_unique_id,acquired_time
         ) VALUES(1,'real-master-equipment','1110001','1','0','0','0','1','0','100')",
        [],
    )
    .unwrap();
    let equipment = equipment::build(&db, &contracts, 1).unwrap();
    let weapons = equipment["weaponDatas"].as_array().unwrap();
    assert_eq!(weapons.len(), 1);
    assert_eq!(weapons[0][0].as_str(), Some("real-master-equipment"));
    assert_eq!(weapons[0][1].as_str(), Some("1"));
    assert_eq!(weapons[0][2].as_str(), Some("1110001"));
    assert!(equipment["armorDatas"].as_array().unwrap().is_empty());
}
