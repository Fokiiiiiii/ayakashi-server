use ayakashi_re::{game::Game, unpack_binary};
use rmpv::{decode::read_value, encode::write_value, Value};
use rusqlite::Connection;
use std::io::Cursor;

fn store_master(db: &Connection, name: &str, rows: Value) {
    let mut bytes = Vec::new();
    write_value(&mut bytes, &rows).unwrap();
    db.execute(
        "INSERT INTO master_cache(name, records_messagepack) VALUES (?1, ?2)",
        rusqlite::params![name, bytes],
    )
    .unwrap();
}

fn fetch(game: &Game, path: &str, signature: &str, session: &str) -> (Value, &'static str) {
    let request = Value::Map(vec![
        (Value::from("loginSessionToken"), Value::from(session)),
        (Value::from("supportDataFormat"), Value::from(2)),
    ]);
    let mut bytes = Vec::new();
    write_value(&mut bytes, &request).unwrap();
    let response = game.dispatch_guest(path, &bytes, signature).unwrap();
    let (token, _) = game.credentials(signature).unwrap();
    let plaintext = unpack_binary(&token, &response.body).unwrap();
    (
        read_value(&mut Cursor::new(plaintext)).unwrap(),
        response.content_type,
    )
}

#[test]
fn gallery_list_fetch_provisions_master_rows_idempotently_and_reports_owner_count() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB NOT NULL);
         CREATE TABLE players(
             id INTEGER PRIMARY KEY,
             name TEXT NOT NULL,
             name_change_count INTEGER NOT NULL DEFAULT 0,
             tutorial_step INTEGER NOT NULL DEFAULT 10000,
             selected_background_id INTEGER NOT NULL DEFAULT 1,
             ap INTEGER NOT NULL DEFAULT 20,
             max_ap INTEGER NOT NULL DEFAULT 20,
             ap_updated_at INTEGER NOT NULL DEFAULT 0,
             signature_id TEXT NOT NULL UNIQUE,
             cipher_token BLOB NOT NULL,
             login_session TEXT NOT NULL
         );
         INSERT INTO players(id,name,signature_id,cipher_token,login_session)
             VALUES (1,'Gallery One','gallery-sig-1',zeroblob(48),'gallery-session-1'),
                    (2,'Gallery Two','gallery-sig-2',zeroblob(48),'gallery-session-2');
         CREATE TABLE player_features(
             player_id INTEGER NOT NULL,
             feature TEXT NOT NULL,
             value BLOB,
             PRIMARY KEY(player_id,feature)
         );
         CREATE TABLE units(id INTEGER PRIMARY KEY, player_id INTEGER NOT NULL);",
    )
    .unwrap();

    let mut galleries = vec![Value::Array(vec![
        Value::from("galleryId"),
        Value::from("galleryName"),
    ])];
    galleries.extend((60001..=60197).map(|id| {
        Value::Array(vec![
            Value::from(id.to_string()),
            Value::from(format!("Gallery {id}")),
        ])
    }));
    store_master(&db, "galm", Value::Array(galleries));
    store_master(
        &db,
        "uslm",
        Value::Array(vec![
            Value::Array(vec![
                Value::from("userLevelId"),
                Value::from("needTotalExperience"),
                Value::from("maxAp"),
            ]),
            Value::Array(vec![Value::from("1"), Value::from("0"), Value::from("20")]),
        ]),
    );

    let game = Game::new(db, vec![7; 48]).unwrap();
    let (first, content_type) = fetch(
        &game,
        "/api/GalleryListFetch",
        "gallery-sig-1",
        "gallery-session-1",
    );
    assert_eq!(content_type, "application/octet-stream");
    assert_eq!(
        first["header"],
        Value::Array(vec![
            Value::from("galleryUniqueId"),
            Value::from("ownerUniqueId"),
            Value::from("galleryId"),
        ])
    );
    let rows = first["datas"].as_array().unwrap();
    assert_eq!(rows.len(), 197);
    assert_eq!(rows.first().unwrap()[2].as_str(), Some("60001"));
    assert_eq!(rows.last().unwrap()[2].as_str(), Some("60197"));
    assert!(rows.iter().all(|row| {
        row.as_array().is_some_and(|fields| {
            fields.len() == 3 && fields[0].as_str().is_some() && fields[1].as_str() == Some("1")
        })
    }));

    let (again, _) = fetch(
        &game,
        "/api/GalleryListFetch",
        "gallery-sig-1",
        "gallery-session-1",
    );
    assert_eq!(again["datas"], first["datas"]);

    let (second_owner, _) = fetch(
        &game,
        "/api/GalleryListFetch",
        "gallery-sig-2",
        "gallery-session-2",
    );
    let second_rows = second_owner["datas"].as_array().unwrap();
    assert_eq!(second_rows.len(), 197);
    assert!(second_rows.iter().all(|row| row[1].as_str() == Some("2")));
    assert_ne!(second_rows[0][0], rows[0][0]);
    assert_eq!(second_rows[0][2], rows[0][2]);

    let (owner_info, _) = fetch(
        &game,
        "/api/OwnerInfoFetch",
        "gallery-sig-1",
        "gallery-session-1",
    );
    assert_eq!(
        owner_info["data"]["havingGalleryCount"].as_str(),
        Some("197")
    );
}
