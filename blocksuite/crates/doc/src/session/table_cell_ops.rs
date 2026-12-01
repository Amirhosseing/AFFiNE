//! Extended `affine:table` CRDT mutations: rich-text delta application (for inline `@` reference
//! chips), insert row above / column left, column width resize, row/column background color,
//! row/column reorder, and row/column clear — all as single atomic undo steps preserving both
//! flat dotted-key and nested `Y.Map` table schemas.

use y_octo::{Any, SessionReadValue, SessionValue, TextDeltaOp, TypePath, TypeTarget};

use crate::{DocError, DocResult};

use super::{
    PageCommit, PageDocSession,
    table_cell::{CellWriteTarget, ResolvedCellValue},
};

fn compose_plain_with_delta(initial: &str, delta: &[TextDeltaOp]) -> Vec<TextDeltaOp> {
    let units: Vec<u16> = initial.encode_utf16().collect();
    let mut cursor = 0usize;
    let mut out = Vec::with_capacity(delta.len() + 2);
    for op in delta {
        match op {
            TextDeltaOp::Retain { retain, format } => {
                let end = (cursor + *retain as usize).min(units.len());
                if end > cursor {
                    let seg = String::from_utf16_lossy(&units[cursor..end]);
                    out.push(TextDeltaOp::Insert {
                        insert: y_octo::TextInsert::Text(seg),
                        format: format.clone(),
                    });
                }
                cursor = end;
            }
            TextDeltaOp::Delete { delete } => {
                cursor = (cursor + *delete as usize).min(units.len());
            }
            TextDeltaOp::Insert { insert, format } => {
                out.push(TextDeltaOp::Insert {
                    insert: insert.clone(),
                    format: format.clone(),
                });
            }
        }
    }
    if cursor < units.len() {
        let tail = String::from_utf16_lossy(&units[cursor..]);
        out.push(TextDeltaOp::Insert {
            insert: y_octo::TextInsert::Text(tail),
            format: None,
        });
    }
    out
}

impl PageDocSession {
    /// Apply a rich-text delta (e.g. inserting an inline `LinkedPage` reference chip) directly
    /// to an `affine:table` cell's `Y.Text`, lazily upgrading unupgraded cells in a single write.
    pub fn apply_table_cell_text_delta(
        &mut self,
        block_id: &str,
        row_id: &str,
        column_id: &str,
        delta: &[TextDeltaOp],
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        let Some((write_target, resolved)) =
            self.resolve_live_table_cell_inner(block_id, row_id, column_id)?
        else {
            return Ok(None);
        };
        if let ResolvedCellValue::LiveText(identity) = resolved {
            self.advance_time(now_ms);
            let commit = self
                .session
                .text_apply_delta(&TypeTarget::Identity(identity), delta)?;
            return Ok(self.record_commit(commit));
        }
        // Compose initial plain text with delta and upgrade the cell to a live Y.Text in one write.
        let initial = match resolved {
            ResolvedCellValue::PlainString(s) => s,
            ResolvedCellValue::Empty => String::new(),
            ResolvedCellValue::LiveText(_) => unreachable!(),
        };
        let composed_ops = compose_plain_with_delta(&initial, delta);
        self.structural_edit(now_ms, move |page| {
            match &write_target {
                CellWriteTarget::Flat {
                    block_target,
                    flat_key,
                } => {
                    page.session.map_set(
                        block_target,
                        flat_key.clone(),
                        SessionValue::Text(composed_ops.clone()),
                    )?;
                }
                CellWriteTarget::LegacyNestedCellMap { cell_target } => {
                    page.session.map_set(
                        cell_target,
                        "text".to_string(),
                        SessionValue::Text(composed_ops.clone()),
                    )?;
                }
                CellWriteTarget::LegacyNestedCellsMap {
                    cells_target,
                    cell_key,
                } => {
                    let cell_val = SessionValue::Map(vec![(
                        "text".into(),
                        SessionValue::Text(composed_ops.clone()),
                    )]);
                    page.session
                        .map_set(cells_target, cell_key.clone(), cell_val)?;
                }
            }
            Ok(())
        })
    }

