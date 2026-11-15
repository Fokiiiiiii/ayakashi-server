use std::collections::HashSet;

use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension};

const SHOP_MARKER_FEATURE: &str = "shop_goods_marker";

pub fn update(db: &mut Connection, player_id: i64, request: &Value) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let pairs = request
        .as_map()
        .ok_or("invalid ShopGoodsMarkerUpdate request")?;
    let mut seen = HashSet::new();
    let mut marker_csv = None;
    for (key, value) in pairs {
        let key = key.as_str().ok_or("invalid ShopGoodsMarkerUpdate key")?;
        if !seen.insert(key) {
            return Err(format!("duplicate ShopGoodsMarkerUpdate field: {key}"));
        }
        if matches!(
            key,
            "platformType"
                | "ipAddress"
                | "loginSessionToken"
                | "fetchPolicy"
                | "supportDataFormat"
        ) {
            continue;
        }
        if key != "lastShopGoodsIdCsv" {
            return Err(format!("unknown ShopGoodsMarkerUpdate field: {key}"));
        }
        marker_csv = Some(value.as_str().ok_or("invalid lastShopGoodsIdCsv")?);
    }
    let marker_csv = marker_csv.ok_or("missing lastShopGoodsIdCsv")?;

    let tx = db.transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO player_features(player_id,feature,value) VALUES(?1,?2,?3)
         ON CONFLICT(player_id,feature) DO UPDATE SET value=excluded.value",
        params![player_id, SHOP_MARKER_FEATURE, marker_csv.as_bytes()],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(Value::Map(Vec::new()))
}

pub fn fetch(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    let owner_id = i32::try_from(player_id).map_err(|_| "invalid player ID")?;
    if owner_id <= 0 {
        return Err("invalid player ID".into());
    }
    let data_type = contracts
        .get("/api/ShopGoodsMarkerFetch")
        .and_then(|value| value.get("fields"))
        .and_then(|value| value.get("data"))
        .and_then(|value| value.get("type"))
        .and_then(serde_json::Value::as_str)
        .ok_or("missing ShopGoodsMarkerFetch contract")?;
    if data_type != "array" {
        return Err("unsupported ShopGoodsMarkerFetch data type".into());
    }

    let saved: Option<Vec<u8>> = db
        .query_row(
            "SELECT value FROM player_features WHERE player_id=?1 AND feature=?2",
            params![player_id, SHOP_MARKER_FEATURE],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let marker_csv = match saved {
        Some(bytes) => String::from_utf8(bytes).map_err(|e| e.to_string())?,
        None => String::new(),
    };
    let record = Value::Array(vec![
        Value::from(0),
        Value::from(owner_id),
        Value::from(marker_csv),
    ]);
    Ok(Value::Map(vec![(
        Value::from("data"),
        Value::Array(vec![record]),
    )]))
}
