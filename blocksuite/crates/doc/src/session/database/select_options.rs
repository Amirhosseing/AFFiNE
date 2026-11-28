//! Select / multi-select option CRUD operations for `affine:database` columns.

use serde_json::{Value as JsonValue, json};

use crate::{
    DocError, DocResult,
    read::{BlockContent, DatabaseCellValue},
    schema::{DatabaseCellSpec, json_to_session_value},
};

use super::{
    PageCommit, PageDocSession, columns::ensure_column_map_target_in_tx,
    ensure_database_block_exists, write_cell_in_tx,
};

impl PageDocSession {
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
            Some((row_id.to_string(), cell_spec)),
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
        cell_update: Option<(String, DatabaseCellSpec)>,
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
            if let Some((row_id, spec)) = cell_update {
                write_cell_in_tx(
                    page,
                    &block_id,
                    &row_id,
                    &column_id,
                    spec.into_session_value(),
                )?;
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

        let mut cleaned_cells: Vec<(String, DatabaseCellSpec)> = Vec::new();
        for row in &db.rows {
            let Some(val) = db.cells.get(&(row.row_id.clone(), column_id.to_string())) else {
                continue;
            };
            match val {
                DatabaseCellValue::Text(s) if s == option_id => {
                    cleaned_cells.push((row.row_id.clone(), DatabaseCellSpec::Null));
                }
                DatabaseCellValue::MultiSelect(items) if items.iter().any(|i| i == option_id) => {
                    let remaining: Vec<String> =
                        items.iter().filter(|i| *i != option_id).cloned().collect();
                    cleaned_cells
                        .push((row.row_id.clone(), DatabaseCellSpec::MultiSelect(remaining)));
                }
                _ => {}
            }
        }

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
            for (row_id, spec) in cleaned_cells {
                write_cell_in_tx(
                    page,
                    &block_id,
                    &row_id,
                    &column_id,
                    spec.into_session_value(),
                )?;
            }
            Ok(())
        })
    }
}
