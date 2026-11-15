use rmpv::Value;
use rusqlite::{params, Connection};

fn request_fields(request: &Value) -> Result<(i64, String), String> {
    let fields = request.as_map().ok_or("invalid PartyNameChange request")?;
    for (key, _) in fields {
        let key = key.as_str().ok_or("invalid PartyNameChange field")?;
        if !matches!(
            key,
            "partyUniqueId"
                | "name"
                | "platformType"
                | "ipAddress"
                | "loginSessionToken"
                | "fetchPolicy"
                | "supportDataFormat"
        ) {
            return Err(format!("unsupported PartyNameChange field: {key}"));
        }
    }

    let field = |name: &str| {
        fields
            .iter()
            .find(|(key, _)| key.as_str() == Some(name))
            .map(|(_, value)| value)
    };
    let party_id = field("partyUniqueId")
        .and_then(|value| value.as_i64().or_else(|| value.as_str()?.parse().ok()))
        .filter(|id| *id > 0)
        .ok_or("invalid partyUniqueId")?;
    let name = field("name")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .ok_or("invalid party name")?
        .to_owned();

    // shortcut: no server-side name length limit is established by RE evidence; add one when the contract confirms it.
    Ok((party_id, name))
}

pub fn name_change(db: &mut Connection, player_id: i64, request: &Value) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let (party_id, name) = request_fields(request)?;
    let tx = db.transaction().map_err(|error| error.to_string())?;
    let changed = tx
        .execute(
            "UPDATE parties SET name=?1 WHERE id=?2 AND player_id=?3",
            params![name, party_id, player_id],
        )
        .map_err(|error| error.to_string())?;
    if changed != 1 {
        return Err("party does not belong to authenticated player".into());
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(Value::Map(Vec::new()))
}