    /// Insert a new row immediately BEFORE `before_row_id` (or at the start when `None`),
    /// supporting insertion above the first row in one atomic undo step.
    pub fn insert_table_row_before(
        &mut self,
        block_id: &str,
        before_row_id: Option<&str>,
        new_row_id: &str,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        let Some(table) = self.read_table_block(block_id)? else {
            return Ok(None);
        };
        if new_row_id.is_empty() || table.rows.iter().any(|r| r.row_id == new_row_id) {
            return Err(DocError::InvalidState(format!(
                "duplicate or empty table row id: {new_row_id}"
            )));
        }
        let (prev_order, next_order) = match before_row_id {
            Some(id) => {
                let idx = table
                    .rows
                    .iter()
                    .position(|r| r.row_id == id)
                    .ok_or_else(|| DocError::InvalidState(format!("table row not found: {id}")))?;
                if idx == 0 {
                    (None, Some(table.rows[0].order.as_str()))
                } else {
                    (
                        Some(table.rows[idx - 1].order.as_str()),
                        Some(table.rows[idx].order.as_str()),
                    )
                }
            }
            None => (None, table.rows.first().map(|r| r.order.as_str())),
        };
        let order = self.next_jittered_order_key(prev_order, next_order)?;
        let col_ids: Vec<String> = table.columns.iter().map(|c| c.column_id.clone()).collect();
        let (rows_nested, _, cells_nested) = self.table_nested_map_targets(block_id)?;
        let bid = block_id.to_string();
        let rid = new_row_id.to_string();
        self.structural_edit(now_ms, move |page| {
            let block_target = TypeTarget::Path(TypePath::root("blocks").key(&bid));
            if let Some(rows_target) = &rows_nested {
                page.session.map_set(
                    rows_target,
                    rid.clone(),
                    SessionValue::Map(vec![
                        (
                            "rowId".to_string(),
                            SessionValue::Any(Any::String(rid.clone())),
                        ),
                        ("order".to_string(), SessionValue::Any(Any::String(order))),
                    ]),
                )?;
            } else {
                page.session.map_set(
                    &block_target,
                    format!("prop:rows.{rid}.rowId"),
                    SessionValue::Any(Any::String(rid.clone())),
                )?;
                page.session.map_set(
                    &block_target,
                    format!("prop:rows.{rid}.order"),
                    SessionValue::Any(Any::String(order)),
                )?;
            }
            for cid in &col_ids {
                if let Some(cells_target) = &cells_nested {
                    page.session.map_set(
                        cells_target,
                        format!("{rid}:{cid}"),
                        SessionValue::Map(vec![(
                            "text".to_string(),
                            SessionValue::Text(Vec::new()),
                        )]),
                    )?;
                } else {
                    page.session.map_set(
                        &block_target,
                        format!("prop:cells.{rid}:{cid}.text"),
                        SessionValue::Text(Vec::new()),
                    )?;
                }
            }
            Ok(())
        })
    }

    /// Insert a new column immediately BEFORE `before_col_id` (or at the start when `None`),
    /// supporting insertion to the left of the first column in one atomic undo step.
    pub fn insert_table_column_before(
        &mut self,
        block_id: &str,
        before_col_id: Option<&str>,
        new_col_id: &str,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        let Some(table) = self.read_table_block(block_id)? else {
            return Ok(None);
        };
        if new_col_id.is_empty() || table.columns.iter().any(|c| c.column_id == new_col_id) {
            return Err(DocError::InvalidState(format!(
                "duplicate or empty table column id: {new_col_id}"
            )));
        }
        let (prev_order, next_order) = match before_col_id {
            Some(id) => {
                let idx = table
                    .columns
                    .iter()
                    .position(|c| c.column_id == id)
                    .ok_or_else(|| {
                        DocError::InvalidState(format!("table column not found: {id}"))
                    })?;
                if idx == 0 {
                    (None, Some(table.columns[0].order.as_str()))
                } else {
                    (
                        Some(table.columns[idx - 1].order.as_str()),
                        Some(table.columns[idx].order.as_str()),
                    )
                }
            }
            None => (None, table.columns.first().map(|c| c.order.as_str())),
        };
        let order = self.next_jittered_order_key(prev_order, next_order)?;
        let row_ids: Vec<String> = table.rows.iter().map(|r| r.row_id.clone()).collect();
        let (_, cols_nested, cells_nested) = self.table_nested_map_targets(block_id)?;
        let bid = block_id.to_string();
        let cid = new_col_id.to_string();
        self.structural_edit(now_ms, move |page| {
            let block_target = TypeTarget::Path(TypePath::root("blocks").key(&bid));
            if let Some(cols_target) = &cols_nested {
                page.session.map_set(
                    cols_target,
                    cid.clone(),
                    SessionValue::Map(vec![
                        (
                            "columnId".to_string(),
                            SessionValue::Any(Any::String(cid.clone())),
                        ),
                        ("order".to_string(), SessionValue::Any(Any::String(order))),
                    ]),
                )?;
            } else {
                page.session.map_set(
                    &block_target,
                    format!("prop:columns.{cid}.columnId"),
                    SessionValue::Any(Any::String(cid.clone())),
                )?;
                page.session.map_set(
                    &block_target,
                    format!("prop:columns.{cid}.order"),
                    SessionValue::Any(Any::String(order)),
                )?;
            }
            for rid in &row_ids {
                if let Some(cells_target) = &cells_nested {
                    page.session.map_set(
                        cells_target,
                        format!("{rid}:{cid}"),
                        SessionValue::Map(vec![(
                            "text".to_string(),
                            SessionValue::Text(Vec::new()),
                        )]),
                    )?;
                } else {
                    page.session.map_set(
                        &block_target,
                        format!("prop:cells.{rid}:{cid}.text"),
                        SessionValue::Text(Vec::new()),
                    )?;
                }
            }
            Ok(())
        })
    }

