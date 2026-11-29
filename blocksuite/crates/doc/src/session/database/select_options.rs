//! Select / multi-select option CRUD operations for `affine:database` columns.

use serde_json::{Value as JsonValue, json};
use y_octo::{Any, SessionReadValue, SessionValue, TypeTarget};

use crate::{
    DocError, DocResult,
    read::{BlockContent, DatabaseCellValue},
    schema::{DatabaseCellSpec, json_to_session_value},
};

use super::{
    PageCommit, PageDocSession, columns::ensure_column_map_target_in_tx, database_row_exists,
    ensure_cell_map_target_in_tx, ensure_database_block_exists, write_cell_in_tx,
};

#[derive(Clone, Copy)]
enum MultiSelectOp<'a> {
    Toggle(&'a str),
    AddIfAbsent(&'a str),
    RemoveIfPresent(&'a str),
}

#[derive(Clone)]
enum SelectOptionCellUpdate {
    Set(String, DatabaseCellSpec),
    AddMulti(String, String),
}

fn mutate_multi_select_cell_in_tx(
    page: &mut PageDocSession,
    block_id: &str,
    row_id: &str,
    column_id: &str,
    op: MultiSelectOp<'_>,
) -> DocResult<()> {
    let cell_target = ensure_cell_map_target_in_tx(page, block_id, row_id, column_id)?;
    if let Some(SessionReadValue::Array(arr_id)) =
        page.inner().get_map_value(&cell_target, "value")?
    {
        let arr_target = TypeTarget::Identity(arr_id);
        let items = page.inner().read_array(&arr_target)?;
        let matches_idx: Vec<u64> = items
            .iter()
            .enumerate()
            .filter_map(|(idx, v)| match (v, &op) {
                (
                    SessionReadValue::Any(Any::String(s)),
                    MultiSelectOp::Toggle(id)
                    | MultiSelectOp::AddIfAbsent(id)
                    | MultiSelectOp::RemoveIfPresent(id),
                ) if s == id => Some(idx as u64),
                _ => None,
            })
            .collect();
        match op {
            MultiSelectOp::Toggle(id) => {
                if matches_idx.is_empty() {
                    page.inner_mut().array_push(
                        &arr_target,
                        vec![SessionValue::Any(Any::String(id.to_string()))],
                    )?;
                } else {
                    for &idx in matches_idx.iter().rev() {
                        page.inner_mut().array_remove(&arr_target, idx, 1)?;
                    }
                }
            }
            MultiSelectOp::AddIfAbsent(id) => {
                if matches_idx.is_empty() {
                    page.inner_mut().array_push(
                        &arr_target,
                        vec![SessionValue::Any(Any::String(id.to_string()))],
                    )?;
                }
            }
            MultiSelectOp::RemoveIfPresent(_) => {
                for &idx in matches_idx.iter().rev() {
                    page.inner_mut().array_remove(&arr_target, idx, 1)?;
                }
            }
        }
        return Ok(());
    }

    match op {
        MultiSelectOp::Toggle(id) | MultiSelectOp::AddIfAbsent(id) => {
            page.inner_mut().map_set(
                &cell_target,
                "value".to_string(),
                SessionValue::Array(vec![SessionValue::Any(Any::String(id.to_string()))]),
            )?;
        }
        MultiSelectOp::RemoveIfPresent(_) => {}
    }
    Ok(())
}

impl PageDocSession {
    /// Toggle a single `option_id` inside a `multi-select` cell's live `Y.Array` in place, so
    /// concurrent tag edits across collaborators merge losslessly without clobbering sibling tags.
    pub fn toggle_database_multi_select_option(
        &mut self,
        block_id: &str,
        row_id: &str,
        column_id: &str,
        option_id: &str,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        ensure_database_block_exists(self, block_id)?;
        if !database_row_exists(self, block_id, row_id) {
            return Ok(None);
        }
        let block_id = block_id.to_string();
        let row_id = row_id.to_string();
        let column_id = column_id.to_string();
        let option_id = option_id.to_string();
        self.structural_edit(now_ms, move |page| {
            mutate_multi_select_cell_in_tx(
                page,
                &block_id,
                &row_id,
                &column_id,
                MultiSelectOp::Toggle(&option_id),
            )
        })
    }

    /// Create or update (rename / recolor) a select/multi-select option in `column.data.options`
    /// in one tracked undo step.
    pub fn upsert_database_select_option(
        &mut self,
        block_id: &str,
        column_id: &str,
        option_id: &str,
        value: &str,
        color: &str,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        self.upsert_database_select_option_inner(
            block_id, column_id, option_id, value, color, None, now_ms,
        )
    }

    /// Create or update a select/multi-select option and assign `cell_spec` on `row_id` in a
    /// single tracked `structural_edit` undo step.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_database_select_option_and_set_cell(
        &mut self,
        block_id: &str,
        column_id: &str,
        option_id: &str,
        value: &str,
        color: &str,
        row_id: &str,
        cell_spec: DatabaseCellSpec,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        self.upsert_database_select_option_inner(
            block_id,
            column_id,
            option_id,
            value,
            color,
            Some(SelectOptionCellUpdate::Set(row_id.to_string(), cell_spec)),
            now_ms,
        )
    }

    /// Create or update a `multi-select` option and append `option_id` in place to `row_id`'s
    /// live `Y.Array` cell in one tracked `structural_edit` undo step.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_database_select_option_and_add_multi(
        &mut self,
        block_id: &str,
        column_id: &str,
        option_id: &str,
        value: &str,
        color: &str,
        row_id: &str,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        self.upsert_database_select_option_inner(
            block_id,
            column_id,
            option_id,
            value,
            color,
            Some(SelectOptionCellUpdate::AddMulti(
                row_id.to_string(),
                option_id.to_string(),
            )),
            now_ms,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn upsert_database_select_option_inner(
        &mut self,
        block_id: &str,
        column_id: &str,
        option_id: &str,
        value: &str,
        color: &str,
        cell_update: Option<SelectOptionCellUpdate>,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        ensure_database_block_exists(self, block_id)?;
        let snap = self.read_page_snapshot()?;
        let Some(BlockContent::Database(db)) = snap.block(block_id).map(|b| &b.content) else {
            return Err(DocError::BlockNotFound(block_id.to_string()));
        };
        let Some(col) = db.columns.iter().find(|c| c.id == column_id) else {
            return Ok(None);
        };
        let mut data_obj = col.data.as_object().cloned().unwrap_or_default();
        let mut options = data_obj
            .get("options")
            .and_then(JsonValue::as_array)
            .cloned()
            .unwrap_or_default();
        let entry = json!({
            "id": option_id,
            "value": value,
            "color": color,
        });
        if let Some(slot) = options
            .iter_mut()
            .find(|o| o.get("id").and_then(JsonValue::as_str) == Some(option_id))
        {
            *slot = entry;
        } else {
            options.push(entry);
        }
        data_obj.insert("options".to_string(), JsonValue::Array(options));
        let next_data = JsonValue::Object(data_obj);

        let block_id = block_id.to_string();
        let column_id = column_id.to_string();
        self.structural_edit(now_ms, move |page| {
            let Some(target) = ensure_column_map_target_in_tx(page, &block_id, &column_id)? else {
                return Ok(());
            };
            page.inner_mut().map_set(
                &target,
                "data".to_string(),
                json_to_session_value(&next_data),
            )?;
            match cell_update {
                Some(SelectOptionCellUpdate::Set(row_id, spec)) => {
                    write_cell_in_tx(
                        page,
                        &block_id,
                        &row_id,
                        &column_id,
                        spec.into_session_value(),
                    )?;
                }
                Some(SelectOptionCellUpdate::AddMulti(row_id, opt_id)) => {
                    mutate_multi_select_cell_in_tx(
                        page,
                        &block_id,
                        &row_id,
                        &column_id,
                        MultiSelectOp::AddIfAbsent(&opt_id),
                    )?;
                }
                None => {}
            }
            Ok(())
        })
    }

    /// Delete an option from a `select` / `multi-select` column and strip references to it from
    /// all rows in one tracked undo step.
    pub fn delete_database_select_option(
        &mut self,
        block_id: &str,
        column_id: &str,
        option_id: &str,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        ensure_database_block_exists(self, block_id)?;
        let snap = self.read_page_snapshot()?;
        let Some(BlockContent::Database(db)) = snap.block(block_id).map(|b| &b.content) else {
            return Err(DocError::BlockNotFound(block_id.to_string()));
        };
        let Some(col) = db.columns.iter().find(|c| c.id == column_id) else {
            return Ok(None);
        };
        let mut data_obj = col.data.as_object().cloned().unwrap_or_default();
        let mut options = data_obj
            .get("options")
            .and_then(JsonValue::as_array)
            .cloned()
            .unwrap_or_default();
        let before_len = options.len();
        options.retain(|o| o.get("id").and_then(JsonValue::as_str) != Some(option_id));
        if options.len() == before_len {
            return Ok(None);
        }
        data_obj.insert("options".to_string(), JsonValue::Array(options));
        let next_data = JsonValue::Object(data_obj);

        let mut clear_single_rows: Vec<String> = Vec::new();
        let mut strip_multi_rows: Vec<String> = Vec::new();
        for row in &db.rows {
            let Some(val) = db.cells.get(&(row.row_id.clone(), column_id.to_string())) else {
                continue;
            };
            match val {
                DatabaseCellValue::Text(s) if s == option_id => {
                    clear_single_rows.push(row.row_id.clone());
                }
                DatabaseCellValue::MultiSelect(items) if items.iter().any(|i| i == option_id) => {
                    strip_multi_rows.push(row.row_id.clone());
                }
                _ => {}
            }
        }

        let block_id = block_id.to_string();
        let column_id = column_id.to_string();
        let option_id = option_id.to_string();
        self.structural_edit(now_ms, move |page| {
            let Some(target) = ensure_column_map_target_in_tx(page, &block_id, &column_id)? else {
                return Ok(());
            };
            page.inner_mut().map_set(
                &target,
                "data".to_string(),
                json_to_session_value(&next_data),
            )?;
            for row_id in clear_single_rows {
                write_cell_in_tx(
                    page,
                    &block_id,
                    &row_id,
                    &column_id,
                    DatabaseCellSpec::Null.into_session_value(),
                )?;
            }
            for row_id in strip_multi_rows {
                mutate_multi_select_cell_in_tx(
                    page,
                    &block_id,
                    &row_id,
                    &column_id,
                    MultiSelectOp::RemoveIfPresent(&option_id),
                )?;
            }
            Ok(())
        })
    }
}
