use std::collections::HashSet;
use std::io::Cursor;

use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension, Transaction};

// shortcut: cap requests at 1,000 goods to bound expansion; raise after the client limit is confirmed.
const MAX_BUY_COUNT: i64 = 1_000;
const MAX_REWARD_ROWS: usize = 10_000;

/// Applies a local, no-charge ShopGoodsBuy against the read-only master view.
/// The caller passes Unix seconds and routes the returned error through its normal API error mapping.
pub fn buy_shop_goods_at(
    db: &mut Connection,
    player_id: i64,
    shop_goods_id: i64,
    buy_count: i64,
    now: i64,
) -> Result<(), String> {
    if player_id <= 0 || shop_goods_id <= 0 || !(1..=MAX_BUY_COUNT).contains(&buy_count) || now < 0
    {
        return Err("invalid shop purchase".into());
    }

    initialize_schema(db)?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let goods = master_record(&tx, "shgm", "shopGoodsId", shop_goods_id)?;
    if number(&goods, "buyableCondition")? != 0
        || number(&goods, "limitedTimeShopConditionId")? != 0
    {
        return Err("unsupported shop purchase condition".into());
    }

    let term_kind = number(&goods, "buyableTermKind")?;
    if term_kind != 1 {
        return Err("unsupported shop purchase term".into());
    }
    let term_start = number(&goods, "buyableTermValue1")?;
    let term_end = number(&goods, "buyableTermValue2")?;
    if (term_start > 0 && now < term_start)
        || (term_end > 0 && now > term_end)
        || (number(&goods, "saleStartTime")? > 0 && now < number(&goods, "saleStartTime")?)
        || (number(&goods, "saleEndTime")? > 0 && now > number(&goods, "saleEndTime")?)
    {
        return Err("shop goods outside sale term".into());
    }

    let cycle = number(&goods, "buyableCycleKind")?;
    if !(0..=3).contains(&cycle) {
        return Err("unsupported shop purchase cycle".into());
    }
    // shortcut: cycle IDs 1/2/3 are treated as day/week/month from master field names; verify against the client enum before adding values.
    let limit = number(&goods, "buyableLimitCount")?;
    if limit < -1 || limit == 0 {
        return Err("shop goods unavailable".into());
    }
    let (old_total, old_daily, old_day, old_weekly, old_week, old_monthly, old_month) = tx
        .query_row(
            "SELECT bought_count,daily_bought_count,day_key,
                    weekly_bought_count,week_key,monthly_bought_count,month_key
             FROM shop_buy_records WHERE player_id=?1 AND shop_goods_id=?2",
            params![player_id, shop_goods_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or((0_i64, 0_i64, -1_i64, 0_i64, -1_i64, 0_i64, -1_i64));

    let day = now.div_euclid(86_400);
    let week = (day + 3).div_euclid(7);
    let month = month_key(day);
    let daily = if old_day == day { old_daily } else { 0 };
    let weekly = if old_week == week { old_weekly } else { 0 };
    let monthly = if old_month == month { old_monthly } else { 0 };
    let used = match cycle {
        0 => old_total,
        1 => daily,
        2 => weekly,
        3 => monthly,
        _ => unreachable!(),
    };
    if limit != -1
        && used
            .checked_add(buy_count)
            .filter(|n| *n <= limit)
            .is_none()
    {
        return Err("shop purchase limit reached".into());
    }
    let total = old_total
        .checked_add(buy_count)
        .ok_or("shop purchase count overflow")?;
    let daily = daily
        .checked_add(buy_count)
        .ok_or("daily shop count overflow")?;
    let weekly = weekly
        .checked_add(buy_count)
        .ok_or("weekly shop count overflow")?;
    let monthly = monthly
        .checked_add(buy_count)
        .ok_or("monthly shop count overflow")?;
    let reward_amount = number(&goods, "rewardAmount")?
        .checked_mul(buy_count)
        .ok_or("shop reward amount overflow")?;
    if reward_amount <= 0 {
        return Err("invalid shop reward amount".into());
    }

    let mut grants = Vec::new();
    let mut pack_path = HashSet::new();
    expand_reward(
        &tx,
        number(&goods, "rewardKind")?,
        number(&goods, "rewardId")?,
        reward_amount,
        &mut pack_path,
        &mut grants,
        0,
    )?;
    if grants.is_empty() || grants.len() > MAX_REWARD_ROWS {
        return Err("invalid shop reward list".into());
    }
    for (kind, id, amount) in grants {
        apply_reward(&tx, player_id, kind, id, amount)?;
    }

    tx.execute(
        "INSERT INTO shop_buy_records(
            player_id,shop_goods_id,bought_count,last_buy_time,
            daily_bought_count,day_key,weekly_bought_count,week_key,monthly_bought_count,month_key
         ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
         ON CONFLICT(player_id,shop_goods_id) DO UPDATE SET
            bought_count=excluded.bought_count,last_buy_time=excluded.last_buy_time,
            daily_bought_count=excluded.daily_bought_count,day_key=excluded.day_key,
            weekly_bought_count=excluded.weekly_bought_count,week_key=excluded.week_key,
            monthly_bought_count=excluded.monthly_bought_count,month_key=excluded.month_key",
        params![
            player_id,
            shop_goods_id,
            total,
            now,
            daily,
            day,
            weekly,
            week,
            monthly,
            month
        ],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

/// Builds the existing contract-shaped ShopBuyRecordFetch from locally committed purchases.
pub fn shop_buy_records(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let header = contracts
        .get("/api/ShopBuyRecordFetch")
        .and_then(|v| v.get("fields"))
        .and_then(|v| v.get("header"))
        .and_then(|v| v.get("fields"))
        .and_then(serde_json::Value::as_array)
        .ok_or("missing shop purchase contract")?;
    let names = header
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or("invalid shop purchase contract")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut statement = db
        .prepare(
            "SELECT id,shop_goods_id,bought_count,last_buy_time,
                    daily_bought_count,weekly_bought_count,monthly_bought_count
             FROM shop_buy_records WHERE player_id=?1 ORDER BY id",
        )
        .map_err(|e| e.to_string())?;
    let rows = statement
        .query_map([player_id], |r| {
            Ok([
                r.get::<_, i64>(0)?,
                player_id,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ])
        })
        .map_err(|e| e.to_string())?;
    let mut datas = Vec::new();
    for row in rows {
        let values = row.map_err(|e| e.to_string())?;
        let mut data = Vec::with_capacity(names.len());
        for name in &names {
            let value = match name.as_str() {
                "shopBuyRecordUniqueId" => values[0],
                "ownerUniqueId" => values[1],
                "shopGoodsId" => values[2],
                "boughtCount" => values[3],
                "lastBuyTime" => values[4],
                "dailyBoughtCount" => values[5],
                "weeklyBoughtCount" => values[6],
                "monthlyBoughtCount" => values[7],
                _ => return Err("unsupported shop purchase contract field".into()),
            };
            data.push(Value::from(value.to_string()));
        }
        datas.push(Value::Array(data));
    }
    Ok(Value::Map(vec![
        (
            Value::from("header"),
            Value::Array(names.into_iter().map(Value::from).collect()),
        ),
        (Value::from("datas"), Value::Array(datas)),
    ]))
}

/// Locally issues the unpriced Passport variant represented by the current master data.
/// Assumption: one referring Passport with no positive-money PaymentItem is the target of this empty-request endpoint.
pub fn liquidate_passport_free_at(
    db: &mut Connection,
    player_id: i64,
    now: i64,
) -> Result<(), String> {
    if player_id <= 0 || now < 0 {
        return Err("invalid free Passport request".into());
    }
    initialize_schema(db)?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let player_exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
            [player_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !player_exists {
        return Err("free Passport owner not found".into());
    }
    let (passport_id, duration_days) = free_passport_master(&tx)?;
    let duration_seconds = duration_days
        .checked_mul(86_400)
        .ok_or("Passport duration overflow")?;
    let active_end = now
        .checked_add(duration_seconds)
        .ok_or("Passport end time overflow")?;
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM passport_free_records WHERE player_id=?1 AND passport_id=?2)",
            params![player_id, passport_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !exists {
        tx.execute(
            "INSERT INTO passport_free_records(
                player_id,passport_id,duration_days,issue_time,active_start_time,active_end_time,
                paid_money,daily_reward_granted_days,last_update_time,accumulated_days
             ) VALUES(?1,?2,?3,?4,?4,?5,0,0,?4,0)",
            params![player_id, passport_id, duration_days, now, active_end],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())
}

/// Returns locally issued free Passports using the PassportListFetch contract.
pub fn passport_records(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    let header = contracts
        .get("/api/PassportListFetch")
        .and_then(|value| value.get("fields"))
        .and_then(|value| value.get("header"))
        .and_then(|value| value.get("fields"))
        .and_then(serde_json::Value::as_array)
        .ok_or("missing PassportListFetch contract")?;
    let names = header
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(str::to_owned)
                .ok_or("invalid PassportListFetch contract")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut statement = db
        .prepare(
            "SELECT id,passport_id,duration_days,issue_time,active_start_time,active_end_time,
                    paid_money,daily_reward_granted_days,last_update_time,accumulated_days
             FROM passport_free_records WHERE player_id=?1 ORDER BY id",
        )
        .map_err(|e| e.to_string())?;
    let rows = statement
        .query_map([player_id], |row| {
            Ok([
                row.get::<_, i64>(0)?,
                player_id,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
            ])
        })
        .map_err(|e| e.to_string())?;
    let mut datas = Vec::new();
    for row in rows {
        let values = row.map_err(|e| e.to_string())?;
        let mut data = Vec::with_capacity(names.len());
        for name in &names {
            let value = match name.as_str() {
                "passportUniqueId" => values[0],
                "ownerUniqueId" => values[1],
                "passportId" => values[2],
                "durationDays" => values[3],
                "issueTime" => values[4],
                "activeStartTime" => values[5],
                "activeEndTime" => values[6],
                "paidMoney" => values[7],
                "dailyRewardGrantedDays" => values[8],
                "lastUpdateTime" => values[9],
                "accumulatedDays" => values[10],
                _ => return Err("unsupported PassportListFetch field".into()),
            };
            data.push(Value::from(value.to_string()));
        }
        datas.push(Value::Array(data));
    }
    Ok(Value::Map(vec![
        (
            Value::from("header"),
            Value::Array(names.into_iter().map(Value::from).collect()),
        ),
        (Value::from("datas"), Value::Array(datas)),
    ]))
}

fn free_passport_master(db: &Connection) -> Result<(i64, i64), String> {
    let passports = master_records(db, "pam")?;
    let payment_items = master_records(db, "paim")?;
    let mut candidates = Vec::new();
    for passport in passports {
        let passport_id = number(&passport, "passportId")?;
        let duration_days = number(&passport, "durationDays")?;
        if number(&passport, "referringPassportId")? <= 0 || duration_days <= 0 {
            continue;
        }
        let mut has_paid_item = false;
        for payment_item in &payment_items {
            if number(payment_item, "grantPassportId")? == passport_id {
                let money = number(payment_item, "money")?;
                if money < 0 {
                    return Err("invalid Passport payment master".into());
                }
                has_paid_item |= money > 0;
            }
        }
        if !has_paid_item {
            candidates.push((passport_id, duration_days));
        }
    }
    match candidates.as_slice() {
        [candidate] => Ok(*candidate),
        [] => Err("free Passport master not found".into()),
        _ => Err("ambiguous free Passport masters".into()),
    }
}

fn master_records(db: &Connection, cache: &str) -> Result<Vec<Value>, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [cache],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let rows = rmpv::decode::read_value(&mut Cursor::new(bytes))
        .map_err(|_| "invalid Passport master data")?
        .as_array()
        .cloned()
        .ok_or("invalid Passport master rows")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing Passport master header")?;
    let names = header
        .iter()
        .map(|value| value.as_str().ok_or("invalid Passport master field"))
        .collect::<Result<Vec<_>, _>>()?;
    let mut unique = HashSet::new();
    if names.iter().any(|name| !unique.insert(*name)) {
        return Err("duplicate Passport master field".into());
    }
    rows.iter()
        .skip(1)
        .map(|row| {
            let values = row.as_array().ok_or("invalid Passport master row")?;
            if values.len() != names.len() {
                return Err("invalid Passport master row length".into());
            }
            Ok(Value::Map(
                names
                    .iter()
                    .zip(values)
                    .map(|(name, value)| (Value::from(*name), value.clone()))
                    .collect(),
            ))
        })
        .collect()
}

pub fn initialize_schema(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS shop_buy_records(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            player_id INTEGER NOT NULL REFERENCES players(id),
            shop_goods_id INTEGER NOT NULL,
            bought_count INTEGER NOT NULL CHECK(bought_count > 0),
            last_buy_time INTEGER NOT NULL,
            daily_bought_count INTEGER NOT NULL CHECK(daily_bought_count > 0),
            day_key INTEGER NOT NULL,
            weekly_bought_count INTEGER NOT NULL CHECK(weekly_bought_count > 0),
            week_key INTEGER NOT NULL,
            monthly_bought_count INTEGER NOT NULL CHECK(monthly_bought_count > 0),
            month_key INTEGER NOT NULL,
            UNIQUE(player_id,shop_goods_id)
         );
         CREATE TABLE IF NOT EXISTS passport_free_records(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            player_id INTEGER NOT NULL REFERENCES players(id),
            passport_id INTEGER NOT NULL CHECK(passport_id > 0),
            duration_days INTEGER NOT NULL CHECK(duration_days > 0),
            issue_time INTEGER NOT NULL,
            active_start_time INTEGER NOT NULL,
            active_end_time INTEGER NOT NULL,
            paid_money INTEGER NOT NULL DEFAULT 0 CHECK(paid_money = 0),
            daily_reward_granted_days INTEGER NOT NULL DEFAULT 0 CHECK(daily_reward_granted_days >= 0),
            last_update_time INTEGER NOT NULL,
            accumulated_days INTEGER NOT NULL DEFAULT 0 CHECK(accumulated_days >= 0),
            UNIQUE(player_id,passport_id)
         );",
    )
    .map_err(|e| e.to_string())
}

fn master_record(db: &Connection, cache: &str, id_field: &str, id: i64) -> Result<Value, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [cache],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let rows = rmpv::decode::read_value(&mut Cursor::new(bytes))
        .map_err(|_| "invalid shop master data")?
        .as_array()
        .cloned()
        .ok_or("invalid shop master rows")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing shop master header")?;
    let mut names = Vec::with_capacity(header.len());
    let mut seen = HashSet::new();
    for name in header {
        let name = name.as_str().ok_or("invalid shop master field")?.to_owned();
        if !seen.insert(name.clone()) {
            return Err("duplicate shop master field".into());
        }
        names.push(name);
    }
    let id_index = names
        .iter()
        .position(|name| name == id_field)
        .ok_or("missing shop master ID")?;
    let mut found = None;
    for row in rows.iter().skip(1) {
        let values = row.as_array().ok_or("invalid shop master row")?;
        if values.len() != names.len() {
            return Err("invalid shop master row length".into());
        }
        if integer(&values[id_index])? == id {
            if found.is_some() {
                return Err("duplicate shop master ID".into());
            }
            found = Some(Value::Map(
                names
                    .iter()
                    .zip(values)
                    .map(|(k, v)| (Value::from(k.as_str()), v.clone()))
                    .collect(),
            ));
        }
    }
    found.ok_or_else(|| format!("{id_field} not found in master data"))
}

fn integer(value: &Value) -> Result<i64, String> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
        .ok_or_else(|| "invalid master integer".into())
}

fn number(record: &Value, name: &str) -> Result<i64, String> {
    let mut values = record
        .as_map()
        .ok_or("invalid master record")?
        .iter()
        .filter(|(key, _)| key.as_str() == Some(name));
    let value = values
        .next()
        .ok_or_else(|| format!("missing master field {name}"))?;
    if values.next().is_some() {
        return Err(format!("duplicate master field {name}"));
    }
    integer(&value.1)
}

fn expand_reward(
    db: &Connection,
    kind: i64,
    id: i64,
    amount: i64,
    pack_path: &mut HashSet<i64>,
    grants: &mut Vec<(i64, i64, i64)>,
    depth: usize,
) -> Result<(), String> {
    if id < 0 || amount < 0 {
        return Err("invalid shop reward".into());
    }
    if amount == 0 {
        return Ok(());
    }
    if kind != 7 {
        grants.push((kind, id, amount));
        return Ok(());
    }
    if depth >= 16 || !pack_path.insert(id) {
        return Err("invalid item pack nesting".into());
    }
    let pack = master_record(db, "itpm", "itemPackId", id)?;
    let group = number(&pack, "itemPackContentsGroupId")?;
    if group <= 0 {
        return Err("invalid item pack contents group".into());
    }
    let contents = master_rows_matching(db, "itpcm", "itemPackContentsGroupId", group)?;
    if contents.is_empty() {
        return Err("item pack contents not found".into());
    }
    for content in contents {
        let content_id = number(&content, "itemPackContentsId")?;
        let reward_kind = number(&content, "rewardKind")?;
        let reward_id = number(&content, "rewardId")?;
        let reward_amount = number(&content, "rewardAmount")?
            .checked_mul(amount)
            .ok_or("item pack reward amount overflow")?;
        let bonus = number(&content, "isBonusItem")?;
        if content_id <= 0
            || reward_kind < 0
            || reward_id < 0
            || reward_amount < 0
            || !(0..=1).contains(&bonus)
        {
            return Err("invalid item pack contents".into());
        }
        expand_reward(
            db,
            reward_kind,
            reward_id,
            reward_amount,
            pack_path,
            grants,
            depth + 1,
        )?;
        if grants.len() > MAX_REWARD_ROWS {
            return Err("too many item pack rewards".into());
        }
    }
    pack_path.remove(&id);
    Ok(())
}

fn master_rows_matching(
    db: &Connection,
    cache: &str,
    field: &str,
    wanted: i64,
) -> Result<Vec<Value>, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [cache],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let rows = rmpv::decode::read_value(&mut Cursor::new(bytes))
        .map_err(|_| "invalid item pack contents master")?
        .as_array()
        .cloned()
        .ok_or("invalid item pack contents rows")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing item pack contents header")?;
    let names = header
        .iter()
        .map(|v| v.as_str().ok_or("invalid item pack field"))
        .collect::<Result<Vec<_>, _>>()?;
    let mut seen = HashSet::new();
    if names.iter().any(|name| !seen.insert(*name)) {
        return Err("duplicate item pack field".into());
    }
    let index = names
        .iter()
        .position(|name| *name == field)
        .ok_or("missing item pack group field")?;
    let mut matches = Vec::new();
    for row in rows.iter().skip(1) {
        let values = row.as_array().ok_or("invalid item pack contents row")?;
        if values.len() != names.len() {
            return Err("invalid item pack contents row length".into());
        }
        if integer(&values[index])? == wanted {
            matches.push(Value::Map(
                names
                    .iter()
                    .zip(values)
                    .map(|(k, v)| (Value::from(*k), v.clone()))
                    .collect(),
            ));
        }
    }
    Ok(matches)
}