    /// Update the explicit width (`>= 60.0`) of `column_id` in one atomic undo step.
    pub fn set_table_column_width(
        &mut self,
        block_id: &str,
        column_id: &str,
        width: f64,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        let Some(table) = self.read_table_block(block_id)? else {
            return Ok(None);
        };
        if !table.columns.iter().any(|c| c.column_id == column_id) {
            return Ok(None);
        }
        let clamped = width.clamp(60.0, 960.0).round();
        let (_, cols_nested, _) = self.table_nested_map_targets(block_id)?;
        let bid = block_id.to_string();
        let cid = column_id.to_string();
        self.structural_edit(now_ms, move |page| {
            let block_target = TypeTarget::Path(TypePath::root("blocks").key(&bid));
            if let Some(cols_target) = &cols_nested {
                if let Some(SessionReadValue::Map(item_id)) =
                    page.session.get_map_value(cols_target, &cid)?
                {
                    page.session.map_set(
                        &TypeTarget::Identity(item_id),
                        "width".to_string(),
                        SessionValue::Any(Any::from(clamped)),
                    )?;
                }
            } else {
                page.session.map_set(
                    &block_target,
                    format!("prop:columns.{cid}.width"),
                    SessionValue::Any(Any::from(clamped)),
                )?;
            }
            Ok(())
        })
    }

    /// Set or clear `backgroundColor` on a table row or column (`is_row == true` for row).
    pub fn set_table_axis_background(
        &mut self,
        block_id: &str,
        is_row: bool,
        axis_id: &str,
        background_color: Option<&str>,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        let Some(table) = self.read_table_block(block_id)? else {
            return Ok(None);
        };
        let exists = if is_row {
            table.rows.iter().any(|r| r.row_id == axis_id)
        } else {
            table.columns.iter().any(|c| c.column_id == axis_id)
        };
        if !exists {
            return Ok(None);
        }
        let (rows_nested, cols_nested, _) = self.table_nested_map_targets(block_id)?;
        let nested = if is_row { rows_nested } else { cols_nested };
        let prefix = if is_row { "prop:rows" } else { "prop:columns" };
        let bid = block_id.to_string();
        let aid = axis_id.to_string();
        let bg = background_color.map(str::to_string);
        self.structural_edit(now_ms, move |page| {
            let block_target = TypeTarget::Path(TypePath::root("blocks").key(&bid));
            if let Some(axis_target) = &nested {
                if let Some(SessionReadValue::Map(item_id)) =
                    page.session.get_map_value(axis_target, &aid)?
                {
                    let target = TypeTarget::Identity(item_id);
                    match &bg {
                        Some(val) => {
                            page.session.map_set(
                                &target,
                                "backgroundColor".to_string(),
                                SessionValue::Any(Any::String(val.clone())),
                            )?;
                        }
                        None => {
                            page.session.map_remove(&target, "backgroundColor")?;
                        }
                    }
                }
            } else {
                let key = format!("{prefix}.{aid}.backgroundColor");
                match &bg {
                    Some(val) => {
                        page.session.map_set(
                            &block_target,
                            key,
                            SessionValue::Any(Any::String(val.clone())),
                        )?;
                    }
                    None => {
                        page.session.map_remove(&block_target, &key)?;
                    }
                }
            }
            Ok(())
        })
    }

