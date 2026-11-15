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

fn attach_master(db: &Connection, path: &std::path::Path) -> Result<(), Box<dyn Error>> {
    let absolute = fs::canonicalize(path)?;
    let path = absolute.to_str().ok_or("invalid master path")?;
    let path = path
        .strip_prefix(r"\\?\")
        .unwrap_or(path)
        .replace('\\', "/");
    let mut uri = String::from("file:");
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~:".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            use std::fmt::Write;
            write!(&mut uri, "%{byte:02X}")?;
        }
    }
    uri.push_str("?mode=ro");
    db.execute("ATTACH DATABASE ?1 AS master_store", [uri])?;
    for table in ["master_cache", "master_versions", "master_data"] {
        db.execute_batch(&format!(
            "CREATE TEMP VIEW {table} AS SELECT * FROM master_store.{table}"
        ))?;
        db.prepare(&format!("SELECT * FROM {table} LIMIT 0"))?;
    }
    Ok(())
}

#[cfg(test)]
mod split_tests {
    use super::*;

    #[test]
    fn attached_master_is_read_only_and_views_shadow_main() {
        let path = env::temp_dir().join(format!("ayakashi master {}.sqlite", uuid::Uuid::new_v4()));
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch("CREATE TABLE master_cache(name TEXT); INSERT INTO master_cache VALUES('new'); CREATE TABLE master_versions(version_code INTEGER); CREATE TABLE master_data(records_messagepack BLOB);").unwrap();
        }
        {
            let db = Connection::open_in_memory().unwrap();
            db.execute_batch(
                "CREATE TABLE master_cache(name TEXT); INSERT INTO master_cache VALUES('old');",
            )
            .unwrap();
            attach_master(&db, &path).unwrap();
            let value: String = db
                .query_row("SELECT name FROM master_cache", [], |r| r.get(0))
                .unwrap();
            assert_eq!(value, "new");
            assert!(db
                .execute(
                    "INSERT INTO master_store.master_cache VALUES('forbidden')",
                    []
                )
                .is_err());
        }
        fs::remove_file(path).unwrap();
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().collect();
    if args.len() != 3 && args.len() != 4 {
        return Err("usage: game-server PLAYER.sqlite COMMON_TOKEN.bin [MASTER.sqlite]".into());
    }
    let db = Connection::open_with_flags(
        &args[1],
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_URI,
    )?;
    if args.len() == 4 {
        if fs::canonicalize(&args[1])? == fs::canonicalize(&args[3])? {
            return Err("player and master paths must differ".into());
        }
        attach_master(&db, std::path::Path::new(&args[3]))?;
    } else {
        for table in ["master_cache", "master_versions", "master_data"] {
            db.prepare(&format!("SELECT * FROM main.{table} LIMIT 0"))?;
        }
    }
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
