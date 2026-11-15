use ayakashi_re::guild_organize;
use rmpv::Value;
use rusqlite::Connection;

fn request(name: &str, mood: i64, approval: Value, guardian: i64, mode: i64) -> Value {
    Value::Map(
        [
            ("guildName", Value::from(name)),
            ("guildMoodId", Value::from(mood)),
            ("autoApprovalEnabled", approval),
            ("initialGuardianId", Value::from(guardian)),
            ("guildBattleModeId", Value::from(mode)),
            ("platformType", Value::from("1")),
            ("ipAddress", Value::from("127.0.0.1")),
            ("loginSessionToken", Value::from("test-session")),
            ("fetchPolicy", Value::from(0)),
            ("supportDataFormat", Value::from(2)),
        ]
        .into_iter()
        .map(|(key, value)| (Value::from(key), value))
        .collect(),
    )
}

fn header() -> Value {
    Value::Array(
        [
            "guildUniqueId",
            "guildName",
            "comment",
            "guildSearchId",
            "guildPoint",
            "totalGuildPoint",
            "guildMoodId",
            "autoApprovalEnabled",
            "organizedTime",
            "selectedGuardianUniqueId",
            "selectedGuardianGrade",
            "leaderOwnerUniqueId",
            "memberCount",
            "chatSpeechCount",
            "leaderActiveTime",
            "guildBattleModeId",
        ]
        .into_iter()
        .map(Value::from)
        .collect(),
    )
}

#[test]
fn guild_info_fetch_returns_client_columns_and_typed_rows_in_requested_order() {
    let mut db = Connection::open_in_memory().unwrap();
    guild_organize::organize(&mut db, 11, &request("First", 1, Value::from(false), 10, 1)).unwrap();
    guild_organize::organize(&mut db, 12, &request("Second", 2, Value::from(true), 20, 2)).unwrap();

    assert_eq!(
        guild_organize::fetch_belonging_guild_unique_id(&db, 11).unwrap(),
        "1"
    );
    assert_eq!(
        guild_organize::fetch_personal_info(&mut db, 11)
            .unwrap()
            .unwrap()["guildUniqueId"],
        Value::from(1)
    );

    let response = guild_organize::fetch_info(&mut db, &[2, 1, 999]).unwrap();
    assert_eq!(response["header"], header());
    let datas = response["datas"].as_array().unwrap();
    assert_eq!(datas.len(), 2);

    let second = datas[0].as_array().unwrap();
    assert_eq!(second[0], Value::from(2));
    assert_eq!(second[1], Value::from("Second"));
    assert_eq!(second[2], Value::from(""));
    assert_eq!(second[3], Value::from(2));
    assert_eq!(second[4], Value::from(0));
    assert_eq!(second[5], Value::from(0));
    assert_eq!(second[6], Value::from(2));
    assert_eq!(second[7], Value::from(true));
    assert!(second[8].as_f64().is_some());
    assert_eq!(second[9], Value::from(0));
    assert_eq!(second[10], Value::from(0));
    let requested_guardian: i64 = db
        .query_row(
            "SELECT initial_guardian_id FROM guild_organizations WHERE guild_id=2",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(requested_guardian, 20);
    assert_eq!(second[11], Value::from(12));
    assert_eq!(second[12], Value::from(1));
    assert_eq!(second[13], Value::from(0));
    assert!(second[14].as_f64().is_some());
    assert_eq!(second[15], Value::from(2));

    guild_organize::organize(
        &mut db,
        11,
        &request("Updated", 4, Value::from(true), 30, 3),
    )
    .unwrap();
    let updated = guild_organize::fetch_info(&mut db, &[1]).unwrap();
    let first = &updated["datas"][0];
    assert_eq!(first[0], Value::from(1));
    assert_eq!(first[1], Value::from("Updated"));
    assert_eq!(first[9], Value::from(0));
    let requested_guardian: i64 = db
        .query_row(
            "SELECT initial_guardian_id FROM guild_organizations WHERE guild_id=1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(requested_guardian, 30);
    assert_eq!(first[15], Value::from(3));
}

#[test]
fn legacy_guild_organization_table_is_upgraded_for_fetch() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE guild_organizations (
             guild_id INTEGER PRIMARY KEY AUTOINCREMENT,
             created_by_owner_id INTEGER NOT NULL UNIQUE,
             guild_name TEXT NOT NULL,
             guild_mood_id INTEGER NOT NULL,
             auto_approval_enabled INTEGER NOT NULL,
             initial_guardian_id INTEGER NOT NULL,
             guild_battle_mode_id INTEGER NOT NULL
         );
         CREATE TABLE guild_memberships (owner_id INTEGER PRIMARY KEY, guild_id INTEGER NOT NULL);
         INSERT INTO guild_organizations
             (guild_id,created_by_owner_id,guild_name,guild_mood_id,auto_approval_enabled,
              initial_guardian_id,guild_battle_mode_id)
         VALUES (7,11,'Legacy',2,1,20,3);",
    )
    .unwrap();

    let response = guild_organize::fetch_info(&mut db, &[7]).unwrap();
    assert_eq!(response["header"], header());
    let row = &response["datas"][0];
    assert_eq!(row[0], Value::from(7));
    assert_eq!(row[1], Value::from("Legacy"));
    assert_eq!(row[3], Value::from(7));
    assert_eq!(row[11], Value::from(11));
    assert_eq!(row[12], Value::from(1));
    assert_eq!(
        guild_organize::fetch_belonging_guild_unique_id(&db, 11).unwrap(),
        "7"
    );
}

#[test]
fn missing_or_invalid_guild_info_is_empty_and_invalid_requests_do_not_create_rows() {
    let mut db = Connection::open_in_memory().unwrap();

    let response = guild_organize::fetch_info(&mut db, &[99]).unwrap();
    assert_eq!(response["header"], header());
    assert_eq!(response["datas"], Value::Array(Vec::new()));
    assert_eq!(
        guild_organize::fetch_belonging_guild_unique_id(&db, 99).unwrap(),
        "0"
    );

    assert!(
        guild_organize::organize(&mut db, 11, &request("Bad", 1, Value::from(1), 10, 1)).is_err()
    );
    let guild_tables: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_master
             WHERE type='table' AND name IN ('guild_organizations','guild_memberships')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(guild_tables, 0);
}

#[test]
fn owner_already_in_another_guild_keeps_membership_when_creation_rolls_back() {
    let mut db = Connection::open_in_memory().unwrap();
    guild_organize::organize(&mut db, 11, &request("First", 1, Value::from(false), 10, 1)).unwrap();
    db.execute(
        "INSERT INTO guild_memberships(owner_id,guild_id) VALUES(12,1)",
        [],
    )
    .unwrap();

    assert!(
        guild_organize::organize(&mut db, 12, &request("Second", 2, Value::from(true), 20, 2),)
            .is_err()
    );

    let guild_count: i64 = db
        .query_row("SELECT count(*) FROM guild_organizations", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(guild_count, 1);
    assert_eq!(
        guild_organize::fetch_belonging_guild_unique_id(&db, 12).unwrap(),
        "1"
    );
}
