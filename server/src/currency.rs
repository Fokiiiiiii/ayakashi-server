use rmpv::Value;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value as Schema;
use std::io::Cursor;

const MAX_BUY_COUNT: i64 = 100;

pub fn initialize_schema(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS payment_item_transactions(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            player_id INTEGER NOT NULL REFERENCES players(id),
            payment_item_id INTEGER NOT NULL CHECK(payment_item_id > 0),
            request_key TEXT NOT NULL CHECK(length(request_key) BETWEEN 1 AND 128),
            buy_count INTEGER NOT NULL CHECK(buy_count > 0),
            granted_count INTEGER NOT NULL CHECK(granted_count > 0),
            state TEXT NOT NULL CHECK(state IN ('granted')),
            extra_reward_state TEXT NOT NULL CHECK(extra_reward_state IN ('none','granted','unsupported')),
            ordered_time INTEGER NOT NULL CHECK(ordered_time >= 0),
            granted_time INTEGER NOT NULL CHECK(granted_time >= 0),
            expires_at INTEGER,
            expiry_state TEXT NOT NULL CHECK(expiry_state IN ('unknown','known')),
            UNIQUE(player_id, request_key)
         );
         CREATE TABLE IF NOT EXISTS charged_payment_stones(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            player_id INTEGER NOT NULL REFERENCES players(id),
            transaction_id INTEGER REFERENCES payment_item_transactions(id),
            payment_item_id INTEGER NOT NULL CHECK(payment_item_id > 0),
            issue_count INTEGER NOT NULL CHECK(issue_count > 0),
            remaining_count INTEGER NOT NULL CHECK(remaining_count BETWEEN 0 AND issue_count),
            issue_time INTEGER NOT NULL CHECK(issue_time >= 0),
            last_consumed_time INTEGER NOT NULL DEFAULT 0 CHECK(last_consumed_time >= 0),
            expires_at INTEGER,
            paid_money INTEGER NOT NULL DEFAULT 0 CHECK(paid_money = 0)
         );
         CREATE TABLE IF NOT EXISTS payment_item_buy_records(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            player_id INTEGER NOT NULL REFERENCES players(id),
            payment_item_id INTEGER NOT NULL CHECK(payment_item_id > 0),
            bought_count INTEGER NOT NULL CHECK(bought_count > 0),
            last_buy_time INTEGER NOT NULL CHECK(last_buy_time >= 0),
            daily_bought_count INTEGER NOT NULL CHECK(daily_bought_count > 0),
            daily_key INTEGER NOT NULL,
            weekly_bought_count INTEGER NOT NULL CHECK(weekly_bought_count > 0),
            weekly_key INTEGER NOT NULL,
            monthly_bought_count INTEGER NOT NULL CHECK(monthly_bought_count > 0),
            monthly_key INTEGER NOT NULL,
            UNIQUE(player_id, payment_item_id)
         );",
    )
    .map_err(|e| e.to_string())?;

    let columns: std::collections::HashSet<String> = {
        let mut statement = db
            .prepare("PRAGMA table_info(charged_payment_stones)")
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |row| row.get(1))
            .map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>()
            .map_err(|e| e.to_string())?
    };
    if !columns.contains("transaction_id") {
        db.execute_batch(
            "ALTER TABLE charged_payment_stones
             ADD COLUMN transaction_id INTEGER REFERENCES payment_item_transactions(id)",
        )
        .map_err(|e| e.to_string())?;
    }
    if !columns.contains("expires_at") {
        db.execute_batch("ALTER TABLE charged_payment_stones ADD COLUMN expires_at INTEGER")
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn free_payment_stone_count(db: &Connection, player_id: i64) -> Result<String, String> {
    if player_id <= 0 {
        return Err("invalid currency owner".into());
    }
    let count: i64 = db
        .query_row(
            "SELECT free_stones FROM players WHERE id=?1",
            [player_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if count < 0 {
        return Err("invalid free stone balance".into());
    }
    Ok(count.to_string())
}

pub fn build(
    db: &Connection,
    contracts: &Schema,
    path: &str,
    player_id: i64,
) -> Result<Value, String> {
    if player_id <= 0 {
        return Err("invalid currency owner".into());
    }
    let contract = contracts.get(path).ok_or("unknown endpoint")?;
    let mut response = empty_value(contract, "")?;
    let rows = match path {
        "/api/ChargedPaymentStoneListFetch" => {
            let mut statement = db
                .prepare(
                    "SELECT id,payment_item_id,issue_count,remaining_count,issue_time,last_consumed_time,paid_money
                     FROM charged_payment_stones WHERE player_id=?1 ORDER BY id",
                )
                .map_err(|e| e.to_string())?;
            let rows = statement
                .query_map([player_id], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, i64>(5)?,
                        r.get::<_, i64>(6)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            let mut data = Vec::new();
            for row in rows {
                let (id, item, issue, remaining, issued_at, consumed_at, paid_money) =
                    row.map_err(|e| e.to_string())?;
                data.push(Value::Array(vec![
                    Value::from(id.to_string()),
                    Value::from(player_id.to_string()),
                    Value::from(item.to_string()),
                    Value::from(issue.to_string()),
                    Value::from(remaining.to_string()),
                    Value::from(issued_at.to_string()),
                    Value::from(consumed_at.to_string()),
                    Value::from(paid_money.to_string()),
                ]));
            }
            data
        }
        "/api/LimitBreakItemListFetch" => {
            crate::rewards::initialize_limit_break_items(db)?;
            let header = contract
                .pointer("/fields/header/fields")
                .and_then(Schema::as_array)
                .ok_or("missing limit break item header")?;
            let expected = [
                "limitBreakItemUniqueId",
                "ownerUniqueId",
                "limitBreakItemId",
                "havingCount",
            ];
            if header.len() != expected.len()
                || !header
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| a.as_str() == Some(b))
            {
                return Err("unsupported limit break item header".into());
            }
            let mut statement = db
                .prepare(
                    "SELECT id,limit_break_item_id,having_count FROM player_limit_break_items
                 WHERE player_id=?1 ORDER BY id",
                )
                .map_err(|e| e.to_string())?;
            let rows = statement
                .query_map([player_id], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            let mut data = Vec::new();
            for row in rows {
                let (id, item, count) = row.map_err(|e| e.to_string())?;
                data.push(Value::Array(
                    [id, player_id, item, count]
                        .into_iter()
                        .map(|v| Value::from(v.to_string()))
                        .collect(),
                ));
            }
            data
        }
        "/api/PaymentItemBuyRecordFetch" => {
            let mut statement = db
                .prepare(
                    "SELECT id,payment_item_id,bought_count,last_buy_time,
                            daily_bought_count,weekly_bought_count,monthly_bought_count
                     FROM payment_item_buy_records WHERE player_id=?1 ORDER BY id",
                )
                .map_err(|e| e.to_string())?;
            let rows = statement
                .query_map([player_id], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, i64>(5)?,
                        r.get::<_, i64>(6)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            let mut data = Vec::new();
            for row in rows {
                let (id, item, count, last, daily, weekly, monthly) =
                    row.map_err(|e| e.to_string())?;
                data.push(Value::Array(vec![
                    Value::from(id.to_string()),
                    Value::from(player_id.to_string()),
                    Value::from(item.to_string()),
                    Value::from(count.to_string()),
                    Value::from(last.to_string()),
                    Value::from(daily.to_string()),
                    Value::from(weekly.to_string()),
                    Value::from(monthly.to_string()),
                ]));
            }
            data
        }
        "/api/UnliquidatedPaymentItemListFetch" => {
            let header = contract
                .pointer("/fields/header/fields")
                .and_then(Schema::as_array)
                .ok_or("missing settlement header")?;
            let expected = [
                "paymentItemSettlementUniqueId",
                "ownerUniqueId",
                "paymentItemId",
                "settlementToken",
                "paymentItemSettlementState",
                "orderedTime",
                "paidTime",
                "liquidatedTime",
            ];
            if header.len() != expected.len()
                || !header
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| a.as_str() == Some(b))
            {
                return Err("unsupported settlement header".into());
            }
            let mut statement = db.prepare(
                "SELECT settlement_id,payment_item_id,settlement_token,state,created_at,updated_at
                 FROM dmm_payment_settlements
                 WHERE player_id=?1 AND state IN (-1,1,2) ORDER BY settlement_id"
            ).map_err(|e| e.to_string())?;
            let rows = statement
                .query_map([player_id], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            let mut data = Vec::new();
            for row in rows {
                let (id, item, token, state, ordered, updated) = row.map_err(|e| e.to_string())?;
                // shortcut: paidTime uses updated_at, until a dedicated paid timestamp is stored.
                let paid = if state == 2 { updated } else { 0 };
                data.push(Value::Array(vec![
                    Value::from(id.to_string()),
                    Value::from(player_id.to_string()),
                    Value::from(item.to_string()),
                    Value::from(token.unwrap_or_default()),
                    Value::from(state.to_string()),
                    Value::from(ordered.to_string()),
                    Value::from(paid.to_string()),
                    Value::from("0"),
                ]));
            }
            data
        }
        "/api/PaymentItemMarkerFetch" => Vec::new(),
        _ => return Err("unsupported currency endpoint".into()),
    };
    if let Value::Map(fields) = &mut response {
        if let Some((_, value)) = fields
            .iter_mut()
            .find(|(key, _)| key.as_str() == Some("datas"))
        {
            *value = Value::Array(rows);
        }
    }
    Ok(response)
}

/// The caller must supply a stable request key; the client request field is not confirmed.
pub fn buy_at(
    db: &mut Connection,
    player_id: i64,
    payment_item_id: i64,
    buy_count: i64,
    request_key: &str,
    now: i64,
) -> Result<(), String> {
    initialize_schema(db)?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    buy_in_transaction(&tx, player_id, payment_item_id, buy_count, request_key, now)?;
    tx.commit().map_err(|e| e.to_string())
}

pub fn buy_in_transaction(
    tx: &rusqlite::Transaction<'_>,
    player_id: i64,
    payment_item_id: i64,
    buy_count: i64,
    request_key: &str,
    now: i64,
) -> Result<(), String> {
    if player_id <= 0
        || payment_item_id <= 0
        || !(1..=MAX_BUY_COUNT).contains(&buy_count)
        || now < 0
        || request_key.trim().is_empty()
        || request_key.len() > 128
    {
        return Err("invalid local payment purchase".into());
    }

    let previous: Option<(i64, i64, String)> = tx
        .query_row(
            "SELECT payment_item_id,buy_count,state
             FROM payment_item_transactions WHERE player_id=?1 AND request_key=?2",
            params![player_id, request_key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some((old_item, old_count, state)) = previous {
        if old_item == payment_item_id && old_count == buy_count && state == "granted" {
            return Ok(());
        }
        return Err("payment request key was already used".into());
    }

    let item = master_record(&tx, payment_item_id)?;
    let grant = number(&item, "grantChargedPaymentStoneCount")?;
    let passport = number(&item, "grantPassportId")?;
    let bonus_kind = number(&item, "bonusRewardKind")?;
    let bonus_id = number(&item, "bonusRewardId")?;
    let bonus_amount = number(&item, "bonusRewardAmount")?;
    let condition = number(&item, "buyableCondition")?;
    let cycle = number(&item, "buyableCycleKind")?;
    let limit = number(&item, "buyableLimitCount")?;
    let term = number(&item, "buyableTermKind")?;
    let start = number(&item, "buyableTermValue1")?;
    let end = number(&item, "buyableTermValue2")?;
    let limited_condition = number(&item, "limitedTimeShopConditionId")?;

    if grant <= 0 || passport < 0 {
        return Err("unsupported payment item grant".into());
    }
    if condition != 0 || limited_condition != 0 || !(0..=3).contains(&cycle) || term != 1 {
        return Err("unsupported payment item purchase condition".into());
    }
    if now < start || now > end {
        return Err("payment item is outside its master term".into());
    }
    if limit == 0 || limit < -1 {
        return Err("invalid payment item purchase limit".into());
    }
    if bonus_kind < 0
        || bonus_amount < 0
        || (bonus_kind == 0 && (bonus_id != 0 || bonus_amount != 0))
        || (bonus_kind == 13 && bonus_id != 0)
    {
        return Err("invalid payment item bonus".into());
    }
    let extra_reward_state = if passport > 0 || bonus_kind != 0 {
        "granted"
    } else {
        "none"
    };
    let charged_amount = grant
        .checked_mul(buy_count)
        .filter(|amount| *amount > 0)
        .ok_or("paid stone grant overflow")?;
    let bonus_amount = bonus_amount
        .checked_mul(buy_count)
        .ok_or("free stone bonus overflow")?;

    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
            [player_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !exists {
        return Err("currency owner not found".into());
    }

    let previous_count: i64 = tx
        .query_row(
            "SELECT coalesce(sum(bought_count),0) FROM payment_item_buy_records
             WHERE player_id=?1 AND payment_item_id=?2",
            params![player_id, payment_item_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let day_key = now.div_euclid(86_400);
    let week_key = (day_key + 3).div_euclid(7);
    let month_key: i64 = tx
        .query_row(
            "SELECT CAST(strftime('%Y%m',?1,'unixepoch') AS INTEGER)",
            [now],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let previous: Option<(i64, i64, i64, i64, i64, i64)> = tx
        .query_row(
            "SELECT daily_bought_count,daily_key,weekly_bought_count,weekly_key,
                    monthly_bought_count,monthly_key
             FROM payment_item_buy_records WHERE player_id=?1 AND payment_item_id=?2",
            params![player_id, payment_item_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let daily = previous
        .as_ref()
        .map_or(0, |r| if r.1 == day_key { r.0 } else { 0 });
    let weekly = previous
        .as_ref()
        .map_or(0, |r| if r.3 == week_key { r.2 } else { 0 });
    let monthly = previous
        .as_ref()
        .map_or(0, |r| if r.5 == month_key { r.4 } else { 0 });
    let used = match cycle {
        0 => previous_count,
        1 => daily,
        2 => weekly,
        3 => monthly,
        _ => unreachable!(),
    };
    if limit != -1
        && used
            .checked_add(buy_count)
            .filter(|count| *count <= limit)
            .is_none()
    {
        return Err("payment item purchase limit exceeded".into());
    }
    let daily = daily
        .checked_add(buy_count)
        .ok_or("daily purchase count overflow")?;
    let weekly = weekly
        .checked_add(buy_count)
        .ok_or("weekly purchase count overflow")?;
    let monthly = monthly
        .checked_add(buy_count)
        .ok_or("monthly purchase count overflow")?;

    // The master exposes expirationShow, but no duration or expiry timestamp.
    tx.execute(
        "INSERT INTO payment_item_transactions
            (player_id,payment_item_id,request_key,buy_count,granted_count,state,
             extra_reward_state,ordered_time,granted_time,expires_at,expiry_state)
         VALUES(?1,?2,?3,?4,?5,'granted',?6,?7,?7,NULL,'unknown')",
        params![
            player_id,
            payment_item_id,
            request_key,
            buy_count,
            charged_amount,
            extra_reward_state,
            now
        ],
    )
    .map_err(|e| e.to_string())?;
    let transaction_id = tx.last_insert_rowid();

    tx.execute(
        "INSERT INTO charged_payment_stones
            (player_id,transaction_id,payment_item_id,issue_count,remaining_count,
             issue_time,expires_at,paid_money)
         VALUES(?1,?2,?3,?4,?4,?5,NULL,0)",
        params![
            player_id,
            transaction_id,
            payment_item_id,
            charged_amount,
            now
        ],
    )
    .map_err(|e| e.to_string())?;
    if passport > 0 {
        if buy_count != 1 {
            return Err("multiple Passport purchases are unsupported".into());
        }
        crate::purchase::initialize_schema(&tx)?;
        let master = crate::purchase::master_record(&tx, "pam", "passportId", passport)?;
        let duration = number(&master, "durationDays")?;
        let spot_group = number(&master, "spotRewardGroupId")?;
        let game_bonus_group = number(&master, "gameBonusGroupId")?;
        if game_bonus_group < 0 {
            return Err("invalid Passport game bonus group".into());
        }
        if game_bonus_group > 0
            && crate::purchase::master_rows_matching(
                &tx,
                "pagbm",
                "gameBonusGroupId",
                game_bonus_group,
            )?
            .is_empty()
        {
            return Err("Passport game bonus group not found".into());
        }
        let end_time = duration
            .checked_mul(86_400)
            .and_then(|seconds| now.checked_add(seconds))
            .filter(|_| duration > 0)
            .ok_or("invalid Passport duration")?;
        tx.execute(
            "INSERT INTO passport_free_records
             (player_id,passport_id,duration_days,issue_time,active_start_time,active_end_time,
              paid_money,daily_reward_granted_days,last_update_time,accumulated_days)
             VALUES(?1,?2,?3,?4,?4,?5,0,0,?4,0)",
            params![player_id, passport, duration, now, end_time],
        )
        .map_err(|e| e.to_string())?;
        let passport_record_id = tx.last_insert_rowid();
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS passport_game_bonus_groups(
                passport_record_id INTEGER PRIMARY KEY REFERENCES passport_free_records(id),
                game_bonus_group_id INTEGER NOT NULL CHECK(game_bonus_group_id >= 0)
            )",
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO passport_game_bonus_groups(passport_record_id,game_bonus_group_id)
             VALUES(?1,?2)",
            params![passport_record_id, game_bonus_group],
        )
        .map_err(|e| e.to_string())?;
        if spot_group > 0 {
            grant_passport_rewards(&tx, player_id, spot_group)?;
        } else if spot_group < 0 {
            return Err("invalid Passport reward group".into());
        }
    }
    if bonus_kind != 0 {
        grant_reward(&tx, player_id, bonus_kind, bonus_id, bonus_amount)?;
    }
    tx.execute(
        "INSERT INTO payment_item_buy_records
            (player_id,payment_item_id,bought_count,last_buy_time,
             daily_bought_count,daily_key,weekly_bought_count,weekly_key,
             monthly_bought_count,monthly_key)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
         ON CONFLICT(player_id,payment_item_id) DO UPDATE SET
            bought_count=payment_item_buy_records.bought_count+excluded.bought_count,
            last_buy_time=excluded.last_buy_time,
            daily_bought_count=excluded.daily_bought_count,
            daily_key=excluded.daily_key,
            weekly_bought_count=excluded.weekly_bought_count,
            weekly_key=excluded.weekly_key,
            monthly_bought_count=excluded.monthly_bought_count,
            monthly_key=excluded.monthly_key",
        params![
            player_id,
            payment_item_id,
            buy_count,
            now,
            daily,
            day_key,
            weekly,
            week_key,
            monthly,
            month_key
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn grant_reward(
    tx: &rusqlite::Transaction<'_>,
    player_id: i64,
    kind: i64,
    id: i64,
    amount: i64,
) -> Result<(), String> {
    if amount <= 0 {
        return Err("invalid payment reward amount".into());
    }
    crate::items::initialize_schema(tx)?;
    let mut grants = Vec::new();
    crate::purchase::expand_reward(
        tx,
        kind,
        id,
        amount,
        &mut std::collections::HashSet::new(),
        &mut grants,
        0,
    )?;
    if grants.is_empty() {
        return Err("empty payment reward".into());
    }
    for (kind, id, amount) in grants {
        crate::purchase::apply_reward(tx, player_id, kind, id, amount)?;
    }
    Ok(())
}

fn grant_passport_rewards(
    tx: &rusqlite::Transaction<'_>,
    player_id: i64,
    group_id: i64,
) -> Result<(), String> {
    let rows =
        crate::purchase::master_rows_matching(tx, "parm", "passportRewardGroupId", group_id)?;
    if rows.is_empty() {
        return Err("Passport reward group not found".into());
    }
    for row in rows {
        let kind = number(&row, "rewardKind")?;
        let id = number(&row, "rewardId")?;
        let alternative = number(&row, "limitBreakMaxItemKind")?;
        if alternative != 0 && kind != 1 {
            return Err("invalid Passport max limit break reward".into());
        }
        if alternative != 0
            && kind == 1
            && crate::rewards::unit_limit_break_is_max(tx, player_id, id)?
        {
            if alternative != 16 {
                return Err("unsupported Passport max limit break reward".into());
            }
            crate::rewards::grant_in_transaction(
                tx,
                player_id,
                &[crate::rewards::Reward {
                    kind: alternative,
                    id: number(&row, "limitBreakMaxItemId")?,
                    amount: number(&row, "limitBreakMaxItemAmount")?,
                }],
            )?;
        } else {
            grant_reward(tx, player_id, kind, id, number(&row, "rewardAmount")?)?;
        }
    }
    Ok(())
}

/// Claims one daily Passport reward for a UTC calendar day; repeated requests are idempotent.
pub fn claim_passport_daily_at(
    db: &mut Connection,
    player_id: i64,
    passport_unique_id: i64,
    now: i64,
) -> Result<(), String> {
    if player_id <= 0 || passport_unique_id <= 0 || now < 0 {
        return Err("invalid Passport daily claim".into());
    }
    crate::purchase::initialize_schema(db)?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS passport_daily_claims(
            passport_unique_id INTEGER NOT NULL REFERENCES passport_free_records(id),
            day_key INTEGER NOT NULL,
            PRIMARY KEY(passport_unique_id,day_key)
        )",
    )
    .map_err(|e| e.to_string())?;
    let (passport_id, start, end, granted_days, duration): (i64,i64,i64,i64,i64) = tx.query_row(
        "SELECT passport_id,active_start_time,active_end_time,daily_reward_granted_days,duration_days
         FROM passport_free_records WHERE id=?1 AND player_id=?2",
        params![passport_unique_id,player_id],
        |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?)),
    ).map_err(|e| e.to_string())?;
    if now < start || now >= end {
        return Err("Passport is outside active period".into());
    }
    let day = now.div_euclid(86_400);
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM passport_daily_claims WHERE passport_unique_id=?1 AND day_key=?2)",
        params![passport_unique_id,day], |row| row.get(0),
    ).map_err(|e| e.to_string())?;
    if exists {
        return tx.commit().map_err(|e| e.to_string());
    }
    if granted_days >= duration {
        return Err("Passport daily rewards exhausted".into());
    }
    let master = crate::purchase::master_record(&tx, "pam", "passportId", passport_id)?;
    let group = number(&master, "dailyRewardGroupId")?;
    if group <= 0 {
        return Err("Passport daily reward group not found".into());
    }
    grant_passport_rewards(&tx, player_id, group)?;
    tx.execute(
        "INSERT INTO passport_daily_claims(passport_unique_id,day_key) VALUES(?1,?2)",
        params![passport_unique_id, day],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE passport_free_records SET daily_reward_granted_days=daily_reward_granted_days+1,
         last_update_time=?1 WHERE id=?2 AND player_id=?3",
        params![now, passport_unique_id, player_id],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

fn empty_value(schema: &Schema, field: &str) -> Result<Value, String> {
    Ok(
        match schema["type"].as_str().ok_or("invalid field schema")? {
            "map" => {
                let fields = schema["fields"].as_object().ok_or("invalid map schema")?;
                Value::Map(
                    fields
                        .iter()
                        .map(|(key, spec)| Ok((Value::from(key.clone()), empty_value(spec, key)?)))
                        .collect::<Result<_, String>>()?,
                )
            }
            "header" => Value::Array(
                schema["fields"]
                    .as_array()
                    .ok_or("invalid header")?
                    .iter()
                    .map(|v| v.as_str().map(Value::from).ok_or("invalid header field"))
                    .collect::<Result<_, _>>()?,
            ),
            "array" => Value::Array(Vec::new()),
            "numeric_string" => Value::from(if field == "ownerUniqueId" { "1" } else { "0" }),
            "string" => Value::from(""),
            "int" => Value::from(0),
            "float" => Value::F64(0.0),
            "bool" => Value::Boolean(false),
            "binary" => Value::Binary(Vec::new()),
            "nil" => Value::Nil,
            _ => return Err("unsupported field schema".into()),
        },
    )
}

fn master_record(db: &Connection, id: i64) -> Result<Value, String> {
    let bytes: Vec<u8> = db
        .query_row(
            "SELECT records_messagepack FROM master_cache WHERE name='paim'",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let rows = rmpv::decode::read_value(&mut Cursor::new(bytes))
        .map_err(|_| "invalid payment master")?
        .as_array()
        .cloned()
        .ok_or("invalid payment master rows")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing payment master header")?;
    let mut names = Vec::with_capacity(header.len());
    for value in header {
        let name = value
            .as_str()
            .ok_or("invalid payment master field")?
            .to_owned();
        if names.contains(&name) {
            return Err("duplicate payment master field".into());
        }
        names.push(name);
    }
    let id_index = names
        .iter()
        .position(|name| name == "paymentItemId")
        .ok_or("missing payment item ID field")?;
    let mut found = None;
    for row in rows.iter().skip(1) {
        let values = row.as_array().ok_or("invalid payment master row")?;
        if values.len() != names.len() {
            return Err("invalid payment master row length".into());
        }
        if integer(&values[id_index])? == id {
            if found.is_some() {
                return Err("duplicate payment item ID".into());
            }
            found = Some(Value::Map(
                names
                    .iter()
                    .zip(values)
                    .map(|(name, value)| (Value::from(name.as_str()), value.clone()))
                    .collect(),
            ));
        }
    }
    found.ok_or_else(|| "payment item not found in master data".into())
}

fn integer(value: &Value) -> Result<i64, String> {
    value
        .as_i64()
        .or_else(|| value.as_str()?.parse().ok())
        .ok_or_else(|| "invalid payment master integer".into())
}

fn number(record: &Value, name: &str) -> Result<i64, String> {
    let mut values = record
        .as_map()
        .ok_or("invalid payment master record")?
        .iter()
        .filter(|(key, _)| key.as_str() == Some(name));
    let value = values
        .next()
        .ok_or_else(|| format!("missing payment master field {name}"))?;
    if values.next().is_some() {
        return Err(format!("duplicate payment master field {name}"));
    }
    integer(&value.1)
}
