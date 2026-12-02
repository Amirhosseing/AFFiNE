//! Desktop pointer move and release handling for active `affine:database` drags (column resize,
//! progress scrub, calendar reschedule and resize, and row, column, and card reorder).

use blocksuite_editor::database::{
    self, CalendarDragState, ColumnResizePreview, DatabaseAuthoringHitKind, ProgressScrubPreview,
};
use ui::{Context, MouseButton, MouseMoveEvent, Window};

use super::{DatabaseDragState, snapshot_database};
use crate::PlaygroundView;

impl PlaygroundView {
    pub(crate) fn scroll_database_panel(
        &mut self,
        dy: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(block_id) = self.active_database_authoring_block() else {
            return false;
        };
        let state = self.flow.database_state.state_for(&block_id);
        let Some(panel) = state.authoring.toolbar_panel else {
            return self.scroll_open_select_popover(dy, cx);
        };
        if panel == database::ActiveToolbarPanel::Filter {
            return false;
        }
        let snap = self.snapshot.clone();
        let Some(db) = snap
            .as_deref()
            .and_then(|s| snapshot_database(s, &block_id))
        else {
            return false;
        };
        let max = (36.0 + 28.0 * database::panel_row_count(db.columns.len(), panel) as f32
            - height)
            .max(0.0);
        let auth = self.flow.database_state.authoring_mut(&block_id);
        let mut axis = blocksuite_editor::scroll::ScrollAxis::new(auth.toolbar_scroll_y, max);
        if axis.apply(dy) {
            auth.toolbar_scroll_y = axis.offset;
            cx.notify();
            return true;
        }
        false
    }

