use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Mutex;
use uuid::Uuid;

fn require_single_player(db: &Connection) -> Result<(), String> {
    let count: i64 = db
        .query_row("SELECT count(*) FROM players", [], |row| row.get(0))
        .map_err(|e| e.to_string())?;
    if count != 1 {
        return Err("single player required".into());
    }
    Ok(())
}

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
             );
             CREATE TABLE IF NOT EXISTS sdk_local_refresh (
                id INTEGER PRIMARY KEY CHECK(id=1),
                token_hash BLOB NOT NULL
             );
             CREATE TABLE IF NOT EXISTS sdk_local_access (
                token_hash BLOB PRIMARY KEY,
                revoked INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN (0,1)),
                expires_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS sdk_local_revoked_tokens (
                token_hash BLOB PRIMARY KEY
             );
             CREATE TABLE IF NOT EXISTS sdk_local_bootstrap (
                id INTEGER PRIMARY KEY CHECK(id=1),
                token_hash BLOB NOT NULL
             );
             CREATE TABLE IF NOT EXISTS sdk_local_bootstrap_access (
                token_hash BLOB PRIMARY KEY REFERENCES sdk_local_access(token_hash),
                refresh_hash BLOB NOT NULL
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
        let mut db = self.database.lock().map_err(|_| "database lock failed")?;
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        require_single_player(&tx)?;
        let valid: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sdk_identity WHERE id=1 AND user_id=?1)",
                [requested_id],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if !valid {
            return Err("unknown user_id".into());
        }
        let unique = Uuid::new_v4().to_string();
        let secure = Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO sdk_sessions(unique_id,secure_id,user_id) VALUES(?1,?2,?3)",
            params![unique, secure, requested_id],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(
            json!({"header":{"result_code":"0","response_id":Uuid::new_v4().to_string()},
            "body":{"unique_id":unique,"secure_id":secure}}),
        )
    }

    pub fn bootstrap_local_refresh_hash(&self, user_id: &str, hash: &[u8]) -> Result<(), String> {
        if user_id.is_empty() || hash.len() != 32 || hash.iter().all(|byte| *byte == 0) {
            return Err("invalid bootstrap request".into());
        }
        let mut db = self.database.lock().map_err(|_| "database lock failed")?;
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        require_single_player(&tx)?;
        let valid: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sdk_identity WHERE id=1 AND user_id=?1)",
                [user_id],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if !valid {
            return Err("unknown user_id".into());
        }
        let revoked: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sdk_local_revoked_tokens WHERE token_hash=?1)",
                [hash],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if revoked {
            return Err("invalid token".into());
        }
        let existing: Option<Vec<u8>> = tx
            .query_row(
                "SELECT token_hash FROM sdk_local_bootstrap WHERE id=1",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        match existing {
            Some(existing) if existing.as_slice() != hash => {
                return Err("refresh already registered".into())
            }
            Some(_) => {}
            None => {
                tx.execute(
                    "INSERT INTO sdk_local_bootstrap(id,token_hash) VALUES(1,?1)",
                    [hash],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn refresh_or_exchange_token(&self, request: &Value) -> Result<Value, String> {
        let grant = request["grant_type"]
            .as_str()
            .ok_or("invalid token request")?;
        let (field, refresh) = match grant {
            "refresh_token" => ("refresh_token", true),
            "exchange_token" => ("access_token", false),
            _ => return Err("invalid token request".into()),
        };
        let input = request[field]
            .as_str()
            .filter(|s| !s.trim().is_empty() && s.len() <= 4096)
            .ok_or("invalid token request")?;
        let hash = Sha256::digest(input.as_bytes()).to_vec();
        let mut db = self.database.lock().map_err(|_| "database lock failed")?;
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        require_single_player(&tx)?;
        if refresh {
            let registered: Option<Vec<u8>> = tx
                .query_row(
                    "SELECT token_hash FROM sdk_local_bootstrap WHERE id=1",
                    [],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let revoked: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sdk_local_revoked_tokens WHERE token_hash=?1)",
                    [&hash],
                    |row| row.get(0),
                )
                .map_err(|e| e.to_string())?;
            if registered.as_deref() != Some(hash.as_slice()) || revoked {
                return Err("invalid token".into());
            }
        } else {
            let valid: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM sdk_local_access a JOIN sdk_local_bootstrap_access b ON b.token_hash=a.token_hash JOIN sdk_local_bootstrap r ON r.id=1 AND r.token_hash=b.refresh_hash WHERE a.token_hash=?1 AND a.revoked=0 AND a.expires_at>unixepoch() AND NOT EXISTS(SELECT 1 FROM sdk_local_revoked_tokens x WHERE x.token_hash=r.token_hash))",
                [&hash], |row| row.get(0),
            ).map_err(|e| e.to_string())?;
            if !valid {
                return Err("invalid token".into());
            }
        }
        let access = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let access_hash = Sha256::digest(access.as_bytes()).to_vec();
        tx.execute(
            "INSERT INTO sdk_local_access(token_hash,expires_at) VALUES(?1,unixepoch()+86400)",
            [&access_hash],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO sdk_local_bootstrap_access(token_hash,refresh_hash) SELECT ?1,token_hash FROM sdk_local_bootstrap WHERE id=1",
            [&access_hash],
        ).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        let scope = request["scope"].as_str().unwrap_or("");
        let mut body =
            json!({"access_token":access,"token_type":"Bearer","expires_in":86400,"scope":scope});
        if refresh {
            body["refresh_token"] = Value::String(input.to_owned());
        }
        Ok(json!({"header":{"result_code":0,"response_id":Uuid::new_v4().to_string()},"body":body}))
    }

    pub fn revoke_local_access_token(&self, token: &str) -> Result<(), String> {
        if token.trim().is_empty() || token.len() > 4096 {
            return Err("invalid token request".into());
        }
        let hash = Sha256::digest(token.as_bytes()).to_vec();
        let mut db = self.database.lock().map_err(|_| "database lock failed")?;
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE sdk_local_access SET revoked=1 WHERE token_hash=?1",
            [&hash],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT OR IGNORE INTO sdk_local_revoked_tokens(token_hash)
             SELECT token_hash FROM sdk_local_bootstrap WHERE token_hash=?1",
            [&hash],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }
}
