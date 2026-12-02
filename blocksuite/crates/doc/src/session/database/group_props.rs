//! Per-group `Y.Map` read/upsert helpers for `prop:views[view_id].groupProperties` (`Y.Array`),
//! preserving lane display order on initial drags (`0.27.5` `kanban-view-manager.ts:184-210`,
//! `table-view-manager.ts:185`) while keeping subsequent reorders scoped to a single group's
//! `Y.Map` so concurrent moves in different lanes merge cleanly.

use y_octo::{Any, SessionReadValue, SessionValue, TypePath, TypeTarget};

use crate::{DocError, DocResult, session::PageDocSession};

use super::any_to_session_value;

pub(super) fn read_group_card_sort_in_array_tx(
    page: &PageDocSession,
    arr_target: &TypeTarget,
    group_key: &str,
) -> DocResult<Option<Vec<String>>> {
    let mut found: Option<Vec<String>> = None;
    for item in page.inner().read_array(arr_target)? {
        match item {
            SessionReadValue::Map(gp_map_id) => {
                let gp_target = TypeTarget::Identity(gp_map_id);
                if matches!(
                    page.inner().get_map_value(&gp_target, "key")?,
                    Some(SessionReadValue::Any(Any::String(ref k))) if k == group_key
                ) {
                    let sort: Vec<String> =
                        match page.inner().get_map_value(&gp_target, "manuallyCardSort")? {
                            Some(SessionReadValue::Array(s_id)) => page
                                .inner()
                                .read_array(&TypeTarget::Identity(s_id))?
                                .into_iter()
                                .filter_map(|v| match v {
                                    SessionReadValue::Any(Any::String(s)) => Some(s),
                                    _ => None,
                                })
                                .collect(),
                            Some(SessionReadValue::Any(Any::Array(arr))) => arr
                                .into_iter()
                                .filter_map(|v| match v {
                                    Any::String(s) => Some(s),
                                    _ => None,
                                })
                                .collect(),
                            _ => Vec::new(),
                        };
                    if !sort.is_empty() {
                        return Ok(Some(sort));
                    }
                    if found.is_none() {
                        found = Some(sort);
                    }
                }
            }
            SessionReadValue::Any(Any::Object(obj)) => {
                if matches!(obj.get("key"), Some(Any::String(k)) if k == group_key) {
                    let sort: Vec<String> = match obj.get("manuallyCardSort") {
                        Some(Any::Array(arr)) => arr
                            .iter()
                            .filter_map(|v| match v {
                                Any::String(s) => Some(s.clone()),
                                _ => None,
                            })
                            .collect(),
                        _ => Vec::new(),
                    };
                    if !sort.is_empty() {
                        return Ok(Some(sort));
                    }
                    if found.is_none() {
                        found = Some(sort);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(found)
}

pub(super) fn upsert_group_card_sort_in_array_tx(
    page: &mut PageDocSession,
    arr_target: &TypeTarget,
    ordered_group_keys: &[String],
    group_key: &str,
    sort_ids: &[String],
    create_if_missing: bool,
) -> DocResult<()> {
    let make_sort_array = |ids: &[String]| -> SessionValue {
        SessionValue::Array(
            ids.iter()
                .map(|id| SessionValue::Any(Any::String(id.clone())))
                .collect(),
        )
    };
    let items = page.inner().read_array(arr_target)?;
    let mut key_counts: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    let mut key_hide_or: std::collections::BTreeMap<String, bool> =
        std::collections::BTreeMap::new();
    for item in &items {
        let (maybe_key, maybe_hide) = match item {
            SessionReadValue::Map(gp_map_id) => {
                let tgt = TypeTarget::Identity(gp_map_id.clone());
                let k = match page.inner().get_map_value(&tgt, "key")? {
                    Some(SessionReadValue::Any(Any::String(k))) => Some(k),
                    _ => None,
                };
                let h = matches!(
                    page.inner().get_map_value(&tgt, "hide")?,
                    Some(SessionReadValue::Any(Any::True))
                );
                (k, h)
            }
            SessionReadValue::Any(Any::Object(obj)) => {
                let k = match obj.get("key") {
                    Some(Any::String(k)) => Some(k.clone()),
                    _ => None,
                };
                let h = matches!(obj.get("hide"), Some(Any::True));
                (k, h)
            }
            _ => (None, false),
        };
        if let Some(k) = maybe_key {
            *key_counts.entry(k.clone()).or_insert(0) += 1;
            if maybe_hide {
                key_hide_or.insert(k, true);
            }
        }
    }
    let mut existing_keys: Vec<Option<String>> = Vec::with_capacity(items.len());
    let mut seen_keys = std::collections::BTreeSet::new();
    let mut updated_target = false;
    let mut duplicate_indices: Vec<usize> = Vec::new();
    for (idx, item) in items.into_iter().enumerate() {
        match item {
            SessionReadValue::Map(gp_map_id) => {
                let gp_target = TypeTarget::Identity(gp_map_id);
                let item_key = match page.inner().get_map_value(&gp_target, "key")? {
                    Some(SessionReadValue::Any(Any::String(k))) => Some(k),
                    _ => None,
                };
                if let Some(ref key_str) = item_key {
                    let has_dups = key_counts.get(key_str).copied().unwrap_or(0) > 1;
                    if !seen_keys.insert(key_str.clone()) {
                        duplicate_indices.push(idx);
                    } else if key_str == group_key {
                        page.inner_mut().map_set(
                            &gp_target,
                            "manuallyCardSort".to_string(),
                            make_sort_array(sort_ids),
                        )?;
                        if has_dups && key_hide_or.get(key_str).copied().unwrap_or(false) {
                            page.inner_mut().map_set(
                                &gp_target,
                                "hide".to_string(),
                                SessionValue::Any(Any::True),
                            )?;
                        }
                        updated_target = true;
                    } else if has_dups {
                        if let Some(merged) =
                            read_group_card_sort_in_array_tx(page, arr_target, key_str)?
                            && !merged.is_empty()
                        {
                            page.inner_mut().map_set(
                                &gp_target,
                                "manuallyCardSort".to_string(),
                                make_sort_array(&merged),
                            )?;
                        }
                        if key_hide_or.get(key_str).copied().unwrap_or(false) {
                            page.inner_mut().map_set(
                                &gp_target,
                                "hide".to_string(),
                                SessionValue::Any(Any::True),
                            )?;
                        }
                    }
                }
                existing_keys.push(item_key);
            }
            SessionReadValue::Any(Any::Object(mut obj)) => {
                let item_key = match obj.get("key") {
                    Some(Any::String(k)) => Some(k.clone()),
                    _ => None,
                };
                if let Some(ref key_str) = item_key {
                    let has_dups = key_counts.get(key_str).copied().unwrap_or(0) > 1;
                    if !seen_keys.insert(key_str.clone()) {
                        duplicate_indices.push(idx);
                    } else if key_str == group_key {
                        obj.remove("manuallyCardSort");
                        if has_dups && key_hide_or.get(key_str).copied().unwrap_or(false) {
                            obj.insert("hide".to_string(), Any::True);
                        }
                        let mut entries: Vec<(String, SessionValue)> = obj
                            .into_iter()
                            .map(|(k, v)| (k, any_to_session_value(v)))
                            .collect();
                        entries.push(("manuallyCardSort".to_string(), make_sort_array(sort_ids)));
                        page.inner_mut().array_remove(arr_target, idx as u64, 1)?;
                        page.inner_mut().array_insert(
                            arr_target,
                            idx as u64,
                            vec![SessionValue::Map(entries)],
                        )?;
                        updated_target = true;
                    } else if has_dups {
                        let merged = read_group_card_sort_in_array_tx(page, arr_target, key_str)?
                            .unwrap_or_default();
                        let force_hide = key_hide_or.get(key_str).copied().unwrap_or(false);
                        if !merged.is_empty() || force_hide {
                            if !merged.is_empty() {
                                obj.remove("manuallyCardSort");
                            }
                            if force_hide {
                                obj.insert("hide".to_string(), Any::True);
                            }
                            let mut entries: Vec<(String, SessionValue)> = obj
                                .into_iter()
                                .map(|(k, v)| (k, any_to_session_value(v)))
                                .collect();
                            if !merged.is_empty() {
                                entries.push((
                                    "manuallyCardSort".to_string(),
                                    make_sort_array(&merged),
                                ));
                            }
                            page.inner_mut().array_remove(arr_target, idx as u64, 1)?;
                            page.inner_mut().array_insert(
                                arr_target,
                                idx as u64,
                                vec![SessionValue::Map(entries)],
                            )?;
                        }
                    }
                }
                existing_keys.push(item_key);
            }
            _ => existing_keys.push(None),
        }
    }
    for dup_idx in duplicate_indices.into_iter().rev() {
        page.inner_mut()
            .array_remove(arr_target, dup_idx as u64, 1)?;
        existing_keys.remove(dup_idx);
    }
    if !create_if_missing {
        return Ok(());
    }

    // Materialize any missing group keys in `ordered_group_keys` display order so the moved group
    // never jumps ahead of earlier groups that had no stored `groupProperties` entry yet.
    for (order_idx, key) in ordered_group_keys.iter().enumerate() {
        if existing_keys
            .iter()
            .any(|ek| ek.as_deref() == Some(key.as_str()))
        {
            continue;
        }
        let insert_pos = ordered_group_keys[..order_idx]
            .iter()
            .rev()
            .find_map(|prev_key| {
                existing_keys
                    .iter()
                    .rposition(|ek| ek.as_deref() == Some(prev_key.as_str()))
                    .map(|pos| pos + 1)
            })
            .unwrap_or(0);
        let initial_sort = if !updated_target && key == group_key {
            updated_target = true;
            make_sort_array(sort_ids)
        } else {
            SessionValue::Array(Vec::new())
        };
        page.inner_mut().array_insert(
            arr_target,
            insert_pos as u64,
            vec![SessionValue::Map(vec![
                (
                    "key".to_string(),
                    SessionValue::Any(Any::String(key.clone())),
                ),
                ("hide".to_string(), SessionValue::Any(Any::False)),
                ("manuallyCardSort".to_string(), initial_sort),
            ])],
        )?;
        existing_keys.insert(insert_pos, Some(key.clone()));
    }

    if !updated_target {
        page.inner_mut().array_insert(
            arr_target,
            existing_keys.len() as u64,
            vec![SessionValue::Map(vec![
                (
                    "key".to_string(),
                    SessionValue::Any(Any::String(group_key.to_string())),
                ),
                ("hide".to_string(), SessionValue::Any(Any::False)),
                ("manuallyCardSort".to_string(), make_sort_array(sort_ids)),
            ])],
        )?;
    }
    Ok(())
}

fn group_property_copy(page: &PageDocSession, value: SessionReadValue) -> DocResult<SessionValue> {
    match value {
        SessionReadValue::Any(any) => Ok(any_to_session_value(any)),
        SessionReadValue::Map(id) => page
            .inner()
            .read_map(&TypeTarget::Identity(id))?
            .into_iter()
            .map(|(key, value)| Ok((key, group_property_copy(page, value)?)))
            .collect::<DocResult<_>>()
            .map(SessionValue::Map),
        SessionReadValue::Array(id) => page
            .inner()
            .read_array(&TypeTarget::Identity(id))?
            .into_iter()
            .map(|value| group_property_copy(page, value))
            .collect::<DocResult<_>>()
            .map(SessionValue::Array),
        SessionReadValue::Text(id) => Ok(SessionValue::Text(
            page.inner().read_text_delta(&TypeTarget::Identity(id))?,
        )),
        _ => Err(DocError::InvalidState(
            "Unsupported value in Kanban lane properties".into(),
        )),
    }
}

fn default_group_property(key: &str) -> SessionValue {
    SessionValue::Map(vec![
        ("key".into(), SessionValue::Any(Any::String(key.into()))),
        ("hide".into(), SessionValue::Any(Any::False)),
        ("manuallyCardSort".into(), SessionValue::Array(Vec::new())),
    ])
}

fn group_property_key(page: &PageDocSession, item: &SessionReadValue) -> DocResult<Option<String>> {
    Ok(match item {
        SessionReadValue::Map(id) => match page
            .inner()
            .get_map_value(&TypeTarget::Identity(id.clone()), "key")?
        {
            Some(SessionReadValue::Any(Any::String(key))) => Some(key),
            _ => None,
        },
        SessionReadValue::Any(Any::Object(fields)) => match fields.get("key") {
            Some(Any::String(key)) => Some(key.clone()),
            _ => None,
        },
        _ => None,
    })
}

/// Move the `source` lane entry next to `target` inside the shared `groupProperties` array.
/// This removes and inserts only the moved entry, so concurrent edits to the other lane maps
/// (card order, visibility) merge. Lanes without an entry get one first, in display order.
fn move_group_property_in_array(
    page: &mut PageDocSession,
    arr: &TypeTarget,
    ordered_keys: &[String],
    source: &str,
    (target, after): (&str, bool),
) -> DocResult<()> {
    let mut stored = Vec::new();
    for item in page.inner().read_array(arr)? {
        stored.push(group_property_key(page, &item)?);
    }
    let position = |stored: &[Option<String>], key: &str| {
        stored.iter().position(|k| k.as_deref() == Some(key))
    };
    for (order_idx, key) in ordered_keys.iter().enumerate() {
        if position(&stored, key).is_some() {
            continue;
        }
        let at = ordered_keys[..order_idx]
            .iter()
            .rev()
            .find_map(|prev| position(&stored, prev).map(|pos| pos + 1))
            .unwrap_or(0);
        page.inner_mut()
            .array_insert(arr, at as u64, vec![default_group_property(key)])?;
        stored.insert(at, Some(key.clone()));
    }
    let (Some(from), Some(over)) = (position(&stored, source), position(&stored, target)) else {
        return Ok(());
    };
    let to = over - usize::from(over > from) + usize::from(after);
    if to == from {
        return Ok(());
    }
    let Some(item) = page.inner().read_array_at(arr, from as u64)? else {
        return Ok(());
    };
    let moved = group_property_copy(page, item)?;
    page.inner_mut().array_remove(arr, from as u64, 1)?;
    page.inner_mut().array_insert(arr, to as u64, vec![moved])?;
    Ok(())
}

fn reorder_group_properties(
    page: &PageDocSession,
    current: Option<SessionReadValue>,
    keys: &[&str],
) -> DocResult<SessionValue> {
    let items = match current {
        Some(SessionReadValue::Array(id)) => page.inner().read_array(&TypeTarget::Identity(id))?,
        Some(SessionReadValue::Any(Any::Array(items))) => {
            items.into_iter().map(SessionReadValue::Any).collect()
        }
        _ => Vec::new(),
    };
    let mut original = Vec::with_capacity(items.len());
    let mut by_key = std::collections::BTreeMap::new();
    for item in items {
        let value = group_property_copy(page, item)?;
        let key = match &value {
            SessionValue::Map(fields) => fields.iter().find_map(|(field, value)| match value {
                SessionValue::Any(Any::String(key)) if field == "key" => Some(key),
                _ => None,
            }),
            _ => None,
        };
        if let Some(key) = key.filter(|key| keys.contains(&key.as_str())) {
            by_key.insert(key.clone(), value);
            original.push(None);
        } else {
            original.push(Some(value));
        }
    }
    let mut ordered = keys.iter().map(|key| {
        by_key
            .remove(*key)
            .unwrap_or_else(|| default_group_property(key))
    });
    // Keep entries outside the current lanes.
    let mut props: Vec<_> = original
        .into_iter()
        .filter_map(|entry| entry.or_else(|| ordered.next()))
        .collect();
    props.extend(ordered);
    Ok(SessionValue::Array(props))
}

impl PageDocSession {
    /// Move one Kanban lane in the view's manual order. The caller supplies current lane keys
    /// so that lanes without stored properties get the same defaults as the web view.
    /// The target tuple contains the lane key and whether to insert after it.
    pub fn move_database_kanban_lane(
        &mut self,
        block_id: &str,
        view_id: &str,
        ordered_keys: &[String],
        source: &str,
        (target, after): (&str, bool),
        now_ms: u64,
    ) -> DocResult<super::PageCommit> {
        if source == target || source == "Ungroups" || target == "Ungroups" {
            return Ok(None);
        }
        let mut keys: Vec<_> = ordered_keys.iter().map(String::as_str).collect();
        let Some(from) = keys.iter().position(|key| *key == source) else {
            return Ok(None);
        };
        keys.remove(from);
        let Some(over) = keys.iter().position(|key| *key == target) else {
            return Ok(None);
        };
        let to = over + usize::from(after);
        if from == to {
            return Ok(None);
        }
        keys.insert(to, source);

        self.structural_edit(now_ms, move |page| {
            let views = TypeTarget::Path(TypePath::root("blocks").key(block_id).key("prop:views"));
            for (index, value) in page.inner().read_array(&views)?.into_iter().enumerate() {
                match value {
                    SessionReadValue::Map(id) => {
                        let map = TypeTarget::Identity(id);
                        if !matches!(
                            page.inner().get_map_value(&map, "id")?,
                            Some(SessionReadValue::Any(Any::String(id))) if id == view_id
                        ) || !matches!(
                            page.inner().get_map_value(&map, "mode")?,
                            Some(SessionReadValue::Any(Any::String(mode))) if mode == "kanban"
                        ) {
                            continue;
                        }
                        match page.inner().get_map_value(&map, "groupProperties")? {
                            Some(SessionReadValue::Array(id)) => move_group_property_in_array(
                                page,
                                &TypeTarget::Identity(id),
                                ordered_keys,
                                source,
                                (target, after),
                            )?,
                            current => {
                                let reordered = reorder_group_properties(page, current, &keys)?;
                                page.inner_mut().map_set(
                                    &map,
                                    "groupProperties".into(),
                                    reordered,
                                )?;
                            }
                        }
                    }
                    SessionReadValue::Any(Any::Object(mut fields))
                        if matches!(fields.get("id"), Some(Any::String(id)) if id == view_id)
                            && matches!(fields.get("mode"), Some(Any::String(mode)) if mode == "kanban") =>
                    {
                        let current = fields.remove("groupProperties").map(SessionReadValue::Any);
                        let reordered = reorder_group_properties(page, current, &keys)?;
                        let mut fields: Vec<_> = fields.into_iter()
                            .map(|(key, value)| (key, any_to_session_value(value))).collect();
                        fields.push(("groupProperties".into(), reordered));
                        page.inner_mut().array_remove(&views, index as u64, 1)?;
                        page.inner_mut().array_insert(
                            &views, index as u64, vec![SessionValue::Map(fields)],
                        )?;
                    }
                    _ => continue,
                }
                break;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use y_octo::{Any, SessionReadValue, SessionValue, TypePath, TypeTarget};

    use crate::{
        read::{BlockContent, DatabaseGroupProperty},
        schema::{BlockSpec, DatabaseColumnSpec, DatabaseSpec, DatabaseViewSpec},
        session::PageDocSession,
    };

    fn seed_board(client_id: u64) -> PageDocSession {
        let mut page = PageDocSession::new("page-lanes", client_id).unwrap();
        page.add_block(
            "p1",
            BlockSpec::Page {
                title: "Lanes".into(),
            },
            None,
            None,
            1,
        )
        .unwrap();
        page.add_block("n1", BlockSpec::Note { xywh: None }, Some("p1"), None, 2)
            .unwrap();
        let lane = |key: &str, sort: &[&str]| json!({ "key": key, "hide": false, "manuallyCardSort": sort });
        page.add_block(
            "db",
            BlockSpec::Database(DatabaseSpec {
                title: "Board".into(),
                columns: vec![DatabaseColumnSpec {
                    id: "c-status".into(),
                    column_type: "select".into(),
                    name: "Status".into(),
                    data: json!({ "options": [] }),
                }],
                views: vec![DatabaseViewSpec {
                    id: "v-kanban".into(),
                    name: "Board".into(),
                    mode: "kanban".into(),
                    raw: json!({
                        "groupBy": { "type": "groupBy", "columnId": "c-status", "name": "select" },
                        "groupProperties": [
                            lane("todo", &["r1", "r2"]),
                            lane("doing", &["r5"]),
                            lane("done", &["r3", "r4"]),
                        ],
                    }),
                }],
                cells: Default::default(),
            }),
            Some("n1"),
            None,
            3,
        )
        .unwrap();
        page.stop_capturing().unwrap();
        page
    }

    fn lanes(page: &PageDocSession) -> Vec<DatabaseGroupProperty> {
        let snapshot = page.read_page_snapshot().unwrap();
        let BlockContent::Database(data) = &snapshot.block("db").unwrap().content else {
            panic!("expected a database");
        };
        data.views[0].group_properties.clone()
    }

    /// Set `manuallyCardSort` and `hide` on the stored map of `key`, as a peer does.
    fn edit_lane(page: &mut PageDocSession, key: &str, sort: &[&str], now_ms: u64) {
        page.structural_edit(now_ms, |page| {
            let views = TypeTarget::Path(TypePath::root("blocks").key("db").key("prop:views"));
            let Some(SessionReadValue::Map(view)) = page.inner().read_array_at(&views, 0)? else {
                panic!("expected a view map");
            };
            let Some(SessionReadValue::Array(arr)) = page
                .inner()
                .get_map_value(&TypeTarget::Identity(view), "groupProperties")?
            else {
                panic!("expected a lane array");
            };
            for item in page.inner().read_array(&TypeTarget::Identity(arr))? {
                let SessionReadValue::Map(id) = item else {
                    continue;
                };
                let lane = TypeTarget::Identity(id);
                if matches!(
                    page.inner().get_map_value(&lane, "key")?,
                    Some(SessionReadValue::Any(Any::String(ref k))) if k == key
                ) {
                    let sort = sort
                        .iter()
                        .map(|id| SessionValue::Any(Any::String((*id).into())))
                        .collect();
                    page.inner_mut().map_set(
                        &lane,
                        "manuallyCardSort".into(),
                        SessionValue::Array(sort),
                    )?;
                    page.inner_mut()
                        .map_set(&lane, "hide".into(), SessionValue::Any(Any::True))?;
                }
            }
            Ok(())
        })
        .unwrap()
        .unwrap();
    }

    #[test]
    fn kanban_lane_move_merges_with_concurrent_edits_of_unmoved_lanes() {
        let ordered = ["todo", "doing", "done"].map(String::from);
        let lane = |key: &str, hide: bool, sort: &[&str]| DatabaseGroupProperty {
            key: key.into(),
            hide,
            manually_card_sort: sort.iter().map(|s| s.to_string()).collect(),
        };
        let expected = vec![
            lane("doing", false, &["r5"]),
            lane("todo", true, &["r2", "r1"]),
            lane("done", true, &["r4", "r3"]),
        ];
        // (client of the replica that moves the lane, client of the replica that edits lanes)
        for (mover_id, editor_id) in [(10, 20), (20, 10)] {
            let mut mover = seed_board(mover_id);
            let mut editor = PageDocSession::new("page-lanes", editor_id).unwrap();
            editor
                .apply_remote_update_v1(&mover.encode_update_v1().unwrap())
                .unwrap();
            let mover_sv = mover.encode_state_vector_v1().unwrap();
            let editor_sv = editor.encode_state_vector_v1().unwrap();

            mover
                .move_database_kanban_lane("db", "v-kanban", &ordered, "doing", ("todo", false), 10)
                .unwrap()
                .unwrap();
            edit_lane(&mut editor, "todo", &["r2", "r1"], 11);
            edit_lane(&mut editor, "done", &["r4", "r3"], 12);

            let to_editor = mover.encode_diff_v1(&editor_sv).unwrap();
            let to_mover = editor.encode_diff_v1(&mover_sv).unwrap();
            mover.apply_remote_update_v1(&to_mover).unwrap();
            editor.apply_remote_update_v1(&to_editor).unwrap();

            assert_eq!(
                lanes(&mover),
                expected,
                "mover {mover_id}, editor {editor_id}"
            );
            assert_eq!(
                lanes(&editor),
                expected,
                "mover {mover_id}, editor {editor_id}"
            );
        }
    }
}
