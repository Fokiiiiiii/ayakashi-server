use ayakashi_re::sdk::Sdk;
use rusqlite::Connection;
use serde_json::json;

#[test]
fn creates_local_identity_and_session_without_recorded_responses() {
    let sdk = Sdk::new(Connection::open_in_memory().unwrap()).unwrap();
    let config = sdk
        .command(&json!({"command":"Config.Get","params":{}}))
        .unwrap();
    assert_eq!(config["code"], "ok");
    assert_eq!(config["result"]["app_id"], "647695");
    let user = sdk
        .command(&json!({"command":"User.Check","params":{}}))
        .unwrap();
    let user_again = sdk
        .command(&json!({"command":"User.Check","params":{}}))
        .unwrap();
    assert_eq!(user["result"]["user_id"], user_again["result"]["user_id"]);
    assert_eq!(
        user["result"]["oauth_token"],
        user_again["result"]["oauth_token"]
    );
    let id = user["result"]["user_id"].as_str().unwrap();
    let session = sdk.issue_session(&json!({"user_id": id})).unwrap();
    assert!(session["body"]["unique_id"].as_str().unwrap().len() >= 16);
    assert!(sdk.issue_session(&json!({"user_id":""})).is_err());
    assert!(sdk.command(&json!({"command":"Unknown"})).is_err());
}

#[test]
fn rejects_other_users_and_persists_identity_and_sessions() {
    let path = std::env::temp_dir().join(format!("sdk-test-{}.sqlite", uuid::Uuid::new_v4()));
    let sdk = Sdk::new(Connection::open(&path).unwrap()).unwrap();
    let user = sdk.command(&json!({"command":"User.Check"})).unwrap();
    let id = user["result"]["user_id"].as_str().unwrap();
    assert!(sdk.issue_session(&json!({"user_id":"other"})).is_err());
    let first = sdk.issue_session(&json!({"user_id":id})).unwrap();
    let second = sdk.issue_session(&json!({"user_id":id})).unwrap();
    assert_ne!(first["body"]["unique_id"], second["body"]["unique_id"]);
    assert_ne!(first["body"]["secure_id"], second["body"]["secure_id"]);
    drop(sdk);
    let db = Connection::open(&path).unwrap();
    let count: i64 = db
        .query_row("SELECT count(*) FROM sdk_sessions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 2);
    let sdk = Sdk::new(db).unwrap();
    assert_eq!(user, sdk.command(&json!({"command":"User.Check"})).unwrap());
    drop(sdk);
    std::fs::remove_file(path).unwrap();
}
