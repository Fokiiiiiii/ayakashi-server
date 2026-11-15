#[path = "../src/party.rs"]
mod party;

use rmpv::Value;
use rusqlite::Connection;
use serde_json::json;

const HEADER: [&str; 26] = [
    "partyUniqueId",
    "ownerUniqueId",
    "partyCategory",
    "name",
    "unitUniqueId1",
    "weaponEquipmentUniqueId1",
    "armorEquipmentUniqueId1",
    "unitUniqueId2",
    "weaponEquipmentUniqueId2",
    "armorEquipmentUniqueId2",
    "unitUniqueId3",
    "weaponEquipmentUniqueId3",
    "armorEquipmentUniqueId3",
    "unitUniqueId4",
    "weaponEquipmentUniqueId4",
    "armorEquipmentUniqueId4",
    "unitUniqueId5",
    "weaponEquipmentUniqueId5",
    "armorEquipmentUniqueId5",
    "unitUniqueId6",
    "weaponEquipmentUniqueId6",
    "armorEquipmentUniqueId6",
    "fairyUniqueId1",
    "fairyUniqueId2",
    "fairyUniqueId3",
    "beastUniqueId1",
];

fn setup() -> (Connection, serde_json::Value) {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY);
         CREATE TABLE units(id INTEGER PRIMARY KEY, player_id INTEGER NOT NULL);
         CREATE TABLE player_equipments(
             player_id INTEGER NOT NULL,
             equipment_unique_id TEXT NOT NULL,
             PRIMARY KEY(player_id,equipment_unique_id)
         );
         CREATE TABLE parties(
             id INTEGER PRIMARY KEY,
             player_id INTEGER NOT NULL,
             name TEXT NOT NULL,
             unit_id INTEGER,
             category INTEGER NOT NULL DEFAULT 1
         );
         CREATE TABLE player_features(
             player_id INTEGER NOT NULL,
             feature TEXT NOT NULL,
             value BLOB,
             PRIMARY KEY(player_id,feature)
         );
         INSERT INTO players VALUES(11),(22);
         INSERT INTO units VALUES(101,11),(102,11),(103,11),(104,11),(105,11),(106,11),
                                 (201,22),(202,22),(203,22),(204,22),(205,22),(206,22);
         INSERT INTO player_equipments VALUES(11,'501'),(11,'601'),(22,'701'),(22,'702');
         INSERT INTO parties VALUES(1,11,'legacy',101,1),(2,22,'other',201,2);",
    )
    .unwrap();
    (
        db,
        json!({"/api/PartyListFetch":{"fields":{"header":{"fields":HEADER}}}}),
    )
}

fn request(id: i64, prefix: i64, weapon: &str, armor: &str) -> Value {
    Value::Map(vec![
        (Value::from("partyUniqueId"), Value::from(id.to_string())),
        (
            Value::from("unitUniqueIds"),
            Value::Array(
                (0..6)
                    .map(|slot| Value::from((prefix + slot).to_string()))
                    .collect(),
            ),
        ),
        (
            Value::from("weaponEquipmentUniqueIds"),
            Value::Array(
                (0..6)
                    .map(|slot| Value::from(if slot == 0 { weapon } else { "0" }))
                    .collect(),
            ),
        ),
        (
            Value::from("armorEquipmentUniqueIds"),
            Value::Array(
                (0..6)
                    .map(|slot| Value::from(if slot == 0 { armor } else { "0" }))
                    .collect(),
            ),
        ),
        (
            Value::from("fairyUniqueIds"),
            Value::Array(["81", "82", "83"].into_iter().map(Value::from).collect()),
        ),
        (
            Value::from("beastUniqueIds"),
            Value::Array(vec![Value::from("91")]),
        ),
        (Value::from("platformType"), Value::from(1)),
        (Value::from("ipAddress"), Value::from("127.0.0.1")),
        (Value::from("loginSessionToken"), Value::from("session")),
        (Value::from("fetchPolicy"), Value::from(0)),
        (Value::from("supportDataFormat"), Value::from(1)),
    ])
}

fn datas(response: &Value) -> &Vec<Value> {
    response
        .as_map()
        .unwrap()
        .iter()
        .find(|(key, _)| key.as_str() == Some("datas"))
        .unwrap()
        .1
        .as_array()
        .unwrap()
}

