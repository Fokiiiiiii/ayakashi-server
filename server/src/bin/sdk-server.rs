use axum::{
    body::Bytes,
    extract::{OriginalUri, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::any,
    Json, Router,
};
use ayakashi_re::sdk::Sdk;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{collections::HashMap, env, error::Error, sync::Arc, time::Duration};

struct SdkState {
    sdk: Sdk,
    client: reqwest::Client,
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
    eprintln!("SDK {} {}{}", method, host, path);
    if host == "osapi.dmm.com" && method == Method::GET && path == "/gadgets/makeRequest" {
        return handle_osapi(&state.client, uri.query().unwrap_or("")).await;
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
        ("gw.dmmapis.com", "POST", "/connect/v1/issueSessionId") => {
            match serde_json::from_slice::<Value>(&body) {
                Ok(value) => {
                    if value["user_id"]
                        .as_str()
                        .filter(|id| !id.is_empty())
                        .is_none()
                    {
                        Err("missing user_id".into())
                    } else {
                        // shortcut: bind the emulator's cached identity to the sole local user; replace for multi-user auth.
                        sdk.command(&json!({"command":"User.Check","params":{}}))
                            .and_then(|identity| {
                                sdk.issue_session(&json!({"user_id":identity["result"]["user_id"]}))
                            })
                    }
                }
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
                "invalid JSON" | "missing user_id" | "unknown user_id" | "unsupported SDK command"
            ) =>
        {
            StatusCode::BAD_REQUEST.into_response()
        }
        Err(error) => {
            eprintln!("SDK database error: {error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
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
        _ => return StatusCode::BAD_REQUEST.into_response(),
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
    let path = env::args_os()
        .nth(1)
        .ok_or("usage: sdk-server DATABASE.sqlite")?;
    let sdk = Sdk::new(Connection::open(path)?)?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()?;
    let state = Arc::new(SdkState { sdk, client });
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
}
