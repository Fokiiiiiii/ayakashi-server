use rmpv::Value;

pub const EVENT_QUEST_MASTER_TYPE: i64 = 118;
pub const EVENT_QUEST_LEVEL_SETTINGS_MASTER_TYPE: i64 = 121;

pub fn unlock_event_master_conditions(
    master_data_type: i64,
    records: &Value,
) -> Result<Value, String> {
    if !matches!(
        master_data_type,
        EVENT_QUEST_MASTER_TYPE | EVENT_QUEST_LEVEL_SETTINGS_MASTER_TYPE
    ) {
        return Ok(records.clone());
    }

    let rows = records.as_array().ok_or("invalid event master records")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing event master header")?;
    if header.iter().any(|field| field.as_str().is_none()) {
        return Err("invalid event master header field".into());
    }

    let (required_index, start_index, end_index, days_index) =
        if master_data_type == EVENT_QUEST_MASTER_TYPE {
            (
                Some(field_index(header, "openRequiredEventQuestId")?),
                Some(field_index(header, "openStartTime")?),
                Some(field_index(header, "openEndTime")?),
                None,
            )
        } else {
            (
                None,
                None,
                None,
                Some(field_index(header, "openRequiredDays")?),
            )
        };

    let mut latest_end_time = 2_147_483_647_i64;
    for row in rows.iter().skip(1) {
        let fields = row.as_array().ok_or("invalid event master row")?;
        if fields.len() != header.len() {
            return Err("invalid event master row length".into());
        }
        if let (Some(required), Some(start), Some(end)) = (required_index, start_index, end_index) {
            fields[required]
                .as_str()
                .and_then(|v| v.parse::<i64>().ok())
                .ok_or("invalid event quest prerequisite")?;
            fields[start]
                .as_i64()
                .or_else(|| fields[start].as_str().and_then(|v| v.parse::<i64>().ok()))
                .filter(|v| *v >= 0)
                .ok_or("invalid event quest start time")?;
            let end_time = fields[end]
                .as_i64()
                .or_else(|| fields[end].as_str().and_then(|v| v.parse::<i64>().ok()))
                .filter(|v| *v >= 0)
                .ok_or("invalid event quest end time")?;
            latest_end_time = latest_end_time.max(end_time);
        }
        if let Some(days) = days_index {
            fields[days]
                .as_str()
                .and_then(|v| v.parse::<i64>().ok())
                .filter(|v| *v >= 0)
                .ok_or("invalid event quest open days")?;
        }
    }

    let mut response = records.clone();
    let Value::Array(response_rows) = &mut response else {
        return Err("invalid event master records".into());
    };
    for row in response_rows.iter_mut().skip(1) {
        let Value::Array(fields) = row else {
            return Err("invalid event master row".into());
        };
        if let (Some(required), Some(start), Some(end)) = (required_index, start_index, end_index) {
            fields[required] = Value::from("0");
            fields[start] = if fields[start].is_str() {
                Value::from("0")
            } else {
                Value::from(0_i64)
            };
            fields[end] = if fields[end].is_str() {
                Value::from(latest_end_time.to_string())
            } else {
                Value::from(latest_end_time)
            };
        }
        if let Some(days) = days_index {
            fields[days] = Value::from("0");
        }
    }

    Ok(response)
}

fn field_index(header: &[Value], name: &str) -> Result<usize, String> {
    let mut matches = header
        .iter()
        .enumerate()
        .filter_map(|(index, field)| (field.as_str() == Some(name)).then_some(index));
    let index = matches
        .next()
        .ok_or_else(|| format!("missing event master field: {name}"))?;
    if matches.next().is_some() {
        return Err(format!("duplicate event master field: {name}"));
    }
    Ok(index)
}
