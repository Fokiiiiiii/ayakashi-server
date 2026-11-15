use axum::{
    body::Bytes,
    extract::{OriginalUri, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::any,
    Json, Router,
};
use ayakashi_re::sdk::Sdk;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    env,
    error::Error,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};

struct SdkState {
    sdk: Sdk,
    client: reqwest::Client,
    database: Arc<Mutex<Connection>>,
}

const DMM_CALLBACK_PATH: &str = "/dmm/DmmAndroidPaymentCallBack";

fn issue_local_dmm_order(db: &mut Connection, body: &[u8]) -> Result<Value, StatusCode> {
    let request: Value = serde_json::from_slice(body).map_err(|_| StatusCode::BAD_REQUEST)?;
    let items = request["paymentItems"]
        .as_array()
        .filter(|items| items.len() == 1)
        .ok_or(StatusCode::BAD_REQUEST)?;
    let item = &items[0];
    if item["quantity"].as_i64() != Some(1) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let product_id = item["itemId"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or(StatusCode::BAD_REQUEST)?;

    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let (count, issuer): (i64, Option<i64>) = tx
        .query_row("SELECT count(*), min(id) FROM players", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let issuer = issuer
        .filter(|id| count == 1 && *id > 0)
        .ok_or(StatusCode::CONFLICT)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS local_dmm_orders(
            payment_id TEXT PRIMARY KEY,
            payment_item_id INTEGER NOT NULL,
            price INTEGER NOT NULL,
            owner_id INTEGER NULL,
            status TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS local_dmm_order_issuers(
            payment_id TEXT PRIMARY KEY REFERENCES local_dmm_orders(payment_id),
            owner_id INTEGER NOT NULL REFERENCES players(id)
        );",
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let bytes: Vec<u8> = tx
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name='paim'",
            [],
            |row| row.get(0),
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let records = rmpv::decode::read_value(&mut std::io::Cursor::new(bytes))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let rows = records
        .as_array()
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
    let header = rows
        .first()
        .and_then(rmpv::Value::as_array)
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
    let field = |name: &str| {
        header
            .iter()
            .position(|value| value.as_str() == Some(name))
            .ok_or(StatusCode::INTERNAL_SERVER_ERROR)
    };
    let id_index = field("paymentItemId")?;
    let product_index = field("dmmReleaseProductId")?;
    let price_index = field("money")?;
    let integer = |value: &rmpv::Value| {
        value
            .as_i64()
            .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
    };
    let mut found = None;
    for row in rows.iter().skip(1) {
        let values = row
            .as_array()
            .filter(|values| values.len() == header.len())
            .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
        if values[product_index].as_str() == Some(product_id) {
            if found.is_some() {
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
            let payment_item_id = integer(&values[id_index])
                .filter(|id| *id > 0)
                .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
            let price = integer(&values[price_index])
                .filter(|price| *price > 0)
                .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
            found = Some((payment_item_id, price));
        }
    }
    let (payment_item_id, price) = found.ok_or(StatusCode::BAD_REQUEST)?;
    let payment_id = uuid::Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO local_dmm_orders(payment_id,payment_item_id,price,owner_id,status)
         VALUES(?1,?2,?3,NULL,'issued')",
        rusqlite::params![payment_id, payment_item_id, price],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tx.execute(
        "INSERT INTO local_dmm_order_issuers(payment_id,owner_id) VALUES(?1,?2)",
        rusqlite::params![payment_id, issuer],
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tx.commit().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let ordered_time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64;
    Ok(json!({
        "IdIssued": 1,
        "entry": {
            "paymentId": payment_id,
            "status": 1,
            "transactionUrl": local_dmm_transaction_url(&payment_id),
            "orderedTime": ordered_time
        }
    }))
}

fn local_dmm_transaction_url(payment_id: &str) -> String {
    format!("https://game.ayarabu.com{DMM_CALLBACK_PATH}?paymentId={payment_id}")
}

fn finish_local_dmm_order(
    db: &mut Connection,
    payment_id: &str,
) -> Result<(StatusCode, Value), StatusCode> {
    if uuid::Uuid::parse_str(payment_id).is_err() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .as_secs() as i64;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let order: Option<(Option<i64>, String, i64, i64)> = tx.query_row(
        "SELECT owner_id,status,payment_item_id,price FROM local_dmm_orders WHERE payment_id=?1",
        [payment_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    ).optional().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let (owner, status, item, price) = order.ok_or(StatusCode::NOT_FOUND)?;
    if status == "issued" && owner.is_none() {
        return Ok((StatusCode::ACCEPTED, json!({"entry":{"status":1}})));
    }
    let owner = owner
        .filter(|owner| *owner > 0)
        .ok_or(StatusCode::CONFLICT)?;
    if !matches!(status.as_str(), "claimed" | "completed") {
        return Err(StatusCode::CONFLICT);
    }
    let hash = Sha256::digest(payment_id.as_bytes()).to_vec();
    let settlement: Option<(i64, Option<String>)> = tx
        .query_row(
            "SELECT s.settlement_id,s.settlement_token
         FROM dmm_payment_receipts r
         JOIN dmm_payment_settlements s ON s.settlement_id=r.settlement_id
             AND s.player_id=r.player_id AND s.payment_item_id=r.payment_item_id
         WHERE r.player_id=?1 AND r.payment_id_sha256=?2
             AND r.payment_item_id=?3 AND r.price=?4",
            rusqlite::params![owner, hash, item, price],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let (settlement_id, token) = settlement.ok_or(StatusCode::CONFLICT)?;
    if status == "claimed" {
        let changed = tx
            .execute(
                "UPDATE local_dmm_orders SET status='completed'
             WHERE payment_id=?1 AND owner_id=?2 AND status='claimed'",
                rusqlite::params![payment_id, owner],
            )
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if changed != 1 {
            return Err(StatusCode::CONFLICT);
        }
    }
    tx.commit().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let token = token.unwrap_or_else(|| format!("local:{payment_id}"));
    let decided =
        ayakashi_re::purchase::decide_dmm_payment_at(db, owner, settlement_id, 2, &token, now)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !matches!(decided, 2 | 3) {
        return Err(StatusCode::CONFLICT);
    }
    ayakashi_re::purchase::liquidate_dmm_payment_at(db, owner, settlement_id, now)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((StatusCode::OK, json!({"entry":{"status":2}})))
}

fn sdk_request_log(method: &Method, host: &str, uri: &axum::http::Uri) -> String {
    format!("SDK {} {}{}", method, host, uri.path())
}

async fn handle(
    State(state): State<Arc<SdkState>>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let host = headers
        .get("x-local-original-host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let path = uri.path();
    eprintln!("{}", sdk_request_log(&method, host, &uri));
    if is_direct_dmm_payment_request(host, &method, path) {
        let result = state
            .database
            .lock()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
            .and_then(|mut db| issue_local_dmm_order(&mut db, &body));
        return match result {
            Ok(response) => (StatusCode::CREATED, Json(response)).into_response(),
            Err(status) => status.into_response(),
        };
    }
    if host == "game.ayarabu.com"
        && path == DMM_CALLBACK_PATH
        && (method == Method::GET || method == Method::POST)
    {
        let params =
            serde_urlencoded::from_str::<HashMap<String, String>>(uri.query().unwrap_or(""));
        let payment_id = params
            .ok()
            .and_then(|params| params.get("paymentId").cloned());
        let Some(payment_id) = payment_id else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        if uuid::Uuid::parse_str(&payment_id).is_err() {
            return StatusCode::BAD_REQUEST.into_response();
        }
        if method == Method::GET {
            let exists = state.database.lock().ok().and_then(|db| {
                db.query_row(
                    "SELECT 1 FROM local_dmm_orders WHERE payment_id=?1",
                    [&payment_id],
                    |_| Ok(()),
                )
                .optional()
                .ok()
            });
            return match exists {
                Some(Some(())) => axum::response::Html(
                    "<!doctype html><html lang='ja'><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'><title>アイテム購入</title><body><h1>アイテム購入</h1><p>ローカル無料モードで決済を完了します。</p><form method='post'><button type='submit'>完了</button></form></body></html>"
                ).into_response(),
                Some(None) => StatusCode::NOT_FOUND.into_response(),
                None => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            };
        }
        let result = state
            .database
            .lock()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
            .and_then(|mut db| finish_local_dmm_order(&mut db, &payment_id));
        return match result {
            Ok((StatusCode::OK, _)) => {
                let result = json!({"response_code":"ok", "kind":1, "paymentId":payment_id, "errorKind":0});
                axum::response::Html(format!(
                    r#"<!doctype html><html lang="ja"><meta charset="utf-8"><title>決済完了</title><body><p>ローカル無料決済が完了しました。</p><script>if (window.dmm) {{ window.dmm.executeCommand("close", JSON.stringify({result})); }}</script></body></html>"#
                )).into_response()
            },
            Ok((StatusCode::ACCEPTED, _)) => (StatusCode::ACCEPTED, axum::response::Html(
                "<!doctype html><html lang='ja'><meta charset='utf-8'><title>確認中</title><body><p>所有者の確認を待っています。</p><form method='post'><button type='submit'>再確認</button></form></body></html>"
            )).into_response(),
            Ok(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            Err(status) => status.into_response(),
        };
    }
    if host == "osapi.dmm.com" && method == Method::GET && path == "/gadgets/makeRequest" {
        let query = uri.query().unwrap_or("");
        let params = serde_urlencoded::from_str::<HashMap<String, String>>(query).ok();
        if let Some(params) = params.as_ref() {
            let target = "https://osapi.dmm.com/social_android/rest/payment/@me/@self/@app";
            if params.get("url").map(String::as_str) == Some(target) {
                if params.get("httpMethod").map(String::as_str) != Some("POST") {
                    return StatusCode::BAD_REQUEST.into_response();
                }
                let Some(post_data) = params.get("postData") else {
                    return StatusCode::BAD_REQUEST.into_response();
                };
                let result = state
                    .database
                    .lock()
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
                    .and_then(|mut db| issue_local_dmm_order(&mut db, post_data.as_bytes()));
                let (status, body) = match result {
                    Ok(value) => (StatusCode::CREATED, value.to_string()),
                    Err(status) => (status, String::new()),
                };
                let wrapper = json!({target: {"rc": status.as_u16(), "body": body,
                    "headers": {"Content-Type": "application/json; charset=UTF-8"}}});
                return (
                    [(header::CONTENT_TYPE, "application/json; charset=UTF-8")],
                    format!("throw 1; < don't be evil' >{wrapper}"),
                )
                    .into_response();
            }
        }
        return handle_osapi(&state.client, query).await;
    }
    let sdk = &state.sdk;
    let result: Result<Value, String> = match (host, method.as_str(), path) {
        ("api.store.games.dmm.com", "GET", "/maintenance") => Ok(json!({"maintenance":null})),
        ("api.store.games.dmm.com", "GET", "/address-info") => Ok(json!({
            "country_code":"JP","domain":"","city":"","company":"","network_type":"",
            "adult_link_disable":false,"is_special_country":false,"is_restricted_country":false
        })),
        ("api.store.games.dmm.com", "GET", "/document-agreement/get") => {
            Ok(json!({"documents":[]}))
        }
        ("api.store.games.dmm.com", "POST", "/log/sdk/usage") => {
            return StatusCode::NO_CONTENT.into_response()
        }
        ("www.dmm.co.jp", "POST", "/service/freegame/-/app/=/env=develop/") => {
            match serde_json::from_slice::<Value>(&body) {
                Ok(value) => {
                    eprintln!(
                        "SDK command {}",
                        value["command"].as_str().unwrap_or("<missing>")
                    );
                    sdk.command(&value)
                }
                Err(_) => Err("invalid JSON".into()),
            }
        }
        ("gw.dmmapis.com", "POST", "/connect/v1/token") => {
            match serde_json::from_slice::<Value>(&body) {
                Ok(value) => sdk.refresh_or_exchange_token(&value),
                Err(_) => Err("invalid JSON".into()),
            }
        }
        ("gw.dmmapis.com", "POST", "/authorization/v1/token/revoke") => {
            match serde_urlencoded::from_bytes::<HashMap<String, String>>(&body) {
                Ok(fields) => fields.get("token").ok_or_else(|| "invalid token request".to_owned())
                    .and_then(|token| sdk.revoke_local_access_token(token))
                    .map(|()| json!({"header":{"result_code":0,"response_id":uuid::Uuid::new_v4().to_string()}})),
                Err(_) => Err("invalid token request".into()),
            }
        }
        ("gw.dmmapis.com", "POST", "/connect/v1/issueSessionId") => {
            match serde_json::from_slice::<Value>(&body) {
                Ok(value) => sdk.issue_session(&value),
                Err(_) => Err("invalid JSON".into()),
            }
        }
        _ => return StatusCode::NOT_IMPLEMENTED.into_response(),
    };
    match result {
        Ok(value) => Json(value).into_response(),
        Err(error)
            if matches!(
                error.as_str(),
                "invalid JSON"
                    | "missing user_id"
                    | "unknown user_id"
                    | "unsupported SDK command"
                    | "invalid token request"
                    | "invalid token"
            ) =>
        {
            StatusCode::BAD_REQUEST.into_response()
        }
        Err(error) if error == "single player required" => StatusCode::CONFLICT.into_response(),
        Err(error) => {
            eprintln!("SDK database error: {error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

const DMM_PAYMENT_PATH: &str = "/social_android/rest/payment/@me/@self/@app";

fn is_direct_dmm_payment_request(host: &str, method: &Method, path: &str) -> bool {
    host == "osapi.dmm.com" && method == Method::POST && path == DMM_PAYMENT_PATH
}

#[cfg(test)]
fn payment_request_shape(body: &str) -> String {
    use serde_json::{Map, Value};

    fn key_name(key: &str) -> String {
        if key.len() <= 64
            && key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-.".contains(&byte))
        {
            key.to_owned()
        } else {
            "<redacted-key>".into()
        }
    }

    fn kind(value: &Value) -> &'static str {
        match value {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        }
    }

    fn keys(object: Option<&Map<String, Value>>) -> String {
        object
            .into_iter()
            .flat_map(|object| object.iter())
            .take(32)
            .map(|(key, value)| format!("{}:{}", key_name(key), kind(value)))
            .collect::<Vec<_>>()
            .join(",")
    }

    fn scalar(object: Option<&Map<String, Value>>, name: &str) -> Option<String> {
        let value = object?.get(name)?;
        let text = value
            .as_i64()
            .map(|number| number.to_string())
            .or_else(|| value.as_str().map(str::to_owned))?;
        (!text.is_empty()
            && text.len() <= 96
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-.".contains(&byte)))
        .then_some(text)
    }

    fn hash(object: Option<&Map<String, Value>>, name: &str) -> String {
        let raw = object
            .and_then(|object| object.get(name))
            .and_then(|value| match value {
                Value::String(value) => Some(value.as_bytes().to_vec()),
                Value::Number(_) | Value::Bool(_) => Some(value.to_string().into_bytes()),
                _ => None,
            });
        raw.map(|value| {
            let digest = format!("{:x}", Sha256::digest(value));
            digest[..12].to_owned()
        })
        .unwrap_or_else(|| "absent".into())
    }

    let parsed = serde_json::from_str::<Value>(body).ok().or_else(|| {
        serde_urlencoded::from_str::<HashMap<String, String>>(body)
            .ok()
            .map(|fields| json!(fields))
    });
    let request = parsed.as_ref().and_then(Value::as_object);
    let params_value = parsed.as_ref().and_then(|value| value.get("params"));
    let params_parsed = params_value
        .and_then(Value::as_str)
        .and_then(|value| serde_json::from_str::<Value>(value).ok());
    let params = params_value
        .and_then(Value::as_object)
        .or_else(|| params_parsed.as_ref().and_then(Value::as_object));
    let payment_items = request
        .and_then(|object| object.get("paymentItems"))
        .and_then(Value::as_array)
        .map(|items| {
            let details = items
                .iter()
                .take(5)
                .enumerate()
                .map(|(index, item)| {
                    let object = item.as_object();
                    let fields = [
                        "paymentItemId",
                        "itemId",
                        "item_id",
                        "productId",
                        "product_id",
                        "sku",
                        "id",
                        "buyCount",
                        "quantity",
                        "count",
                    ]
                    .iter()
                    .filter_map(|name| scalar(object, name).map(|value| format!("{name}={value}")))
                    .collect::<Vec<_>>()
                    .join(",");
                    format!(
                        "item{index}_type={} item{index}_keys=[{}] item{index}_fields=[{}]",
                        kind(item),
                        keys(object),
                        fields
                    )
                })
                .collect::<Vec<_>>()
                .join(";");
            format!("count={} [{}]", items.len(), details)
        })
        .unwrap_or_else(|| "absent".into());
    let callback_location = request
        .and_then(|object| object.get("callbackUrl"))
        .and_then(Value::as_str)
        .and_then(|value| reqwest::Url::parse(value).ok())
        .and_then(|url| {
            if !matches!(url.scheme(), "http" | "https") {
                return None;
            }
            let host = url.host_str()?;
            let path = url
                .path_segments()?
                .map(|segment| {
                    let lower = segment.to_ascii_lowercase();
                    let token_like = segment.len() >= 12
                        && segment.bytes().any(|byte| byte.is_ascii_alphabetic())
                        && segment.bytes().any(|byte| byte.is_ascii_digit());
                    if segment.len() > 40
                        || token_like
                        || ["token", "secret", "signature", "auth"]
                            .iter()
                            .any(|word| lower.contains(word))
                    {
                        "<redacted>"
                    } else {
                        segment
                    }
                })
                .collect::<Vec<_>>()
                .join("/");
            Some(format!("{}://{host}/{path}", url.scheme()))
        })
        .unwrap_or_else(|| "unavailable".into());
    let fields = [
        "paymentItemId",
        "itemId",
        "productId",
        "buyCount",
        "quantity",
        "count",
    ]
    .iter()
    .filter_map(|name| {
        scalar(params, name)
            .or_else(|| scalar(request, name))
            .map(|value| format!("{name}={value}"))
    })
    .collect::<Vec<_>>()
    .join(",");
    let status = ["status", "paymentStatus", "settlementState"]
        .iter()
        .find_map(|name| {
            scalar(params, name)
                .or_else(|| scalar(request, name))
                .and_then(|value| value.parse::<u8>().ok())
                .filter(|value| (1..=5).contains(value))
                .map(|value| format!("{name}={value}"))
        })
        .unwrap_or_else(|| "status=absent".into());
    let owner_present = ["ownerId", "userId", "viewerId"].iter().any(|name| {
        params.is_some_and(|object| object.contains_key(*name))
            || request.is_some_and(|object| object.contains_key(*name))
    });
    let order_hash = ["orderId", "requestId", "paymentId", "transactionId"]
        .iter()
        .find_map(|name| {
            let value = params
                .and_then(|object| object.get(*name))
                .or_else(|| request.and_then(|object| object.get(*name)))?;
            let raw = match value {
                Value::String(value) => value.as_bytes().to_vec(),
                Value::Number(_) | Value::Bool(_) => value.to_string().into_bytes(),
                _ => return None,
            };
            let digest = format!("{:x}", Sha256::digest(raw));
            Some(digest[..12].to_owned())
        })
        .unwrap_or_else(|| "absent".into());
    let unique_hash = hash(params, "uniqueId");
    let settlement_hash = hash(params, "settlementToken");
    format!(
        "body_bytes={} top_keys=[{}] params_keys=[{}] safe_fields=[{}] payment_items=[{}] callback_location={} {} owner_id_present={} order_key_sha256={} unique_id_sha256={} settlement_token_sha256={}",
        body.len(),
        keys(request),
        keys(params),
        fields,
        payment_items,
        callback_location,
        status,
        owner_present,
        order_hash,
        unique_hash,
        settlement_hash
    )
}

async fn handle_osapi(client: &reqwest::Client, query: &str) -> Response {
    let params: HashMap<String, String> = match serde_urlencoded::from_str(query) {
        Ok(value) => value,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    let (Some(target), Some(post_data)) = (params.get("url"), params.get("postData")) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let _url = match reqwest::Url::parse(target) {
        Ok(value)
            if value.scheme() == "https"
                && value.host_str() == Some("game.ayarabu.com")
                && value.username().is_empty()
                && value.password().is_none()
                && value.port().is_none()
                && value.query().is_none()
                && value.fragment().is_none()
                && value.path() == "/api/OwnerStartup" =>
        {
            value
        }
        _ => {
            if target == "https://osapi.dmm.com/social_android/rest/payment/@me/@self/@app" {
                eprintln!(
                    "SDK DMM payment response status=400 response_body_bytes=0 outcome=unmapped_local_target"
                );
            }
            return StatusCode::BAD_REQUEST.into_response();
        }
    };
    if params.get("httpMethod").map(String::as_str) != Some("POST") {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let reply = match client
        .post("http://127.0.0.1:18082/api/OwnerStartup")
        .header("content-type", "application/x-www-form-urlencoded")
        .header("x-authentication-type", "DMM")
        .body(post_data.clone())
        .send()
        .await
    {
        Ok(value) => value,
        Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
    };
    let status = reply.status().as_u16();
    let error = reply
        .headers()
        .get("x-error-code")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let time = reply
        .headers()
        .get("x-server-time")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let body = match reply.text().await {
        Ok(value) => value,
        Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
    };
    let mut root = serde_json::Map::new();
    root.insert(target.to_owned(), json!({
        "rc":status,"body":body,
        "headers":{"Content-Type":"text/plain; charset=UTF-8","X-Error-Code":error,"X-Server-Time":time}
    }));
    let encoded = format!("throw 1; < don't be evil' >{}", Value::Object(root));
    (
        [(header::CONTENT_TYPE, "application/json; charset=UTF-8")],
        encoded,
    )
        .into_response()
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let first = args.next().ok_or("usage: sdk-server DATABASE.sqlite")?;
    if first == "--bootstrap-refresh-hash" {
        use std::io::Read;
        let path = args.next().ok_or("missing database path")?;
        let user_id = args
            .next()
            .ok_or("missing user id")?
            .into_string()
            .map_err(|_| "invalid user id")?;
        if args.next().is_some() {
            return Err("unexpected argument".into());
        }
        let mut input = String::new();
        std::io::stdin().take(130).read_to_string(&mut input)?;
        let hex = input.trim();
        if hex.len() != 64 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("expected 64 hexadecimal SHA-256 characters on stdin".into());
        }
        let hash = (0..64)
            .step_by(2)
            .map(|index| u8::from_str_radix(&hex[index..index + 2], 16))
            .collect::<Result<Vec<_>, _>>()?;
        let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let sdk = Sdk::new(db)?;
        sdk.bootstrap_local_refresh_hash(&user_id, &hash)?;
        return Ok(());
    }
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    let sdk = Sdk::new(Connection::open(&first)?)?;
    let database = Arc::new(Mutex::new(Connection::open(first)?));
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()?;
    let state = Arc::new(SdkState {
        sdk,
        client,
        database,
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:18083").await?;
    eprintln!("local SDK service listening on 127.0.0.1:18083");
    axum::serve(
        listener,
        Router::new().fallback(any(handle)).with_state(state),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn osapi_rejects_unexpected_targets_and_methods() {
        let client = reqwest::Client::new();
        for target in [
            "http://game.ayarabu.com/api/OwnerStartup",
            "https://other.example/api/OwnerStartup",
            "https://user@game.ayarabu.com/api/OwnerStartup",
            "https://game.ayarabu.com:444/api/OwnerStartup",
            "https://game.ayarabu.com/api/OwnerStartup?extra=1",
            "https://game.ayarabu.com/api/OwnerStartup#fragment",
            "https://game.ayarabu.com/api/Other",
            "https://osapi.dmm.com/social_android/rest/payment/@me/@self/@app",
        ] {
            let query = serde_urlencoded::to_string([
                ("url", target),
                ("httpMethod", "POST"),
                ("postData", "x=1"),
            ])
            .unwrap();
            assert_eq!(
                handle_osapi(&client, &query).await.status(),
                StatusCode::BAD_REQUEST,
                "{target}"
            );
        }
        let query = serde_urlencoded::to_string([
            ("url", "https://game.ayarabu.com/api/OwnerStartup"),
            ("httpMethod", "GET"),
            ("postData", "x=1"),
        ])
        .unwrap();
        assert_eq!(
            handle_osapi(&client, &query).await.status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            handle_osapi(&client, "").await.status(),
            StatusCode::BAD_REQUEST
        );
    }

    #[test]
    fn osapi_payment_diagnostics_redact_secret_values() {
        let summary = payment_request_shape(
            r#"{"params":{"paymentItemId":321,"buyCount":2,"orderId":"sensitive-order","oauth_token":"sensitive-token","ownerId":"1000001","status":2,"uniqueId":"private-unique","settlementToken":"private-settlement"}}"#,
        );
        assert!(summary.contains("paymentItemId=321"));
        assert!(summary.contains("buyCount=2"));
        assert!(summary.contains("status=2"));
        assert!(summary.contains("order_key_sha256="));
        assert!(summary.contains("unique_id_sha256="));
        assert!(summary.contains("settlement_token_sha256="));
        assert!(summary.contains("owner_id_present=true"));
        assert!(!summary.contains("sensitive"));
        assert!(!summary.contains("private"));
        assert!(!summary.contains("1000001"));
    }

    #[test]
    fn recognizes_direct_dmm_payment_post_only() {
        assert!(is_direct_dmm_payment_request(
            "osapi.dmm.com",
            &Method::POST,
            "/social_android/rest/payment/@me/@self/@app"
        ));
        assert!(!is_direct_dmm_payment_request(
            "osapi.dmm.com",
            &Method::GET,
            "/social_android/rest/payment/@me/@self/@app"
        ));
        assert!(!is_direct_dmm_payment_request(
            "other.example",
            &Method::POST,
            "/social_android/rest/payment/@me/@self/@app"
        ));
    }

    #[test]
    fn local_orders_require_one_player_and_rollback_with_issuer_failure() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys=ON;
             CREATE TABLE players(id INTEGER PRIMARY KEY);
             CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB NOT NULL);
             CREATE TABLE local_dmm_orders(payment_id TEXT PRIMARY KEY,payment_item_id INTEGER NOT NULL,price INTEGER NOT NULL,owner_id INTEGER,status TEXT NOT NULL);
             CREATE TABLE local_dmm_order_issuers(payment_id TEXT PRIMARY KEY REFERENCES local_dmm_orders(payment_id),owner_id INTEGER NOT NULL REFERENCES players(id));
             INSERT INTO local_dmm_orders VALUES('old-order',9,10,NULL,'issued');"
        ).unwrap();
        let rows = rmpv::Value::Array(vec![
            rmpv::Value::Array(vec![
                "paymentItemId".into(),
                "dmmReleaseProductId".into(),
                "money".into(),
            ]),
            rmpv::Value::Array(vec![10002.into(), "shiki_passport_2".into(), 1200.into()]),
        ]);
        let mut master = Vec::new();
        rmpv::encode::write_value(&mut master, &rows).unwrap();
        db.execute("INSERT INTO master_cache VALUES('paim',?1)", [master])
            .unwrap();
        let request = br#"{"paymentItems":[{"itemId":"shiki_passport_2","quantity":1}]}"#;
        assert_eq!(
            issue_local_dmm_order(&mut db, request).unwrap_err(),
            StatusCode::CONFLICT
        );
        db.execute("INSERT INTO players VALUES(77)", []).unwrap();
        let result = issue_local_dmm_order(&mut db, request).unwrap();
        let payment_id = result["entry"]["paymentId"].as_str().unwrap();
        let row: (i64, Option<i64>, String) = db
            .query_row(
                "SELECT i.owner_id,o.owner_id,o.status FROM local_dmm_order_issuers i
             JOIN local_dmm_orders o ON o.payment_id=i.payment_id WHERE i.payment_id=?1",
                [payment_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, (77, None, "issued".into()));
        db.execute("INSERT INTO players VALUES(78)", []).unwrap();
        assert_eq!(
            issue_local_dmm_order(&mut db, request).unwrap_err(),
            StatusCode::CONFLICT
        );
        db.execute("DELETE FROM players WHERE id=78", []).unwrap();
        db.execute_batch(
            "CREATE TRIGGER fail_issuer BEFORE INSERT ON local_dmm_order_issuers
            BEGIN SELECT RAISE(ABORT,'forced'); END;",
        )
        .unwrap();
        assert_eq!(
            issue_local_dmm_order(&mut db, request).unwrap_err(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        let counts: (i64, i64) = db.query_row(
            "SELECT (SELECT count(*) FROM local_dmm_orders),(SELECT count(*) FROM local_dmm_order_issuers)",
            [], |row| Ok((row.get(0)?, row.get(1)?)),
        ).unwrap();
        assert_eq!(counts, (2, 1));
        assert_eq!(
            db.query_row(
                "SELECT status FROM local_dmm_orders WHERE payment_id='old-order'",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
            "issued"
        );
    }

    #[test]
    fn sdk_request_log_omits_token_query() {
        let uri = "/connect/v1/token?refresh_token=private-refresh&token=private-access"
            .parse::<axum::http::Uri>()
            .unwrap();
        let line = sdk_request_log(&Method::POST, "gw.dmmapis.com", &uri);
        assert_eq!(line, "SDK POST gw.dmmapis.com/connect/v1/token");
        assert!(!line.contains("private"));
    }

    #[tokio::test]
    async fn local_bootstrap_requires_identity_and_single_player_on_each_issuance() {
        use axum::{body::to_bytes, http::Uri};
        use rusqlite::OpenFlags;
        let uri = format!("file:{}?mode=memory&cache=shared", uuid::Uuid::new_v4());
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_URI;
        let anchor = Connection::open_with_flags(&uri, flags).unwrap();
        anchor
            .execute_batch("CREATE TABLE players(id INTEGER PRIMARY KEY);")
            .unwrap();
        let sdk = Sdk::new(Connection::open_with_flags(&uri, flags).unwrap()).unwrap();
        let identity = sdk.command(&json!({"command":"User.Check"})).unwrap();
        let user = identity["result"]["user_id"].as_str().unwrap();
        let refresh_token = "private-refresh-synthetic";
        let hash = Sha256::digest(refresh_token.as_bytes()).to_vec();
        let request =
            json!({"grant_type":"refresh_token","refresh_token":refresh_token,"scope":null});
        assert!(sdk.refresh_or_exchange_token(&request).is_err());
        assert!(sdk.bootstrap_local_refresh_hash(user, &hash).is_err());
        anchor.execute("INSERT INTO players VALUES(1)", []).unwrap();
        let legacy_hash = Sha256::digest(b"legacy-untrusted").to_vec();
        anchor
            .execute(
                "INSERT INTO sdk_local_refresh(id,token_hash) VALUES(1,?1)",
                [&legacy_hash],
            )
            .unwrap();
        let legacy_access_hash = Sha256::digest(b"legacy-access").to_vec();
        anchor
            .execute(
                "INSERT INTO sdk_local_access(token_hash,expires_at) VALUES(?1,unixepoch()+86400)",
                [&legacy_access_hash],
            )
            .unwrap();
        assert!(sdk
            .refresh_or_exchange_token(
                &json!({"grant_type":"exchange_token","access_token":"legacy-access"})
            )
            .is_err());
        assert!(sdk
            .refresh_or_exchange_token(
                &json!({"grant_type":"refresh_token","refresh_token":"legacy-untrusted"})
            )
            .is_err());
        assert!(sdk.refresh_or_exchange_token(&request).is_err());
        assert!(sdk
            .bootstrap_local_refresh_hash("other-user", &hash)
            .is_err());
        assert!(sdk.issue_session(&json!({"user_id":"other-user"})).is_err());
        sdk.bootstrap_local_refresh_hash(user, &hash).unwrap();
        let stored_legacy: Vec<u8> = anchor
            .query_row(
                "SELECT token_hash FROM sdk_local_refresh WHERE id=1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored_legacy, legacy_hash);
        assert!(sdk
            .bootstrap_local_refresh_hash(user, &Sha256::digest(b"different"))
            .is_err());
        let session = sdk.issue_session(&json!({"user_id":user})).unwrap();
        let response = sdk.refresh_or_exchange_token(&request).unwrap();
        let access = response["body"]["access_token"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(response["header"]["result_code"], 0);
        assert!(sdk
            .refresh_or_exchange_token(
                &json!({"grant_type":"refresh_token","refresh_token":"unknown"})
            )
            .is_err());
        let exchanged = sdk
            .refresh_or_exchange_token(
                &json!({"grant_type":"exchange_token","access_token":access}),
            )
            .unwrap();
        let expired = exchanged["body"]["access_token"].as_str().unwrap();
        anchor
            .execute(
                "UPDATE sdk_local_access SET expires_at=0 WHERE token_hash=?1",
                [Sha256::digest(expired.as_bytes()).to_vec()],
            )
            .unwrap();
        assert!(sdk
            .refresh_or_exchange_token(
                &json!({"grant_type":"exchange_token","access_token":expired})
            )
            .is_err());
        anchor.execute("INSERT INTO players VALUES(2)", []).unwrap();
        assert!(sdk.refresh_or_exchange_token(&request).is_err());
        assert!(sdk
            .refresh_or_exchange_token(
                &json!({"grant_type":"exchange_token","access_token":access})
            )
            .is_err());
        assert!(sdk.issue_session(&json!({"user_id":user})).is_err());
        assert!(sdk.bootstrap_local_refresh_hash(user, &hash).is_err());
        anchor
            .execute("DELETE FROM players WHERE id=2", [])
            .unwrap();
        drop(sdk);
        let sdk = Sdk::new(Connection::open_with_flags(&uri, flags).unwrap()).unwrap();
        assert_eq!(
            sdk.command(&json!({"command":"User.Check"})).unwrap(),
            identity
        );
        assert!(sdk.refresh_or_exchange_token(&request).is_ok());
        let count: i64 = anchor
            .query_row(
                "SELECT count(*) FROM sdk_sessions WHERE unique_id=?1",
                [session["body"]["unique_id"].as_str().unwrap()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);
        let state = Arc::new(SdkState {
            sdk,
            client: reqwest::Client::new(),
            database: Arc::new(Mutex::new(Connection::open_in_memory().unwrap())),
        });
        let mut headers = HeaderMap::new();
        headers.insert("x-local-original-host", "gw.dmmapis.com".parse().unwrap());
        let wrong = handle(
            State(state.clone()),
            Method::POST,
            OriginalUri(Uri::from_static("/connect/v1/issueSessionId")),
            headers.clone(),
            Bytes::from(json!({"user_id":"other-user"}).to_string()),
        )
        .await;
        assert_eq!(wrong.status(), StatusCode::BAD_REQUEST);
        let correct = handle(
            State(state.clone()),
            Method::POST,
            OriginalUri(Uri::from_static("/connect/v1/issueSessionId")),
            headers.clone(),
            Bytes::from(json!({"user_id":user}).to_string()),
        )
        .await;
        assert_eq!(correct.status(), StatusCode::OK);
        let revoke_body = serde_urlencoded::to_string([("token", access.as_str())]).unwrap();
        let revoke = handle(
            State(state.clone()),
            Method::POST,
            OriginalUri(Uri::from_static("/authorization/v1/token/revoke")),
            headers.clone(),
            Bytes::from(revoke_body),
        )
        .await;
        assert_eq!(revoke.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(revoke.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(body["header"]["result_code"], 0);
        assert!(body.get("body").is_none());
        assert!(state
            .sdk
            .refresh_or_exchange_token(
                &json!({"grant_type":"exchange_token","access_token":access})
            )
            .is_err());
        let still_valid = state.sdk.refresh_or_exchange_token(&request).unwrap();
        let active_after_refresh = still_valid["body"]["access_token"]
            .as_str()
            .unwrap()
            .to_owned();
        let revoke_refresh = serde_urlencoded::to_string([("token", refresh_token)]).unwrap();
        let revoke = handle(
            State(state.clone()),
            Method::POST,
            OriginalUri(Uri::from_static("/authorization/v1/token/revoke")),
            headers,
            Bytes::from(revoke_refresh),
        )
        .await;
        assert_eq!(revoke.status(), StatusCode::OK);
        assert!(state.sdk.refresh_or_exchange_token(&request).is_err());
        assert!(state
            .sdk
            .refresh_or_exchange_token(
                &json!({"grant_type":"exchange_token","access_token":active_after_refresh})
            )
            .is_err());
        assert!(state.sdk.bootstrap_local_refresh_hash(user, &hash).is_err());
        drop(state);
        let reopened = Sdk::new(Connection::open_with_flags(&uri, flags).unwrap()).unwrap();
        assert_eq!(
            reopened.command(&json!({"command":"User.Check"})).unwrap(),
            identity
        );
        assert!(reopened.refresh_or_exchange_token(&request).is_err());
    }

    #[tokio::test]
    async fn osapi_payment_post_issues_local_order() {
        use axum::{body::to_bytes, http::Uri};
        let db = Arc::new(Mutex::new(Connection::open_in_memory().unwrap()));
        {
            let db = db.lock().unwrap();
            db.execute_batch("CREATE TABLE master_cache(name TEXT PRIMARY KEY,records_messagepack BLOB NOT NULL); CREATE TABLE players(id INTEGER PRIMARY KEY); INSERT INTO players VALUES(1);").unwrap();
            let rows = rmpv::Value::Array(vec![
                rmpv::Value::Array(vec![
                    "paymentItemId".into(),
                    "dmmReleaseProductId".into(),
                    "money".into(),
                ]),
                rmpv::Value::Array(vec![10002.into(), "shiki_passport_2".into(), 1200.into()]),
            ]);
            let mut bytes = Vec::new();
            rmpv::encode::write_value(&mut bytes, &rows).unwrap();
            db.execute("INSERT INTO master_cache VALUES('paim',?1)", [bytes])
                .unwrap();
        }
        let state = Arc::new(SdkState {
            sdk: Sdk::new(Connection::open_in_memory().unwrap()).unwrap(),
            client: reqwest::Client::new(),
            database: db.clone(),
        });
        let target = "https://osapi.dmm.com/social_android/rest/payment/@me/@self/@app";
        let query = serde_urlencoded::to_string([
            ("url", target),
            ("httpMethod", "POST"),
            (
                "postData",
                r#"{"paymentItems":[{"itemId":"shiki_passport_2","quantity":1,"unitPrice":1200}]}"#,
            ),
        ])
        .unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("x-local-original-host", "osapi.dmm.com".parse().unwrap());
        let response = handle(
            State(state),
            Method::GET,
            OriginalUri(
                format!("/gadgets/makeRequest?{query}")
                    .parse::<Uri>()
                    .unwrap(),
            ),
            headers,
            Bytes::new(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        let wrapper: Value =
            serde_json::from_str(text.strip_prefix("throw 1; < don't be evil' >").unwrap())
                .unwrap();
        assert_eq!(wrapper[target]["rc"], 201);
        let body: Value = serde_json::from_str(wrapper[target]["body"].as_str().unwrap()).unwrap();
        let payment_id = body["entry"]["paymentId"].as_str().unwrap();
        let order: (i64, Option<i64>, String) = db
            .lock()
            .unwrap()
            .query_row(
                "SELECT payment_item_id,owner_id,status FROM local_dmm_orders WHERE payment_id=?1",
                [payment_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(order, (10002, None, "issued".into()));
    }

    #[tokio::test]
    async fn direct_dmm_payment_completes_only_after_claim() {
        use axum::{body::to_bytes, http::Uri};
        use std::sync::Mutex;

        let db = Arc::new(Mutex::new(Connection::open_in_memory().unwrap()));
        {
            let db = db.lock().unwrap();
            db.execute_batch("CREATE TABLE master_cache(name TEXT PRIMARY KEY, records_messagepack BLOB NOT NULL);
                CREATE TABLE players(id INTEGER PRIMARY KEY,free_stones INTEGER NOT NULL DEFAULT 10,game_money INTEGER NOT NULL DEFAULT 20);
                INSERT INTO players(id) VALUES(77);").unwrap();
            let rows = rmpv::Value::Array(vec![
                rmpv::Value::Array(
                    [
                        "paymentItemId",
                        "dmmReleaseProductId",
                        "money",
                        "grantChargedPaymentStoneCount",
                        "grantPassportId",
                        "bonusRewardKind",
                        "bonusRewardId",
                        "bonusRewardAmount",
                        "buyableCondition",
                        "buyableCycleKind",
                        "buyableLimitCount",
                        "buyableTermKind",
                        "buyableTermValue1",
                        "buyableTermValue2",
                        "limitedTimeShopConditionId",
                    ]
                    .into_iter()
                    .map(rmpv::Value::from)
                    .collect(),
                ),
                rmpv::Value::Array(
                    [
                        "10002",
                        "shiki_passport_2",
                        "1200",
                        "5",
                        "0",
                        "0",
                        "0",
                        "0",
                        "0",
                        "0",
                        "-1",
                        "1",
                        "0",
                        "9999999999",
                        "0",
                    ]
                    .into_iter()
                    .map(rmpv::Value::from)
                    .collect(),
                ),
            ]);
            let mut master = Vec::new();
            rmpv::encode::write_value(&mut master, &rows).unwrap();
            db.execute(
                "INSERT INTO master_cache(name,records_messagepack) VALUES('paim',?1)",
                [master],
            )
            .unwrap();
        }
        let state = Arc::new(SdkState {
            sdk: Sdk::new(Connection::open_in_memory().unwrap()).unwrap(),
            client: reqwest::Client::new(),
            database: db.clone(),
        });
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-local-original-host",
            axum::http::HeaderValue::from_static("osapi.dmm.com"),
        );
        headers.insert(
            header::CONTENT_TYPE,
            axum::http::HeaderValue::from_static("application/json"),
        );
        let response = handle(
            State(state.clone()),
            Method::POST,
            OriginalUri(Uri::from_static(DMM_PAYMENT_PATH)),
            headers,
            Bytes::from_static(br#"{"callbackUrl":"http://game.ayarabu.com/dmm/DmmAndroidPaymentCallBack","paymentItems":[{"itemId":"shiki_passport_2","quantity":1,"unitPrice":1200}]}"#),
        ).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(body["IdIssued"], 1);
        let payment_id = body["entry"]["paymentId"].as_str().unwrap().to_owned();
        assert_eq!(body["entry"]["status"], 1);
        assert!(body["entry"]["transactionUrl"]
            .as_str()
            .unwrap()
            .starts_with(&format!(
                "https://game.ayarabu.com{DMM_CALLBACK_PATH}?paymentId="
            )));
        assert!(body["entry"]["orderedTime"].as_i64().unwrap() > 0);
        {
            let db = db.lock().unwrap();
            let order: (i64, i64, Option<i64>, String) = db.query_row(
                "SELECT payment_item_id,price,owner_id,status FROM local_dmm_orders WHERE payment_id=?1",
                [&payment_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            ).unwrap();
            assert_eq!(order, (10002, 1200, None, "issued".into()));
        }

        let callback_uri: Uri = format!("{DMM_CALLBACK_PATH}?paymentId={payment_id}")
            .parse()
            .unwrap();
        let mut callback_headers = HeaderMap::new();
        callback_headers.insert(
            "x-local-original-host",
            axum::http::HeaderValue::from_static("game.ayarabu.com"),
        );
        let unknown = handle(
            State(state.clone()),
            Method::POST,
            OriginalUri(
                format!("{DMM_CALLBACK_PATH}?paymentId={}", uuid::Uuid::new_v4())
                    .parse()
                    .unwrap(),
            ),
            callback_headers.clone(),
            Bytes::new(),
        )
        .await;
        assert_eq!(unknown.status(), StatusCode::NOT_FOUND);
        let pending = handle(
            State(state.clone()),
            Method::GET,
            OriginalUri(callback_uri.clone()),
            callback_headers.clone(),
            Bytes::new(),
        )
        .await;
        assert_eq!(pending.status(), StatusCode::OK);
        assert!(pending.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/html"));
        let pending = String::from_utf8(
            to_bytes(pending.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(pending.contains("method='post'"));
        assert!(!pending.contains("executeCommand"));
        let unclaimed = handle(
            State(state.clone()),
            Method::POST,
            OriginalUri(callback_uri.clone()),
            callback_headers.clone(),
            Bytes::new(),
        )
        .await;
        assert_eq!(unclaimed.status(), StatusCode::ACCEPTED);
        let unclaimed = String::from_utf8(
            to_bytes(unclaimed.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(!unclaimed.contains("executeCommand"));
        assert_eq!(
            db.lock()
                .unwrap()
                .query_row(
                    "SELECT status FROM local_dmm_orders WHERE payment_id=?1",
                    [&payment_id],
                    |row| row.get::<_, String>(0)
                )
                .unwrap(),
            "issued"
        );
        {
            let mut db = db.lock().unwrap();
            db.execute("INSERT INTO players(id) VALUES(78)", [])
                .unwrap();
            let receipt = json!({"paymentId":payment_id,"price":1200}).to_string();
            ayakashi_re::purchase::apply_dmm_receipt_at(
                &mut db,
                77,
                10002,
                &receipt,
                1_800_000_000,
            )
            .unwrap();
            assert!(ayakashi_re::purchase::apply_dmm_receipt_at(
                &mut db,
                78,
                10002,
                &receipt,
                1_800_000_000
            )
            .is_err());
            db.execute("INSERT INTO local_dmm_orders(payment_id,payment_item_id,price,status) VALUES('00000000-0000-4000-8000-000000000001',10002,1200,'issued')", []).unwrap();
            db.execute_batch("CREATE TABLE dmm_liquidation_results(settlement_id INTEGER PRIMARY KEY,response BLOB NOT NULL);
                CREATE TRIGGER fail_decide BEFORE UPDATE ON dmm_payment_settlements BEGIN SELECT RAISE(ABORT,'forced'); END;
                CREATE TRIGGER fail_liquidation BEFORE INSERT ON dmm_liquidation_results BEGIN SELECT RAISE(ABORT,'forced'); END;").unwrap();
        }
        db.lock()
            .unwrap()
            .execute("UPDATE dmm_payment_receipts SET price=price+1", [])
            .unwrap();
        let mismatch = handle(
            State(state.clone()),
            Method::POST,
            OriginalUri(callback_uri.clone()),
            callback_headers.clone(),
            Bytes::new(),
        )
        .await;
        assert_eq!(mismatch.status(), StatusCode::CONFLICT);
        {
            let db = db.lock().unwrap();
            assert_eq!(
                db.query_row(
                    "SELECT status FROM local_dmm_orders WHERE payment_id=?1",
                    [&payment_id],
                    |row| row.get::<_, String>(0)
                )
                .unwrap(),
                "claimed"
            );
            db.execute("UPDATE dmm_payment_receipts SET price=price-1", [])
                .unwrap();
        }
        let interrupted = handle(
            State(state.clone()),
            Method::POST,
            OriginalUri(callback_uri.clone()),
            callback_headers.clone(),
            Bytes::new(),
        )
        .await;
        assert_eq!(interrupted.status(), StatusCode::INTERNAL_SERVER_ERROR);
        {
            let db = db.lock().unwrap();
            assert_eq!(
                db.query_row(
                    "SELECT status FROM local_dmm_orders WHERE payment_id=?1",
                    [&payment_id],
                    |row| row.get::<_, String>(0)
                )
                .unwrap(),
                "completed"
            );
            assert_eq!(
                db.query_row("SELECT state FROM dmm_payment_settlements", [], |row| row
                    .get::<_, i64>(
                    0
                ))
                .unwrap(),
                1
            );
            db.execute_batch("DROP TRIGGER fail_decide").unwrap();
        }
        let failed = handle(
            State(state.clone()),
            Method::POST,
            OriginalUri(callback_uri.clone()),
            callback_headers.clone(),
            Bytes::new(),
        )
        .await;
        assert_eq!(failed.status(), StatusCode::INTERNAL_SERVER_ERROR);
        {
            let db = db.lock().unwrap();
            assert_eq!(
                db.query_row("SELECT state FROM dmm_payment_settlements", [], |row| row
                    .get::<_, i64>(
                    0
                ))
                .unwrap(),
                2
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM payment_item_transactions",
                    [],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
                0
            );
            db.execute_batch("DROP TRIGGER fail_liquidation").unwrap();
        }

        let completed = handle(
            State(state.clone()),
            Method::POST,
            OriginalUri(callback_uri.clone()),
            callback_headers.clone(),
            Bytes::new(),
        )
        .await;
        assert_eq!(completed.status(), StatusCode::OK);
        let completed = String::from_utf8(
            to_bytes(completed.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert!(completed.contains(r#"executeCommand("close", JSON.stringify("#));
        assert!(completed.contains(r#""response_code":"ok""#));
        assert!(completed.contains(r#""kind":1"#));
        assert!(completed.contains(r#""errorKind":0"#));
        assert!(completed.contains(&format!(r#""paymentId":"{}""#, payment_id)));
        assert!(!completed.contains("subjectId"));

        let repeated = handle(
            State(state),
            Method::POST,
            OriginalUri(callback_uri),
            callback_headers,
            Bytes::new(),
        )
        .await;
        assert_eq!(repeated.status(), StatusCode::OK);
        let db = db.lock().unwrap();
        let order: (Option<i64>, String) = db
            .query_row(
                "SELECT owner_id,status FROM local_dmm_orders WHERE payment_id=?1",
                [&payment_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(order, (Some(77), "completed".into()));
        assert_eq!(db.query_row("SELECT status FROM local_dmm_orders WHERE payment_id='00000000-0000-4000-8000-000000000001'", [], |row| row.get::<_,String>(0)).unwrap(), "issued");
        assert_eq!(
            db.query_row("SELECT state FROM dmm_payment_settlements", [], |row| row
                .get::<_, i64>(
                0
            ))
            .unwrap(),
            3
        );
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM payment_item_transactions",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
        assert_eq!(
            db.query_row(
                "SELECT coalesce(sum(issue_count),0) FROM charged_payment_stones",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            5
        );
    }

    #[test]
    fn payment_diagnostics_show_item_shape_and_sanitize_callback() {
        let summary = payment_request_shape(
            r#"{"callbackUrl":"https://game.ayarabu.com/api/SettlementApply/abCDef1234567890?access_token=query-private","paymentItems":[{"productId":"com.ayarabu.stonepack_01","quantity":2,"unitPrice":1200,"secret":"item-private"}]}"#,
        );
        assert!(summary.contains("payment_items=[count=1"));
        assert!(summary.contains("productId=com.ayarabu.stonepack_01"));
        assert!(summary.contains("quantity=2"));
        assert!(summary.contains("unitPrice:number"));
        assert!(summary
            .contains("callback_location=https://game.ayarabu.com/api/SettlementApply/<redacted>"));
        assert!(!summary.contains("query-private"));
        assert!(!summary.contains("item-private"));
        assert!(!summary.contains("abCDef1234567890"));
        assert!(!summary.contains("1200"));
    }
}
