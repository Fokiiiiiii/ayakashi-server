#[path = "../src/profile.rs"]
mod profile;

use rusqlite::Connection;

fn database() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY, name TEXT NOT NULL,
             name_change_count INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE player_features(player_id INTEGER NOT NULL, feature TEXT NOT NULL,
             value BLOB, PRIMARY KEY(player_id,feature));
         INSERT INTO players(id,name) VALUES (1,'Starter'), (2,'Other');",
    )
    .unwrap();
    db
}

#[test]
fn update_persists_name_comment_and_change_count_per_player() {
    let mut db = database();

    profile::update(&mut db, 1, Some("新しい名前"), Some("コメント\n二行目")).unwrap();

    let profile = profile::fetch(&db, 1).unwrap();
    assert_eq!(profile.user_name, "新しい名前");
    assert_eq!(profile.comment, "コメント\n二行目");
    assert_eq!(profile.name_change_count, 1);
    assert_eq!(profile::fetch(&db, 2).unwrap().user_name, "Other");
    assert_eq!(profile::fetch(&db, 2).unwrap().comment, "");
}

#[test]
fn update_can_clear_comment_without_changing_name() {
    let mut db = database();
    profile::update(&mut db, 1, None, Some("initial")).unwrap();

    profile::update(&mut db, 1, None, Some("")).unwrap();

    let profile = profile::fetch(&db, 1).unwrap();
    assert_eq!(profile.user_name, "Starter");
    assert_eq!(profile.comment, "");
    assert_eq!(profile.name_change_count, 0);
}

#[test]
fn invalid_and_unknown_updates_leave_profile_unchanged() {
    let mut db = database();
    profile::update(&mut db, 1, None, Some("saved")).unwrap();

    for invalid_name in ["  ", "1234567890123", "bad\nname"] {
        assert!(profile::update(&mut db, 1, Some(invalid_name), Some("must not save")).is_err());
    }
    for invalid_id in [0, 3] {
        assert!(
            profile::update(&mut db, invalid_id, Some("valid"), Some("must not save")).is_err()
        );
    }
    assert!(profile::update(&mut db, 1, None, None).is_err());
    assert!(profile::fetch(&db, 0).is_err());
    assert!(profile::fetch(&db, 3).is_err());

    assert_eq!(
        profile::fetch(&db, 1).unwrap(),
        profile::Profile {
            user_name: "Starter".into(),
            comment: "saved".into(),
            name_change_count: 0,
        }
    );
}

#[test]
fn name_limit_counts_unicode_characters_and_preserves_accepted_input() {
    let mut db = database();

    profile::update(&mut db, 1, Some("😀😀😀😀😀😀😀😀😀😀😀😀"), None).unwrap();
    assert!(profile::update(&mut db, 1, Some("😀😀😀😀😀😀😀😀😀😀😀😀😀"), None).is_err());

    assert_eq!(
        profile::fetch(&db, 1).unwrap().user_name,
        "😀😀😀😀😀😀😀😀😀😀😀😀"
    );
}

#[test]
fn failed_comment_write_rolls_back_name_change() {
    let mut db = database();
    db.execute_batch(
        "DROP TABLE player_features;
         CREATE TABLE player_features(player_id INTEGER NOT NULL, feature TEXT NOT NULL
             CHECK(feature <> 'profile_comment'), value BLOB,
             PRIMARY KEY(player_id,feature));",
    )
    .unwrap();

    assert!(profile::update(&mut db, 1, Some("Changed"), Some("comment")).is_err());

    let name: String = db
        .query_row("SELECT name FROM players WHERE id=1", [], |row| row.get(0))
        .unwrap();
    let count: i64 = db
        .query_row(
            "SELECT name_change_count FROM players WHERE id=1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(name, "Starter");
    assert_eq!(count, 0);
}
