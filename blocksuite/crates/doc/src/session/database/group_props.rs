//! Per-group `Y.Map` read/upsert helpers for `prop:views[view_id].groupProperties` (`Y.Array`),
//! preserving lane display order on initial drags (`0.27.5` `kanban-view-manager.ts:184-210`,
//! `table-view-manager.ts:185`) while keeping subsequent reorders scoped to a single group's
//! `Y.Map` so concurrent moves in different lanes merge cleanly.

use y_octo::{Any, SessionReadValue, SessionValue, TypeTarget};

use crate::{DocResult, session::PageDocSession};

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
