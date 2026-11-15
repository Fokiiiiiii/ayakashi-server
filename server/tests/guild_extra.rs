#[path = "../src/guild_extra.rs"]
mod guild_extra;

use ayakashi_re::guild_organize;

use rmpv::Value;
use rusqlite::Connection;

fn value_map(fields: &[(&str, Value)]) -> Value {
    Value::Map(
        fields
            .iter()
            .map(|(key, value)| (Value::from(*key), value.clone()))
            .collect(),
    )
}

fn guild_request(name: &str, mood: i64, approval: bool, mode: i64) -> Value {
    value_map(&[
        ("guildName", Value::from(name)),
        ("guildMoodId", Value::from(mood)),
        ("autoApprovalEnabled", Value::from(approval)),
        ("initialGuardianId", Value::from(0)),
        ("guildBattleModeId", Value::from(mode)),
    ])
}

fn guild(db: &mut Connection, owner: i64, name: &str, mood: i64, approval: bool, mode: i64) {
    guild_organize::organize(db, owner, &guild_request(name, mood, approval, mode)).unwrap();
}

#[test]
fn searches_by_id_and_supported_conditions() {
    let mut db = Connection::open_in_memory().unwrap();
    guild(&mut db, 1, "One", 7, true, 1);
    guild(&mut db, 2, "Two", 7, false, 2);

    let by_id = guild_extra::guild_id_search(&db, &value_map(&[("guildSearchId", Value::from(2))]))
        .unwrap();
    assert_eq!(by_id["guildUniqueId"], Value::from(2));

    let results = guild_extra::guild_condition_search(
        &db,
        &value_map(&[
            ("guildMoodId", Value::from(7)),
            ("autoApprovalCondition", Value::from(2)),
            ("capacityCondition", Value::from(0)),
            ("guildBattleModeId", Value::from(2)),
        ]),
    )
    .unwrap();
    assert_eq!(
        results["guildUniqueIds"],
        Value::Array(vec![Value::from(2)])
    );
    assert_eq!(
        guild_extra::guild_id_search(&db, &value_map(&[("guildSearchId", Value::from(999))]))
            .unwrap()["guildUniqueId"],
        Value::from(0)
    );
}

#[test]
fn join_request_is_pending_or_auto_approved_and_leave_removes_membership() {
    let mut db = Connection::open_in_memory().unwrap();
    guild(&mut db, 1, "Manual", 1, false, 1);
    guild(&mut db, 2, "Automatic", 2, true, 2);

    let pending = value_map(&[("targetGuildUniqueId", Value::from(1))]);
    guild_extra::guild_join_request(&mut db, 10, &pending).unwrap();
    guild_extra::guild_join_request(&mut db, 10, &pending).unwrap();
    let pending_state: i32 = db
        .query_row(
            "SELECT state FROM guild_join_requests WHERE owner_id=10 AND guild_id=1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let pending_count: i32 = db
        .query_row("SELECT count(*) FROM guild_join_requests", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(pending_state, 1);
    assert_eq!(pending_count, 1);

    guild_extra::guild_join_request(
        &mut db,
        11,
        &value_map(&[("targetGuildUniqueId", Value::from(2))]),
    )
    .unwrap();
    let (approved_state, joined_guild): (i32, i32) = db
        .query_row(
            "SELECT r.state,m.guild_id FROM guild_join_requests r
             JOIN guild_memberships m ON m.owner_id=r.owner_id
             WHERE r.owner_id=11",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((approved_state, joined_guild), (3, 2));

    guild_extra::guild_leave(&mut db, 11, &Value::Map(Vec::new())).unwrap();
    let membership_count: i32 = db
        .query_row(
            "SELECT count(*) FROM guild_memberships WHERE owner_id=11",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(membership_count, 0);
    assert_eq!(
        guild_extra::guild_id_search(&db, &value_map(&[("guildSearchId", Value::from(2))]))
            .unwrap()["guildUniqueId"],
        Value::from(2)
    );
}

#[test]
fn rejects_membership_and_unsupported_requests_without_mutating_membership() {
    let mut db = Connection::open_in_memory().unwrap();
    guild(&mut db, 1, "One", 1, false, 1);
    guild(&mut db, 2, "Two", 1, false, 2);
    guild_extra::guild_join_request(
        &mut db,
        20,
        &value_map(&[("targetGuildUniqueId", Value::from(1))]),
    )
    .unwrap();
    assert!(guild_extra::guild_join_request(
        &mut db,
        1,
        &value_map(&[("targetGuildUniqueId", Value::from(2))]),
    )
    .is_err());
    assert!(guild_extra::guild_join_request(
        &mut db,
        21,
        &value_map(&[("targetGuildUniqueId", Value::from(999))]),
    )
    .is_err());
    assert!(guild_extra::guild_condition_search(
        &db,
        &value_map(&[
            ("guildMoodId", Value::from(1)),
            ("autoApprovalCondition", Value::from(0)),
            ("capacityCondition", Value::from(1)),
            ("guildBattleModeId", Value::from(0)),
        ]),
    )
    .is_err());
    assert!(guild_extra::guild_condition_search(
        &db,
        &value_map(&[
            ("guildMoodId", Value::from(1)),
            ("autoApprovalCondition", Value::from(3)),
            ("capacityCondition", Value::from(0)),
            ("guildBattleModeId", Value::from(0)),
        ]),
    )
    .is_err());
    let membership_count: i32 = db
        .query_row(
            "SELECT count(*) FROM guild_memberships WHERE owner_id=20",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(membership_count, 0);
}
