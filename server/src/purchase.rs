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

/// Creates the local settlement state before the DMM SDK starts a payment.
pub fn begin_dmm_payment_at(
    db: &mut Connection,
    player_id: i64,
    payment_item_id: i64,
    now: i64,
) -> Result<i64, String> {
    if player_id <= 0 || payment_item_id <= 0 || now < 0 {
        return Err("invalid DMM payment request".into());
    }
    initialize_schema(db)?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let item = master_record(&tx, "paim", "paymentItemId", payment_item_id)?;
    if number(&item, "money")? <= 0 {
        return Err("DMM payment item has no positive price".into());
    }
    let player_exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
            [player_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !player_exists {
        return Err("DMM payment owner not found".into());
    }
    tx.execute(
        "INSERT INTO dmm_payment_settlements
            (player_id,payment_item_id,state,created_at,updated_at)
         VALUES(?1,?2,1,?3,?3)",
        params![player_id, payment_item_id, now],
    )
    .map_err(|e| e.to_string())?;
    let settlement_id = tx.last_insert_rowid();
    tx.commit().map_err(|e| e.to_string())?;
    Ok(settlement_id)
}

pub fn apply_dmm_receipt_at(
    db: &mut Connection,
    player_id: i64,
    payment_item_id: i64,
    receipt: &str,
    now: i64,
) -> Result<i64, String> {
    use sha2::{Digest, Sha256};

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct DmmReceipt {
        #[serde(rename = "paymentId")]
        payment_id: String,
        price: i32,
    }

    if player_id <= 0 || payment_item_id <= 0 || now < 0 || receipt.len() > 4096 {
        return Err("invalid DMM payment request".into());
    }
    let receipt: DmmReceipt = serde_json::from_str(receipt).map_err(|_| "invalid DMM receipt")?;
    if receipt.payment_id.trim().is_empty() || receipt.payment_id.len() > 1024 || receipt.price <= 0
    {
        return Err("invalid DMM receipt".into());
    }
    let payment_hash = Sha256::digest(receipt.payment_id.as_bytes()).to_vec();
    initialize_schema(db)?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM players WHERE id=?1)",
            [player_id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if !exists {
        return Err("DMM payment owner not found".into());
    }

    let order: (i64, i64, Option<i64>, String) = tx
        .query_row(
            "SELECT payment_item_id,price,owner_id,status
             FROM local_dmm_orders WHERE payment_id=?1",
            [&receipt.payment_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or("unknown DMM payment ID")?;
    let (order_item_id, order_price, order_owner, order_status) = order;
    let issuer: Option<i64> = tx
        .query_row(
            "SELECT owner_id FROM local_dmm_order_issuers WHERE payment_id=?1",
            [&receipt.payment_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if issuer != Some(player_id) {
        return Err("DMM order issuer does not match owner".into());
    }
    if order_item_id != payment_item_id || order_price != i64::from(receipt.price) {
        return Err("DMM order item or price mismatch".into());
    }
    if order_owner.is_some_and(|owner| owner != player_id) {
        return Err("DMM payment already claimed by another owner".into());
    }

    let receipt_record: Option<(i64, i64, i64)> = tx
        .query_row(
            "SELECT settlement_id,payment_item_id,price
             FROM dmm_payment_receipts WHERE player_id=?1 AND payment_id_sha256=?2",
            params![player_id, payment_hash],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if order_status == "claimed" || order_status == "completed" {
        if order_owner != Some(player_id) {
            return Err("invalid DMM order claim".into());
        }
        let (settlement_id, old_item, old_price) =
            receipt_record.ok_or("claimed DMM order has no settlement")?;
        if old_item != payment_item_id || old_price != i64::from(receipt.price) {
            return Err("DMM payment ID already used for another item".into());
        }
        tx.commit().map_err(|e| e.to_string())?;
        return Ok(settlement_id);
    }
    if order_status != "issued" || order_owner.is_some() || receipt_record.is_some() {
        return Err("invalid DMM order state".into());
    }

    let item = master_record(&tx, "paim", "paymentItemId", payment_item_id)?;
    if number(&item, "money")? != i64::from(receipt.price) {
        return Err("DMM receipt price mismatch".into());
    }
    let changed = tx
        .execute(
            "UPDATE local_dmm_orders SET owner_id=?1,status='claimed'
             WHERE payment_id=?2 AND owner_id IS NULL AND status='issued'",
            params![player_id, receipt.payment_id],
        )
        .map_err(|e| e.to_string())?;
    if changed != 1 {
        return Err("DMM payment order claim conflict".into());
    }
    tx.execute(
        "INSERT INTO dmm_payment_settlements(player_id,payment_item_id,state,created_at,updated_at)
         VALUES(?1,?2,1,?3,?3)",
        params![player_id, payment_item_id, now],
    )
    .map_err(|e| e.to_string())?;
    let settlement_id = tx.last_insert_rowid();
    if !(1..=i32::MAX as i64).contains(&settlement_id) {
        return Err("DMM settlement ID exceeds client range".into());
    }
    tx.execute(
        "INSERT INTO dmm_payment_receipts(player_id,payment_id_sha256,payment_item_id,price,settlement_id)
         VALUES(?1,?2,?3,?4,?5)",
        params![player_id, payment_hash, payment_item_id, receipt.price, settlement_id],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(settlement_id)
}

/// Records an SDK-verified DMM result. A successful payment remains Paid until Liquidate grants it.
/// The caller validates the SDK result; this local state transition performs no network request.
pub fn decide_dmm_payment_at(
    db: &mut Connection,
    player_id: i64,
    settlement_id: i64,
    dmm_status: i64,
    settlement_token: &str,
    now: i64,
) -> Result<i64, String> {
    if player_id <= 0
        || settlement_id <= 0
        || now < 0
        || settlement_token.trim().is_empty()
        || settlement_token.len() > 128
    {
        return Err("invalid DMM payment result".into());
    }
    let requested_state = match dmm_status {
        0 => 0,  // None
        1 => -1, // IdIssued -> PaidWait
        2 => 2,  // Completed -> Paid
        3 => 4,  // Cancel
        4 => 5,  // Expired
        _ => return Err("unsupported DMM payment status".into()),
    };

    initialize_schema(db)?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    if dmm_status == 2 {
        use sha2::{Digest, Sha256};
        let mut statement = tx
            .prepare(
                "SELECT o.payment_id,r.payment_id_sha256 FROM dmm_payment_settlements s
             JOIN dmm_payment_receipts r ON r.settlement_id=s.settlement_id
                AND r.player_id=s.player_id AND r.payment_item_id=s.payment_item_id
             JOIN local_dmm_orders o ON o.owner_id=s.player_id
                AND o.payment_item_id=r.payment_item_id AND o.price=r.price
             JOIN local_dmm_order_issuers i ON i.payment_id=o.payment_id AND i.owner_id=s.player_id
             WHERE s.player_id=?1 AND s.settlement_id=?2 AND o.status='completed'",
            )
            .map_err(|e| e.to_string())?;
        let matches = statement
            .query_map(params![player_id, settlement_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })
            .map_err(|e| e.to_string())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| e.to_string())?;
        if !matches.iter().any(|(payment_id, hash)| {
            Sha256::digest(payment_id.as_bytes()).as_slice() == hash.as_slice()
        }) {
            return Err("DMM order is not completed for this settlement".into());
        }
    }
    let (current_state, current_token): (i64, Option<String>) = tx
        .query_row(
            "SELECT state,settlement_token
             FROM dmm_payment_settlements WHERE player_id=?1 AND settlement_id=?2",
            params![player_id, settlement_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|e| e.to_string())?;
    if current_token
        .as_deref()
        .is_some_and(|existing| existing != settlement_token)
    {
        return Err("DMM settlement token changed".into());
    }
    let token_owner: Option<i64> = tx
        .query_row(
            "SELECT settlement_id FROM dmm_payment_settlements
             WHERE player_id=?1 AND settlement_token=?2",
            params![player_id, settlement_token],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if token_owner.is_some_and(|owner| owner != settlement_id) {
        return Err("DMM settlement token already used".into());
    }
    let next_state = match current_state {
        3 => 3,
        4 | 5 if requested_state != current_state => {
            return Err("DMM settlement is already terminal".into());
        }
        4 | 5 => current_state,
        2 if requested_state != 2 => 2,
        2 => 2,
        1 if requested_state == 0 => 1,
        state if state == -1 && requested_state == 0 => -1,
        _ => requested_state,
    };
    tx.execute(
        "UPDATE dmm_payment_settlements
         SET settlement_token=?1,state=?2,updated_at=?3
         WHERE player_id=?4 AND settlement_id=?5",
        params![settlement_token, next_state, now, player_id, settlement_id],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;

    Ok(next_state)
}

/// Grants a Paid DMM item and updates its settlement in one transaction.
pub fn liquidate_dmm_payment_at(
    db: &mut Connection,
    player_id: i64,
    settlement_id: i64,
    now: i64,
) -> Result<Value, String> {
    if player_id <= 0 || settlement_id <= 0 || now < 0 {
        return Err("invalid DMM liquidation request".into());
    }
    initialize_schema(db)?;
    crate::currency::initialize_schema(db)?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS dmm_liquidation_results(
            settlement_id INTEGER PRIMARY KEY REFERENCES dmm_payment_settlements(settlement_id),
            response BLOB NOT NULL
         )",
    )
    .map_err(|e| e.to_string())?;
    let (payment_item_id, state): (i64, i64) = tx
        .query_row(
            "SELECT payment_item_id,state FROM dmm_payment_settlements
         WHERE player_id=?1 AND settlement_id=?2",
            params![player_id, settlement_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .ok_or("DMM settlement not found")?;
    if state == 3 {
        let bytes: Vec<u8> = tx
            .query_row(
                "SELECT response FROM dmm_liquidation_results WHERE settlement_id=?1",
                [settlement_id],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        let response =
            rmpv::decode::read_value(&mut Cursor::new(bytes)).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        return Ok(response);
    }
    if state != 2 {
        return Err("DMM settlement is not paid".into());
    }
    let item = master_record(&tx, "paim", "paymentItemId", payment_item_id)?;
    let charged = number(&item, "grantChargedPaymentStoneCount")?;
    let passport = number(&item, "grantPassportId")?;
    let kind = number(&item, "bonusRewardKind")?;
    let id = number(&item, "bonusRewardId")?;
    let amount = number(&item, "bonusRewardAmount")?;
    let request_key = format!("dmm-settlement-{settlement_id}");
    crate::currency::buy_in_transaction(&tx, player_id, payment_item_id, 1, &request_key, now)?;
    let response = Value::Map(vec![
        (
            Value::from("chargedPaymentStoneCount"),
            Value::from(charged),
        ),
        (Value::from("passportId"), Value::from(passport)),
        (
            Value::from("bonus"),
            Value::Map(vec![
                (Value::from("rewardKind"), Value::from(kind)),
                (Value::from("rewardId"), Value::from(id)),
                (Value::from("rewardAmount"), Value::from(amount)),
                // shortcut: actual reward status is not returned by currency, replace when available.
                (Value::from("rewardStatus"), Value::from(0)),
            ]),
        ),
    ]);
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &response).map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO dmm_liquidation_results(settlement_id,response) VALUES(?1,?2)",
        params![settlement_id, bytes],
    )
    .map_err(|e| e.to_string())?;
    let changed = tx
        .execute(
            "UPDATE dmm_payment_settlements SET state=3,updated_at=?1
         WHERE player_id=?2 AND settlement_id=?3 AND payment_item_id=?4 AND state=2",
            params![now, player_id, settlement_id, payment_item_id],
        )
        .map_err(|e| e.to_string())?;
    if changed != 1 {
        return Err("DMM settlement state changed during liquidation".into());
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(response)
}

/// Returns the local PaymentItemSettlementState associated with an SDK token.
pub fn dmm_payment_state_at(
    db: &Connection,
    player_id: i64,
    settlement_token: &str,
) -> Result<i64, String> {
    if player_id <= 0 || settlement_token.trim().is_empty() {
        return Err("invalid DMM settlement state request".into());
    }
    initialize_schema(db)?;
    db.query_row(
        "SELECT state FROM dmm_payment_settlements
         WHERE player_id=?1 AND settlement_token=?2",
        params![player_id, settlement_token],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| e.to_string())?
    .ok_or_else(|| "DMM settlement token not found".into())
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
    db.execute_batch("SAVEPOINT migrate_local_dmm_orders")
        .map_err(|e| e.to_string())?;
    let migration = (|| -> Result<(), String> {
        let schema: Option<String> = db
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type='table' AND name='local_dmm_orders'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if schema
            .as_deref()
            .is_some_and(|sql| sql.contains("CHECK(status IN ('issued','claimed'))"))
        {
            db.execute_batch(
                "CREATE TABLE local_dmm_orders_migrating(
                    payment_id TEXT PRIMARY KEY,
                    payment_item_id INTEGER NOT NULL CHECK(payment_item_id > 0),
                    price INTEGER NOT NULL CHECK(price > 0),
                    owner_id INTEGER REFERENCES players(id),
                    status TEXT NOT NULL CHECK(status IN ('issued','claimed','completed')),
                    CHECK((status='issued' AND owner_id IS NULL) OR
                          (status IN ('claimed','completed') AND owner_id IS NOT NULL))
                 );
                 INSERT INTO local_dmm_orders_migrating
                    SELECT payment_id,payment_item_id,price,owner_id,status FROM local_dmm_orders;
                 DROP TABLE local_dmm_orders;
                 ALTER TABLE local_dmm_orders_migrating RENAME TO local_dmm_orders;",
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    if let Err(error) = migration {
        db.execute_batch("ROLLBACK TO migrate_local_dmm_orders; RELEASE migrate_local_dmm_orders")
            .map_err(|e| format!("{error}; migration rollback failed: {e}"))?;
        return Err(error);
    }
    db.execute_batch("RELEASE migrate_local_dmm_orders")
        .map_err(|e| e.to_string())?;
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
         );
         CREATE TABLE IF NOT EXISTS dmm_payment_settlements(
            settlement_id INTEGER PRIMARY KEY AUTOINCREMENT,
            player_id INTEGER NOT NULL REFERENCES players(id),
            payment_item_id INTEGER NOT NULL CHECK(payment_item_id > 0),
            settlement_token TEXT,
            state INTEGER NOT NULL CHECK(state IN (-1,0,1,2,3,4,5)),
            created_at INTEGER NOT NULL CHECK(created_at >= 0),
            updated_at INTEGER NOT NULL CHECK(updated_at >= 0),
            UNIQUE(player_id,settlement_id),
            UNIQUE(player_id,settlement_token)
         );
         CREATE TABLE IF NOT EXISTS dmm_payment_receipts(
            player_id INTEGER NOT NULL REFERENCES players(id),
            payment_id_sha256 BLOB NOT NULL,
            payment_item_id INTEGER NOT NULL,
            price INTEGER NOT NULL,
            settlement_id INTEGER NOT NULL REFERENCES dmm_payment_settlements(settlement_id),
            PRIMARY KEY(player_id,payment_id_sha256)
         );
         CREATE TABLE IF NOT EXISTS local_dmm_orders(
            payment_id TEXT PRIMARY KEY,
            payment_item_id INTEGER NOT NULL CHECK(payment_item_id > 0),
            price INTEGER NOT NULL CHECK(price > 0),
            owner_id INTEGER REFERENCES players(id),
            status TEXT NOT NULL CHECK(status IN ('issued','claimed','completed')),
            CHECK((status='issued' AND owner_id IS NULL) OR (status IN ('claimed','completed') AND owner_id IS NOT NULL))
         );
         CREATE TABLE IF NOT EXISTS local_dmm_order_issuers(
            payment_id TEXT PRIMARY KEY REFERENCES local_dmm_orders(payment_id),
            owner_id INTEGER NOT NULL REFERENCES players(id)
         );",
    )
    .map_err(|e| e.to_string())
}

pub(crate) fn master_record(
    db: &Connection,
    cache: &str,
    id_field: &str,
    id: i64,
) -> Result<Value, String> {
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

pub(crate) fn expand_reward(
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

pub(crate) fn master_rows_matching(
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

pub(crate) fn apply_reward(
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
