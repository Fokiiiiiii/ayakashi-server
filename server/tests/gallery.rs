#[path = "../src/gallery.rs"]
mod gallery;
use rmpv::Value as MpValue;
use rusqlite::Connection;
use serde_json::Value;

fn database(master_rows: MpValue) -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys=ON;
         CREATE TABLE players(id INTEGER PRIMARY KEY);
         INSERT INTO players VALUES(1),(2);
         CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB NOT NULL);",
    )
    .unwrap();
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &master_rows).unwrap();
    db.execute(
        "INSERT INTO master_cache(name,records_messagepack) VALUES('galm',?1)",
        [bytes],
    )
    .unwrap();
    gallery::initialize_schema(&db).unwrap();
    db
}

fn gallery_master(ids: &[&str]) -> MpValue {
    let mut rows = vec![MpValue::Array(vec![
        MpValue::from("galleryId"),
        MpValue::from("name"),
    ])];
    rows.extend(
        ids.iter()
            .map(|id| MpValue::Array(vec![MpValue::from(*id), MpValue::from("gallery")])),
    );
    MpValue::Array(rows)
}

#[test]
fn provisions_every_gallery_idempotently_and_returns_owned_contract_rows() {
    let mut db = database(gallery_master(&["60012", "60021"]));

    assert_eq!(gallery::provision(&mut db, 1).unwrap(), 2);
    assert_eq!(gallery::provision(&mut db, 1).unwrap(), 0);

    let contracts: Value = serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    assert_eq!(
        contracts["/api/GalleryListFetch"]["fields"]["header"]["fields"],
        serde_json::json!(["galleryUniqueId", "ownerUniqueId", "galleryId"])
    );

    let rows = gallery::build(&db, 1).unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][1].as_str(), Some("1"));
    assert_eq!(rows[0][2].as_str(), Some("60012"));
    assert_eq!(rows[1][1].as_str(), Some("1"));
    assert_eq!(rows[1][2].as_str(), Some("60021"));
    assert!(rows.iter().all(|row| row[0].as_str().is_some()));
    assert_ne!(rows[0][0], rows[1][0]);
    assert!(gallery::build(&db, 2)
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn rejects_duplicate_master_ids_without_granting_partial_rows() {
    let mut db = database(gallery_master(&["60012", "60012"]));

    assert!(gallery::provision(&mut db, 1).is_err());
    assert!(gallery::build(&db, 1)
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
}

fn database_with_read_only_master() -> Connection {
    let db = Connection::open_in_memory().unwrap();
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
         INSERT INTO players VALUES(1);
         PRAGMA foreign_keys=ON;",
    )
    .unwrap();
    gallery::initialize_schema(&db).unwrap();
    db
}

#[test]
#[ignore = "requires local data/ayakashi-private.sqlite; attached read-only"]
fn real_gallery_master_provisions_all_rows_for_synthetic_player() {
    let mut db = database_with_read_only_master();

    let count = gallery::provision(&mut db, 1).unwrap();
    let rows = gallery::build(&db, 1).unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), count);
    assert_eq!(rows.len(), 197);
    assert!(rows
        .iter()
        .all(|row| row.as_array().unwrap()[1].as_str() == Some("1")));
    assert_eq!(gallery::provision(&mut db, 1).unwrap(), 0);
}
