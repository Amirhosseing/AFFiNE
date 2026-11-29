//! Screen-space geometry, IME preedit snapshot patching, pointer hit-testing, and first-cell
//! focus helpers for [`super::DatabaseInlineSession`].

use std::ops::Range;

use blocksuite_editor::{
    block_flow::{FlowRect, InlineAlign, InlineBaseline, InlineStyle, layout_inline},
    database::{self, initial_cell_draft},
    theme::{FONT_SANS, TYPOGRAPHY},
};
use blocksuite_playground_doc::{
    read::{BlockContent, DatabaseCellValue, PageSnapshot, RichText},
    session::split_delta,
};
use ui::{Bounds, Context, Pixels, Point, Window, point, px};
use y_octo::{TextDeltaOp, TextInsert};

use crate::{PlaygroundView, TOPBAR_HEIGHT};

use super::inline::DatabaseInlineTarget;

impl PlaygroundView {
    /// Locate the screen-space center of the first database authoring hit matching `pred`.
    pub fn database_authoring_hit_screen_center<F>(
        &self,
        block_id: &str,
        window: &Window,
        pred: F,
    ) -> Option<(f32, f32)>
    where
        F: Fn(&database::DatabaseAuthoringHitKind) -> bool,
    {
        let layout = self.flow_layout()?;
        let block = layout.block(block_id)?;
        let geom = self.current_page_geometry(f32::from(window.viewport_size().width));
        let scroll_x = block
            .body
            .code_scroll
            .map_or(0.0, |cs| self.overlays.code_scroll_x_for(block_id, cs));
        let hit = self
            .flow
            .database_authoring_hits(block_id)
            .iter()
            .find(|h| pred(&h.kind))?;
        let sx = geom.column_x + block.x + (hit.rect.x + hit.rect.w * 0.5)
            - if hit.scrolls_x { scroll_x } else { 0.0 };
        let sy = TOPBAR_HEIGHT + block.y + (hit.rect.y + hit.rect.h * 0.5) - self.scroll_y;
        Some((sx, sy))
    }

    /// Splice any active database `LiveRichCell` IME preedit into a cloned snapshot via
    /// `split_delta` so untouched bold/italic/color/link/`@reference` marks remain intact.
    pub(crate) fn apply_database_cell_preedit_to_snapshot(
        &self,
        snapshot: &mut PageSnapshot,
    ) -> bool {
        let Some(session) = self.database_input.as_ref() else {
            return false;
        };
        let DatabaseInlineTarget::LiveRichCell {
            block_id,
            row_id,
            column_id,
            is_title,
        } = &session.target
        else {
            return false;
        };
        let Some(pre) = session.anchored.input.preedit.as_ref() else {
            return false;
        };
        let Some(root) = snapshot.root.as_mut() else {
            return false;
        };
        let display = session.anchored.input.display_text();
        let rep = pre.replacement.clone();
        let pre_text = pre.text.as_str();

        fn splice_rich(rt: &mut RichText, rep: &Range<usize>, pre_text: &str, display: &str) {
            let delta = if let Ok((mut before, rest)) = split_delta(&rt.delta, rep.start as u64)
                && let Ok((_, after)) =
                    split_delta(&rest, (rep.end.saturating_sub(rep.start)) as u64)
            {
                if !pre_text.is_empty() {
                    before.push(TextDeltaOp::Insert {
                        insert: TextInsert::Text(pre_text.to_string()),
                        format: None,
                    });
                }
                before.extend(after);
                before
            } else if display.is_empty() {
                Vec::new()
            } else {
                vec![TextDeltaOp::Insert {
                    insert: TextInsert::Text(display.to_string()),
                    format: None,
                }]
            };
            *rt = RichText {
                plain: display.to_string(),
                delta,
            };
        }

        fn patch_node(
            node: &mut blocksuite_playground_doc::read::BlockNode,
            block_id: &str,
            row_id: &str,
            column_id: &str,
            is_title: bool,
            rep: &Range<usize>,
            pre_text: &str,
            display: &str,
        ) -> bool {
            if node.id == block_id {
                if let BlockContent::Database(db) = &mut node.content {
                    if is_title {
                        if let Some(row) = db.rows.iter_mut().find(|r| r.row_id == row_id) {
                            splice_rich(&mut row.title, rep, pre_text, display);
                            return true;
                        }
                    } else {
                        let entry = db
                            .cells
                            .entry((row_id.to_string(), column_id.to_string()))
                            .or_insert_with(|| DatabaseCellValue::RichText(RichText::default()));
                        if let DatabaseCellValue::RichText(rt) = entry {
                            splice_rich(rt, rep, pre_text, display);
                        } else {
                            let mut rt = RichText::default();
                            splice_rich(&mut rt, rep, pre_text, display);
                            *entry = DatabaseCellValue::RichText(rt);
                        }
                        return true;
                    }
                }
                return false;
            }
            for child in &mut node.children {
                if patch_node(
                    child, block_id, row_id, column_id, is_title, rep, pre_text, display,
                ) {
                    return true;
                }
            }
            false
        }

        patch_node(
            root, block_id, row_id, column_id, *is_title, &rep, pre_text, &display,
        )
    }

