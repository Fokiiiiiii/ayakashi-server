#[path = "../src/unlocks.rs"]
mod unlocks;

use rmpv::Value;

fn records() -> Value {
    Value::Array(vec![
        Value::Array(vec![
            "mainQuestEpisodeId".into(),
            "clearMainQuestEpisode2".into(),
            "name".into(),
            "clearMainQuestEpisode1".into(),
        ]),
        Value::Array(vec![
            "101".into(),
            "100".into(),
            "opening".into(),
            "0".into(),
        ]),
        Value::Array(vec![
            "102".into(),
            "101".into(),
            "chapter one".into(),
            "99".into(),
        ]),
    ])
}

#[test]
fn type_21_returns_unlocked_copy_without_mutating_source() {
    let source = records();
    let original = source.clone();

    let response = unlocks::unlock_main_quest_episode_prerequisites(21, &source).unwrap();

    assert_eq!(source, original);
    assert_eq!(
        response,
        Value::Array(vec![
            Value::Array(vec![
                "mainQuestEpisodeId".into(),
                "clearMainQuestEpisode2".into(),
                "name".into(),
                "clearMainQuestEpisode1".into(),
            ]),
            Value::Array(vec!["101".into(), "0".into(), "opening".into(), "0".into(),]),
            Value::Array(vec![
                "102".into(),
                "0".into(),
                "chapter one".into(),
                "0".into(),
            ]),
        ])
    );
}

#[test]
fn other_master_types_are_returned_unchanged() {
    let source = Value::String("not a record array".into());
    assert_eq!(
        unlocks::unlock_main_quest_episode_prerequisites(20, &source).unwrap(),
        source
    );
}

#[test]
fn invalid_type_21_records_are_rejected() {
    let invalid = [
        Value::Nil,
        Value::Array(vec![Value::String("not a header".into())]),
        Value::Array(vec![Value::Array(vec!["field".into()])]),
        Value::Array(vec![
            Value::Array(vec![
                "clearMainQuestEpisode1".into(),
                "clearMainQuestEpisode1".into(),
                "clearMainQuestEpisode2".into(),
            ]),
            Value::Array(vec!["1".into(), "2".into(), "3".into()]),
        ]),
        Value::Array(vec![
            Value::Array(vec![
                "clearMainQuestEpisode1".into(),
                "clearMainQuestEpisode2".into(),
            ]),
            Value::Array(vec!["1".into()]),
        ]),
        Value::Array(vec![
            Value::Array(vec![
                "clearMainQuestEpisode1".into(),
                "clearMainQuestEpisode2".into(),
            ]),
            Value::Array(vec!["1".into(), 2.into()]),
        ]),
        Value::Array(vec![
            Value::Array(vec![
                "clearMainQuestEpisode1".into(),
                "clearMainQuestEpisode2".into(),
            ]),
            Value::Array(vec!["not-an-id".into(), "0".into()]),
        ]),
    ];

    for source in invalid {
        assert!(
            unlocks::unlock_main_quest_episode_prerequisites(21, &source).is_err(),
            "accepted invalid records: {source:?}"
        );
    }
}

#[test]
fn chapter_and_part_gates_are_unlocked_in_a_copy() {
    let chapter = Value::Array(vec![
        Value::Array(vec![
            "mainQuestChapterId".into(),
            "openRequiredChapterId".into(),
            "name".into(),
        ]),
        Value::Array(vec!["1".into(), "0".into(), "chapter one".into()]),
        Value::Array(vec!["2".into(), "1".into(), "chapter two".into()]),
    ]);
    let original_chapter = chapter.clone();
    let unlocked_chapter = unlocks::unlock_main_quest_episode_prerequisites(18, &chapter).unwrap();

    assert_eq!(chapter, original_chapter);
    assert_eq!(
        unlocked_chapter,
        Value::Array(vec![
            Value::Array(vec![
                "mainQuestChapterId".into(),
                "openRequiredChapterId".into(),
                "name".into(),
            ]),
            Value::Array(vec!["1".into(), "0".into(), "chapter one".into()]),
            Value::Array(vec!["2".into(), "0".into(), "chapter two".into()]),
        ])
    );

    let part = Value::Array(vec![
        Value::Array(vec!["partId".into(), "openStartTime".into()]),
        Value::Array(vec!["1".into(), 1_700_000_000_i64.into()]),
        Value::Array(vec!["2".into(), "1700000000".into()]),
    ]);
    let original_part = part.clone();
    let unlocked_part = unlocks::unlock_main_quest_episode_prerequisites(403, &part).unwrap();

    assert_eq!(part, original_part);
    assert_eq!(
        unlocked_part,
        Value::Array(vec![
            Value::Array(vec!["partId".into(), "openStartTime".into()]),
            Value::Array(vec!["1".into(), 0_i64.into()]),
            Value::Array(vec!["2".into(), "0".into()]),
        ])
    );
}

#[test]
fn invalid_chapter_and_part_unlock_conditions_are_rejected() {
    for (master_type, records) in [
        (
            18,
            Value::Array(vec![
                Value::Array(vec!["openRequiredChapterId".into()]),
                Value::Array(vec!["-1".into()]),
            ]),
        ),
        (
            403,
            Value::Array(vec![
                Value::Array(vec!["openStartTime".into()]),
                Value::Array(vec![Value::from(-1_i64)]),
            ]),
        ),
    ] {
        assert!(unlocks::unlock_main_quest_episode_prerequisites(master_type, &records).is_err());
    }
}
