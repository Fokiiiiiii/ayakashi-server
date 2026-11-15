use std::io::Cursor;

use ayakashi_re::{game::Game, unpack_binary};
use rmpv::{decode::read_value, encode::write_value, Value};
use rusqlite::Connection;

fn setup() -> Game {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(
             id INTEGER PRIMARY KEY,
             signature_id TEXT NOT NULL UNIQUE,
             cipher_token BLOB NOT NULL,
             login_session TEXT NOT NULL
         );
         CREATE TABLE player_features(
             player_id INTEGER NOT NULL,
             feature TEXT NOT NULL,
             value BLOB,
             PRIMARY KEY(player_id, feature)
         );
         INSERT INTO players VALUES
             (11, 'sig-11', zeroblob(48), 'session-11'),
             (22, 'sig-22', zeroblob(48), 'session-22');",
    )
    .unwrap();
    Game::new(db, vec![7; 48]).unwrap()
}

fn request(session: &str, fields: Vec<(&str, Value)>) -> Vec<u8> {
    let mut pairs = vec![
        (Value::from("loginSessionToken"), Value::from(session)),
        (Value::from("supportDataFormat"), Value::from(2)),
        (Value::from("platformType"), Value::from("1")),
        (Value::from("ipAddress"), Value::from("127.0.0.1")),
        (Value::from("fetchPolicy"), Value::from(0)),
    ];
    pairs.extend(
        fields
            .into_iter()
            .map(|(key, value)| (Value::from(key), value)),
    );
    let mut bytes = Vec::new();
    write_value(&mut bytes, &Value::Map(pairs)).unwrap();
    bytes
}

fn call(
    game: &Game,
    path: &str,
    signature: &str,
    fields: Vec<(&str, Value)>,
) -> Result<Value, String> {
    let (cipher_token, session) = game.credentials(signature)?;
    let response = game.dispatch_guest(path, &request(&session, fields), signature)?;
    assert_eq!(response.content_type, "application/octet-stream");
    let plaintext = unpack_binary(&cipher_token, &response.body).map_err(str::to_owned)?;
    let mut cursor = Cursor::new(plaintext);
    let value = read_value(&mut cursor).map_err(|e| e.to_string())?;
    if cursor.position() != cursor.get_ref().len() as u64 {
        return Err("trailing MessagePack response bytes".into());
    }
    Ok(value)
}

fn party_fields(
    units: [i32; 6],
    patterns: [i32; 6],
    extra_flags: Value,
) -> Vec<(&'static str, Value)> {
    vec![
        (
            "unitUniqueIds",
            Value::Array(units.into_iter().map(Value::from).collect()),
        ),
        (
            "standingPatternNumbers",
            Value::Array(patterns.into_iter().map(Value::from).collect()),
        ),
        ("extraFlags", extra_flags),
    ]
}

fn expected_party(owner: i64, units: [i32; 6], patterns: [i32; 6], flags: i32) -> Value {
    Value::Array(
        [
            vec![Value::from(0), Value::from(owner)],
            units.into_iter().map(Value::from).collect(),
            patterns.into_iter().map(Value::from).collect(),
            vec![Value::from(flags)],
        ]
        .concat(),
    )
}

#[test]
fn authenticated_party_organize_and_info_fetch_round_trip_over_messagepack() {
    let game = setup();
    let user_one_units = [101, 102, 103, 104, 105, 106];
    let user_one_patterns = [1, 2, 3, 4, 5, 6];
    let user_two_units = [201, 202, 203, 204, 205, 206];
    let user_two_patterns = [6, 5, 4, 3, 2, 1];

    // A session belonging to another identity cannot organize this user's party.
    let wrong_session = request(
        "session-22",
        party_fields(user_one_units, user_one_patterns, Value::from(65)),
    );
    assert_eq!(
        game.dispatch_guest("/api/MyPagePartyOrganize", &wrong_session, "sig-11")
            .err()
            .as_deref(),
        Some("invalid login session")
    );

    assert_eq!(
        call(
            &game,
            "/api/MyPagePartyOrganize",
            "sig-11",
            party_fields(user_one_units, user_one_patterns, Value::from(65)),
        )
        .unwrap(),
        Value::Map(Vec::new())
    );
    call(
        &game,
        "/api/MyPagePartyOrganize",
        "sig-11",
        party_fields(user_one_units, user_one_patterns, Value::Nil),
    )
    .unwrap();
    call(
        &game,
        "/api/MyPagePartyOrganize",
        "sig-22",
        party_fields(user_two_units, user_two_patterns, Value::Nil),
    )
    .unwrap();

    let user_one = call(&game, "/api/MyPagePartyInfoFetch", "sig-11", Vec::new()).unwrap();
    let user_two = call(&game, "/api/MyPagePartyInfoFetch", "sig-22", Vec::new()).unwrap();

    assert_eq!(
        user_one["data"],
        expected_party(11, user_one_units, user_one_patterns, 65)
    );
    assert_eq!(
        user_two["data"],
        expected_party(22, user_two_units, user_two_patterns, 0)
    );
}