    pub(crate) fn database_local_rect_to_screen(
        &self,
        block_id: &str,
        local_rect: FlowRect,
        scrolls_x: bool,
        window: &Window,
    ) -> Option<FlowRect> {
        let layout = self.flow_layout()?;
        let block = layout.block(block_id)?;
        let scroll_x = if scrolls_x {
            block
                .body
                .code_scroll
                .map_or(0.0, |cs| self.overlays.code_scroll_x_for(block_id, cs))
        } else {
            0.0
        };
        let geom = self.current_page_geometry(f32::from(window.viewport_size().width));
        Some(FlowRect::new(
            geom.column_x + block.x + local_rect.x - scroll_x,
            TOPBAR_HEIGHT + block.y + local_rect.y - self.scroll_y,
            local_rect.w,
            local_rect.h,
        ))
    }

    /// Convert a block-local database rect to screen space and clip horizontally to the visible
    /// bounds of `block_id` (`[column_x + block.x, column_x + block.x + block.body.width]`).
    pub(crate) fn database_clipped_local_rect_to_screen(
        &self,
        block_id: &str,
        local_rect: FlowRect,
        scrolls_x: bool,
        window: &Window,
    ) -> Option<FlowRect> {
        let raw = self.database_local_rect_to_screen(block_id, local_rect, scrolls_x, window)?;
        let layout = self.flow_layout()?;
        let block = layout.block(block_id)?;
        let geom = self.current_page_geometry(f32::from(window.viewport_size().width));
        let (vis_left, vis_right) = if let Some(cs) = block.body.code_scroll {
            (
                geom.column_x + block.x + cs.area.x,
                geom.column_x + block.x + cs.area.right(),
            )
        } else {
            (
                geom.column_x + block.x + 8.0,
                geom.column_x + block.x + (block.body.width - 8.0).max(9.0),
            )
        };
        let left = raw.x.max(vis_left);
        let right = raw.right().min(vis_right);
        (right > left).then(|| FlowRect::new(left, raw.y, right - left, raw.h))
    }

