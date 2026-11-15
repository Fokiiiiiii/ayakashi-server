#[path = "../src/guild_chat.rs"]
mod guild_chat;

use ayakashi_re::guild_organize;
use rmpv::Value;
use rusqlite::Connection;

fn map(fields: &[(&str, Value)]) -> Value {
    Value::Map(
        fields
            .iter()
            .map(|(key, value)| (Value::from(*key), value.clone()))
            .collect(),
    )
}

fn guild(db: &mut Connection, owner_id: i64) {
    guild_organize::organize(
        db,
        owner_id,
        &map(&[
            ("guildName", Value::from("Test guild")),
            ("guildMoodId", Value::from(1)),
            ("autoApprovalEnabled", Value::from(true)),
            ("initialGuardianId", Value::from(0)),
            ("guildBattleModeId", Value::from(1)),
        ]),
    )
    .unwrap();
}

fn token(response: Value) -> String {
    response["chatSessionToken"].as_str().unwrap().to_owned()
}

#[test]
fn starts_persists_posts_lists_reads_and_finishes_a_session() {
    let mut db = Connection::open_in_memory().unwrap();
    guild(&mut db, 1);
    guild_chat::start(&mut db, 2, &Value::Map(Vec::new())).unwrap_err();
    db.execute(
        "INSERT INTO guild_memberships(owner_id,guild_id) VALUES(2,1)",
        [],
    )
    .unwrap();

    let session_token = token(guild_chat::start(&mut db, 1, &Value::Map(Vec::new())).unwrap());
    let first = map(&[
        ("chatSessionToken", Value::from(session_token.as_str())),
        ("sessionSpeechNumber", Value::from(1)),
        ("comment", Value::from("hello guild")),
    ]);
    guild_chat::comment_post(&mut db, 1, &first).unwrap();
    let second = map(&[
        ("chatSessionToken", Value::from(session_token.as_str())),
        ("sessionSpeechNumber", Value::from(2)),
        ("chatStampId", Value::from(7)),
    ]);
    guild_chat::stamp_post(&mut db, 1, &second).unwrap();

    let messages = guild_chat::message_list_fetch(&mut db, 2, &Value::Map(Vec::new())).unwrap();
    assert_eq!(
        messages["header"],
        Value::Array(
            [
                "chatMessageUniqueId",
                "originOwnerUniqueId",
                "chatTargetUniqueId",
                "comment",
                "chatStampId",
                "sentTime",
            ]
            .into_iter()
            .map(Value::from)
            .collect()
        )
    );
    let rows = messages["datas"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][1], Value::from(1));
    assert_eq!(rows[0][3], Value::from("hello guild"));
    assert_eq!(rows[1][4], Value::from(7));

    let reader_token = token(guild_chat::start(&mut db, 2, &Value::Map(Vec::new())).unwrap());
    guild_chat::read(
        &mut db,
        2,
        &map(&[("chatSessionToken", Value::from(reader_token.as_str()))]),
    )
    .unwrap();
    let read_marker: i64 = db
        .query_row(
            "SELECT last_message_id FROM guild_chat_reads WHERE owner_id=2",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(read_marker, rows[1][0].as_i64().unwrap());

    guild_chat::finish(
        &mut db,
        1,
        &map(&[("chatSessionToken", Value::from(session_token.as_str()))]),
    )
    .unwrap();
    assert!(guild_chat::comment_post(&mut db, 1, &first).is_err());
    assert_eq!(
        guild_chat::message_list_fetch(&mut db, 1, &Value::Map(Vec::new())).unwrap()["datas"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn deletes_only_own_messages_and_rejects_stale_speech_numbers() {
    let mut db = Connection::open_in_memory().unwrap();
    guild(&mut db, 1);
    db.execute(
        "INSERT INTO guild_memberships(owner_id,guild_id) VALUES(2,1)",
        [],
    )
    .unwrap();
    let t1 = token(guild_chat::start(&mut db, 1, &Value::Map(Vec::new())).unwrap());
    let t2 = token(guild_chat::start(&mut db, 2, &Value::Map(Vec::new())).unwrap());
    let post = |token: &str, number, comment: &str| {
        map(&[
            ("chatSessionToken", Value::from(token)),
            ("sessionSpeechNumber", Value::from(number)),
            ("comment", Value::from(comment)),
        ])
    };
    guild_chat::comment_post(&mut db, 1, &post(&t1, 1, "one")).unwrap();
    guild_chat::comment_post(&mut db, 2, &post(&t2, 1, "two")).unwrap();
    assert!(guild_chat::comment_post(&mut db, 1, &post(&t1, 1, "duplicate")).is_err());

    let delete_other = map(&[
        ("chatSessionToken", Value::from(t1.as_str())),
        ("chatMessageUniqueId", Value::from(2)),
    ]);
    guild_chat::message_delete(&mut db, 1, &delete_other).unwrap();
    let count: i64 = db
        .query_row("SELECT count(*) FROM guild_chat_messages", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 2);

    let delete_own = map(&[
        ("chatSessionToken", Value::from(t1.as_str())),
        ("chatMessageUniqueId", Value::from(1)),
    ]);
    guild_chat::message_delete(&mut db, 1, &delete_own).unwrap();
    let count: i64 = db
        .query_row("SELECT count(*) FROM guild_chat_messages", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn session_fetch_and_guild_messages_are_isolated_by_owner_and_guild() {
    let mut db = Connection::open_in_memory().unwrap();
    let empty = Value::Map(Vec::new());
    let inactive = guild_chat::session_fetch(&db, 1, &empty).unwrap();
    assert_eq!(inactive["started"], Value::from(false));
    assert_eq!(inactive["data"], empty);

    guild(&mut db, 1);
    guild(&mut db, 3);
    db.execute(
        "INSERT INTO guild_memberships(owner_id,guild_id) VALUES(2,1)",
        [],
    )
    .unwrap();
    let t1 = token(guild_chat::start(&mut db, 1, &empty).unwrap());
    let t3 = token(guild_chat::start(&mut db, 3, &empty).unwrap());
    let active = guild_chat::session_fetch(&db, 1, &empty).unwrap();
    assert_eq!(active["started"], Value::from(true));
    assert_eq!(active["data"]["ownerUniqueId"], Value::from(1));
    assert_eq!(active["data"]["guildUniqueId"], Value::from(1));
    assert_eq!(active["data"]["friendOwnerUniqueId"], Value::from(0));
    assert_eq!(active["data"]["sessionSpeechCount"], Value::from(0));
    assert_eq!(active["data"]["chatSessionToken"], Value::from(t1.as_str()));
    assert!(active["data"]["chatSessionUniqueId"].as_i64().unwrap() > 0);
    assert!(active["data"]["sessionStartTime"].as_f64().unwrap() > 0.0);
    assert_eq!(
        guild_chat::session_fetch(&db, 2, &empty).unwrap()["started"],
        Value::from(false)
    );
    assert_ne!(
        guild_chat::session_fetch(&db, 3, &empty).unwrap()["data"]["chatSessionToken"],
        Value::from(t1.as_str())
    );

    let post = |token: &str, comment: &str| {
        map(&[
            ("chatSessionToken", Value::from(token)),
            ("sessionSpeechNumber", Value::from(1)),
            ("comment", Value::from(comment)),
        ])
    };
    assert!(guild_chat::comment_post(&mut db, 2, &post(&t1, "forged")).is_err());
    guild_chat::comment_post(&mut db, 1, &post(&t1, "first guild")).unwrap();
    guild_chat::comment_post(&mut db, 3, &post(&t3, "second guild")).unwrap();
    assert_eq!(
        guild_chat::session_fetch(&db, 1, &empty).unwrap()["data"]["sessionSpeechCount"],
        Value::from(1)
    );
    let first = guild_chat::message_list_fetch(&mut db, 2, &empty).unwrap();
    let second = guild_chat::message_list_fetch(&mut db, 3, &empty).unwrap();
    assert_eq!(first["datas"].as_array().unwrap().len(), 1);
    assert_eq!(first["datas"][0][3], Value::from("first guild"));
    assert_eq!(second["datas"].as_array().unwrap().len(), 1);
    assert_eq!(second["datas"][0][3], Value::from("second guild"));
    assert!(guild_chat::finish(
        &mut db,
        2,
        &map(&[("chatSessionToken", Value::from(t1.as_str()))])
    )
    .is_err());
    guild_chat::finish(
        &mut db,
        1,
        &map(&[("chatSessionToken", Value::from(t1.as_str()))]),
    )
    .unwrap();
    assert_eq!(
        guild_chat::session_fetch(&db, 1, &empty).unwrap()["started"],
        Value::from(false)
    );
    assert_eq!(
        guild_chat::session_fetch(&db, 3, &empty).unwrap()["started"],
        Value::from(true)
    );
}

#[test]
fn rejects_unexpected_api_fields_without_state_changes() {
    let mut db = Connection::open_in_memory().unwrap();
    guild(&mut db, 1);
    let empty = Value::Map(Vec::new());
    let extra = map(&[("unexpected", Value::from(1))]);
    assert!(guild_chat::start(&mut db, 1, &extra).is_err());
    assert!(guild_chat::session_fetch(&db, 1, &extra).is_err());
    let t = token(guild_chat::start(&mut db, 1, &empty).unwrap());
    let wrong = map(&[
        ("chatSessionToken", Value::from(t.as_str())),
        ("sessionSpeechNumber", Value::from(1)),
        ("comment", Value::from("x")),
        ("chatStampId", Value::from(1)),
    ]);
    assert!(guild_chat::comment_post(&mut db, 1, &wrong).is_err());
    assert!(guild_chat::stamp_post(&mut db, 1, &wrong).is_err());
    assert!(guild_chat::read(&mut db, 1, &wrong).is_err());
    assert!(guild_chat::finish(&mut db, 1, &wrong).is_err());
    assert!(guild_chat::message_delete(&mut db, 1, &wrong).is_err());
    assert_eq!(
        guild_chat::message_list_fetch(&mut db, 1, &empty).unwrap()["datas"],
        Value::Array(vec![])
    );
}
