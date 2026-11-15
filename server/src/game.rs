use rmpv::Value;
use base64::{engine::general_purpose::URL_SAFE, Engine};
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

fn migrate_database(db: &mut Connection) -> Result<(), String> {
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let columns: std::collections::HashSet<String> = {
        let mut statement = tx
            .prepare("PRAGMA table_info(players)")
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |row| row.get(1))
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>()
            .map_err(|e| e.to_string())?
    };
    if !columns.contains("free_stones") {
        tx.execute_batch(
            "ALTER TABLE players ADD COLUMN free_stones INTEGER NOT NULL DEFAULT 999999999;",
        )
        .map_err(|e| e.to_string())?;
    }
    if !columns.contains("game_money") {
        tx.execute_batch(
            "ALTER TABLE players ADD COLUMN game_money INTEGER NOT NULL DEFAULT 999999999;",
        )
        .map_err(|e| e.to_string())?;
    }
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS scenario_read_records (
            record_unique_id INTEGER PRIMARY KEY AUTOINCREMENT,
            owner_unique_id INTEGER NOT NULL REFERENCES players(id),
            adventure_id INTEGER NOT NULL CHECK(adventure_id BETWEEN 1 AND 2147483647),
            play_count INTEGER NOT NULL CHECK(play_count >= 1),
            skip_count INTEGER NOT NULL DEFAULT 0 CHECK(skip_count >= 0),
            last_read_time INTEGER NOT NULL,
            UNIQUE(owner_unique_id, adventure_id)
        );",
    )
    .map_err(|e| e.to_string())?;
    crate::equipment::initialize_schema(&tx)?;
    tx.commit().map_err(|e| e.to_string())
}


