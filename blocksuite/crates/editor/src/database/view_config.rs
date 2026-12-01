//! Per-column footer statistics stored in the live view configuration.

use blocksuite_playground_doc::{
    DocResult,
    read::DatabaseView,
    schema::json_to_session_value,
    session::{PageDocSession, any_to_normalized_json},
};
use serde_json::json;
use y_octo::{Any, SessionReadValue, SessionValue, TypePath, TypeTarget};

/// Find the `Y.Map` of view `view_id` inside `prop:views`, upgrading a legacy plain-object view
/// into a shared `Y.Map` in place first. Call only inside a transaction.
fn view_map_in_tx(
    page: &mut PageDocSession,
    block_id: &str,
    view_id: &str,
) -> DocResult<Option<TypeTarget>> {
    let views = TypeTarget::Path(TypePath::root("blocks").key(block_id).key("prop:views"));
    for (idx, item) in page.inner().read_array(&views)?.into_iter().enumerate() {
        match item {
            SessionReadValue::Map(id) => {
                let target = TypeTarget::Identity(id);
                if matches!(
                    page.inner().get_map_value(&target, "id")?,
                    Some(SessionReadValue::Any(Any::String(ref id))) if id == view_id
                ) {
                    return Ok(Some(target));
                }
            }
            SessionReadValue::Any(Any::Object(obj)) if matches!(obj.get("id"), Some(Any::String(id)) if id == view_id) =>
            {
                let json = any_to_normalized_json(&Any::Object(obj));
                page.inner_mut().array_remove(&views, idx as u64, 1)?;
                page.inner_mut().array_insert(
                    &views,
                    idx as u64,
                    vec![json_to_session_value(&json)],
                )?;
                if let Some(SessionReadValue::Map(id)) =
                    page.inner().read_array(&views)?.into_iter().nth(idx)
                {
                    return Ok(Some(TypeTarget::Identity(id)));
                }
            }
            _ => {}
        }
    }
    Ok(None)
}

/// The live `Y.Array` under `key` of `map`, upgrading a legacy plain array in place (or
/// creating an empty one) first, so later writes change single entries instead of replacing the
/// whole array. Call only inside a transaction.
fn live_array_in_tx(
    page: &mut PageDocSession,
    map: &TypeTarget,
    key: &str,
) -> DocResult<Option<TypeTarget>> {
    let value = match page.inner().get_map_value(map, key)? {
        Some(SessionReadValue::Array(id)) => return Ok(Some(TypeTarget::Identity(id))),
        Some(SessionReadValue::Any(any @ Any::Array(_))) => {
            json_to_session_value(&any_to_normalized_json(&any))
        }
        _ => SessionValue::Array(Vec::new()),
    };
    page.inner_mut().map_set(map, key.to_string(), value)?;
    Ok(match page.inner().get_map_value(map, key)? {
        Some(SessionReadValue::Array(id)) => Some(TypeTarget::Identity(id)),
        _ => None,
    })
}

/// Persist the footer statistic `calc` (`"none"`, `"count-all"`, `"sum"`, ...) of `column_id`
/// in view `view.id`. It rewrites one entry of `view.columns` and keeps the width and the
/// visibility of every column.
pub fn set_database_view_stat_calc(
    page: &mut PageDocSession,
    block_id: &str,
    view: &DatabaseView,
    column_id: &str,
    calc: &str,
    now_ms: u64,
) -> DocResult<bool> {
    let current = view
        .columns
        .iter()
        .find(|c| c.id == column_id)
        .and_then(|c| c.stat_calc_type.as_deref())
        .unwrap_or("none");
    if current == calc {
        return Ok(false);
    }
    let (block_id, view_id) = (block_id.to_string(), view.id.clone());
    let (column_id, calc) = (column_id.to_string(), calc.to_string());
    let commit = page.structural_edit(now_ms, move |page| {
        let Some(view_map) = view_map_in_tx(page, &block_id, &view_id)? else {
            return Ok(());
        };
        let value = SessionValue::Any(Any::String(calc.clone()));
        let Some(arr) = live_array_in_tx(page, &view_map, "columns")? else {
            return Ok(());
        };
        for (idx, item) in page.inner().read_array(&arr)?.into_iter().enumerate() {
            match item {
                SessionReadValue::Map(id) => {
                    let col = TypeTarget::Identity(id);
                    if matches!(
                        page.inner().get_map_value(&col, "id")?,
                        Some(SessionReadValue::Any(Any::String(ref id))) if *id == column_id
                    ) {
                        page.inner_mut()
                            .map_set(&col, "statCalcType".to_string(), value)?;
                        return Ok(());
                    }
                }
                SessionReadValue::Any(Any::Object(mut obj))
                    if matches!(obj.get("id"), Some(Any::String(id)) if *id == column_id) =>
                {
                    obj.insert("statCalcType".to_string(), Any::String(calc.clone()));
                    let json = any_to_normalized_json(&Any::Object(obj));
                    page.inner_mut().array_remove(&arr, idx as u64, 1)?;
                    page.inner_mut()
                        .array_insert(&arr, idx as u64, vec![json_to_session_value(&json)])?;
                    return Ok(());
                }
                _ => {}
            }
        }
        page.inner_mut().array_push(
            &arr,
            vec![json_to_session_value(
                &json!({ "id": column_id, "statCalcType": calc }),
            )],
        )?;
        Ok(())
    })?;
    Ok(commit.is_some())
}