fn apply_reward(
    tx: &Transaction<'_>,
    player_id: i64,
    kind: i64,
    id: i64,
    amount: i64,
) -> Result<(), String> {
    if amount <= 0 {
        return Err("invalid shop reward amount".into());
    }
    match (kind, id) {
        (2, id) if id > 0 && amount <= MAX_BUY_COUNT => {
            crate::equipment::grant_equipment(tx, player_id, id, amount)?
        }
        (2, _) => return Err("equipment reward amount exceeds bound".into()),
        (5, id) if id > 0 => crate::equipment::grant_rune(tx, player_id, id, amount)?,
        (8, id) if id > 0 => crate::items::grant_ap_potion(tx, player_id, id, amount)?,
        (9, id) if id > 0 => crate::items::grant_bp_potion(tx, player_id, id, amount)?,
        (1 | 11 | 20, id) if id > 0 => crate::rewards::grant_in_transaction(
            tx,
            player_id,
            &[crate::rewards::Reward { kind, id, amount }],
        )?,
        (3, 0) => add_balance(tx, "game_money", player_id, amount)?,
        (13, 0) => add_balance(tx, "free_stones", player_id, amount)?,
        _ => return Err(format!("unsupported shop reward: kind={kind}, id={id}")),
    }
    Ok(())
}

fn add_balance(
    tx: &Transaction<'_>,
    column: &str,
    player_id: i64,
    amount: i64,
) -> Result<(), String> {
    let sql = match column {
        "game_money" => "UPDATE players SET game_money=game_money+?1 WHERE id=?2 AND game_money>=0 AND game_money<=?3",
        "free_stones" => "UPDATE players SET free_stones=free_stones+?1 WHERE id=?2 AND free_stones>=0 AND free_stones<=?3",
        _ => return Err("unsupported shop currency".into()),
    };
    let changed = tx
        .execute(
            sql,
            params![
                amount,
                player_id,
                i64::MAX
                    .checked_sub(amount)
                    .ok_or("shop reward amount overflow")?
            ],
        )
        .map_err(|e| e.to_string())?;
    if changed != 1 {
        return Err("shop reward owner not found or balance overflow".into());
    }
    Ok(())
}

fn month_key(day: i64) -> i64 {
    let z = day + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 }.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096).div_euclid(365);
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2).div_euclid(153);
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = year + if month <= 2 { 1 } else { 0 };
    year * 12 + month - 1
}