fn ensure_roster(db: &mut Connection, player_id: i64) -> Result<(), String> {
    let features: i64 = db
        .query_row(
            "SELECT count(*) FROM player_features WHERE player_id=?1 AND feature IN ('max_roster_units','max_roster_potential','max_roster_bonds_bloom')",
            [player_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if features != 3 {
        crate::roster::provision(db, player_id)?;
    }
    Ok(())
}


fn sort_settings_fetch(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let fields = contracts
        .get("/api/SortSettingsSaveInfoFetch")
        .and_then(|value| value.get("fields"))
        .and_then(|value| value.get("data"))
        .and_then(|value| value.get("fields"))
        .and_then(serde_json::Value::as_object)
        .ok_or("missing sort settings fetch contract")?;
    for (name, expected_type) in [
        ("encodedBinary", "string"),
        ("ownerUniqueId", "numeric_string"),
        ("sortSettingsSaveUniqueId", "numeric_string"),
    ] {
        if fields.get(name).and_then(|field| field.get("type")).and_then(serde_json::Value::as_str)
            != Some(expected_type)
        {
            return Err(format!("invalid sort settings fetch field: {name}"));
        }
    }
    let saved: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature='sort_settings'",
            [player_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let encoded = saved
        .as_ref()
        .map(|bytes| URL_SAFE.encode(bytes).replace('=', "."))
        .unwrap_or_default();
    Ok(Value::Map(vec![(
        Value::from("data"),
        Value::Map(vec![
            (Value::from("encodedBinary"), Value::from(encoded)),
            (Value::from("ownerUniqueId"), Value::from(player_id.to_string())),
            (Value::from("sortSettingsSaveUniqueId"), Value::from(if saved.is_some() { "1" } else { "0" })),
        ]),
    )]))
}

impl Game {
    pub fn new(mut database: Connection, token: Vec<u8>) -> Result<Self, String> {
        if token.len() != 48 {
            return Err("invalid common token".into());
        }
        migrate_database(&mut database)?;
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
            "/api/MissionSceneChangeUpdate" => {
                let new_csv = request["newSceneIdCsv"]
                    .as_str()
                    .ok_or("missing newSceneIdCsv")?;
                if new_csv.len() > 8192 {
                    return Err("scene list too large".into());
                }
                let saved: Option<Vec<u8>> = db.query_row("SELECT value FROM player_features WHERE player_id=1 AND feature='scene_changes'",[],|r|r.get(0))
                    .optional().map_err(|e|e.to_string())?;
                let old = std::str::from_utf8(saved.as_deref().unwrap_or_default())
                    .map_err(|_| "invalid saved scene list")?;
                let mut ids = std::collections::BTreeSet::new();
                for item in old
                    .split(',')
                    .chain(new_csv.split(','))
                    .filter(|x| !x.is_empty())
                {
                    ids.insert(item.parse::<i64>().map_err(|_| "invalid scene id")?);
                }
                let merged = ids
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                db.execute("INSERT INTO player_features(player_id,feature,value) VALUES (1,'scene_changes',?1) ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value", [merged.as_bytes()]).map_err(|e|e.to_string())?;
                Value::Map(Vec::new())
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
            "/api/ScenarioRead" => {
                let player: i64 = db
                    .query_row(
                        "SELECT id FROM players WHERE signature_id=?1",
                        [signature],
                        |row| row.get(0),
                    )
                    .map_err(|e| e.to_string())?;
                let adventure_id = request["adventureId"]
                    .as_i64()
                    .ok_or("invalid adventureId")?;
                let skipped = request["skipped"].as_bool().ok_or("invalid skipped")?;
                let play_number = request["playNumber"].as_i64().ok_or("invalid playNumber")?;
                crate::scenario::record_read(&mut db, player, adventure_id, skipped, play_number)?;
                Value::Map(Vec::new())
            }
            "/api/UnitListFetch" | "/api/PotentialOpenListFetch" | "/api/BondsBloomProgressFetch" => {
                let player: i64 = db
                    .query_row("SELECT id FROM players WHERE signature_id=?1", [signature], |row| row.get(0))
                    .map_err(|e| e.to_string())?;
                ensure_roster(&mut db, player)?;
                let roster = crate::roster::build(&db, &self.contracts, path, player)?;
                crate::home::preserve_existing_units(&db, path, player, roster)?
            }
            "/api/SettingsChange" | "/api/SettingsFetch" => {
                let player: i64 = db.query_row("SELECT id FROM players WHERE signature_id=?1", [signature], |row| row.get(0)).map_err(|e| e.to_string())?;
                if path == "/api/SettingsChange" { crate::settings::update(&mut db, player, &request)? } else { crate::settings::fetch(&db, &self.contracts, player)? }
            }
            "/api/RuneListFetch" => {
                let player: i64 = db.query_row("SELECT id FROM players WHERE signature_id=?1", [signature], |row| row.get(0)).map_err(|e| e.to_string())?;
                crate::equipment::build_rune_list(&db, &self.contracts, player)?
            }
            "/api/EquipmentListFetch" => {
                let player: i64 = db.query_row("SELECT id FROM players WHERE signature_id=?1", [signature], |row| row.get(0)).map_err(|e| e.to_string())?;
                crate::equipment::build(&db, &self.contracts, player)?
            }
            "/api/SortSettingsSaveInfoUpdate" => {
                let player: i64 = db
                    .query_row("SELECT id FROM players WHERE signature_id=?1", [signature], |row| row.get(0))
                    .map_err(|e| e.to_string())?;
                // Assumption: like mission/menu saves, the client's encodedBinary update is a MessagePack bin.
                let Value::Binary(bytes) = &request["encodedBinary"] else {
                    return Err("missing binary encodedBinary".into());
                };
                let tx = db.transaction().map_err(|e| e.to_string())?;
                tx.execute(
                    "INSERT INTO player_features(player_id,feature,value) VALUES(?1,'sort_settings',?2)
                     ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
                    params![player, bytes],
                )
                .map_err(|e| e.to_string())?;
                tx.commit().map_err(|e| e.to_string())?;
                Value::Map(Vec::new())
            }
            "/api/SortSettingsSaveInfoFetch" => {
                let player: i64 = db
                    .query_row("SELECT id FROM players WHERE signature_id=?1", [signature], |row| row.get(0))
                    .map_err(|e| e.to_string())?;
                sort_settings_fetch(&db, &self.contracts, player)?
            }
            "/api/HaremBrowse" | "/api/HaremBrowseListFetch" => {
                let player: i64 = db.query_row("SELECT id FROM players WHERE signature_id=?1", [signature], |row| row.get(0)).map_err(|e| e.to_string())?;
                if path == "/api/HaremBrowse" {
                    let harem_id = request["haremId"].as_i64().ok_or("invalid haremId")?;
                    let browse_number = request["browseNumber"].as_i64().ok_or("invalid browseNumber")?;
                    crate::scenario::record_harem_browse(&mut db, player, harem_id, browse_number)?;
                    Value::Map(Vec::new())
                } else {
                    crate::scenario::fetch_harem_browse_records(&db, &self.contracts, player)?
                }
            }
            "/api/ScenarioReadRecordFetch" => {
                let player: i64 = db
                    .query_row(
                        "SELECT id FROM players WHERE signature_id=?1",
                        [signature],
                        |row| row.get(0),
                    )
                    .map_err(|e| e.to_string())?;
                crate::scenario::fetch_records(&db, &self.contracts, player)?
            }
            "/api/MainQuestRead" | "/api/PlayedMainQuestUpdate" => {
                let episode=request["mainQuestEpisodeId"].as_i64().filter(|v|*v>0).ok_or("invalid mainQuestEpisodeId")?;
                if path == "/api/MainQuestRead" {
                    crate::battle::read_adventure(&mut db,1,episode)?;
                } else {
                    db.execute("UPDATE players SET last_played_episode=?1 WHERE id=1",[episode]).map_err(|e|e.to_string())?;
                }
                Value::Map(Vec::new())
            }
            "/api/MainQuestStart" => {
                let player: i64 = db
                    .query_row(
                        "SELECT id FROM players WHERE signature_id=?1",
                        [signature],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())?;
                let get_id = |key: &str| {
                    request[key]
                        .as_i64()
                        .filter(|v| *v > 0 && *v <= i32::MAX as i64)
                        .ok_or_else(|| format!("invalid {key}"))
                };
                let episode = get_id("mainQuestEpisodeId")?;
                let difficulty = get_id("mainQuestDifficulty")?;
                let party = get_id("partyUniqueId")?;
                let now = i64::try_from(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_err(|e| e.to_string())?
                        .as_secs(),
                )
                .map_err(|e| e.to_string())?;
                crate::battle::start(&mut db, player, episode, difficulty, party, now)?;
                // shortcut: provisional response until the original start response is verified.
                Value::Map(Vec::new())
            }
            "/api/BattleSessionFetch" => {
                if !request["extraFetching"].is_nil()
                    && request["extraFetching"].as_bool().is_none()
                {
                    return Err("invalid extraFetching".into());
                }
                if request["extraFetching"].as_bool() == Some(true) {
                    return Err("extra drops not implemented".into());
                }
                let player: i64 = db
                    .query_row(
                        "SELECT id FROM players WHERE signature_id=?1",
                        [signature],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())?;
                let active: Option<(i64, String, i64, i64, i64, i64, i64)> = db.query_row(
                    "SELECT id,token,episode_id,difficulty,party_id,wave_id,started_at FROM battle_sessions WHERE player_id=?1 AND status='active'",
                    [player], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))
                ).optional().map_err(|e| e.to_string())?;
                if let Some((id, token, episode, difficulty, party, wave, started_at)) = active {
                    // shortcut: provisional session fields and common rule until client behavior is verified.
                    Value::Map(vec![
                        (Value::from("started"), Value::from(true)),
                        (
                            Value::from("data"),
                            Value::Map(vec![
                                (Value::from("battleSessionUniqueId"), Value::from(id)),
                                (Value::from("ownerUniqueId"), Value::from(player)),
                                (Value::from("battleSessionToken"), Value::from(token)),
                                (Value::from("waveId"), Value::from(wave)),
                                (Value::from("battleRuleId"), Value::from(1)),
                                (Value::from("partyUniqueId"), Value::from(party)),
                                (Value::from("partyEntryJson"), Value::from("")),
                                (Value::from("mainQuestEpisodeId"), Value::from(episode)),
                                (Value::from("mainQuestDifficulty"), Value::from(difficulty)),
                                (Value::from("sessionStartTime"), Value::from(started_at)),
                            ]),
                        ),
                    ])
                } else {
                    Value::Map(vec![(Value::from("started"), Value::from(false))])
                }
            }
            "/api/MainQuestSucceed" | "/api/MainQuestFail" => {
                let player: i64 = db
                    .query_row(
                        "SELECT id FROM players WHERE signature_id=?1",
                        [signature],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())?;
                let token = request["battleSessionToken"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("missing battleSessionToken")?;
                if path == "/api/MainQuestSucceed" {
                    match &request["dropBonusBinary"] {
                        Value::Nil => (),
                        Value::Binary(bytes) if bytes.is_empty() => (),
                        Value::Binary(_) => return Err("drop bonuses not implemented".into()),
                        _ => return Err("invalid dropBonusBinary".into()),
                    }
                }
                let outcome = if path == "/api/MainQuestSucceed" {
                    crate::battle::Outcome::Success
                } else {
                    crate::battle::Outcome::Failure
                };
                crate::battle::finish(&mut db, player, token, outcome)?;
                // shortcut: provisional response until the original finish response is verified.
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
        let mut db = self.database.lock().map_err(|_| "database lock failed")?;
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
                db.execute("INSERT OR IGNORE INTO player_backgrounds(id,player_id,background_id) VALUES (1,1,3)", [])
                    .map_err(|e| e.to_string())?;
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
            "/api/UnitListFetch" | "/api/PotentialOpenListFetch" | "/api/BondsBloomProgressFetch" => {
                ensure_roster(&mut db, 1)?;
                let roster = crate::roster::build(&db, &self.contracts, path, 1)?;
                crate::home::preserve_existing_units(&db, path, 1, roster)?
            }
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
