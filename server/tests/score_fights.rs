#[path = "../src/score_fights.rs"]
mod score_fights;

use rmpv::{encode::write_value, Value};
use rusqlite::Connection;

fn database() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE players(id INTEGER PRIMARY KEY);
         CREATE TABLE units(
             id INTEGER PRIMARY KEY,
             player_id INTEGER NOT NULL REFERENCES players(id),
             unit_id INTEGER NOT NULL,
             level INTEGER NOT NULL DEFAULT 1
         );
         CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB NOT NULL);
         INSERT INTO players(id) VALUES(1),(2);
         INSERT INTO units(id,player_id,unit_id) VALUES(100,1,1001),(101,1,1002),(200,2,2001);",
    )
    .unwrap();

    let records = Value::Array(vec![
        Value::Array(
            [
                "battleId",
                "questId",
                "battleNumber",
                "waveId",
                "scoreBonusIconNum",
                "scoreSettingsId",
            ]
            .into_iter()
            .map(Value::from)
            .collect(),
        ),
        Value::Array(
            ["1231", "123", "1", "140123", "1", "125"]
                .into_iter()
                .map(Value::from)
                .collect(),
        ),
        Value::Array(
            ["1232", "123", "2", "140124", "2", "123"]
                .into_iter()
                .map(Value::from)
                .collect(),
        ),
    ]);
    let mut bytes = Vec::new();
    write_value(&mut bytes, &records).unwrap();
    db.execute(
        "INSERT INTO master_cache(name,records_messagepack) VALUES('scfbm',?1)",
        [bytes],
    )
    .unwrap();
    db
}

fn request(battles: Vec<i64>, teams: Vec<Vec<Value>>, keeps: Vec<bool>, loads: Vec<bool>) -> Value {
    Value::Map(vec![
        (
            Value::from("battleIds"),
            Value::Array(battles.into_iter().map(Value::from).collect()),
        ),
        (
            Value::from("unitUniqueIdsSet"),
            Value::Array(teams.into_iter().map(Value::Array).collect()),
        ),
        (
            Value::from("scoreKeeps"),
            Value::Array(keeps.into_iter().map(Value::from).collect()),
        ),
        (
            Value::from("scoreLoads"),
            Value::Array(loads.into_iter().map(Value::from).collect()),
        ),
    ])
}

fn team(ids: [i64; 6]) -> Vec<Value> {
    ids.into_iter().map(Value::from).collect()
}

#[test]
fn team_organize_persists_and_replaces_each_battle_team() {
    let mut db = database();
    score_fights::organize_team(
        &mut db,
        1,
        &request(
            vec![1231],
            vec![team([100, 101, 0, 0, 0, 0])],
            vec![true],
            vec![false],
        ),
    )
    .unwrap();
    score_fights::organize_team(
        &mut db,
        1,
        &request(
            vec![1231],
            vec![team([101, 100, 0, 0, 0, 0])],
            vec![false],
            vec![true],
        ),
    )
    .unwrap();

    let saved: (i64, i64, i64, i64, i64, i64, i64, bool, bool) = db
        .query_row(
            "SELECT quest_id,unit_unique_id1,unit_unique_id2,unit_unique_id3,
                    unit_unique_id4,unit_unique_id5,unit_unique_id6,score_keep,score_load
             FROM score_fights_team_progress_records
             WHERE owner_unique_id=1 AND battle_id=1231",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(saved, (123, 101, 100, 0, 0, 0, 0, false, true));
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM score_fights_team_progress_records",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
}

#[test]
fn team_organize_rejects_foreign_units_without_partial_saves() {
    let mut db = database();
    let result = score_fights::organize_team(
        &mut db,
        1,
        &request(
            vec![1231, 1232],
            vec![team([100, 0, 0, 0, 0, 0]), team([200, 0, 0, 0, 0, 0])],
            vec![true, true],
            vec![false, false],
        ),
    );
    assert_eq!(
        result.unwrap_err(),
        "ScoreFights team contains an unowned unit"
    );
    let table_count: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='score_fights_team_progress_records'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(table_count, 0);
}

#[test]
fn team_organize_rejects_misaligned_arrays_before_writing() {
    let mut db = database();
    let result = score_fights::organize_team(
        &mut db,
        1,
        &request(
            vec![1231],
            vec![team([100, 0, 0, 0, 0, 0])],
            vec![],
            vec![false],
        ),
    );
    assert_eq!(
        result.unwrap_err(),
        "ScoreFights team arrays must have matching non-empty lengths"
    );
}
