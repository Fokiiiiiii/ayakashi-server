use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use std::io::Cursor;

const MAX_BUY_COUNT: i64 = 1_000;

pub fn initialize_schema(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS player_exchange_items(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            player_id INTEGER NOT NULL REFERENCES players(id),
            exchange_item_id INTEGER NOT NULL CHECK(exchange_item_id > 0),
            having_count INTEGER NOT NULL CHECK(having_count >= 0),
            obtained_count INTEGER NOT NULL CHECK(obtained_count >= 0),
            UNIQUE(player_id,exchange_item_id)
         );",
    )
    .map_err(|e| e.to_string())
}

/// Builds the contract-shaped ExchangeItemListFetch for one local player.
pub fn build(
    db: &Connection,
    contracts: &serde_json::Value,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid player ID".into());
    }
    initialize_schema(db)?;
    let names = contracts
        .get("/api/ExchangeItemListFetch")
        .and_then(|v| v.get("fields"))
        .and_then(|v| v.get("header"))
        .and_then(|v| v.get("fields"))
        .and_then(serde_json::Value::as_array)
        .ok_or("missing exchange item contract")?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or("invalid exchange item contract")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut statement = db
        .prepare(
            "SELECT id,exchange_item_id,having_count,obtained_count
             FROM player_exchange_items WHERE player_id=?1 ORDER BY id",
        )
        .map_err(|e| e.to_string())?;
    let rows = statement
        .query_map([player_id], |r| {
            Ok([
                r.get::<_, i64>(0)?,
                player_id,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
            ])
        })
        .map_err(|e| e.to_string())?;
    let mut datas = Vec::new();
    for row in rows {
        let values = row.map_err(|e| e.to_string())?;
        let mut data = Vec::with_capacity(names.len());
        for name in &names {
            let value = match name.as_str() {
                "exchangeItemUniqueId" => values[0],
                "ownerUniqueId" => values[1],
                "exchangeItemId" => values[2],
                "havingCount" => values[3],
                "obtainedCount" => values[4],
                _ => return Err("unsupported exchange item contract field".into()),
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

/// Executes an ExchangeItem-for-ExchangeItem ShopGoodsBuy without real-money payment.
/// Only unlimited or total-count-limited goods with no extra conditions are supported.
pub fn buy_shop_goods_at(
    db: &mut Connection,
    player_id: i64,
    shop_goods_id: i64,
    buy_count: i64,
    now: i64,
) -> Result<(), String> {
    if player_id <= 0 || shop_goods_id <= 0 || !(1..=MAX_BUY_COUNT).contains(&buy_count) || now < 0
    {
        return Err("invalid shop exchange".into());
    }
    initialize_schema(db)?;
    crate::purchase::initialize_schema(db)?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let goods = master_record(&tx, "shgm", "shopGoodsId", shop_goods_id)?;
    if number(&goods, "buyableCondition")? != 0
        || number(&goods, "limitedTimeShopConditionId")? != 0
        || number(&goods, "buyableTermKind")? != 1
    {
        return Err("unsupported shop exchange condition".into());
    }
    let term_start = number(&goods, "buyableTermValue1")?;
    let term_end = number(&goods, "buyableTermValue2")?;
    let sale_start = number(&goods, "saleStartTime")?;
    let sale_end = number(&goods, "saleEndTime")?;
    if (term_start > 0 && now < term_start)
        || (term_end > 0 && now > term_end)
        || (sale_start > 0 && now < sale_start)
        || (sale_end > 0 && now > sale_end)
    {
        return Err("shop goods outside sale term".into());
    }
    if number(&goods, "buyableCycleKind")? != 0 {
        return Err("unsupported shop exchange cycle".into());
    }
    let limit = number(&goods, "buyableLimitCount")?;
    if limit < -1 || limit == 0 {
        return Err("shop goods unavailable".into());
    }

    let price_id = number(&goods, "priceId")?;
    let reward_id = number(&goods, "rewardId")?;
    if number(&goods, "priceKind")? != 68 || number(&goods, "rewardKind")? != 68 {
        return Err("unsupported shop exchange item kind".into());
    }
    let cost = number(&goods, "priceAmount")?
        .checked_mul(buy_count)
        .filter(|n| *n > 0)
        .ok_or("invalid shop exchange price")?;
    let reward = number(&goods, "rewardAmount")?
        .checked_mul(buy_count)
        .filter(|n| *n > 0)
        .ok_or("invalid shop exchange reward")?;
    let price_master = master_record(&tx, "exim", "exchangeItemId", price_id)?;
    let reward_master = master_record(&tx, "exim", "exchangeItemId", reward_id)?;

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
    if limit != -1
        && old_total
            .checked_add(buy_count)
            .filter(|n| *n <= limit)
            .is_none()
    {
        return Err("shop purchase limit reached".into());
    }
    let total = old_total
        .checked_add(buy_count)
        .ok_or("shop count overflow")?;
    let daily = daily
        .checked_add(buy_count)
        .ok_or("daily shop count overflow")?;
    let weekly = weekly
        .checked_add(buy_count)
        .ok_or("weekly shop count overflow")?;
    let monthly = monthly
        .checked_add(buy_count)
        .ok_or("monthly shop count overflow")?;

    if price_id == reward_id {
        apply_item_delta(&tx, player_id, price_id, -cost, 0, &price_master)?;
        apply_item_delta(&tx, player_id, reward_id, reward, reward, &reward_master)?;
    } else {
        apply_item_delta(&tx, player_id, price_id, -cost, 0, &price_master)?;
        apply_item_delta(&tx, player_id, reward_id, reward, reward, &reward_master)?;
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

fn apply_item_delta(
    tx: &Transaction<'_>,
    player_id: i64,
    exchange_item_id: i64,
    delta: i64,
    obtained_delta: i64,
    master: &Value,
) -> Result<(), String> {
    if exchange_item_id <= 0 || obtained_delta < 0 {
        return Err("invalid exchange item".into());
    }
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
            [player_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !exists {
        return Err("exchange item owner not found".into());
    }
    let old = tx
        .query_row(
            "SELECT having_count,obtained_count FROM player_exchange_items
             WHERE player_id=?1 AND exchange_item_id=?2",
            params![player_id, exchange_item_id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let (having, obtained) = match old {
        Some((having, obtained)) => (having, obtained),
        None if delta < 0 => return Err("insufficient exchange item".into()),
        None => (0, 0),
    };
    let next_having = having
        .checked_add(delta)
        .filter(|n| *n >= 0)
        .ok_or("insufficient exchange item or balance overflow")?;
    let next_obtained = obtained
        .checked_add(obtained_delta)
        .ok_or("obtained count overflow")?;
    let limit = number(master, "havingCountLimit")?;
    if limit >= 0 && next_having > limit {
        return Err("exchange item holding limit reached".into());
    }
    match old {
        Some(_) => {
            let changed = tx.execute(
                "UPDATE player_exchange_items SET having_count=?1,obtained_count=?2
                 WHERE player_id=?3 AND exchange_item_id=?4 AND having_count=?5 AND obtained_count=?6",
                params![next_having, next_obtained, player_id, exchange_item_id, having, obtained],
            ).map_err(|e| e.to_string())?;
            if changed != 1 {
                return Err("exchange item changed concurrently".into());
            }
        }
        None => {
            tx.execute(
                "INSERT INTO player_exchange_items(player_id,exchange_item_id,having_count,obtained_count)
                 VALUES(?1,?2,?3,?4)",
                params![player_id, exchange_item_id, next_having, next_obtained],
            ).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn master_record(db: &Connection, cache: &str, id_field: &str, id: i64) -> Result<Value, String> {
    if id <= 0 {
        return Err("invalid master ID".into());
    }
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name=?1",
            [cache],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let rows = rmpv::decode::read_value(&mut Cursor::new(bytes))
        .map_err(|_| "invalid exchange master data")?
        .as_array()
        .cloned()
        .ok_or("invalid exchange master rows")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing exchange master header")?;
    let mut found = None;
    for row in rows.iter().skip(1) {
        let values = row.as_array().ok_or("invalid exchange master row")?;
        if values.len() != header.len() {
            return Err("invalid exchange master row length".into());
        }
        let index = header
            .iter()
            .position(|v| v.as_str() == Some(id_field))
            .ok_or("missing exchange master ID")?;
        if integer(&values[index])? == id {
            if found.is_some() {
                return Err("duplicate exchange master ID".into());
            }
            found = Some(Value::Map(
                header
                    .iter()
                    .zip(values)
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            ));
        }
    }
    found.ok_or_else(|| format!("{id_field} not found in master data"))
}

fn number(row: &Value, field: &str) -> Result<i64, String> {
    let value = row
        .as_map()
        .and_then(|map| {
            map.iter()
                .find(|(k, _)| k.as_str() == Some(field))
                .map(|(_, v)| v)
        })
        .ok_or_else(|| format!("missing exchange master field: {field}"))?;
    integer(value)
}

fn integer(value: &Value) -> Result<i64, String> {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
        .ok_or("invalid exchange master integer".into())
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
