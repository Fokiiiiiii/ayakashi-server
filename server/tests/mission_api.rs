use ayakashi_re::{
    game::{Game, GameResponse},
    unpack_binary,
};
use rmpv::{decode::read_value, encode::write_value, Value};
use rusqlite::{params, Connection, OpenFlags};
use std::io::Cursor;

fn store_master_cache(
    db: &Connection,
    name: &str,
    version: i64,
    header: &[&str],
    records: &[&[&str]],
) {
    let rows = std::iter::once(header.iter().map(|field| Value::from(*field)).collect())
        .chain(
            records
                .iter()
                .map(|row| row.iter().map(|field| Value::from(*field)).collect()),
        )
        .map(Value::Array)
        .collect();
    let mut bytes = Vec::new();
    write_value(&mut bytes, &Value::Array(rows)).unwrap();
    db.execute(
        "INSERT INTO master_cache(name,records_messagepack,version_code) VALUES(?1,?2,?3)",
        params![name, bytes, version],
    )
    .unwrap();
}

fn setup(name: &str) -> (Game, Connection) {
    let uri = format!("file:{name}?mode=memory&cache=shared");
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(&uri, flags).unwrap();
    db.execute_batch(
        "CREATE TABLE players(
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            tutorial_step INTEGER NOT NULL DEFAULT 10000,
            signature_id TEXT NOT NULL UNIQUE,
            cipher_token BLOB NOT NULL,
            login_session TEXT NOT NULL,
            name_change_count INTEGER NOT NULL DEFAULT 0,
            owner_status INTEGER NOT NULL DEFAULT 0,
            ap INTEGER NOT NULL DEFAULT 20,
            max_ap INTEGER NOT NULL DEFAULT 20,
            ap_updated_at INTEGER NOT NULL DEFAULT 0,
            selected_background_id INTEGER NOT NULL DEFAULT 1,
            last_played_episode INTEGER NOT NULL DEFAULT 0,
            free_stones INTEGER NOT NULL,
            game_money INTEGER NOT NULL
         );
         CREATE TABLE player_features(
            player_id INTEGER NOT NULL REFERENCES players(id),
            feature TEXT NOT NULL,
            value BLOB,
            PRIMARY KEY(player_id, feature)
         );
         CREATE TABLE mission_progress(
            player_id INTEGER NOT NULL REFERENCES players(id),
            mission_id INTEGER NOT NULL,
            progress_rate REAL NOT NULL,
            PRIMARY KEY(player_id, mission_id)
         );
         CREATE TABLE master_cache(
            name TEXT PRIMARY KEY,
            records_messagepack BLOB NOT NULL,
            version_code INTEGER NOT NULL
         );
         INSERT INTO players(id,name,signature_id,cipher_token,login_session,free_stones,game_money)
         VALUES(1,'one','sig-one',zeroblob(48),'session-one',10,20);
         INSERT INTO players(id,name,signature_id,cipher_token,login_session,free_stones,game_money)
         VALUES(2,'two','sig-two',zeroblob(48),'session-two',30,40);",
    )
    .unwrap();
    db.execute(
        "UPDATE players SET cipher_token=?1 WHERE id=1",
        [vec![1_u8; 48]],
    )
    .unwrap();
    db.execute(
        "UPDATE players SET cipher_token=?1 WHERE id=2",
        [vec![2_u8; 48]],
    )
    .unwrap();
    store_master_cache(
        &db,
        "mim",
        1,
        &["missionId", "rewardKind", "rewardId", "rewardAmount"],
        &[&["42", "13", "0", "25"]],
    );
    store_master_cache(
        &db,
        "uslm",
        1,
        &["userLevelId", "needTotalExperience", "maxAp"],
        &[&["1", "0", "20"]],
    );

    let game = Game::new(db, vec![9; 48]).unwrap();
    let inspect = Connection::open_with_flags(&uri, flags).unwrap();
    (game, inspect)
}

fn send(
    game: &Game,
    path: &str,
    signature: &str,
    session: &str,
    fields: Vec<(&str, Value)>,
) -> Result<GameResponse, String> {
    let mut entries = vec![(Value::from("loginSessionToken"), Value::from(session))];
    entries.extend(
        fields
            .into_iter()
            .map(|(key, value)| (Value::from(key), value)),
    );
    let mut request = Vec::new();
    write_value(&mut request, &Value::Map(entries)).map_err(|error| error.to_string())?;
    game.dispatch_guest(path, &request, signature)
}