    /// Move a table row (`is_row == true`) or column (`is_row == false`) one position earlier
    /// (`earlier == true`) or later (`earlier == false`) by updating its fractional `order`.
    pub fn move_table_axis(
        &mut self,
        block_id: &str,
        is_row: bool,
        axis_id: &str,
        earlier: bool,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        let Some(table) = self.read_table_block(block_id)? else {
            return Ok(None);
        };
        let orders: Vec<(&str, &str)> = if is_row {
            table
                .rows
                .iter()
                .map(|r| (r.row_id.as_str(), r.order.as_str()))
                .collect()
        } else {
            table
                .columns
                .iter()
                .map(|c| (c.column_id.as_str(), c.order.as_str()))
                .collect()
        };
        let Some(idx) = orders.iter().position(|(id, _)| *id == axis_id) else {
            return Ok(None);
        };
        let (prev_order, next_order) = if earlier {
            if idx == 0 {
                return Ok(None);
            }
            let prev = idx.checked_sub(2).map(|i| orders[i].1);
            let next = Some(orders[idx - 1].1);
            (prev, next)
        } else {
            if idx + 1 >= orders.len() {
                return Ok(None);
            }
            let prev = Some(orders[idx + 1].1);
            let next = orders.get(idx + 2).map(|(_, o)| *o);
            (prev, next)
        };
        let new_order = self.next_jittered_order_key(prev_order, next_order)?;
        let (rows_nested, cols_nested, _) = self.table_nested_map_targets(block_id)?;
        let nested = if is_row { rows_nested } else { cols_nested };
        let prefix = if is_row { "prop:rows" } else { "prop:columns" };
        let bid = block_id.to_string();
        let aid = axis_id.to_string();
        self.structural_edit(now_ms, move |page| {
            let block_target = TypeTarget::Path(TypePath::root("blocks").key(&bid));
            if let Some(axis_target) = &nested {
                if let Some(SessionReadValue::Map(item_id)) =
                    page.session.get_map_value(axis_target, &aid)?
                {
                    page.session.map_set(
                        &TypeTarget::Identity(item_id),
                        "order".to_string(),
                        SessionValue::Any(Any::String(new_order)),
                    )?;
                }
            } else {
                page.session.map_set(
                    &block_target,
                    format!("{prefix}.{aid}.order"),
                    SessionValue::Any(Any::String(new_order)),
                )?;
            }
            Ok(())
        })
    }

