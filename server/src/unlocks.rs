use rmpv::Value;

pub const MAIN_QUEST_EPISODE_MASTER_TYPE: i64 = 21;

pub const MAIN_QUEST_CHAPTER_MASTER_TYPE: i64 = 18;
pub const MAIN_QUEST_PART_MASTER_TYPE: i64 = 403;

pub fn unlock_main_quest_episode_prerequisites(
    master_data_type: i64,
    records: &Value,
) -> Result<Value, String> {
    let (field_names, string_fields): (&[&str], bool) = match master_data_type {
        MAIN_QUEST_CHAPTER_MASTER_TYPE => (&["openRequiredChapterId"], true),
        MAIN_QUEST_EPISODE_MASTER_TYPE => {
            (&["clearMainQuestEpisode1", "clearMainQuestEpisode2"], true)
        }
        MAIN_QUEST_PART_MASTER_TYPE => (&["openStartTime"], false),
        _ => return Ok(records.clone()),
    };

    let rows = records.as_array().ok_or("invalid main quest records")?;
    let header = rows
        .first()
        .and_then(Value::as_array)
        .ok_or("missing main quest header")?;
    if header.iter().any(|field| field.as_str().is_none()) {
        return Err("invalid main quest header field".into());
    }
    let indices = field_names
        .iter()
        .map(|name| field_index(header, name))
        .collect::<Result<Vec<_>, _>>()?;

    for row in rows.iter().skip(1) {
        let fields = row.as_array().ok_or("invalid main quest row")?;
        if fields.len() != header.len() {
            return Err("invalid main quest row length".into());
        }
        for &index in &indices {
            let valid = if string_fields {
                fields[index]
                    .as_str()
                    .and_then(|value| value.parse::<i64>().ok())
            } else {
                fields[index]
                    .as_i64()
                    .or_else(|| fields[index].as_str().and_then(|value| value.parse().ok()))
            };
            if valid.filter(|value| *value >= 0).is_none() {
                return Err("invalid main quest unlock condition".into());
            }
        }
    }

    let mut response = records.clone();
    let Value::Array(response_rows) = &mut response else {
        return Err("invalid main quest records".into());
    };
    for row in response_rows.iter_mut().skip(1) {
        let Value::Array(fields) = row else {
            return Err("invalid main quest row".into());
        };
        for &index in &indices {
            fields[index] = if string_fields || fields[index].is_str() {
                Value::from("0")
            } else {
                Value::from(0_i64)
            };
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
        .ok_or_else(|| format!("missing master field: {name}"))?;
    if matches.next().is_some() {
        return Err(format!("duplicate master field: {name}"));
    }
    Ok(index)
}
