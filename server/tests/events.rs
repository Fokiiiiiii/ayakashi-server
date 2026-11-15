#[path = "../src/events.rs"]
mod events;

use events::{
    unlock_event_master_conditions, EVENT_QUEST_LEVEL_SETTINGS_MASTER_TYPE, EVENT_QUEST_MASTER_TYPE,
};
use rmpv::Value;

fn records() -> Value {
    Value::Array(vec![
        Value::Array(vec![
            "eventQuestId".into(),
            "openRequiredEventQuestId".into(),
            "openStartTime".into(),
            "openEndTime".into(),
            "name".into(),
        ]),
        Value::Array(vec![
            "101".into(),
            "0".into(),
            "1571637600".into(),
            "1572400799".into(),
            "event A".into(),
        ]),
        Value::Array(vec![
            "102".into(),
            "101".into(),
            "1575432000".into(),
            "32490212399".into(),
            "event B".into(),
        ]),
    ])
}

#[test]
fn event_quest_conditions_are_unlocked_in_a_copy() {
    let source = records();
    let original = source.clone();

    let response = unlock_event_master_conditions(EVENT_QUEST_MASTER_TYPE, &source).unwrap();

    assert_eq!(source, original);
    assert_eq!(
        response,
        Value::Array(vec![
            Value::Array(vec![
                "eventQuestId".into(),
                "openRequiredEventQuestId".into(),
                "openStartTime".into(),
                "openEndTime".into(),
                "name".into(),
            ]),
            Value::Array(vec![
                "101".into(),
                "0".into(),
                "0".into(),
                "32490212399".into(),
                "event A".into()
            ]),
            Value::Array(vec![
                "102".into(),
                "0".into(),
                "0".into(),
                "32490212399".into(),
                "event B".into()
            ]),
        ])
    );
}

#[test]
fn event_quest_preserves_integer_timestamp_wire_types() {
    let source = Value::Array(vec![
        Value::Array(vec![
            "openRequiredEventQuestId".into(),
            "openStartTime".into(),
            "openEndTime".into(),
        ]),
        Value::Array(vec![
            "0".into(),
            Value::from(1_729_220_400_i64),
            Value::from(1_730_343_599_i64),
        ]),
    ]);
    let result = unlock_event_master_conditions(EVENT_QUEST_MASTER_TYPE, &source).unwrap();
    assert_eq!(result[1][1].as_i64(), Some(0));
    assert_eq!(result[1][2].as_i64(), Some(2_147_483_647));
}

#[test]
fn event_level_delay_is_removed_without_changing_other_settings() {
    let source = Value::Array(vec![
        Value::Array(vec![
            "eventQuestLevelSettingsId".into(),
            "openRequiredDays".into(),
            "dailyClearLimitCount".into(),
        ]),
        Value::Array(vec!["-1".into(), "4".into(), "3".into()]),
    ]);
    let original = source.clone();

    let response =
        unlock_event_master_conditions(EVENT_QUEST_LEVEL_SETTINGS_MASTER_TYPE, &source).unwrap();

    assert_eq!(source, original);
    assert_eq!(
        response,
        Value::Array(vec![
            Value::Array(vec![
                "eventQuestLevelSettingsId".into(),
                "openRequiredDays".into(),
                "dailyClearLimitCount".into(),
            ]),
            Value::Array(vec!["-1".into(), "0".into(), "3".into()]),
        ])
    );
}

#[test]
fn unrelated_master_records_are_returned_unchanged() {
    let source = Value::String("not event data".into());
    assert_eq!(unlock_event_master_conditions(21, &source).unwrap(), source);
}

#[test]
fn malformed_event_records_are_rejected_without_mutating_source() {
    let source = Value::Array(vec![
        Value::Array(vec![
            "eventQuestId".into(),
            "openRequiredEventQuestId".into(),
            "openStartTime".into(),
            "openEndTime".into(),
        ]),
        Value::Array(vec!["101".into(), "bad".into(), "0".into(), "1".into()]),
    ]);
    let original = source.clone();

    assert!(unlock_event_master_conditions(EVENT_QUEST_MASTER_TYPE, &source).is_err());
    assert_eq!(source, original);
}

#[test]
#[ignore = "requires local data/ayakashi-private.sqlite; opened read-only"]
fn real_event_master_ids_match_progress_api_contract() {
    use rusqlite::{Connection, OpenFlags};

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
    let db = Connection::open_with_flags(
        format!("file:{master_path}?mode=ro"),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .unwrap();
    let source: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name='evqm'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let source = rmpv::decode::read_value(&mut source.as_slice()).unwrap();
    let response = unlock_event_master_conditions(EVENT_QUEST_MASTER_TYPE, &source).unwrap();
    let source_rows = source.as_array().unwrap();
    let response_rows = response.as_array().unwrap();
    assert_eq!(response_rows.len(), source_rows.len());
    assert_eq!(response_rows[0], source_rows[0]);

    let header = response_rows[0].as_array().unwrap();
    let column = |name| {
        header
            .iter()
            .position(|field| field.as_str() == Some(name))
            .unwrap()
    };
    let quest_id = column("eventQuestId");
    let prerequisite = column("openRequiredEventQuestId");
    let start = column("openStartTime");
    let end = column("openEndTime");
    let latest_end = source_rows[1..]
        .iter()
        .map(|row| row.as_array().unwrap()[end].as_i64().unwrap())
        .max()
        .unwrap();
    let quest_ids: Vec<_> = response_rows[1..]
        .iter()
        .map(|row| {
            let fields = row.as_array().unwrap();
            let id = fields[quest_id].as_str().unwrap();
            assert!(id.parse::<i64>().is_ok());
            assert_eq!(fields[prerequisite].as_str(), Some("0"));
            assert_eq!(fields[start].as_i64(), Some(0));
            assert_eq!(fields[end].as_i64(), Some(latest_end));
            id
        })
        .collect();
    let unique_quest_ids: std::collections::HashSet<_> = quest_ids.iter().collect();
    assert_eq!(unique_quest_ids.len(), quest_ids.len());

    let contracts: serde_json::Value =
        serde_json::from_str(include_str!("../contracts/home.json")).unwrap();
    let progress_header = contracts["/api/EventQuestProgressFetch"]["fields"]["header"]["fields"]
        .as_array()
        .unwrap();
    assert!(progress_header
        .iter()
        .any(|field| field.as_str() == Some("eventQuestId")));
}
