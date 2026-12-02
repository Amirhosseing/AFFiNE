//! View configuration CRDT operations for `affine:database`:
//! column width resize, column reorder, footer statistics, filter, sort, and group-by persistence.

use serde_json::{Map as JsonMap, Value as JsonValue, json};
use y_octo::{Any, SessionReadValue, SessionValue, TypePath, TypeTarget};

use crate::{
    DocError, DocResult,
    read::{BlockContent, DatabaseGroupBy, DatabaseViewColumn},
    schema::json_to_session_value,
};

use super::{PageCommit, PageDocSession, any_to_session_value, ensure_database_block_exists};

const MIN_VIEW_COLUMN_WIDTH: f64 = 65.0;

fn find_view_target_in_tx(
    page: &mut PageDocSession,
    block_id: &str,
    view_id: &str,
) -> DocResult<Option<TypeTarget>> {
    let views_target = TypeTarget::Path(TypePath::root("blocks").key(block_id).key("prop:views"));
    let views = page.inner().read_array(&views_target)?;
    for (idx, item) in views.into_iter().enumerate() {
        match item {
            SessionReadValue::Map(map_id) => {
                let target = TypeTarget::Identity(map_id);
                if matches!(
                    page.inner().get_map_value(&target, "id")?,
                    Some(SessionReadValue::Any(Any::String(ref id))) if id == view_id
                ) {
                    return Ok(Some(target));
                }
            }
            SessionReadValue::Any(Any::Object(obj)) => {
                if matches!(obj.get("id"), Some(Any::String(id)) if id == view_id) {
                    // Upgrade legacy atomic Any::Object view to a shared Y.Map.
                    let upgraded = SessionValue::Map(
                        obj.into_iter()
                            .map(|(k, v)| (k, any_to_session_value(v)))
                            .collect(),
                    );
                    page.inner_mut()
                        .array_remove(&views_target, idx as u64, 1)?;
                    page.inner_mut()
                        .array_insert(&views_target, idx as u64, vec![upgraded])?;
                    let refreshed = page.inner().read_array(&views_target)?;
                    if let Some(SessionReadValue::Map(new_id)) = refreshed.into_iter().nth(idx) {
                        return Ok(Some(TypeTarget::Identity(new_id)));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(None)
}

fn view_column_to_session_value(col: &DatabaseViewColumn) -> SessionValue {
    let mut entries = vec![(
        "id".to_string(),
        SessionValue::Any(Any::String(col.id.clone())),
    )];
    if let Some(w) = col.width {
        entries.push((
            "width".to_string(),
            SessionValue::Any(Any::Float64(w.into())),
        ));
    }
    if let Some(hide) = col.hide {
        entries.push((
            "hide".to_string(),
            SessionValue::Any(if hide { Any::True } else { Any::False }),
        ));
    }
    if let Some(calc) = &col.stat_calc_type {
        entries.push((
            "statCalcType".to_string(),
            SessionValue::Any(Any::String(calc.clone())),
        ));
    }
    SessionValue::Map(entries)
}

fn group_by_to_json(group_by: &DatabaseGroupBy) -> JsonValue {
    let mut obj = JsonMap::new();
    obj.insert(
        "type".to_string(),
        JsonValue::String(if group_by.kind.is_empty() {
            "groupBy".to_string()
        } else {
            group_by.kind.clone()
        }),
    );
    obj.insert(
        "columnId".to_string(),
        JsonValue::String(group_by.column_id.clone()),
    );
    obj.insert("name".to_string(), JsonValue::String(group_by.name.clone()));
    if let Some(sort) = &group_by.sort {
        obj.insert("sort".to_string(), JsonValue::String(sort.clone()));
    }
    if let Some(hide_empty) = group_by.hide_empty {
        obj.insert("hideEmpty".to_string(), JsonValue::Bool(hide_empty));
    }
    JsonValue::Object(obj)
}

impl PageDocSession {
    /// Write a supported footer statistic into one view column in one undo step.
    pub fn set_database_view_column_stat(
        &mut self,
        block_id: &str,
        view_id: &str,
        column_id: &str,
        calc: &str,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        let calc = match calc {
            "avg" => "average",
            "none"
            | "count-all"
            | "count-values"
            | "count-unique-values"
            | "count-empty"
            | "count-not-empty"
            | "percent-empty"
            | "percent-not-empty"
            | "sum"
            | "average"
            | "median"
            | "min"
            | "max"
            | "range" => calc,
            _ => return Ok(None),
        };
        ensure_database_block_exists(self, block_id)?;
        let (block_id, view_id, column_id, calc) = (
            block_id.to_string(),
            view_id.to_string(),
            column_id.to_string(),
            calc.to_string(),
        );
        self.structural_edit(now_ms, move |page| {
            let Some(view) = find_view_target_in_tx(page, &block_id, &view_id)? else {
                return Ok(());
            };
            let array = match page.inner().get_map_value(&view, "columns")? {
                Some(SessionReadValue::Array(id)) => TypeTarget::Identity(id),
                current => {
                    let columns = match current {
                        Some(SessionReadValue::Any(Any::Array(values))) => {
                            values.into_iter().map(any_to_session_value).collect()
                        }
                        _ => Vec::new(),
                    };
                    page.inner_mut().map_set(
                        &view,
                        "columns".to_string(),
                        SessionValue::Array(columns),
                    )?;
                    let Some(SessionReadValue::Array(id)) =
                        page.inner().get_map_value(&view, "columns")?
                    else {
                        return Ok(());
                    };
                    TypeTarget::Identity(id)
                }
            };
            let value = Any::String(calc);
            for (index, item) in page.inner().read_array(&array)?.into_iter().enumerate() {
                match item {
                    SessionReadValue::Map(id) => {
                        let column = TypeTarget::Identity(id);
                        if matches!(
                            page.inner().get_map_value(&column, "id")?,
                            Some(SessionReadValue::Any(Any::String(ref id))) if id == &column_id
                        ) {
                            let current = page.inner().get_map_value(&column, "statCalcType")?;
                            if !matches!(current, Some(SessionReadValue::Any(curr)) if curr == value)
                            {
                                page.inner_mut().map_set(
                                    &column,
                                    "statCalcType".to_string(),
                                    SessionValue::Any(value),
                                )?;
                            }
                            return Ok(());
                        }
                    }
                    SessionReadValue::Any(Any::Object(mut column))
                        if matches!(column.get("id"), Some(Any::String(id)) if id == &column_id) =>
                    {
                        if column.get("statCalcType") != Some(&value) {
                            column.insert("statCalcType".to_string(), value);
                            page.inner_mut().array_remove(&array, index as u64, 1)?;
                            page.inner_mut().array_insert(
                                &array,
                                index as u64,
                                vec![any_to_session_value(Any::Object(column))],
                            )?;
                        }
                        return Ok(());
                    }
                    _ => {}
                }
            }
            page.inner_mut().array_push(
                &array,
                vec![SessionValue::Map(vec![
                    ("id".to_string(), SessionValue::Any(Any::String(column_id))),
                    ("statCalcType".to_string(), SessionValue::Any(value)),
                ])],
            )?;
            Ok(())
        })
    }

    /// Persist one column's width (`>= 65.0`) into `prop:views[view_id].columns` in one tracked
    /// undo step.
    pub fn set_database_view_column_width(
        &mut self,
        block_id: &str,
        view_id: &str,
        column_id: &str,
        width: f64,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        ensure_database_block_exists(self, block_id)?;
        let clamped_w = if width.is_finite() {
            width.max(MIN_VIEW_COLUMN_WIDTH).round()
        } else {
            180.0
        };
        let block_id = block_id.to_string();
        let view_id = view_id.to_string();
        let column_id = column_id.to_string();
        self.structural_edit(now_ms, move |page| {
            let Some(view_target) = find_view_target_in_tx(page, &block_id, &view_id)? else {
                return Ok(());
            };
            match page.inner().get_map_value(&view_target, "columns")? {
                Some(SessionReadValue::Array(arr_id)) => {
                    let arr_target = TypeTarget::Identity(arr_id);
                    let items = page.inner().read_array(&arr_target)?;
                    for (idx, item) in items.into_iter().enumerate() {
                        match item {
                            SessionReadValue::Map(col_map_id) => {
                                let col_target = TypeTarget::Identity(col_map_id);
                                if matches!(
                                    page.inner().get_map_value(&col_target, "id")?,
                                    Some(SessionReadValue::Any(Any::String(ref id))) if id == &column_id
                                ) {
                                    page.inner_mut().map_set(
                                        &col_target,
                                        "width".to_string(),
                                        SessionValue::Any(Any::Float64(clamped_w.into())),
                                    )?;
                                    return Ok(());
                                }
                            }
                            SessionReadValue::Any(Any::Object(mut obj)) => {
                                if matches!(obj.get("id"), Some(Any::String(id)) if id == &column_id)
                                {
                                    obj.insert("width".to_string(), Any::Float64(clamped_w.into()));
                                    let upgraded = SessionValue::Map(
                                        obj.into_iter()
                                            .map(|(k, v)| (k, any_to_session_value(v)))
                                            .collect(),
                                    );
                                    page.inner_mut()
                                        .array_remove(&arr_target, idx as u64, 1)?;
                                    page.inner_mut().array_insert(
                                        &arr_target,
                                        idx as u64,
                                        vec![upgraded],
                                    )?;
                                    return Ok(());
                                }
                            }
                            _ => {}
                        }
                    }
                    page.inner_mut().array_push(
                        &arr_target,
                        vec![SessionValue::Map(vec![
                            (
                                "id".to_string(),
                                SessionValue::Any(Any::String(column_id)),
                            ),
                            (
                                "width".to_string(),
                                SessionValue::Any(Any::Float64(clamped_w.into())),
                            ),
                        ])],
                    )?;
                }
                _ => {
                    page.inner_mut().map_set(
                        &view_target,
                        "columns".to_string(),
                        SessionValue::Array(vec![SessionValue::Map(vec![
                            (
                                "id".to_string(),
                                SessionValue::Any(Any::String(column_id)),
                            ),
                            (
                                "width".to_string(),
                                SessionValue::Any(Any::Float64(clamped_w.into())),
                            ),
                        ])]),
                    )?;
                }
            }
            Ok(())
        })
    }

    /// Set `hide: hidden` on one column inside `prop:views[view_id].columns` in one tracked undo
    /// step, appending a view column entry if not yet listed.
    pub fn set_database_view_column_hidden(
        &mut self,
        block_id: &str,
        view_id: &str,
        column_id: &str,
        hidden: bool,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        ensure_database_block_exists(self, block_id)?;
        let block_id = block_id.to_string();
        let view_id = view_id.to_string();
        let column_id = column_id.to_string();
        self.structural_edit(now_ms, move |page| {
            let Some(view_target) = find_view_target_in_tx(page, &block_id, &view_id)? else {
                return Ok(());
            };
            let hide_val = SessionValue::Any(if hidden { Any::True } else { Any::False });
            match page.inner().get_map_value(&view_target, "columns")? {
                Some(SessionReadValue::Array(arr_id)) => {
                    let arr_target = TypeTarget::Identity(arr_id);
                    let items = page.inner().read_array(&arr_target)?;
                    for (idx, item) in items.into_iter().enumerate() {
                        match item {
                            SessionReadValue::Map(col_map_id) => {
                                let col_target = TypeTarget::Identity(col_map_id);
                                if matches!(
                                    page.inner().get_map_value(&col_target, "id")?,
                                    Some(SessionReadValue::Any(Any::String(ref id))) if id == &column_id
                                ) {
                                    page.inner_mut().map_set(
                                        &col_target,
                                        "hide".to_string(),
                                        hide_val,
                                    )?;
                                    return Ok(());
                                }
                            }
                            SessionReadValue::Any(Any::Object(mut obj)) => {
                                if matches!(obj.get("id"), Some(Any::String(id)) if id == &column_id)
                                {
                                    obj.insert(
                                        "hide".to_string(),
                                        if hidden { Any::True } else { Any::False },
                                    );
                                    let upgraded = SessionValue::Map(
                                        obj.into_iter()
                                            .map(|(k, v)| (k, any_to_session_value(v)))
                                            .collect(),
                                    );
                                    page.inner_mut()
                                        .array_remove(&arr_target, idx as u64, 1)?;
                                    page.inner_mut().array_insert(
                                        &arr_target,
                                        idx as u64,
                                        vec![upgraded],
                                    )?;
                                    return Ok(());
                                }
                            }
                            _ => {}
                        }
                    }
                    page.inner_mut().array_push(
                        &arr_target,
                        vec![SessionValue::Map(vec![
                            (
                                "id".to_string(),
                                SessionValue::Any(Any::String(column_id)),
                            ),
                            ("hide".to_string(), hide_val),
                        ])],
                    )?;
                }
                _ => {
                    page.inner_mut().map_set(
                        &view_target,
                        "columns".to_string(),
                        SessionValue::Array(vec![SessionValue::Map(vec![
                            (
                                "id".to_string(),
                                SessionValue::Any(Any::String(column_id)),
                            ),
                            ("hide".to_string(), hide_val),
                        ])]),
                    )?;
                }
            }
            Ok(())
        })
    }

    /// Reorder one column inside `prop:views[view_id].columns` to `to_index` in one tracked undo
    /// step. Any schema columns not yet listed in `view.columns` are materialized in their current
    /// display order first so reordering is deterministic.
    pub fn reorder_database_view_column(
        &mut self,
        block_id: &str,
        view_id: &str,
        column_id: &str,
        to_index: usize,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        ensure_database_block_exists(self, block_id)?;
        let snap = self.read_page_snapshot()?;
        let Some(BlockContent::Database(db)) = snap.block(block_id).map(|b| &b.content) else {
            return Err(DocError::BlockNotFound(block_id.to_string()));
        };
        let Some(view) = db.views.iter().find(|v| v.id == view_id) else {
            return Ok(None);
        };

        // Materialize complete column list in current display order.
        let mut ordered: Vec<DatabaseViewColumn> = view.columns.clone();
        for schema_col in &db.columns {
            if !ordered.iter().any(|c| c.id == schema_col.id) {
                ordered.push(DatabaseViewColumn {
                    id: schema_col.id.clone(),
                    width: Some(match schema_col.column_type.as_str() {
                        "title" => 220.0,
                        "checkbox" => 100.0,
                        _ => 180.0,
                    }),
                    hide: None,
                    stat_calc_type: None,
                });
            }
        }
        let Some(from_idx) = ordered.iter().position(|c| c.id == column_id) else {
            return Ok(None);
        };
        let target_idx = to_index.min(ordered.len().saturating_sub(1));
        if from_idx == target_idx {
            return Ok(None);
        }
        let moved = ordered.remove(from_idx);
        ordered.insert(target_idx, moved);

        let serialized: Vec<SessionValue> =
            ordered.iter().map(view_column_to_session_value).collect();
        let block_id = block_id.to_string();
        let view_id = view_id.to_string();
        self.structural_edit(now_ms, move |page| {
            let Some(view_target) = find_view_target_in_tx(page, &block_id, &view_id)? else {
                return Ok(());
            };
            page.inner_mut().map_set(
                &view_target,
                "columns".to_string(),
                SessionValue::Array(serialized),
            )?;
            Ok(())
        })
    }

    /// Persist `filter` (`FilterGroup` JSON, or `None` to clear) on `prop:views[view_id]` in one
    /// tracked undo step.
    pub fn set_database_view_filter(
        &mut self,
        block_id: &str,
        view_id: &str,
        filter: Option<JsonValue>,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        ensure_database_block_exists(self, block_id)?;
        let block_id = block_id.to_string();
        let view_id = view_id.to_string();
        let wire_filter = filter.unwrap_or_else(|| {
            json!({
                "type": "group",
                "op": "and",
                "conditions": []
            })
        });
        self.structural_edit(now_ms, move |page| {
            let Some(view_target) = find_view_target_in_tx(page, &block_id, &view_id)? else {
                return Ok(());
            };
            page.inner_mut().map_set(
                &view_target,
                "filter".to_string(),
                json_to_session_value(&wire_filter),
            )?;
            Ok(())
        })
    }

    /// Persist `sort` (`{ sortBy: [...] }` JSON, or `None` to clear) on `prop:views[view_id]` in
    /// one tracked undo step.
    pub fn set_database_view_sort(
        &mut self,
        block_id: &str,
        view_id: &str,
        sort: Option<JsonValue>,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        ensure_database_block_exists(self, block_id)?;
        let block_id = block_id.to_string();
        let view_id = view_id.to_string();
        let wire_sort = sort.unwrap_or_else(|| json!({ "sortBy": [] }));
        self.structural_edit(now_ms, move |page| {
            let Some(view_target) = find_view_target_in_tx(page, &block_id, &view_id)? else {
                return Ok(());
            };
            page.inner_mut().map_set(
                &view_target,
                "sort".to_string(),
                json_to_session_value(&wire_sort),
            )?;
            Ok(())
        })
    }

    /// Persist `groupBy` (`Some(DatabaseGroupBy)` or `None` to clear) on `prop:views[view_id]` in
    /// one tracked undo step.
    pub fn set_database_view_group_by(
        &mut self,
        block_id: &str,
        view_id: &str,
        group_by: Option<DatabaseGroupBy>,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        ensure_database_block_exists(self, block_id)?;
        let block_id = block_id.to_string();
        let view_id = view_id.to_string();
        self.structural_edit(now_ms, move |page| {
            let Some(view_target) = find_view_target_in_tx(page, &block_id, &view_id)? else {
                return Ok(());
            };
            match group_by {
                Some(ref gb) => {
                    let val = json_to_session_value(&group_by_to_json(gb));
                    page.inner_mut()
                        .map_set(&view_target, "groupBy".to_string(), val)?;
                    if !matches!(
                        page.inner()
                            .get_map_value(&view_target, "groupProperties")?,
                        Some(SessionReadValue::Array(_))
                    ) {
                        page.inner_mut().map_set(
                            &view_target,
                            "groupProperties".to_string(),
                            SessionValue::Array(Vec::new()),
                        )?;
                    }
                }
                None => {
                    if page
                        .inner()
                        .get_map_value(&view_target, "groupBy")?
                        .is_some()
                    {
                        page.inner_mut().map_remove(&view_target, "groupBy")?;
                    }
                }
            }
            Ok(())
        })
    }

    /// Move or reorder `row_id` within a grouped view (`Kanban` or grouped `Table`) by updating
    /// `prop:views[view_id].groupProperties[].manuallyCardSort` (mirroring BlockSuite `0.27.5`
    /// `GroupTrait.moveCardTo` -> `changeRowSort`) and optionally updating the grouping cell in
    /// one tracked undo step, without mutating `sys:children`.
    #[allow(clippy::too_many_arguments)]
    pub fn move_database_grouped_card(
        &mut self,
        block_id: &str,
        view_id: &str,
        row_id: &str,
        ordered_group_keys: &[String],
        origin_group_key: Option<&str>,
        target_group_key: &str,
        current_target_row_ids: &[String],
        next_target_row_ids: &[String],
        group_update: super::DatabaseRowGroupUpdate,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        if !super::database_row_exists(self, block_id, row_id) {
            return Ok(None);
        }
        let has_group_update = match &group_update {
            super::DatabaseRowGroupUpdate::None => false,
            super::DatabaseRowGroupUpdate::SetCell { .. } => true,
            super::DatabaseRowGroupUpdate::MoveMultiSelect { remove, add, .. } => remove != add,
        };
        let cross_group = origin_group_key.is_some_and(|orig| orig != target_group_key);
        let order_changes = cross_group || current_target_row_ids != next_target_row_ids;
        if !order_changes && !has_group_update {
            return Ok(None);
        }

        let snap = self.read_page_snapshot()?;
        let Some(BlockContent::Database(db)) = snap.block(block_id).map(|b| &b.content) else {
            return Err(DocError::BlockNotFound(block_id.to_string()));
        };
        let Some(view) = db.views.iter().find(|v| v.id == view_id) else {
            return Ok(None);
        };

        let mut final_keys: Vec<String> = Vec::with_capacity(ordered_group_keys.len() + 2);
        for key in ordered_group_keys {
            if !final_keys.iter().any(|k| k == key) {
                final_keys.push(key.clone());
            }
        }
        for gp in &view.group_properties {
            if !final_keys.iter().any(|k| k == &gp.key) {
                final_keys.push(gp.key.clone());
            }
        }
        if !final_keys.iter().any(|k| k == target_group_key) {
            final_keys.push(target_group_key.to_string());
        }

        let props_json: Vec<JsonValue> = final_keys
            .iter()
            .map(|key| {
                let existing = view.group_properties.iter().find(|p| &p.key == key);
                let hide = existing.is_some_and(|p| p.hide);
                let sort_ids: Vec<String> = if key == target_group_key {
                    next_target_row_ids.to_vec()
                } else if cross_group && origin_group_key == Some(key.as_str()) {
                    existing
                        .map(|p| {
                            p.manually_card_sort
                                .iter()
                                .filter(|id| id.as_str() != row_id)
                                .cloned()
                                .collect()
                        })
                        .unwrap_or_default()
                } else {
                    existing
                        .map(|p| p.manually_card_sort.clone())
                        .unwrap_or_default()
                };
                json!({
                    "key": key,
                    "hide": hide,
                    "manuallyCardSort": sort_ids,
                })
            })
            .collect();

        let block_id = block_id.to_string();
        let view_id = view_id.to_string();
        let row_id = row_id.to_string();
        let orig_key_owned = origin_group_key.map(str::to_string);
        let target_key_owned = target_group_key.to_string();
        let next_target_owned = next_target_row_ids.to_vec();
        self.structural_edit(now_ms, move |page| {
            let Some(view_target) = find_view_target_in_tx(page, &block_id, &view_id)? else {
                return Ok(());
            };
            match page
                .inner()
                .get_map_value(&view_target, "groupProperties")?
            {
                Some(SessionReadValue::Array(arr_id)) => {
                    let arr_target = TypeTarget::Identity(arr_id);
                    if cross_group
                        && let Some(ref orig_key) = orig_key_owned
                        && let Some(orig_sort) =
                            super::group_props::read_group_card_sort_in_array_tx(
                                page,
                                &arr_target,
                                orig_key,
                            )?
                        && orig_sort.iter().any(|id| id == &row_id)
                    {
                        let cleaned: Vec<String> =
                            orig_sort.into_iter().filter(|id| id != &row_id).collect();
                        super::group_props::upsert_group_card_sort_in_array_tx(
                            page,
                            &arr_target,
                            &final_keys,
                            orig_key,
                            &cleaned,
                            false,
                        )?;
                    }
                    super::group_props::upsert_group_card_sort_in_array_tx(
                        page,
                        &arr_target,
                        &final_keys,
                        &target_key_owned,
                        &next_target_owned,
                        true,
                    )?;
                }
                _ => {
                    page.inner_mut().map_set(
                        &view_target,
                        "groupProperties".to_string(),
                        json_to_session_value(&JsonValue::Array(props_json)),
                    )?;
                }
            }
            match group_update {
                super::DatabaseRowGroupUpdate::None => {}
                super::DatabaseRowGroupUpdate::SetCell { column_id, value } => {
                    super::write_cell_in_tx(
                        page,
                        &block_id,
                        &row_id,
                        &column_id,
                        value.into_session_value(),
                    )?;
                }
                super::DatabaseRowGroupUpdate::MoveMultiSelect {
                    column_id,
                    remove,
                    add,
                } => {
                    super::select_options::move_multi_select_group_in_tx(
                        page,
                        &block_id,
                        &row_id,
                        &column_id,
                        remove.as_deref(),
                        add.as_deref(),
                    )?;
                }
            }
            Ok(())
        })
    }

    /// Append a new view to an `affine:database` block's `prop:views` array in one tracked undo
    /// step.
    pub fn add_database_view(
        &mut self,
        block_id: &str,
        view_json: JsonValue,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        ensure_database_block_exists(self, block_id)?;
        let block_id = block_id.to_string();
        self.structural_edit(now_ms, move |page| {
            let views_target =
                TypeTarget::Path(TypePath::root("blocks").key(&block_id).key("prop:views"));
            let len = page.inner().read_array(&views_target)?.len() as u64;
            page.inner_mut().array_insert(
                &views_target,
                len,
                vec![json_to_session_value(&view_json)],
            )?;
            Ok(())
        })
    }
}
