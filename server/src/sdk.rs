use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::sync::Mutex;
use uuid::Uuid;

pub struct Sdk {
    database: Mutex<Connection>,
}

impl Sdk {
    pub fn new(database: Connection) -> Result<Self, String> {
        database
            .pragma_update(None, "foreign_keys", "ON")
            .map_err(|e| e.to_string())?;
        database
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS sdk_identity (
                id INTEGER PRIMARY KEY CHECK(id = 1),
                user_id TEXT NOT NULL UNIQUE,
                oauth_token TEXT NOT NULL,
                oauth_secret TEXT NOT NULL,
                security_token TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS sdk_sessions (
                unique_id TEXT PRIMARY KEY,
                secure_id TEXT NOT NULL,
                user_id TEXT NOT NULL REFERENCES sdk_identity(user_id)
             );",
            )
            .map_err(|e| e.to_string())?;
        Ok(Self {
            database: Mutex::new(database),
        })
    }

    pub fn command(&self, request: &Value) -> Result<Value, String> {
        match request["command"].as_str() {
            Some("Config.Get") => Ok(json!({
                "code": "ok",
                "result": {
                    "site": "adult", "app_id": "647695",
                    "title": {"profile":"","setting":"","inquiry":"","point":"","rule":"","mygame":"","notification":"","community":""},
                    "webview": {"profile":"","setting":"","inquiry":"","point":""},
                    "social_api": {"host":"osapi.dmm.com","endpoint":"/social_android/rest","schema":"https","scheme":"https"},
                    "portalapp": {"rule":"","community":""},
                    "maintenance": {"flag":false,"title":"","message":""},
                    "mente": {"flag":0,"title":"","message":""}
                }
            })),
            Some("User.Check") => {
                let db = self.database.lock().map_err(|_| "database lock failed")?;
                db.execute(
                    "INSERT OR IGNORE INTO sdk_identity (id,user_id,oauth_token,oauth_secret,security_token) VALUES (1,?1,?2,?3,?4)",
                    params!["1000001", Uuid::new_v4().to_string(), Uuid::new_v4().to_string(), Uuid::new_v4().to_string()]
                ).map_err(|e| e.to_string())?;
                let (id, token, secret, st): (String, String, String, String) = db.query_row(
                    "SELECT user_id,oauth_token,oauth_secret,security_token FROM sdk_identity WHERE id=1", [],
                    |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))
                ).map_err(|e| e.to_string())?;
                Ok(
                    json!({"code":"ok","result":{"user_id":id,"oauth_token":token,"oauth_token_secret":secret,"st":st}}),
                )
            }
            _ => Err("unsupported SDK command".into()),
        }
    }

    pub fn issue_session(&self, request: &Value) -> Result<Value, String> {
        let requested_id = request["user_id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("missing user_id")?;
        let identity = self.command(&json!({"command":"User.Check","params":{}}))?;
        let id = identity["result"]["user_id"]
            .as_str()
            .ok_or("missing local user")?;
        if requested_id != id {
            return Err("unknown user_id".into());
        }
        let db = self.database.lock().map_err(|_| "database lock failed")?;
        let unique = Uuid::new_v4().to_string();
        let secure = Uuid::new_v4().to_string();
        db.execute(
            "INSERT INTO sdk_sessions (unique_id,secure_id,user_id) VALUES (?1,?2,?3)",
            params![unique, secure, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(
            json!({"header":{"result_code":"0","response_id":Uuid::new_v4().to_string()},
                  "body":{"unique_id":unique,"secure_id":secure}}),
        )
    }
}
