//! Caret navigation for the focused `affine:table` cell: vertical line steps, cross-cell focus,
//! and leaving the table for the adjacent block.

use blocksuite_editor::inline_input::utf16_len;
use blocksuite_playground_doc::read::BlockContent;
use ui::Window;

use crate::PlaygroundView;

impl PlaygroundView {
    /// Move the table cell caret one visual line up or down using `TableCellHit` geometry.
    /// Returns `Some(moved_within_cell)` or `None` when at the top/bottom visual edge (unshifted),
    /// always latching `cell.goal_x` so cross-row navigation preserves horizontal column position.
    pub(super) fn move_table_cell_vertical(&mut self, down: bool, shift: bool) -> Option<bool> {
        let (block_id, row_id, column_id, focus, display, saved_goal) =
            self.table_cell.as_ref().map(|c| {
                (
                    c.block_id.clone(),
                    c.row_id.clone(),
                    c.column_id.clone(),
                    c.input.focus(),
                    c.input.display_text(),
                    c.goal_x,
                )
            })?;
        let end = utf16_len(&display);
        let mut latched_x = saved_goal;
        let at_edge = self.flow_layout().and_then(|layout| {
            let (_, _, hit) = Self::find_table_cell_hit(&layout, &block_id, &row_id, &column_id)?;
            let lh = hit.text.line_height();
            let (cx_local, line) = hit.text.caret(focus);
            let gx = saved_goal.unwrap_or(cx_local);
            latched_x = Some(gx);
            let lines = (hit.text.height() / lh.max(1.0)).round().max(1.0) as usize;
            if down && line + 1 >= lines {
                return Some(Err(end));
            }
            if !down && line == 0 {
                return Some(Err(0));
            }
            let target = if down { line + 1 } else { line - 1 };
            let y = hit.text_origin.1 + target as f32 * lh + lh * 0.5;
            Some(Ok(hit
                .hit_text(hit.text_origin.0 + gx, y, &display)
                .utf16_offset as usize))
        });
        if let Some(cell) = self.table_cell.as_mut() {
            cell.goal_x = latched_x;
        }
        let to = match at_edge {
            Some(Ok(pos)) => pos,
            Some(Err(_)) if !shift => return None,
            Some(Err(edge)) => edge,
            None if !shift => return None,
            None => {
                if down {
                    end
                } else {
                    0
                }
            }
        };
        if let Some(cell) = self.table_cell.as_mut() {
            cell.input.move_caret(to, shift);
            cell.clear_preedit_anchors();
            Some(true)
        } else {
            Some(false)
        }
    }

    pub(super) fn focused_table_grid(
        &self,
    ) -> Option<(String, Vec<String>, Vec<String>, usize, usize)> {
        let cell = self.table_cell.as_ref()?;
        let snap = self.snapshot.as_ref()?;
        let BlockContent::Table(table) = &snap.block(&cell.block_id)?.content else {
            return None;
        };
        let rows: Vec<String> = table.rows.iter().map(|r| r.row_id.clone()).collect();
        let cols: Vec<String> = table.columns.iter().map(|c| c.column_id.clone()).collect();
        let r_idx = rows.iter().position(|r| r == &cell.row_id)?;
        let c_idx = cols.iter().position(|c| c == &cell.column_id)?;
        Some((cell.block_id.clone(), rows, cols, r_idx, c_idx))
    }

    pub(super) fn focus_table_cell_at_edge(
        &mut self,
        block_id: String,
        row_id: String,
        column_id: String,
        at_end: bool,
        window: &mut Window,
        cx: &mut ui::Context<Self>,
    ) {
        self.focus_table_cell(block_id, row_id, column_id, None, window, cx);
        if let Some(cell) = self.table_cell.as_mut() {
            let pos = if at_end {
                blocksuite_editor::inline_input::utf16_len(&cell.input.text)
            } else {
                0
            };
            cell.input.select(pos..pos);
        }
        self.reveal_table_cell();
        self.table_cell_update_anchors();
        window.notify_text_selection_changed(&self.editor_focus);
        cx.notify();
    }

    pub(super) fn focus_table_cell_at_x(
        &mut self,
        block_id: String,
        row_id: String,
        column_id: String,
        goal_x: Option<f32>,
        from_top: bool,
        window: &mut Window,
        cx: &mut ui::Context<Self>,
    ) {
        self.focus_table_cell(
            block_id.clone(),
            row_id.clone(),
            column_id.clone(),
            None,
            window,
            cx,
        );
        let target_pos = goal_x.and_then(|gx| {
            let layout = self.flow_layout()?;
            let (_, _, hit) = Self::find_table_cell_hit(&layout, &block_id, &row_id, &column_id)?;
            let display = self.table_cell.as_ref()?.input.display_text();
            let lh = hit.text.line_height();
            let lines = (hit.text.height() / lh.max(1.0)).round().max(1.0) as usize;
            let line = if from_top { 0 } else { lines.saturating_sub(1) };
            let y = hit.text_origin.1 + line as f32 * lh + lh * 0.5;
            Some(
                hit.hit_text(hit.text_origin.0 + gx, y, &display)
                    .utf16_offset as usize,
            )
        });
        if let Some(cell) = self.table_cell.as_mut() {
            let pos = target_pos.unwrap_or_else(|| {
                if from_top {
                    0
                } else {
                    blocksuite_editor::inline_input::utf16_len(&cell.input.text)
                }
            });
            cell.input.select(pos..pos);
            cell.goal_x = goal_x;
        }
        self.reveal_table_cell();
        self.table_cell_update_anchors();
        window.notify_text_selection_changed(&self.editor_focus);
        cx.notify();
    }

    pub(super) fn exit_table_to_adjacent_block(
        &mut self,
        table_block_id: &str,
        forward: bool,
        allow_non_editable: bool,
        window: &mut Window,
        cx: &mut ui::Context<Self>,
    ) -> bool {
        let Some(layout) = self.flow_layout() else {
            return false;
        };
        let Some(idx) = layout
            .blocks
            .iter()
            .position(|b| b.block_id == table_block_id)
        else {
            return false;
        };
        let target = if forward {
            if allow_non_editable {
                layout.blocks.get(idx + 1)
            } else {
                layout.blocks[idx + 1..].iter().find(|b| b.editable())
            }
        } else if allow_non_editable {
            idx.checked_sub(1).and_then(|i| layout.blocks.get(i))
        } else {
            layout.blocks[..idx].iter().rev().find(|b| b.editable())
        };
        let Some(target) = target else {
            return false;
        };
        let target_id = target.block_id.clone();
        let target_editable = target.editable();
        let target_len = target.body.plain.encode_utf16().count() as u64;
        self.finish_inline_targets(
            super::InlineTargetEnd::CommitPreedit,
            Some(window),
            Some(cx),
        );
        if target_editable {
            let offset = if forward { 0 } else { target_len };
            self.change_selection(
                crate::editor_session::DocumentSelection::caret(
                    crate::editor_session::DocPoint::new(target_id, offset),
                ),
                window,
                cx,
            );
        } else {
            self.set_block_selection(vec![target_id], false, window, cx);
        }
        true
    }
}
