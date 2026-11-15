#[path = "../src/friends.rs"]
mod friends;

use rmpv::Value;
use rusqlite::Connection;

const HEADER: [&str; 4] = [
    "friendUniqueId",
    "originOwnerUniqueId",
    "targetOwnerUniqueId",
    "friendState",
];

fn setup() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY);
         INSERT INTO players(id) VALUES (11), (22), (33);",
    )
    .unwrap();
    friends::initialize_schema(&db).unwrap();
    db
}

fn request(target: i64) -> Value {
    Value::Map(vec![(
        Value::from("targetOwnerUniqueId"),
        Value::from(target.to_string()),
    )])
}

fn answer(target: i64, kind: i64) -> Value {
    Value::Map(vec![
        (
            Value::from("targetOwnerUniqueId"),
            Value::from(target.to_string()),
        ),
        (Value::from("answerKind"), Value::from(kind.to_string())),
    ])
}

fn rows<'a>(response: &'a Value, field: &str) -> &'a [Value] {
    response
        .as_map()
        .unwrap()
        .iter()
        .find(|(key, _)| key.as_str() == Some(field))
        .unwrap()
        .1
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
fn requests_are_directional_and_owner_scoped() {
    let mut db = setup();
    friends::request(&mut db, 11, &request(22)).unwrap();

    let outgoing = friends::fetch(&db, 11).unwrap();
    let incoming = friends::fetch(&db, 22).unwrap();
    let unrelated = friends::fetch(&db, 33).unwrap();

    assert_eq!(rows(&outgoing, "givenFriendUserDatas").len(), 1);
    assert_eq!(rows(&outgoing, "takenFriendUserDatas").len(), 0);
    assert_eq!(rows(&incoming, "givenFriendUserDatas").len(), 0);
    assert_eq!(rows(&incoming, "takenFriendUserDatas").len(), 1);
    assert!(rows(&unrelated, "givenFriendUserDatas").is_empty());
    assert!(rows(&unrelated, "takenFriendUserDatas").is_empty());

    let record = &rows(&outgoing, "givenFriendUserDatas")[0];
    assert_eq!(
        record.as_array().unwrap(),
        &[
            Value::from("1"),
            Value::from("11"),
            Value::from("22"),
            Value::from("1"),
        ]
    );
    let header = outgoing
        .as_map()
        .unwrap()
        .iter()
        .find(|(key, _)| key.as_str() == Some("givenFriendUserDatas"))
        .unwrap()
        .1
        .as_map()
        .unwrap()
        .iter()
        .find(|(key, _)| key.as_str() == Some("header"))
        .unwrap()
        .1
        .as_array()
        .unwrap();
    assert_eq!(
        header,
        &HEADER
            .iter()
            .map(|field| Value::from(*field))
            .collect::<Vec<_>>()
    );
}

#[test]
fn approval_completes_friendship_and_break_removes_it() {
    let mut db = setup();
    friends::request(&mut db, 11, &request(22)).unwrap();
    friends::answer(&mut db, 22, &answer(11, 1)).unwrap();

    let accepted = friends::fetch(&db, 22).unwrap();
    assert_eq!(
        rows(&accepted, "takenFriendUserDatas")[0][3],
        Value::from("3")
    );

    friends::break_friend(&mut db, 11, &request(22)).unwrap();
    assert!(rows(&friends::fetch(&db, 11).unwrap(), "givenFriendUserDatas").is_empty());
    assert!(rows(&friends::fetch(&db, 22).unwrap(), "takenFriendUserDatas").is_empty());
}

#[test]
fn cancellation_and_rejection_are_hidden_and_a_request_can_be_retried() {
    let mut db = setup();
    friends::request(&mut db, 11, &request(22)).unwrap();
    friends::cancel(&mut db, 11, &request(22)).unwrap();
    assert!(rows(&friends::fetch(&db, 22).unwrap(), "takenFriendUserDatas").is_empty());

    friends::request(&mut db, 11, &request(22)).unwrap();
    friends::answer(&mut db, 22, &answer(11, 2)).unwrap();
    assert!(rows(&friends::fetch(&db, 11).unwrap(), "givenFriendUserDatas").is_empty());
    assert!(rows(&friends::fetch(&db, 22).unwrap(), "takenFriendUserDatas").is_empty());
}

#[test]
fn invalid_targets_and_wrong_direction_do_not_mutate_relationships() {
    let mut db = setup();
    assert!(friends::request(&mut db, 11, &request(11)).is_err());
    assert!(friends::request(&mut db, 11, &request(99)).is_err());
    friends::request(&mut db, 11, &request(22)).unwrap();

    assert!(friends::cancel(&mut db, 22, &request(11)).is_err());
    assert!(friends::answer(&mut db, 11, &answer(22, 1)).is_err());
    assert!(friends::answer(&mut db, 22, &answer(11, 0)).is_err());

    let outgoing = friends::fetch(&db, 11).unwrap();
    assert_eq!(rows(&outgoing, "givenFriendUserDatas").len(), 1);
    assert_eq!(
        rows(&friends::fetch(&db, 22).unwrap(), "takenFriendUserDatas").len(),
        1
    );
}