    fn resolve_active_cell_local_rect(
        &self,
        session: &super::DatabaseInlineSession,
    ) -> Option<(FlowRect, bool)> {
        let block_id = session.target.block_id();
        let (target_row, target_col, is_title) = match &session.target {
            DatabaseInlineTarget::LiveRichCell {
                row_id,
                column_id,
                is_title,
                ..
            } => (row_id.as_str(), column_id.as_str(), *is_title),
            DatabaseInlineTarget::ScalarCell {
                row_id, column_id, ..
            } => (row_id.as_str(), column_id.as_str(), false),
            _ => return None,
        };
        if let Some(hit) = self.flow.database_active_cell_rich(block_id)
            && hit.row_id == target_row
            && hit.column_id == target_col
            && let Some(active) = self.flow.database_active_cell_rect(block_id)
        {
            return Some(active);
        }
        let active_cal_day = self
            .flow
            .database_state
            .state_for(block_id)
            .authoring
            .active_cell
            .as_ref()
            .and_then(|ed| ed.calendar_day_index);
        let auth_hits = self.flow.database_authoring_hits(block_id);
        if is_title
            && let Some(h) = auth_hits.iter().find(|h| match &h.kind {
                database::DatabaseAuthoringHitKind::CalendarDragEventStart {
                    row_id,
                    day_index,
                } => row_id == target_row && active_cal_day.is_none_or(|d| d == *day_index),
                _ => false,
            })
        {
            return Some((h.rect, h.scrolls_x));
        }
        if let Some(h) = auth_hits.iter().rev().find(|h| match &h.kind {
            database::DatabaseAuthoringHitKind::EditCell {
                row_id, column_id, ..
            } => row_id == target_row && column_id == target_col,
            _ => false,
        }) {
            return Some((h.rect, h.scrolls_x));
        }
        self.flow.database_active_cell_rect(block_id)
    }

    /// Screen-space box `(rect, font_size)` of the active database inline input (cell or popover
    /// text box), accounting for horizontal table scroll and page vertical scroll.
    pub(crate) fn database_inline_screen_box(&self, w: &Window) -> Option<(FlowRect, f32)> {
        let session = self.database_input.as_ref()?;
        let layout = self.flow_layout()?;
        if session.target.is_popover_field() {
            let (_, overlay) = self.database_popover_overlay(&layout, w)?;
            return Some((overlay.text_input_rect?, TYPOGRAPHY.font_xs_px + 1.0));
        }
        let block_id = session.target.block_id();
        let block = layout.block(block_id)?;
        let (cell_rect, scrolls_x) = self.resolve_active_cell_local_rect(session)?;
        let scroll_x = if scrolls_x {
            block
                .body
                .code_scroll
                .map_or(0.0, |cs| self.overlays.code_scroll_x_for(block_id, cs))
        } else {
            0.0
        };
        let geom = self.current_page_geometry(f32::from(w.viewport_size().width));
        let screen_x = geom.column_x + block.x + cell_rect.x - scroll_x;
        let screen_y = TOPBAR_HEIGHT + block.y + cell_rect.y - self.scroll_y;
        let font_px = if cell_rect.h <= 26.0 {
            TYPOGRAPHY.font_xs_px
        } else {
            TYPOGRAPHY.font_sm_px
        };
        Some((
            FlowRect::new(screen_x, screen_y, cell_rect.w, cell_rect.h),
            font_px,
        ))
    }