    /// Continue an active database column resize, progress scrub, or calendar reschedule drag,
    /// or update desktop Calendar day-cell hover (`+` button visibility) when idle.
    pub(crate) fn database_authoring_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pos_x = f32::from(event.position.x);
        let pos_y = f32::from(event.position.y);
        if self.is_database_write_readonly() {
            self.database_drag = None;
            self.update_database_hover(Some((pos_x, pos_y)), window, cx);
            return false;
        }
        let Some(drag) = self.database_drag.clone() else {
            self.update_database_hover(Some((pos_x, pos_y)), window, cx);
            return false;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            return self.database_authoring_mouse_up(window, cx);
        }
        match drag {
            DatabaseDragState::ColumnResize {
                block_id,
                column_id,
                start_x,
                start_width,
            } => {
                let Some((local_x, _)) =
                    self.database_block_local_coords(&block_id, pos_x, pos_y, window)
                else {
                    return true;
                };
                let scroll_x = self
                    .flow_layout()
                    .and_then(|l| l.block(&block_id).and_then(|b| b.body.code_scroll))
                    .map_or(0.0, |cs| self.overlays.code_scroll_x_for(&block_id, cs));
                let frozen = self.flow.database_authoring_hits(&block_id).iter().any(|hit| {
                    !hit.scrolls_x && matches!(&hit.kind,
                        DatabaseAuthoringHitKind::ResizeColumnHandle { column_id: id, .. } if *id == column_id)
                });
                let cur_x = if frozen { local_x } else { local_x + scroll_x };
                let next_w = (start_width + (cur_x - start_x)).max(65.0).round() as i32;
                self.flow
                    .database_state
                    .authoring_mut(&block_id)
                    .column_resize = Some(ColumnResizePreview {
                    column_id,
                    preview_width_px: next_w,
                });
                cx.notify();
                true
            }
            DatabaseDragState::ProgressScrub {
                block_id,
                row_id,
                column_id,
                bar_x,
                bar_w,
                scrolls_x,
            } => {
                let Some((local_x, _)) =
                    self.database_block_local_coords(&block_id, pos_x, pos_y, window)
                else {
                    return true;
                };
                let scroll_x = if scrolls_x {
                    self.flow_layout()
                        .and_then(|l| l.block(&block_id).and_then(|b| b.body.code_scroll))
                        .map_or(0.0, |cs| self.overlays.code_scroll_x_for(&block_id, cs))
                } else {
                    0.0
                };
                let x = if self.database_record_sheet.is_some() {
                    pos_x
                } else {
                    local_x + scroll_x
                };
                let value = database::progress_from_bar_x(x, bar_x, bar_w);
                self.flow
                    .database_state
                    .authoring_mut(&block_id)
                    .progress_preview = Some(ProgressScrubPreview {
                    row_id,
                    column_id,
                    value,
                });
                cx.notify();
                true
            }
            DatabaseDragState::CalendarReschedule {
                block_id,
                row_id,
                origin_day,
                target_day,
                grab_day_offset,
                source_chip_rect,
                grab_offset_x,
                grab_offset_y,
                start_screen,
                event_title,
                promoted,
                ..
            } => {
                if !promoted && (pos_x - start_screen.0).hypot(pos_y - start_screen.1) < 4.0 {
                    self.database_drag = Some(DatabaseDragState::CalendarReschedule {
                        block_id,
                        row_id,
                        origin_day,
                        target_day,
                        grab_day_offset,
                        source_chip_rect,
                        grab_offset_x,
                        grab_offset_y,
                        pointer_screen: (pos_x, pos_y),
                        start_screen,
                        event_title,
                        promoted: false,
                    });
                    return false;
                }
                if !promoted {
                    self.finish_inline_targets(
                        crate::overlays::InlineTargetEnd::DiscardPreedit,
                        Some(window),
                        Some(cx),
                    );
                    self.flow
                        .database_state
                        .authoring_mut(&block_id)
                        .dismiss_popovers();
                }
                let Some((local_x, local_y)) =
                    self.database_block_local_coords(&block_id, pos_x, pos_y, window)
                else {
                    return true;
                };
                let hovered_day = self
                    .flow
                    .database_authoring_hits(&block_id)
                    .iter()
                    .find_map(|h| match h.kind {
                        DatabaseAuthoringHitKind::CalendarDayDropTarget { day_index }
                            if h.rect.contains(local_x, local_y) =>
                        {
                            Some(day_index)
                        }
                        _ => None,
                    });
                let next_day = hovered_day.map_or(target_day, |day| day - grab_day_offset);
                self.database_drag = Some(DatabaseDragState::CalendarReschedule {
                    block_id: block_id.clone(),
                    row_id: row_id.clone(),
                    origin_day,
                    target_day: next_day,
                    grab_day_offset,
                    source_chip_rect,
                    grab_offset_x,
                    grab_offset_y,
                    pointer_screen: (pos_x, pos_y),
                    start_screen,
                    event_title,
                    promoted: true,
                });
                if !promoted || next_day != target_day {
                    self.flow
                        .database_state
                        .authoring_mut(&block_id)
                        .calendar_resize_end = None;
                    self.flow
                        .database_state
                        .authoring_mut(&block_id)
                        .calendar_drag = Some(CalendarDragState {
                        row_id,
                        origin_day,
                        target_day: next_day,
                    });
                }
                cx.notify();
                true
            }
            drag @ DatabaseDragState::KanbanMoveCard { .. } => {
                self.update_kanban_card_drag(drag, pos_x, pos_y, window, cx)
            }
            drag @ DatabaseDragState::TableRowReorder { .. } => {
                self.update_table_row_drag(drag, pos_x, pos_y, window, cx)
            }
            drag @ DatabaseDragState::CalendarResize { .. } => {
                self.update_calendar_resize_drag(drag, pos_x, pos_y, window, cx)
            }
            drag @ DatabaseDragState::TableColumnReorder { .. } => {
                self.update_table_column_drag(drag, pos_x, pos_y, window, cx)
            }
        }
    }

    /// Commit any active database drag on pointer release in a single CRDT undo step.
    pub(crate) fn database_authoring_mouse_up(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(drag) = self.database_drag.take() else {
            return false;
        };
        if self.is_database_write_readonly() {
            self.dismiss_all_database_authoring(None, cx);
            return false;
        }
        let now_ms = self.now_ms(cx) as u64;
        match drag {
            DatabaseDragState::ColumnResize {
                block_id,
                column_id,
                ..
            } => self.commit_column_resize_drag(block_id, column_id, now_ms, cx),
            DatabaseDragState::ProgressScrub { block_id, .. } => {
                self.commit_progress_scrub_drag(block_id, now_ms, cx)
            }
            drag @ DatabaseDragState::CalendarReschedule { .. } => {
                self.commit_calendar_reschedule_drag(drag, now_ms, window, cx)
            }
            drag @ DatabaseDragState::KanbanMoveCard { .. } => {
                self.commit_kanban_card_drag(drag, now_ms, window, cx)
            }
            drag @ DatabaseDragState::TableRowReorder { .. } => {
                self.commit_table_row_drag(drag, now_ms, cx)
            }
            drag @ DatabaseDragState::CalendarResize { .. } => {
                self.commit_calendar_resize_drag(drag, now_ms, cx)
            }
            drag @ DatabaseDragState::TableColumnReorder { .. } => {
                self.commit_table_column_drag(drag, now_ms, window, cx)
            }
        }
    }
}