    /// Clear text in every cell of a table row (`is_row == true`) or column (`is_row == false`)
    /// in one atomic undo step.
    pub fn clear_table_axis(
        &mut self,
        block_id: &str,
        is_row: bool,
        axis_id: &str,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        let Some(table) = self.read_table_block(block_id)? else {
            return Ok(None);
        };
        let pairs: Vec<(String, String)> = if is_row {
            table
                .columns
                .iter()
                .map(|c| (axis_id.to_string(), c.column_id.clone()))
                .collect()
        } else {
            table
                .rows
                .iter()
                .map(|r| (r.row_id.clone(), axis_id.to_string()))
                .collect()
        };
        let bid = block_id.to_string();
        self.structural_edit(now_ms, move |page| {
            for (rid, cid) in &pairs {
                let Some((write_target, resolved)) =
                    page.resolve_live_table_cell_inner(&bid, rid, cid)?
                else {
                    continue;
                };
                match resolved {
                    ResolvedCellValue::LiveText(identity) => {
                        let target = TypeTarget::Identity(identity);
                        let len = page.session.read_text_len(&target)?;
                        if len > 0 {
                            page.session.text_apply_delta(
                                &target,
                                &[TextDeltaOp::Delete { delete: len }],
                            )?;
                        }
                    }
                    ResolvedCellValue::PlainString(s) if !s.is_empty() => match write_target {
                        CellWriteTarget::Flat {
                            block_target,
                            flat_key,
                        } => {
                            page.session.map_set(
                                &block_target,
                                flat_key,
                                SessionValue::Text(Vec::new()),
                            )?;
                        }
                        CellWriteTarget::LegacyNestedCellMap { cell_target } => {
                            page.session.map_set(
                                &cell_target,
                                "text".to_string(),
                                SessionValue::Text(Vec::new()),
                            )?;
                        }
                        CellWriteTarget::LegacyNestedCellsMap {
                            cells_target,
                            cell_key,
                        } => {
                            let val = SessionValue::Map(vec![(
                                "text".to_string(),
                                SessionValue::Text(Vec::new()),
                            )]);
                            page.session.map_set(&cells_target, cell_key, val)?;
                        }
                    },
                    _ => {}
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use y_octo::{Any, SessionValue, TextDeltaOp, TextInsert, TypePath, TypeTarget};

    use crate::{schema::BlockSpec, session::PageDocSession};

    #[test]
    fn table_ops_reject_missing_target_and_corrupt_orders_and_support_nested_maps() {
        let mut page = PageDocSession::new("p1", 42).unwrap();
        page.add_block("page", BlockSpec::Page { title: "T".into() }, None, None, 1)
            .unwrap();
        page.add_block(
            "note",
            BlockSpec::Note { xywh: None },
            Some("page"),
            None,
            2,
        )
        .unwrap();
        // Build a nested Y.Map table (rows, columns, cells as nested maps).
        page.structural_edit(3, |p| {
            p.add_raw_block(
                "tbl",
                "affine:table",
                1,
                vec![
                    (
                        "prop:rows".into(),
                        SessionValue::Map(vec![
                            (
                                "r1".into(),
                                SessionValue::Map(vec![
                                    ("rowId".into(), SessionValue::Any(Any::String("r1".into()))),
                                    ("order".into(), SessionValue::Any(Any::String("a0".into()))),
                                ]),
                            ),
                            (
                                "r2".into(),
                                SessionValue::Map(vec![
                                    ("rowId".into(), SessionValue::Any(Any::String("r2".into()))),
                                    ("order".into(), SessionValue::Any(Any::String("a1".into()))),
                                ]),
                            ),
                        ]),
                    ),
                    (
                        "prop:columns".into(),
                        SessionValue::Map(vec![(
                            "c1".into(),
                            SessionValue::Map(vec![
                                (
                                    "columnId".into(),
                                    SessionValue::Any(Any::String("c1".into())),
                                ),
                                ("order".into(), SessionValue::Any(Any::String("a0".into()))),
                            ]),
                        )]),
                    ),
                    (
                        "prop:cells".into(),
                        SessionValue::Map(vec![(
                            "r1:c1".into(),
                            SessionValue::Map(vec![(
                                "text".into(),
                                SessionValue::Any(Any::String("hi".into())),
                            )]),
                        )]),
                    ),
                ],
                Some("note"),
                None,
                3,
            )?;
            Ok(())
        })
        .unwrap();

        // Nonexistent target row/column must return Err (never silently insert at start).
        assert!(
            page.insert_table_row_before("tbl", Some("no-such-row"), "r-bad", 4)
                .is_err()
        );
        assert!(
            page.insert_table_column_before("tbl", Some("no-such-col"), "c-bad", 5)
                .is_err()
        );

        // Nested Y.Map operations: insert before, resize, background, move, delta upgrade, clear.
        page.insert_table_row_before("tbl", Some("r1"), "r0", 6)
            .unwrap();
        page.insert_table_column_before("tbl", Some("c1"), "c0", 7)
            .unwrap();
        page.set_table_column_width("tbl", "c1", 220.0, 8).unwrap();
        page.set_table_axis_background("tbl", true, "r1", Some("var(--affine-tag-blue)"), 9)
            .unwrap();
        page.move_table_axis("tbl", true, "r2", true, 10).unwrap();
        page.apply_table_cell_text_delta(
            "tbl",
            "r1",
            "c1",
            &[
                TextDeltaOp::Retain {
                    retain: 2,
                    format: None,
                },
                TextDeltaOp::Insert {
                    insert: TextInsert::Text("!".into()),
                    format: None,
                },
            ],
            11,
        )
        .unwrap();
        let snap = page.read_table_block("tbl").unwrap().unwrap();
        assert_eq!(snap.rows.len(), 3);
        assert_eq!(snap.rows[0].row_id, "r0");
        assert_eq!(snap.columns.len(), 2);
        assert_eq!(snap.columns[0].column_id, "c0");
        assert_eq!(snap.columns[1].width, Some(220.0));
        assert_eq!(
            snap.cells
                .get(&("r1".into(), "c1".into()))
                .unwrap()
                .text
                .plain,
            "hi!"
        );
        page.clear_table_axis("tbl", true, "r1", 12).unwrap();
        let after_clear = page.read_table_block("tbl").unwrap().unwrap();
        assert_eq!(
            after_clear
                .cells
                .get(&("r1".into(), "c1".into()))
                .unwrap()
                .text
                .plain,
            ""
        );

        // Duplicate order keys must return Err instead of writing invalid "a..." fallback keys.
        let rows_target = TypeTarget::Path(TypePath::root("blocks").key("tbl").key("prop:rows"));
        if let Some(y_octo::SessionReadValue::Map(r2_id)) =
            page.session.get_map_value(&rows_target, "r2").unwrap()
        {
            page.session
                .map_set(
                    &TypeTarget::Identity(r2_id),
                    "order".into(),
                    SessionValue::Any(Any::String(after_clear.rows[0].order.clone())),
                )
                .unwrap();
        }
        assert!(
            page.insert_table_row_before("tbl", Some("r2"), "r-dup", 13)
                .is_err()
        );
    }

    #[test]
    fn two_peer_concurrent_row_insert_produces_distinct_jittered_orders_and_supports_midpoint_insert()
     {
        let mut peer_a = PageDocSession::new("p-coop", 101).unwrap();
        peer_a
            .add_block("page", BlockSpec::Page { title: "T".into() }, None, None, 1)
            .unwrap();
        peer_a
            .add_block(
                "note",
                BlockSpec::Note { xywh: None },
                Some("page"),
                None,
                2,
            )
            .unwrap();
        peer_a
            .add_block(
                "tbl",
                BlockSpec::Table {
                    rows: vec![vec!["A1".into()], vec!["A2".into()]],
                },
                Some("note"),
                None,
                3,
            )
            .unwrap();
        let seed_v1 = peer_a.encode_update_v1().unwrap();

        let mut peer_b = PageDocSession::new("p-coop", 202).unwrap();
        peer_b.apply_remote_update_v1(&seed_v1).unwrap();

        let initial = peer_a.read_table_block("tbl").unwrap().unwrap();
        let r1_id = initial.rows[0].row_id.clone();
        let r2_id = initial.rows[1].row_id.clone();
        let r1_order = initial.rows[0].order.clone();
        let r2_order = initial.rows[1].order.clone();

        // Both peers concurrently insert a row before `r2` without seeing each other's update.
        let upd_a = peer_a
            .insert_table_row_before("tbl", Some(&r2_id), "row-peer-a", 10)
            .unwrap()
            .expect("peer A insert commit")
            .update;
        let upd_b = peer_b
            .insert_table_row_before("tbl", Some(&r2_id), "row-peer-b", 10)
            .unwrap()
            .expect("peer B insert commit")
            .update;

        peer_a.apply_remote_update_v1(&upd_b).unwrap();
        peer_b.apply_remote_update_v1(&upd_a).unwrap();

        let merged = peer_a.read_table_block("tbl").unwrap().unwrap();
        assert_eq!(merged.rows.len(), 4);
        assert_eq!(merged.rows[0].row_id, r1_id);
        assert_eq!(merged.rows[3].row_id, r2_id);
        let first_mid = &merged.rows[1];
        let second_mid = &merged.rows[2];
        assert_ne!(
            first_mid.order, second_mid.order,
            "concurrent inserts at same slot must produce distinct jittered order keys"
        );
        assert!(r1_order < first_mid.order);
        assert!(first_mid.order < second_mid.order);
        assert!(second_mid.order < r2_order);

        // Subsequent midpoint insertion between the two concurrent rows must succeed cleanly.
        peer_a
            .insert_table_row_before("tbl", Some(&second_mid.row_id), "row-between", 20)
            .unwrap()
            .expect("midpoint insert between concurrent rows must succeed");
        let after_mid = peer_a.read_table_block("tbl").unwrap().unwrap();
        assert_eq!(after_mid.rows.len(), 5);
        assert_eq!(after_mid.rows[2].row_id, "row-between");
        for pair in after_mid.rows.windows(2) {
            assert!(
                pair[0].order < pair[1].order,
                "row orders must stay strictly increasing: {} vs {}",
                pair[0].order,
                pair[1].order
            );
            assert!(crate::fractional_index::validate_order_key(&pair[0].order).is_ok());
            assert!(crate::fractional_index::validate_order_key(&pair[1].order).is_ok());
        }
    }
}
