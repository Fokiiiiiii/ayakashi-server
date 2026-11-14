use axum::{
    body::Bytes,
    extract::{OriginalUri, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::any,
    Router,
};
use ayakashi_re::game::Game;
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::HashMap,
    env,
    error::Error,
    fs,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

struct StateData {
    game: Game,
    token: Vec<u8>,
}

async fn handle(
    State(state): State<Arc<StateData>>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let auth = headers
        .get("x-authentication-type")
        .and_then(|x| x.to_str().ok())
        .unwrap_or("");
    eprintln!("game request {} auth={}", uri.path(), auth);
    let signature = headers
        .get("x-user-signature-id")
        .and_then(|x| x.to_str().ok())
        .unwrap_or("");
    let token = if auth == "Guest" {
        match state.game.credentials(signature) {
            Ok((token, _)) => token,
            Err(_) => return StatusCode::UNAUTHORIZED.into_response(),
        }
    } else if auth == "None" || (auth == "DMM" && uri.path() == "/api/OwnerStartup") {
        state.token.clone()
    } else {
        return StatusCode::NOT_IMPLEMENTED.into_response();
    };
    let raw = if method == Method::GET {
        uri.query().unwrap_or("").as_bytes()
    } else {
        &body
    };
    let params: HashMap<String, String> = match serde_urlencoded::from_bytes(raw) {
        Ok(value) => value,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    let (Some(data), Some(hash)) = (params.get("d"), params.get("h")) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let request = match ayakashi_re::unpack_text(&token, data, hash) {
        Ok(value) => value,
        Err(_) => return StatusCode::BAD_REQUEST.into_response(),
    };
    let result = if auth == "Guest" {
        state.game.dispatch_guest(uri.path(), &request, signature)
    } else {
        state.game.dispatch(uri.path(), &request)
    };
    match result {
        Ok(result) => {
            let timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
                .to_string();
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, result.content_type)
                .header("x-error-code", "0")
                .header("x-server-time", timestamp)
                .body(result.body.into())
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
        Err(error) => {
            eprintln!("unavailable {}: {}", uri.path(), error);
            StatusCode::NOT_IMPLEMENTED.into_response()
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().collect();
    if args.len() != 3 {
        return Err("usage: game-server DATABASE.sqlite COMMON_TOKEN.bin".into());
    }
    let db = Connection::open_with_flags(&args[1], OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.pragma_update(None, "foreign_keys", "ON")?;
    let token = fs::read(&args[2])?;
    let state = Arc::new(StateData {
        game: Game::new(db, token.clone())?,
        token,
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:18082").await?;
    eprintln!("local game server listening on 127.0.0.1:18082");
    axum::serve(
        listener,
        Router::new().fallback(any(handle)).with_state(state),
    )
    .await?;
    Ok(())
}