fn mission_receive(game: &Game, signature: &str, session: &str) -> Result<GameResponse, String> {
    send(
        game,
        "/api/MissionRewardReceive",
        signature,
        session,
        vec![("missionIds", Value::Array(vec![Value::from(42)]))],
    )
}

fn decode(response: &GameResponse, cipher: &[u8]) -> Value {
    let plaintext = unpack_binary(cipher, &response.body).unwrap();
    read_value(&mut Cursor::new(plaintext)).unwrap()
}

fn add_progress(db: &Connection, owner: i64) {
    db.execute(
        "INSERT INTO mission_progress(player_id,mission_id,progress_rate) VALUES(?1,42,1.0)",
        [owner],
    )
    .unwrap();
}

#[test]
fn mission_reward_receive_is_authenticated_encrypted_idempotent_and_updates_progress_flag() {
    let (game, inspect) = setup("mission_api_encrypted_idempotent");
    add_progress(&inspect, 1);
    let (cipher_one, session_one) = game.credentials("sig-one").unwrap();
    let (cipher_two, session_two) = game.credentials("sig-two").unwrap();

    assert!(mission_receive(&game, "sig-one", &session_two).is_err());

    let received = mission_receive(&game, "sig-one", &session_one).unwrap();
    assert_eq!(received.content_type, "application/octet-stream");
    assert_eq!(decode(&received, &cipher_one), Value::Map(Vec::new()));
    assert!(unpack_binary(&cipher_two, &received.body).is_err());

    let progress = send(
        &game,
        "/api/MissionProgressListFetch",
        "sig-one",
        &session_one,
        Vec::new(),
    )
    .unwrap();
    let progress = decode(&progress, &cipher_one);
    assert_eq!(progress["datas"][0][3].as_str(), Some("1"));

    let duplicate = mission_receive(&game, "sig-one", &session_one).unwrap();
    assert_eq!(decode(&duplicate, &cipher_one), Value::Map(Vec::new()));
    let stones: i64 = inspect
        .query_row("SELECT free_stones FROM players WHERE id=1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(stones, 35);

    let progress = send(
        &game,
        "/api/MissionProgressListFetch",
        "sig-one",
        &session_one,
        Vec::new(),
    )
    .unwrap();
    assert_eq!(
        decode(&progress, &cipher_one)["datas"][0][3].as_str(),
        Some("1")
    );
}

#[test]
fn mission_progress_list_fetch_is_scoped_to_authenticated_owner() {
    let (game, inspect) = setup("mission_api_owner_list");
    add_progress(&inspect, 1);
    add_progress(&inspect, 2);
    let (cipher_one, session_one) = game.credentials("sig-one").unwrap();
    let (cipher_two, session_two) = game.credentials("sig-two").unwrap();

    mission_receive(&game, "sig-one", &session_one).unwrap();
    let progress_response = send(
        &game,
        "/api/MissionProgressListFetch",
        "sig-two",
        &session_two,
        Vec::new(),
    )
    .unwrap();
    assert_eq!(progress_response.content_type, "application/octet-stream");
    let progress = decode(&progress_response, &cipher_two);
    assert_eq!(progress["datas"].as_array().unwrap().len(), 1);
    assert_eq!(progress["datas"][0][1].as_str(), Some("2"));
    assert_eq!(progress["datas"][0][3].as_str(), Some("0"));
    assert!(unpack_binary(&cipher_one, &progress_response.body).is_err());
}

#[test]
fn mission_reward_receipts_are_separate_for_each_authenticated_owner() {
    let (game, inspect) = setup("mission_api_owner_receipts");
    add_progress(&inspect, 1);
    let (cipher_one, session_one) = game.credentials("sig-one").unwrap();
    let (cipher_two, session_two) = game.credentials("sig-two").unwrap();

    mission_receive(&game, "sig-one", &session_one).unwrap();
    assert!(mission_receive(&game, "sig-two", &session_two).is_err());

    let second_receipt: bool = inspect
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM mission_reward_receipts WHERE player_id=2 AND mission_id=42)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!second_receipt);

    add_progress(&inspect, 2);
    let received_two = mission_receive(&game, "sig-two", &session_two).unwrap();
    assert_eq!(decode(&received_two, &cipher_two), Value::Map(Vec::new()));

    let balances: (i64, i64) = inspect
        .query_row(
            "SELECT (SELECT free_stones FROM players WHERE id=1),
                    (SELECT free_stones FROM players WHERE id=2)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(balances, (35, 55));
    assert!(unpack_binary(&cipher_one, &received_two.body).is_err());
}