    /// Map a screen-space click inside the active database inline input to its UTF-16 offset.
    pub(crate) fn database_inline_character_index_for_point(
        &self,
        p: Point<Pixels>,
        w: &Window,
    ) -> Option<usize> {
        let session = self.database_input.as_ref()?;
        if !session.target.is_popover_field() {
            let block_id = session.target.block_id();
            let target_ids = match &session.target {
                DatabaseInlineTarget::LiveRichCell {
                    row_id, column_id, ..
                } => Some((row_id.as_str(), column_id.as_str())),
                _ => None,
            };
            if let Some((target_row, target_col)) = target_ids
                && let Some(layout) = self.flow_layout()
                && let Some(block) = layout.block(block_id)
                && let Some((_, scrolls_x)) = self.flow.database_active_cell_rect(block_id)
                && let Some(hit) = self.flow.database_active_cell_rich(block_id)
                && hit.row_id == target_row
                && hit.column_id == target_col
            {
                let scroll_x = if scrolls_x {
                    block
                        .body
                        .code_scroll
                        .map_or(0.0, |cs| self.overlays.code_scroll_x_for(block_id, cs))
                } else {
                    0.0
                };
                let geom = self.current_page_geometry(f32::from(w.viewport_size().width));
                let local_x = f32::from(p.x) - geom.column_x - block.x + scroll_x;
                let local_y = f32::from(p.y) - TOPBAR_HEIGHT + self.scroll_y - block.y;
                return hit.rect.contains(local_x, local_y).then(|| {
                    hit.hit_text(local_x, local_y, &session.anchored.input.display_text())
                        .utf16_offset as usize
                });
            }
        }
        let (rect, font_size) = self.database_inline_screen_box(w)?;
        let sx = f32::from(p.x);
        let sy = f32::from(p.y);
        if !rect.contains(sx, sy) {
            return None;
        }
        let display = session.anchored.input.display_text();
        let weight = if matches!(
            session.target,
            DatabaseInlineTarget::LiveRichCell { is_title: true, .. }
        ) {
            500.0
        } else {
            400.0
        };
        let style = InlineStyle::new(
            FONT_SANS,
            font_size,
            weight,
            self.theme.palette().text_primary,
        );
        let inner_w = (rect.w - 16.0).max(1.0);
        let single_line = rect.h <= 34.5;
        let lh = if single_line { rect.h } else { 20.0 };
        let wrap_w = if single_line { f32::INFINITY } else { inner_w };
        let text_top_y = if single_line { rect.y } else { rect.y + 6.0 };
        let laid = layout_inline(
            &display,
            &style,
            wrap_w,
            lh,
            InlineBaseline::Of(&style),
            InlineAlign::Left,
            w,
        );
        let local_x = (sx - (rect.x + 8.0)).max(0.0);
        let target_line = ((sy - text_top_y).max(0.0) / lh).floor() as usize;
        let mut best_off = 0usize;
        let mut best_dist = f32::MAX;
        let mut u16_off = 0usize;
        for ch in display.chars() {
            let (cx, line) = laid.caret(u16_off);
            let dist = (line.abs_diff(target_line) as f32) * 10_000.0 + (cx - local_x).abs();
            if dist < best_dist {
                best_dist = dist;
                best_off = u16_off;
            }
            u16_off += ch.len_utf16();
        }
        let (cx, line) = laid.caret(u16_off);
        let dist = (line.abs_diff(target_line) as f32) * 10_000.0 + (cx - local_x).abs();
        if dist < best_dist {
            best_off = u16_off;
        }
        Some(best_off)
    }

    /// Screen-space IME candidate / caret bounds for the active database inline input.
    pub(crate) fn database_authoring_input_bounds(
        &self,
        r: Range<usize>,
        w: &Window,
    ) -> Option<Bounds<Pixels>> {
        let session = self.database_input.as_ref()?;
        if !session.target.is_popover_field() {
            let block_id = session.target.block_id();
            if let Some(layout) = self.flow_layout()
                && let Some(block) = layout.block(block_id)
                && let Some((_, scrolls_x)) = self.flow.database_active_cell_rect(block_id)
                && let Some(hit) = self.flow.database_active_cell_rich(block_id)
            {
                let scroll_x = if scrolls_x {
                    block
                        .body
                        .code_scroll
                        .map_or(0.0, |cs| self.overlays.code_scroll_x_for(block_id, cs))
                } else {
                    0.0
                };
                let geom = self.current_page_geometry(f32::from(w.viewport_size().width));
                let lh = hit.text.line_height();
                let (cx_off, line) = hit.text.caret(r.start);
                let wx = block.x + hit.text_origin.0 - scroll_x + cx_off;
                let wy = block.y + hit.text_origin.1 + line as f32 * lh;
                let sx = geom.column_x + wx;
                let sy = TOPBAR_HEIGHT + wy - self.scroll_y;
                return Some(FlowRect::new(sx, sy, 2.0, lh).bounds(point(px(0.0), px(0.0))));
            }
        }
        let (rect, font_size) = self.database_inline_screen_box(w)?;
        let display = session.anchored.input.display_text();
        let weight = if matches!(
            session.target,
            DatabaseInlineTarget::LiveRichCell { is_title: true, .. }
        ) {
            500.0
        } else {
            400.0
        };
        let style = InlineStyle::new(
            FONT_SANS,
            font_size,
            weight,
            self.theme.palette().text_primary,
        );
        let inner_w = (rect.w - 16.0).max(1.0);
        let single_line = rect.h <= 34.5;
        let lh = if single_line { rect.h } else { 20.0 };
        let wrap_w = if single_line { f32::INFINITY } else { inner_w };
        let text_top_y = if single_line { rect.y } else { rect.y + 6.0 };
        let laid = layout_inline(
            &display,
            &style,
            wrap_w,
            lh,
            InlineBaseline::Of(&style),
            InlineAlign::Left,
            w,
        );
        let (cx, line) = laid.caret(r.start);
        let caret_x = (rect.x + 8.0 + cx).min(rect.right() - 2.0);
        let caret_y = (text_top_y + line as f32 * lh).min((rect.bottom() - lh).max(rect.y));
        Some(FlowRect::new(caret_x, caret_y, 2.0, lh).bounds(point(px(0.0), px(0.0))))
    }

