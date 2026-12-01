//! Growing an `affine:table` at its end: new rows after the last row and new columns after the
//! last column, with their cells, in one undo step.

use y_octo::{Any, SessionValue, TypePath, TypeTarget};

use crate::DocResult;

use super::{PageCommit, PageDocSession};

impl PageDocSession {
    /// Append `row_ids` after the last row and `column_ids` after the last column of `block_id`,
    /// with an empty `Y.Text` for every new cell, in one atomic undo step. Keeps the storage
    /// format of the table (nested `Y.Map` or flat dotted keys).
    pub fn append_table_rows_and_columns(
        &mut self,
        block_id: &str,
        row_ids: &[String],
        column_ids: &[String],
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        if row_ids.is_empty() && column_ids.is_empty() {
            return Ok(None);
        }
        let Some(table) = self.read_table_block(block_id)? else {
            return Ok(None);
        };
        let rows = self.orders_after(table.rows.last().map(|r| r.order.clone()), row_ids)?;
        let columns =
            self.orders_after(table.columns.last().map(|c| c.order.clone()), column_ids)?;
        let all_columns: Vec<&str> = table
            .columns
            .iter()
            .map(|c| c.column_id.as_str())
            .chain(column_ids.iter().map(String::as_str))
            .collect();
        let new_cells: Vec<(String, String)> = table
            .rows
            .iter()
            .map(|r| r.row_id.as_str())
            .chain(row_ids.iter().map(String::as_str))
            .flat_map(|row| {
                let new_row = row_ids.iter().any(|id| id == row);
                all_columns
                    .iter()
                    .filter(move |col| new_row || column_ids.iter().any(|id| id == *col))
                    .map(move |col| (row.to_string(), col.to_string()))
            })
            .collect();
        let (rows_nested, columns_nested, cells_nested) =
            self.table_nested_map_targets(block_id)?;
        let block = TypeTarget::Path(TypePath::root("blocks").key(block_id));
        self.structural_edit(now_ms, move |page| {
            for (id, order) in &rows {
                page.set_table_axis_entry(
                    &block,
                    rows_nested.as_ref(),
                    "rows",
                    "rowId",
                    id,
                    order,
                )?;
            }
            for (id, order) in &columns {
                page.set_table_axis_entry(
                    &block,
                    columns_nested.as_ref(),
                    "columns",
                    "columnId",
                    id,
                    order,
                )?;
            }
            for (row, col) in &new_cells {
                match &cells_nested {
                    Some(cells) => page.session.map_set(
                        cells,
                        format!("{row}:{col}"),
                        SessionValue::Map(vec![(
                            "text".to_string(),
                            SessionValue::Text(Vec::new()),
                        )]),
                    )?,
                    None => page.session.map_set(
                        &block,
                        format!("prop:cells.{row}:{col}.text"),
                        SessionValue::Text(Vec::new()),
                    )?,
                };
            }
            Ok(())
        })
    }

    /// Pair each of `ids` with an order key that sorts after `last` and after the ids before it.
    fn orders_after(
        &self,
        mut last: Option<String>,
        ids: &[String],
    ) -> DocResult<Vec<(String, String)>> {
        ids.iter()
            .map(|id| {
                let order = self.next_jittered_order_key(last.as_deref(), None)?;
                last = Some(order.clone());
                Ok((id.clone(), order))
            })
            .collect()
    }

    /// Write the id and the order of one row or column in the storage format of the table.
    fn set_table_axis_entry(
        &mut self,
        block: &TypeTarget,
        nested: Option<&TypeTarget>,
        axis: &str,
        id_field: &str,
        id: &str,
        order: &str,
    ) -> DocResult {
        let id_value = SessionValue::Any(Any::String(id.to_string()));
        let order_value = SessionValue::Any(Any::String(order.to_string()));
        match nested {
            Some(target) => {
                self.session.map_set(
                    target,
                    id.to_string(),
                    SessionValue::Map(vec![
                        (id_field.to_string(), id_value),
                        ("order".to_string(), order_value),
                    ]),
                )?;
            }
            None => {
                self.session
                    .map_set(block, format!("prop:{axis}.{id}.{id_field}"), id_value)?;
                self.session
                    .map_set(block, format!("prop:{axis}.{id}.order"), order_value)?;
            }
        }
        Ok(())
    }
}
