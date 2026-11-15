#[path = "../src/party_extra.rs"]
mod party_extra;

use rmpv::Value;
use rusqlite::Connection;

fn setup() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE parties(
            id INTEGER PRIMARY KEY,
            player_id INTEGER NOT NULL,
            name TEXT NOT NULL
        );
        INSERT INTO parties VALUES (1, 11, 'legacy'), (2, 22, 'other');",
    )
    .unwrap();
    db
}

fn request(party_id: i64, name: &str) -> Value {
    Value::Map(vec![
        (Value::from("partyUniqueId"), Value::from(party_id)),
        (Value::from("name"), Value::from(name)),
        (Value::from("platformType"), Value::from(1)),
    ])
}

#[test]

fn name_change_preserves_accepted_name_input_and_updates_only_the_owned_party() {
    let mut db = setup();
    let name = "  assault  ";

    assert_eq!(
        party_extra::name_change(&mut db, 11, &request(1, name)).unwrap(),
        Value::Map(Vec::new())
    );
    let names: Vec<(i64, String)> = db
        .prepare("SELECT id,name FROM parties ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(names, [(1, name.to_owned()), (2, "other".to_owned())]);
}

#[test]
fn name_change_rejects_other_players_party_without_mutating_it() {
    let mut db = setup();

    assert!(party_extra::name_change(&mut db, 11, &request(2, "changed")).is_err());
    let name: String = db
        .query_row("SELECT name FROM parties WHERE id=2", [], |row| row.get(0))
        .unwrap();
    assert_eq!(name, "other");
}

#[test]
fn name_change_rejects_missing_or_blank_names_and_unknown_fields() {
    let mut db = setup();
    let invalid = [
        Value::Map(vec![(Value::from("partyUniqueId"), Value::from(1))]),
        request(1, " 	 "),
        Value::Map(vec![
            (Value::from("partyUniqueId"), Value::from(1)),
            (Value::from("name"), Value::from("changed")),
            (Value::from("unexpected"), Value::from(1)),
        ]),
    ];

    for request in invalid {
        assert!(party_extra::name_change(&mut db, 11, &request).is_err());
    }
    let name: String = db
        .query_row("SELECT name FROM parties WHERE id=1", [], |row| row.get(0))
        .unwrap();
    assert_eq!(name, "legacy");
}