    /// Position the caret of a newly focused database inline cell at the exact clicked character
    /// index rather than defaulting to `end..end`.
    pub(crate) fn place_database_inline_caret_at_point(
        &mut self,
        p: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .database_input
            .as_ref()
            .is_some_and(|s| !s.target.is_popover_field())
            && let Some(off) = self.database_inline_character_index_for_point(p, window)
        {
            let _ = self.database_authoring_input_edit(window, cx, |a| {
                a.input.select(off..off);
                None
            });
        }
    }

    /// Focus the first visible editable non-checkbox column of `row_id` into the database inline
    /// editor (used after `+ New record` on both title and title-less tables).
    pub(crate) fn focus_database_first_editable_cell(
        &mut self,
        block_id: &str,
        row_id: &str,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(db_data) = self.database_snapshot_data(block_id) else {
            return;
        };
        let ui_state = self.flow.database_state.state_for(block_id);
        let active_view = ui_state
            .active_view_id
            .as_deref()
            .and_then(|id| db_data.views.iter().find(|v| v.id == id))
            .or_else(|| db_data.views.first());
        let first_col = active_view
            .and_then(|v| {
                let title_id = v
                    .header
                    .as_ref()
                    .and_then(|h| h.title_column.as_deref())
                    .filter(|id| !id.is_empty())
                    .or_else(|| {
                        db_data
                            .columns
                            .iter()
                            .find(|c| c.column_type == "title")
                            .map(|c| c.id.as_str())
                    });
                if let Some(tid) = title_id
                    && !v
                        .columns
                        .iter()
                        .any(|c| c.id == tid && c.hide == Some(true))
                {
                    let ty = db_data
                        .columns
                        .iter()
                        .find(|c| c.id == tid)
                        .map_or_else(|| "title".to_string(), |c| c.column_type.clone());
                    if database::is_editable_column_type(&ty) && ty != "checkbox" {
                        return Some((tid.to_string(), ty));
                    }
                }
                for vc in &v.columns {
                    if vc.hide == Some(true) {
                        continue;
                    }
                    if let Some(col) = db_data.columns.iter().find(|c| c.id == vc.id)
                        && database::is_editable_column_type(&col.column_type)
                        && col.column_type != "checkbox"
                    {
                        return Some((col.id.clone(), col.column_type.clone()));
                    }
                }
                None
            })
            .or_else(|| {
                db_data
                    .columns
                    .iter()
                    .find(|c| {
                        database::is_editable_column_type(&c.column_type)
                            && c.column_type != "checkbox"
                    })
                    .map(|c| (c.id.clone(), c.column_type.clone()))
            })
            .or_else(|| {
                db_data
                    .columns
                    .is_empty()
                    .then(|| ("title".to_string(), "title".to_string()))
            });
        let Some((col_id, col_type)) = first_col else {
            return;
        };
        let offset_at = self.utc_offset_resolver();
        let draft = db_data
            .rows
            .iter()
            .find(|r| r.row_id == row_id)
            .and_then(|row| {
                if col_type == "title" {
                    Some(row.title.plain.clone())
                } else {
                    db_data
                        .columns
                        .iter()
                        .find(|c| c.id == col_id)
                        .map(|col| initial_cell_draft(&db_data, row, col, &offset_at))
                }
            })
            .unwrap_or_default();
        let auth = self.flow.database_state.authoring_mut(block_id);
        auth.dismiss_popovers();
        auth.active_cell = Some(database::ActiveCellEditor {
            row_id: row_id.to_string(),
            column_id: col_id,
            col_type,
            draft,
            error: None,
            select_filter: String::new(),
            calendar_day_index: None,
        });
        self.env_rev += 1;
        let mut window = window;
        if let Some(w) = window.as_deref_mut() {
            self.editor_focus.focus(w, cx);
        }
        self.sync_database_authoring_input(window, cx);
    }