#[test]
fn organize_updates_existing_parties_per_owner_and_returns_all_six_slots() {
    let (mut db, contracts) = setup();
    party::organize(&mut db, 11, &request(1, 101, "501", "601")).unwrap();
    party::organize(&mut db, 22, &request(2, 201, "701", "702")).unwrap();

    let owner_one = datas(&party::fetch(&db, &contracts, 11).unwrap()).clone();
    let owner_two = datas(&party::fetch(&db, &contracts, 22).unwrap()).clone();
    assert_eq!(owner_one.len(), 1);
    assert_eq!(owner_two.len(), 1);
    assert_eq!(owner_one[0].as_array().unwrap().len(), 26);
    assert_eq!(owner_one[0][0], Value::from("1"));
    assert_eq!(owner_one[0][1], Value::from("11"));
    assert_eq!(owner_one[0][2], Value::from("1"));
    assert_eq!(owner_one[0][3], Value::from("legacy"));
    assert_eq!(owner_one[0][4], Value::from("101"));
    assert_eq!(owner_one[0][19], Value::from("106"));
    assert_eq!(owner_one[0][22], Value::from("81"));
    assert_eq!(owner_one[0][25], Value::from("91"));
    assert_eq!(owner_two[0][1], Value::from("22"));
    assert_eq!(owner_two[0][4], Value::from("201"));
    assert_eq!(owner_two[0][19], Value::from("206"));
}

#[test]

fn unowned_references_and_invalid_array_lengths_do_not_overwrite_existing_party() {
    let (mut db, contracts) = setup();
    party::organize(&mut db, 11, &request(1, 101, "501", "601")).unwrap();

    assert!(party::organize(&mut db, 11, &request(1, 201, "501", "601")).is_err());
    assert!(party::organize(&mut db, 11, &request(1, 101, "701", "601")).is_err());

    let mut short = request(1, 101, "501", "601");
    if let Value::Map(fields) = &mut short {
        fields
            .iter_mut()
            .find(|(key, _)| key.as_str() == Some("unitUniqueIds"))
            .unwrap()
            .1 = Value::Array(vec![Value::from("101")]);
    }
    assert!(party::organize(&mut db, 11, &short).is_err());

    let mut extra_beasts = request(1, 101, "501", "601");
    if let Value::Map(fields) = &mut extra_beasts {
        fields
            .iter_mut()
            .find(|(key, _)| key.as_str() == Some("beastUniqueIds"))
            .unwrap()
            .1 = Value::Array(vec![Value::from("91"), Value::from("92")]);
    }
    assert!(party::organize(&mut db, 11, &extra_beasts).is_err());

    let rows = datas(&party::fetch(&db, &contracts, 11).unwrap()).clone();
    assert_eq!(rows[0][3], Value::from("legacy"));
    assert_eq!(rows[0][4], Value::from("101"));
}

#[test]
fn party_id_owned_by_another_player_cannot_be_updated() {
    let (mut db, contracts) = setup();
    assert!(party::organize(&mut db, 11, &request(2, 101, "501", "601")).is_err());

    let owner_two = datas(&party::fetch(&db, &contracts, 22).unwrap()).clone();
    assert_eq!(owner_two.len(), 1);
    assert_eq!(owner_two[0][3], Value::from("other"));
    assert_eq!(owner_two[0][4], Value::from("201"));
}

#[test]
fn fetch_projects_legacy_party_rows_into_client_header_shape() {
    let (db, contracts) = setup();
    let rows = datas(&party::fetch(&db, &contracts, 11).unwrap()).clone();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].as_array().unwrap().len(), 26);
    assert_eq!(rows[0][3], Value::from("legacy"));
    assert_eq!(rows[0][4], Value::from("101"));
    assert_eq!(rows[0][19], Value::from("0"));
    assert_eq!(rows[0][25], Value::from("0"));
}

#[test]
fn organize_accepts_empty_or_omitted_beast_array_as_empty_slot() {
    let (mut db, contracts) = setup();

    for omitted in [false, true] {
        let mut request = request(1, 101, "501", "601");
        let fields = match &mut request {
            Value::Map(fields) => fields,
            _ => unreachable!(),
        };
        if omitted {
            fields.retain(|(key, _)| key.as_str() != Some("beastUniqueIds"));
        } else {
            fields
                .iter_mut()
                .find(|(key, _)| key.as_str() == Some("beastUniqueIds"))
                .unwrap()
                .1 = Value::Array(Vec::new());
        }

        party::organize(&mut db, 11, &request).unwrap();
        let records = datas(&party::fetch(&db, &contracts, 11).unwrap()).to_vec();
        assert_eq!(records[0][25], Value::from("0"));
    }
}
