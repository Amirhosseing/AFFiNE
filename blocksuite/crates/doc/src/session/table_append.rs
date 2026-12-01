//! Growing an `affine:table` at its end: new rows after the last row and new columns after the
//! last column, with their cells, in one undo step.

use std::collections::HashSet;

use y_octo::{Any, SessionValue, TypePath, TypeTarget};

use crate::{DocError, DocResult, read::TableData};

use super::{PageCommit, PageDocSession};

fn reject_duplicate_axis_ids(
    kind: &str,
    mut seen: HashSet<String>,
    incoming: &[String],
) -> DocResult {
    for id in incoming {
        if id.is_empty() || !seen.insert(id.clone()) {
            return Err(DocError::InvalidState(format!(
                "duplicate or empty table {kind} id: {id}"
            )));
        }
    }
    Ok(())
}

impl TableData {
    /// Count consecutive empty axes at the end. Keep one row and one column.
    pub fn empty_table_tail(&self, rows: bool) -> usize {
        let occupied: HashSet<_> = self
            .cells
            .iter()
            .filter(|(_, cell)| !cell.text.is_empty())
            .map(|((row, col), _)| if rows { row } else { col })
            .collect();
        if rows {
            self.rows
                .iter()
                .skip(1)
                .rev()
                .take_while(|r| !occupied.contains(&r.row_id))
                .count()
        } else {
            self.columns
                .iter()
                .skip(1)
                .rev()
                .take_while(|c| !occupied.contains(&c.column_id))
                .count()
        }
    }
}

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
        let (used_rows, used_cols) = self.reserved_table_axis_ids(block_id, &table)?;
        reject_duplicate_axis_ids("row", used_rows, row_ids)?;
        reject_duplicate_axis_ids("column", used_cols, column_ids)?;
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

    /// Recheck the current document on release before removing empty trailing axes.
    pub fn trim_empty_table_tail(
        &mut self,
        block_id: &str,
        rows: usize,
        cols: usize,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        let Some(table) = self.read_table_block(block_id)? else {
            return Ok(None);
        };
        let rows = rows.min(table.empty_table_tail(true));
        let cols = cols.min(table.empty_table_tail(false));
        self.remove_table_axes(
            block_id,
            table
                .rows
                .iter()
                .rev()
                .take(rows)
                .map(|r| r.row_id.as_str())
                .collect(),
            table
                .columns
                .iter()
                .rev()
                .take(cols)
                .map(|c| c.column_id.as_str())
                .collect(),
            now_ms,
        )
    }

    /// Copy one axis, its dimensions, colors and rich cell text into the adjacent slot.
    pub fn duplicate_table_axis(
        &mut self,
        block_id: &str,
        row: bool,
        source: &str,
        target: &str,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        let Some(table) = self.read_table_block(block_id)? else {
            return Ok(None);
        };
        let (bg, width) = if row {
            let Some(r) = table.rows.iter().find(|r| r.row_id == source) else {
                return Ok(None);
            };
            (r.background_color.as_deref(), None)
        } else {
            let Some(c) = table.columns.iter().find(|c| c.column_id == source) else {
                return Ok(None);
            };
            (c.background_color.as_deref(), c.width)
        };
        let (_, columns, cells) = self.table_nested_map_targets(block_id)?;
        let block = TypeTarget::Path(TypePath::root("blocks").key(block_id));
        self.structural_edit(now_ms, |page| {
            if row {
                page.insert_table_row(block_id, Some(source), target, now_ms)?;
            } else {
                page.insert_table_column(block_id, Some(source), target, now_ms)?;
            }
            if let Some(bg) = bg {
                page.set_table_axis_background(block_id, row, target, Some(bg), now_ms)?;
            }
            if let Some(width) = width {
                let value = SessionValue::Any(Any::Float64(width.into()));
                if columns.is_some() {
                    let column = TypeTarget::Path(
                        TypePath::root("blocks")
                            .key(block_id)
                            .key("prop:columns")
                            .key(target),
                    );
                    page.session.map_set(&column, "width".into(), value)?;
                } else {
                    page.session
                        .map_set(&block, format!("prop:columns.{target}.width"), value)?;
                }
            }
            for ((rid, cid), cell) in &table.cells {
                if cell.text.is_empty() || (if row { rid } else { cid }) != source {
                    continue;
                }
                let key = if row {
                    format!("{target}:{cid}")
                } else {
                    format!("{rid}:{target}")
                };
                let text = SessionValue::Text(cell.text.delta.clone());
                if let Some(cells) = &cells {
                    page.session.map_set(
                        cells,
                        key,
                        SessionValue::Map(vec![("text".into(), text)]),
                    )?;
                } else {
                    page.session
                        .map_set(&block, format!("prop:cells.{key}.text"), text)?;
                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::BlockSpec;

    fn seed_table() -> PageDocSession {
        let mut page = PageDocSession::new("page-table-dup", 17).expect("page");
        page.add_block(
            "root",
            BlockSpec::Page {
                title: "Table Guard".into(),
            },
            None,
            None,
            1,
        )
        .unwrap();
        page.add_block(
            "note",
            BlockSpec::Note { xywh: None },
            Some("root"),
            None,
            2,
        )
        .unwrap();
        page.add_block(
            "tbl",
            BlockSpec::Table {
                rows: vec![vec!["a0".into(), "b0".into()]],
            },
            Some("note"),
            None,
            3,
        )
        .unwrap();
        page.append_table_rows_and_columns("tbl", &["row-native-11-1".into()], &[], 4)
            .unwrap()
            .unwrap();
        let table = page.read_table_block("tbl").unwrap().unwrap();
        let col0 = table.columns[0].column_id.clone();
        page.splice_table_cell_text("tbl", "row-native-11-1", &col0, 0, 0, "kept", 5)
            .unwrap()
            .unwrap();
        page
    }

    #[test]
    fn axis_duplicates_keep_rich_text_in_independent_shared_cells() {
        use y_octo::{TextAttributes, TextDeltaOp, TextInsert};
        for row in [true, false] {
            let mut page = seed_table();
            let mut marks = TextAttributes::default();
            marks.insert("bold".into(), Any::True);
            let delta = vec![TextDeltaOp::Insert {
                insert: TextInsert::Text("kept".into()),
                format: Some(marks),
            }];
            page.set_block_prop(
                "tbl",
                "prop:cells.row-0:col-0.text",
                SessionValue::Text(delta.clone()),
                10,
            )
            .unwrap();
            let source = if row { "row-0" } else { "col-0" };
            page.set_table_axis_background("tbl", row, source, Some("blue"), 11)
                .unwrap();
            page.set_table_column_width("tbl", "col-0", 185.0, 12)
                .unwrap();
            page.duplicate_table_axis("tbl", row, source, "copy", 13)
                .unwrap()
                .unwrap();
            let copy = if row {
                ("copy".into(), "col-0".into())
            } else {
                ("row-0".into(), "copy".into())
            };
            let table = page.read_table_block("tbl").unwrap().unwrap();
            assert_eq!(table.cells[&copy].text.delta, delta);
            if row {
                assert_eq!(table.rows[1].background_color.as_deref(), Some("blue"));
            } else {
                assert_eq!(
                    (
                        table.columns[1].width,
                        table.columns[1].background_color.as_deref()
                    ),
                    (Some(185.0), Some("blue"))
                );
            }
            page.splice_table_cell_text("tbl", &copy.0, &copy.1, 0, 4, "edited", 14)
                .unwrap();
            assert_eq!(
                page.read_table_block("tbl").unwrap().unwrap().cells
                    [&("row-0".into(), "col-0".into())]
                    .text
                    .delta,
                delta
            );
        }
    }

    #[test]
    fn table_axis_mutations_reject_duplicate_or_existing_ids_without_overwriting_cells() {
        let mut page = seed_table();
        let before = page.read_table_block("tbl").unwrap().unwrap();
        let existing_row = "row-native-11-1".to_string();
        let existing_col = before.columns[0].column_id.clone();
        assert_eq!(before.rows.len(), 2);
        assert_eq!(
            before
                .cells
                .get(&(existing_row.clone(), existing_col.clone()))
                .map(|c| c.text.plain.as_str()),
            Some("kept")
        );

        let append_cases: [(&str, Vec<String>, Vec<String>); 4] = [
            ("existing row", vec![existing_row.clone()], vec![]),
            ("existing col", vec![], vec![existing_col.clone()]),
            (
                "in-batch dup rows",
                vec!["row-dup".into(), "row-dup".into()],
                vec![],
            ),
            (
                "in-batch dup cols",
                vec![],
                vec!["col-dup".into(), "col-dup".into()],
            ),
        ];
        for (label, rows, cols) in append_cases {
            let err = page
                .append_table_rows_and_columns("tbl", &rows, &cols, 10)
                .expect_err(label);
            assert!(
                matches!(err, DocError::InvalidState(_)),
                "{label}: expected InvalidState, got {err:?}"
            );
        }

        assert!(matches!(
            page.insert_table_row("tbl", None, &existing_row, 11),
            Err(DocError::InvalidState(_))
        ));
        assert!(matches!(
            page.insert_table_column("tbl", None, &existing_col, 12),
            Err(DocError::InvalidState(_))
        ));
        assert!(matches!(
            page.insert_table_row_before("tbl", None, &existing_row, 13),
            Err(DocError::InvalidState(_))
        ));
        assert!(matches!(
            page.insert_table_column_before("tbl", None, &existing_col, 14),
            Err(DocError::InvalidState(_))
        ));

        let after = page.read_table_block("tbl").unwrap().unwrap();
        assert_eq!(after.rows.len(), 2);
        assert_eq!(after.columns.len(), before.columns.len());
        assert_eq!(
            after
                .cells
                .get(&(existing_row, existing_col))
                .map(|c| c.text.plain.as_str()),
            Some("kept"),
            "rejected duplicate axis writes must never clear existing cell text"
        );
    }
}
