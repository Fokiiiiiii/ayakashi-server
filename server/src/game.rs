use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension};
use std::{io::Cursor, sync::Mutex};
use uuid::Uuid;

pub struct Game {
    database: Mutex<Connection>,
    token: Vec<u8>,
    contracts: serde_json::Value,
    master_map: serde_json::Value,
}

pub struct GameResponse {
    pub body: Vec<u8>,
    pub content_type: &'static str,
}

impl Game {
    pub fn new(database: Connection, token: Vec<u8>) -> Result<Self, String> {
        if token.len() != 48 {
            return Err("invalid common token".into());
        }
        Ok(Self {
            database: Mutex::new(database),
            token,
            contracts: serde_json::from_str(include_str!("../contracts/home.json"))
                .map_err(|e| e.to_string())?,
            master_map: serde_json::from_str(include_str!("../contracts/master-map.json"))
                .map_err(|e| e.to_string())?,
        })
    }

    pub fn credentials(&self, signature: &str) -> Result<(Vec<u8>, String), String> {
        let db = self.database.lock().map_err(|_| "database lock failed")?;
        db.query_row(
            "SELECT cipher_token,login_session FROM players WHERE signature_id=?1",
            [signature],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| "unknown local identity".into())
    }

    pub fn dispatch_guest(
        &self,
        path: &str,
        plaintext: &[u8],
        signature: &str,
    ) -> Result<GameResponse, String> {
        use subtle::ConstantTimeEq;
        let (token, session) = self.credentials(signature)?;
        let mut cursor = Cursor::new(plaintext);
        let request = rmpv::decode::read_value(&mut cursor).map_err(|e| e.to_string())?;
        let incoming = request["loginSessionToken"]
            .as_str()
            .ok_or("missing login session")?;
        if cursor.position() != plaintext.len() as u64
            || incoming.as_bytes().ct_eq(session.as_bytes()).unwrap_u8() != 1
        {
            return Err("invalid login session".into());
        }
        let mut db = self.database.lock().map_err(|_| "database lock failed")?;
        let response = match path {
            "/api/DailyCheck" | "/api/LoginBonusCheck" | "/api/OwnerActiveNotify" => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|e| e.to_string())?
                    .as_secs();
                let marker = if path == "/api/DailyCheck" {
                    "daily_check"
                } else if path == "/api/LoginBonusCheck" {
                    "login_bonus_check"
                } else {
                    "last_active"
                };
                db.execute("INSERT INTO player_features(player_id,feature,value) VALUES (1,?1,?2) ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value", params![marker,now.to_be_bytes().to_vec()]).map_err(|e| e.to_string())?;
                // shortcut: login bonus grants are not implemented; fill from master data before enabling rewards.
                if path == "/api/LoginBonusCheck" {
                    Value::Map(vec![
                        (Value::from("loginBonusIds"), Value::Array(Vec::new())),
                        (Value::from("passportIds"), Value::Array(Vec::new())),
                        (Value::from("passportDayses"), Value::Array(Vec::new())),
                    ])
                } else {
                    Value::Map(vec![(Value::from("data"), Value::Array(Vec::new()))])
                }
            }
            "/api/AliasObtain" => {
                let ids = request["aliasIds"].as_array().ok_or("missing aliasIds")?;
                let amounts = request["addAmounts"]
                    .as_array()
                    .ok_or("missing addAmounts")?;
                if ids.len() != amounts.len() {
                    return Err("alias array length mismatch".into());
                }
                let mut additions = Vec::with_capacity(ids.len());
                for (id, amount) in ids.iter().zip(amounts) {
                    let id = id.as_i64().filter(|v| *v > 0).ok_or("invalid alias id")?;
                    let amount = amount
                        .as_i64()
                        .filter(|v| *v >= 0)
                        .ok_or("invalid alias amount")?;
                    additions.push((id, amount));
                }
                let tx = db.transaction().map_err(|e| e.to_string())?;
                for (id, amount) in additions {
                    let old: Option<i64> = tx
                        .query_row(
                            "SELECT amount FROM player_aliases WHERE player_id=1 AND alias_id=?1",
                            [id],
                            |r| r.get(0),
                        )
                        .optional()
                        .map_err(|e| e.to_string())?;
                    let total = old
                        .unwrap_or(0)
                        .checked_add(amount)
                        .ok_or("alias amount overflow")?;
                    tx.execute("INSERT INTO player_aliases(player_id,alias_id,amount) VALUES (1,?1,?2) ON CONFLICT(player_id,alias_id) DO UPDATE SET amount=excluded.amount",params![id,total]).map_err(|e|e.to_string())?;
                }
                tx.commit().map_err(|e| e.to_string())?;
                Value::Map(vec![(Value::from("data"), Value::Array(Vec::new()))])
            }
            "/api/InformationVisualSkipTargetsUpdate" => {
                let csv = request["todayVisualIdCsv"]
                    .as_str()
                    .ok_or("missing todayVisualIdCsv")?;
                db.execute("INSERT INTO player_features(player_id,feature,value) VALUES (1,'information_skip',?1) ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value", [csv.as_bytes()])
                    .map_err(|e| e.to_string())?;
                Value::Map(Vec::new())
            }
            "/api/TutorialProgressUpdate" => {
                db.execute("UPDATE players SET tutorial_step=10000 WHERE id=1", [])
                    .map_err(|e| e.to_string())?;
                Value::Map(Vec::new())
            }
            "/api/OwnerStatusUpdate" => {
                let enabled = request["enabledOwnerStatus"]
                    .as_i64()
                    .ok_or("missing enabledOwnerStatus")?;
                let disabled = request["disabledOwnerStatus"]
                    .as_i64()
                    .ok_or("missing disabledOwnerStatus")?;
                db.execute(
                    "UPDATE players SET owner_status=(owner_status | ?1) & ~?2 WHERE id=1",
                    params![enabled, disabled],
                )
                .map_err(|e| e.to_string())?;
                Value::Map(Vec::new())
            }
            "/api/UserNameChange" => {
                let name = request["userName"].as_str().ok_or("missing userName")?;
                if name.trim().is_empty()
                    || name.chars().count() > 12
                    || name.chars().any(char::is_control)
                {
                    return Err("invalid userName".into());
                }
                db.execute(
                    "UPDATE players SET name=?1, name_change_count=name_change_count+1 WHERE id=1",
                    [name],
                )
                .map_err(|e| e.to_string())?;
                Value::Map(Vec::new())
            }
            "/api/MissionProgressUpdate" => {
                let ids = request["missionIds"]
                    .as_array()
                    .ok_or("missing missionIds")?;
                let rates = request["progressRates"]
                    .as_array()
                    .ok_or("missing progressRates")?;
                if ids.len() != rates.len() {
                    return Err("mission array length mismatch".into());
                }
                let mut updates = Vec::with_capacity(ids.len());
                for (id, rate) in ids.iter().zip(rates) {
                    let id = id.as_i64().filter(|v| *v > 0).ok_or("invalid mission id")?;
                    let rate = match rate {
                        Value::F32(v) => *v as f64,
                        Value::F64(v) => *v,
                        _ => return Err("invalid progress rate".into()),
                    };
                    if !rate.is_finite() {
                        return Err("invalid progress rate".into());
                    }
                    updates.push((id, rate));
                }
                let tx = db.transaction().map_err(|e| e.to_string())?;
                for (id, rate) in updates {
                    tx.execute("INSERT INTO mission_progress(player_id,mission_id,progress_rate) VALUES (1,?1,?2) ON CONFLICT(player_id,mission_id) DO UPDATE SET progress_rate=excluded.progress_rate", params![id,rate]).map_err(|e| e.to_string())?;
                }
                tx.commit().map_err(|e| e.to_string())?;
                Value::Map(Vec::new())
            }
            "/api/ApFlowerPersonalEntry" => {
                db.execute("INSERT OR IGNORE INTO player_features(player_id,feature,value) VALUES (1,'ap_flower',NULL)", [])
                    .map_err(|e| e.to_string())?;
                Value::Map(Vec::new())
            }
            "/api/MissionSituationSaveInfoUpdate" | "/api/MenuSituationSaveInfoUpdate" => {
                let Value::Binary(bytes) = &request["encodedBinary"] else {
                    return Err("missing encodedBinary".into());
                };
                let feature = if path == "/api/MissionSituationSaveInfoUpdate" {
                    "mission_situation"
                } else {
                    "menu_situation"
                };
                db.execute("INSERT INTO player_features(player_id,feature,value) VALUES (1,?1,?2) ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value", params![feature,bytes])
                    .map_err(|e| e.to_string())?;
                Value::Map(Vec::new())
            }
            _ => match crate::home::build(&db, &self.contracts, path) {
                Ok(value) => value,
                Err(error) => {
                    let fields: Vec<&str> = request
                        .as_map()
                        .into_iter()
                        .flatten()
                        .filter_map(|(k, _)| k.as_str())
                        .collect();
                    eprintln!("unknown request fields {} {:?}", path, fields);
                    return Err(error);
                }
            },
        };
        let mut encoded = Vec::new();
        rmpv::encode::write_value(&mut encoded, &response).map_err(|e| e.to_string())?;
        if request["supportDataFormat"].as_i64() == Some(1) {
            let (data, hash) = crate::pack_text(&token, &encoded).map_err(str::to_owned)?;
            Ok(GameResponse {
                body: format!("d={data}&h={hash}").into_bytes(),
                content_type: "text/plain; charset=UTF-8",
            })
        } else {
            Ok(GameResponse {
                body: crate::pack_binary(&token, &encoded).map_err(str::to_owned)?,
                content_type: "application/octet-stream",
            })
        }
    }

    pub fn dispatch(&self, path: &str, plaintext: &[u8]) -> Result<GameResponse, String> {
        let mut cursor = Cursor::new(plaintext);
        let request = rmpv::decode::read_value(&mut cursor).map_err(|e| e.to_string())?;
        if cursor.position() != plaintext.len() as u64 || !request.is_map() {
            return Err("invalid request".into());
        }
        if path == "/api/GameStartup" {
            return Ok(GameResponse {
                body: crate::startup_response(&self.token, plaintext, "127.0.0.1")
                    .map_err(str::to_owned)?,
                content_type: "application/octet-stream",
            });
        }
        let db = self.database.lock().map_err(|_| "database lock failed")?;
        let response = match path {
            "/api/OwnerStartup" => {
                let signature = Uuid::new_v4().simple().to_string();
                let session = Uuid::new_v4().to_string();
                let mut cipher = Vec::with_capacity(48);
                for _ in 0..3 {
                    cipher.extend_from_slice(Uuid::new_v4().as_bytes());
                }
                db.execute(
                    "INSERT OR IGNORE INTO players (id,name,tutorial_step,signature_id,cipher_token,login_session) VALUES (1,'Player',10000,?1,?2,?3)",
                    params![signature,cipher,session]
                ).map_err(|e| e.to_string())?;
                db.execute(
                    "INSERT OR IGNORE INTO units(id,player_id,unit_id,level) VALUES (1,1,10001,1)",
                    [],
                )
                .map_err(|e| e.to_string())?;
                db.execute("INSERT OR IGNORE INTO parties(id,player_id,name,category,unit_id) VALUES (1,1,'Party',1,1)", [])
                    .map_err(|e| e.to_string())?;
                let (signature, cipher, session): (String, Vec<u8>, String) = db
                    .query_row(
                        "SELECT signature_id,cipher_token,login_session FROM players WHERE id=1",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .map_err(|e| e.to_string())?;
                let token: String = cipher.iter().map(|b| format!("{b:02x}")).collect();
                Value::Map(vec![(
                    Value::from("data"),
                    Value::Map(vec![
                        (Value::from("ownerUniqueId"), Value::from("1")),
                        (Value::from("dmmOwnerId"), Value::from("1000001")),
                        (Value::from("userSignatureId"), Value::from(signature)),
                        (Value::from("cipherToken"), Value::from(token)),
                        (Value::from("loginSessionToken"), Value::from(session)),
                        (Value::from("dmmAccountLinkCount"), Value::from("0")),
                    ]),
                )])
            }
            "/api/MasterDataVersionCheck" => {
                let mut query = db.prepare("SELECT master_data_type,version_code FROM master_versions ORDER BY master_data_type").map_err(|e| e.to_string())?;
                let rows = query
                    .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
                    .map_err(|e| e.to_string())?;
                let mut data = Vec::new();
                for row in rows {
                    let (kind, version) = row.map_err(|e| e.to_string())?;
                    data.push(Value::Array(vec![
                        Value::from(kind.to_string()),
                        Value::from(version.to_string()),
                    ]));
                }
                Value::Map(vec![
                    (
                        Value::from("header"),
                        Value::Array(vec![
                            Value::from("masterDataType"),
                            Value::from("versionCode"),
                        ]),
                    ),
                    (Value::from("datas"), Value::Array(data)),
                ])
            }
            "/api/MasterDataDownload" => {
                let kind = request["masterDataType"]
                    .as_i64()
                    .ok_or("missing masterDataType")?;
                let data: Option<Vec<u8>> = db
                    .query_row(
                        "SELECT d.records_messagepack FROM master_data d JOIN master_versions v ON v.master_data_type=d.master_data_type AND v.version_code=d.version_code WHERE d.master_data_type=?1",
                        [kind],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?;
                let bytes = if let Some(data) = data {
                    data
                } else {
                    let mapping = &self.master_map[kind.to_string()];
                    if mapping["version_match"].as_bool() != Some(true) {
                        return Err("master data version is not verified".into());
                    }
                    let name = mapping["cache"]
                        .as_str()
                        .ok_or("master data is unavailable")?;
                    db.query_row("SELECT c.records_messagepack FROM master_cache c JOIN master_versions v ON v.master_data_type=?1 AND v.version_code=c.version_code WHERE c.name=?2", params![kind,name], |r| r.get::<_,Vec<u8>>(0))
                        .optional().map_err(|e| e.to_string())?.ok_or("master data is unavailable")?
                };
                let records =
                    rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())?;
                Value::Map(vec![(Value::from("records"), records)])
            }
            "/api/PotentialOpenListFetch" => crate::home::build(&db, &self.contracts, path)?,
            _ => return Err("unsupported endpoint".into()),
        };
        let mut encoded = Vec::new();
        rmpv::encode::write_value(&mut encoded, &response).map_err(|e| e.to_string())?;
        if path == "/api/MasterDataDownload" || path == "/api/OwnerStartup" {
            let (data, hash) = crate::pack_text(&self.token, &encoded).map_err(str::to_owned)?;
            Ok(GameResponse {
                body: format!("d={data}&h={hash}").into_bytes(),
                content_type: "text/plain; charset=UTF-8",
            })
        } else {
            Ok(GameResponse {
                body: crate::pack_binary(&self.token, &encoded).map_err(str::to_owned)?,
                content_type: "application/octet-stream",
            })
        }
    }
}
