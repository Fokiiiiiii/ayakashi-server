use axum::{
    body::Bytes,
    extract::{OriginalUri, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::any,
    Router,
};
use std::{error::Error, time::Duration};

fn local_port(host: &str, path: &str) -> Option<u16> {
    match host {
        "game.ayarabu.com" if path == "/dmm/DmmAndroidPaymentCallBack" => Some(18083),
        "game.ayarabu.com" if path.starts_with("/api/") => Some(18082),
        "www.dmm.co.jp" | "api.store.games.dmm.com" | "gw.dmmapis.com" | "osapi.dmm.com" => {
            Some(18083)
        }
        _ => None,
    }
}

async fn handle(
    State(client): State<reqwest::Client>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if method != Method::GET && method != Method::POST {
        return StatusCode::NOT_FOUND.into_response();
    }
    let host = headers
        .get("x-local-original-host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let port = match local_port(host, uri.path()) {
        Some(port) => port,
        None => return StatusCode::NOT_FOUND.into_response(),
    };
    let path = uri.path_and_query().map(|x| x.as_str()).unwrap_or("/");
    let mut request = client
        .request(method, format!("http://127.0.0.1:{port}{path}"))
        .header("x-local-original-host", host);
    for key in [
        "content-type",
        "x-authentication-type",
        "x-user-signature-id",
        "x-app-version",
        "x-platform-type",
        "x-unity-version",
    ] {
        if let Some(value) = headers.get(key) {
            request = request.header(key, value);
        }
    }
    let result = match request.body(body).send().await {
        Ok(value) => value,
        Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
    };
    let status = result.status();
    let mut output = Response::builder().status(status);
    for key in [
        header::CONTENT_TYPE.as_str(),
        "x-error-code",
        "x-server-time",
    ] {
        if let Some(value) = result.headers().get(key) {
            output = output.header(key, value);
        }
    }
    match result.bytes().await {
        Ok(bytes) => output
            .body(bytes.into())
            .unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response()),
        Err(_) => StatusCode::BAD_GATEWAY.into_response(),
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:18081").await?;
    eprintln!("local gateway listening on 127.0.0.1:18081");
    axum::serve(
        listener,
        Router::new().fallback(any(handle)).with_state(client),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::local_port;

    #[test]
    fn dmm_payment_callback_routes_only_for_exact_path_and_host() {
        assert_eq!(
            local_port("game.ayarabu.com", "/dmm/DmmAndroidPaymentCallBack"),
            Some(18083)
        );
        assert_eq!(
            local_port("game.ayarabu.com", "/dmm/DmmAndroidPaymentCallBack/"),
            None
        );
        assert_eq!(
            local_port("game.ayarabu.com", "/dmm/DmmAndroidPaymentCallBackExtra"),
            None
        );
        assert_eq!(
            local_port("other.example", "/dmm/DmmAndroidPaymentCallBack"),
            None
        );
    }
}