#[cfg(test)]
mod tests {
    use blocksuite_playground_doc::{
        read::{BlockContent, DatabaseData},
        schema::{BlockSpec, DatabaseColumnSpec, DatabaseSpec, DatabaseViewSpec},
    };
    use serde_json::Value as JsonValue;

    use super::*;

    /// A Kanban database grouped by a select column with options `a`, `b`, and `c`.
    fn kanban_page(client: u64) -> PageDocSession {
        let options = json!({ "options": [
            { "id": "a", "value": "A", "color": "var(--affine-tag-blue)" },
            { "id": "b", "value": "B", "color": "var(--affine-tag-green)" },
            { "id": "c", "value": "C", "color": "var(--affine-tag-red)" }
        ] });
        let db = DatabaseSpec {
            title: "Lanes".into(),
            columns: vec![
                DatabaseColumnSpec {
                    id: "title".into(),
                    column_type: "title".into(),
                    name: "Title".into(),
                    data: json!({}),
                },
                DatabaseColumnSpec {
                    id: "s".into(),
                    column_type: "select".into(),
                    name: "Status".into(),
                    data: options,
                },
            ],
            views: vec![DatabaseViewSpec {
                id: "k".into(),
                name: "Kanban".into(),
                mode: "kanban".into(),
                raw: json!({
                    "groupBy": { "type": "groupBy", "columnId": "s", "name": "select" },
                    "columns": [{ "id": "title", "width": 200 }, { "id": "s", "width": 140 }]
                }),
            }],
            ..Default::default()
        };
        let mut page = PageDocSession::new("lanes", client).unwrap();
        page.add_block("db", BlockSpec::Database(db), None, None, 1)
            .unwrap();
        page.stop_capturing().unwrap();
        page
    }

    fn read(page: &PageDocSession) -> DatabaseData {
        let snapshot = page.read_page_snapshot().unwrap();
        let BlockContent::Database(data) = &snapshot.block("db").unwrap().content else {
            panic!("expected a database");
        };
        data.clone()
    }

    /// Write `value` into `key` of view `k` in one step.
    fn set_view_value(page: &mut PageDocSession, key: &str, value: SessionValue) {
        let key = key.to_string();
        page.structural_edit(2, move |page| {
            let view = view_map_in_tx(page, "db", "k")?.unwrap();
            page.inner_mut().map_set(&view, key, value)?;
            Ok(())
        })
        .unwrap();
        page.stop_capturing().unwrap();
    }

    #[test]
    fn legacy_plain_columns_keep_widths_when_setting_statistics() {
        let mut page = kanban_page(7);
        let plain = |v: JsonValue| match json_to_session_value(&v) {
            SessionValue::Array(_) => SessionValue::Any(any_from_json(&v)),
            other => other,
        };
        set_view_value(
            &mut page,
            "columns",
            plain(json!([{ "id": "title", "width": 260 }, { "id": "s", "width": 90 }])),
        );
        let view = read(&page).views[0].clone();
        assert!(set_database_view_stat_calc(&mut page, "db", &view, "s", "count-all", 6).unwrap());
        let columns = &read(&page).views[0].columns;
        let widths: Vec<_> = columns.iter().map(|c| (c.id.as_str(), c.width)).collect();
        assert_eq!(widths, [("title", Some(260.0)), ("s", Some(90.0))]);
        assert_eq!(columns[1].stat_calc_type.as_deref(), Some("count-all"));
    }

    /// The plain (`Any`) form of `value`, as an old client stores a whole array.
    fn any_from_json(value: &JsonValue) -> Any {
        match value {
            JsonValue::Null => Any::Null,
            JsonValue::Bool(b) => {
                if *b {
                    Any::True
                } else {
                    Any::False
                }
            }
            JsonValue::Number(n) => n
                .as_i64()
                .and_then(|i| i32::try_from(i).ok())
                .map_or(Any::Float64(n.as_f64().unwrap_or(0.0).into()), Any::Integer),
            JsonValue::String(s) => Any::String(s.clone()),
            JsonValue::Array(items) => Any::Array(items.iter().map(any_from_json).collect()),
            JsonValue::Object(map) => Any::Object(Box::new(
                map.iter()
                    .map(|(k, v)| (k.clone(), any_from_json(v)))
                    .collect(),
            )),
        }
    }
}