    pub(super) fn update_calendar_hover(
        &mut self,
        pos_x: f32,
        pos_y: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let mut hit_target: Option<(String, i64)> = None;
        let mut kanban_target: Option<(String, String)> = None;
        if pos_y >= TOPBAR_HEIGHT
            && let Some(layout) = self.flow_layout()
        {
            let geom = self.current_page_geometry(f32::from(window.viewport_size().width));
            let world_x = pos_x - geom.column_x;
            let world_y = pos_y - TOPBAR_HEIGHT + self.scroll_y;
            for block in &layout.blocks {
                if block.body.kind == crate::block_flow::FlowKind::Database
                    && block.rect().contains(world_x, world_y)
                {
                    let lx = world_x - block.x;
                    let ly = world_y - block.y;
                    let sx = block.body.code_scroll.map_or(0.0, |cs| {
                        self.overlays.code_scroll_x_for(&block.block_id, cs)
                    });
                    for h in self.flow.database_authoring_hits(&block.block_id) {
                        let hx = if h.scrolls_x { lx + sx } else { lx };
                        if !h.rect.contains(hx, ly) {
                            continue;
                        }
                        match &h.kind {
                            database::DatabaseAuthoringHitKind::CalendarDayDropTarget {
                                day_index,
                            } => {
                                hit_target = Some((block.block_id.clone(), *day_index));
                            }
                            database::DatabaseAuthoringHitKind::KanbanLaneDropTarget {
                                bucket_key,
                                ..
                            } => {
                                kanban_target = Some((block.block_id.clone(), bucket_key.clone()));
                            }
                            _ => {}
                        }
                    }
                    break;
                }
            }
        }
        let mut changed = false;
        for (bid, st) in &mut self.flow.database_state.ui_states {
            let desired_day = hit_target
                .as_ref()
                .and_then(|(hb, d)| (hb == bid).then_some(*d));
            if st.calendar_hovered_day != desired_day {
                st.calendar_hovered_day = desired_day;
                changed = true;
            }
            let desired_lane = kanban_target
                .as_ref()
                .and_then(|(hb, k)| (hb == bid).then(|| k.clone()));
            if st.kanban_hovered_lane != desired_lane {
                st.kanban_hovered_lane = desired_lane;
                changed = true;
            }
        }
        if let Some((hb, d)) = hit_target {
            changed |= self
                .flow
                .database_state
                .set_calendar_hovered_day(&hb, Some(d));
        }
        if let Some((hb, k)) = kanban_target {
            changed |= self
                .flow
                .database_state
                .set_kanban_hovered_lane(&hb, Some(k));
        }
        if changed {
            self.env_rev += 1;
            cx.notify();
        }
    }
}
