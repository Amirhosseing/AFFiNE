//! Keyboard navigation, control-key routing, and snapshot reconciliation for
//! [`PlaygroundView`]'s database authoring controller.

use blocksuite_editor::database::{self, DatabaseAuthoringKey};
use blocksuite_playground_doc::read::{BlockContent, DatabaseCellValue};
use ui::{Context, KeyDownEvent, Window};

use crate::PlaygroundView;

use super::inline::DatabaseInlineTarget;

impl PlaygroundView {
    /// Route control/navigation keys to an active database authoring input. Printable text and
    /// CJK IME composition enter exclusively via [`ui::EntityInputHandler`]. `Cmd/Ctrl+Z` /
    /// `Shift+Cmd/Ctrl+Z` dismiss popovers and pass through to native Undo/Redo.
    pub(crate) fn database_authoring_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(block_id) = self.active_database_authoring_block() else {
            return false;
        };
        let m = event.keystroke.modifiers;
        let cmd = m.secondary(cx);
        let key = event.keystroke.key.as_str();
        if cmd && matches!(key, "z" | "y") {
            self.finish_inline_targets(
                crate::overlays::InlineTargetEnd::DiscardPreedit,
                Some(window),
                Some(cx),
            );
            let _ = self.flow.database_state.close_more_views(&block_id);
            self.flow
                .database_state
                .authoring_mut(&block_id)
                .dismiss_popovers();
            return false;
        }
        if self
            .database_input
            .as_ref()
            .is_some_and(|d| d.anchored.input.composing())
        {
            if key == "escape" {
                let _ = self.database_authoring_input_edit(window, cx, |a| {
                    a.input.cancel_preedit();
                    None
                });
                return true;
            }
            return false;
        }
        if key == "enter"
            && m.shift
            && self
                .database_input
                .as_ref()
                .is_some_and(|d| d.anchored.input.multiline)
        {
            return self.database_authoring_input_edit(window, cx, |a| a.input.replace(None, "\n"));
        }
        if cmd && key == "a" {
            return self.database_authoring_input_edit(window, cx, |a| {
                a.input.select_all();
                None
            });
        }
        if matches!(
            key,
            "backspace" | "delete" | "left" | "right" | "home" | "end" | "up" | "down"
        ) {
            if self.database_input.is_some() {
                return self.database_authoring_input_edit(window, cx, |a| {
                    a.input.key(key, m.shift, cmd).flatten()
                });
            }
            return false;
        }
        let mapped = match key {
            "enter" => Some(DatabaseAuthoringKey::Enter),
            "escape" => Some(DatabaseAuthoringKey::Escape),
            "tab" if m.shift => Some(DatabaseAuthoringKey::ShiftTab),
            "tab" => Some(DatabaseAuthoringKey::Tab),
            _ => None,
        };
        let Some(auth_key) = mapped else {
            return false;
        };
        if auth_key == DatabaseAuthoringKey::Escape
            && self.flow.database_state.close_more_views(&block_id)
        {
            cx.notify();
            return true;
        }
        if self.database_input.as_ref().is_some_and(|d| {
            matches!(
                d.target,
                DatabaseInlineTarget::LiveRichCell { .. }
                    | DatabaseInlineTarget::RecordTitle { .. }
            )
        }) && matches!(
            auth_key,
            DatabaseAuthoringKey::Enter | DatabaseAuthoringKey::Escape
        ) {
            let end = if auth_key == DatabaseAuthoringKey::Enter {
                crate::overlays::InlineTargetEnd::CommitPreedit
            } else {
                crate::overlays::InlineTargetEnd::DiscardPreedit
            };
            self.finish_inline_targets(end, Some(window), Some(cx));
            return true;
        }
        let handled = self.dispatch_database_authoring_key(&block_id, auth_key, cx);
        if handled {
            self.sync_database_authoring_input(Some(window), cx);
        }
        handled
    }

    fn dispatch_database_authoring_key(
        &mut self,
        block_id: &str,
        key: DatabaseAuthoringKey,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(db_data) = self.database_snapshot_data(block_id) else {
            return false;
        };
        let now_ms = self.now_ms(cx) as u64;
        let offset_at = self.utc_offset_resolver();
        let before_sv = self.page().and_then(|p| p.encode_state_vector_v1().ok());
        let outcome = {
            let Some(page) = self
                .page_id
                .as_deref()
                .and_then(|id| self.state.workspace.page_mut(id))
            else {
                return false;
            };
            let _ = page.stop_capturing();
            let res = database::handle_authoring_key(
                page,
                &mut self.flow.database_state,
                block_id,
                &db_data,
                &self.page_titles,
                key,
                &offset_at,
                now_ms,
            );
            let _ = page.stop_capturing();
            res
        };
        match outcome {
            Ok(res) if res.handled => {
                if res.doc_mutated {
                    self.sync_after_database_mutation(before_sv, cx);
                } else {
                    cx.notify();
                }
                true
            }
            _ => false,
        }
    }

    /// Reconcile open database authoring popovers and `self.database_input` after a snapshot
    /// refresh (Undo/Redo or remote collaborator edit).
    pub(crate) fn sync_database_authoring_from_snapshot(&mut self) {
        let states = self.flow.database_state.states();
        let block_ids: Vec<String> = states.map(|(id, _)| id.clone()).collect();
        for bid in block_ids {
            let db_opt = self
                .snapshot
                .as_ref()
                .and_then(|s| s.block(&bid))
                .and_then(|n| match &n.content {
                    BlockContent::Database(db) => Some(db.clone()),
                    _ => None,
                });
            let Some(db) = db_opt else {
                let a = self.flow.database_state.authoring_mut(&bid);
                a.dismiss_popovers();
                a.calendar_drag = None;
                a.kanban_drag = None;
                a.column_resize = None;
                a.progress_preview = None;
                continue;
            };
            let a = self.flow.database_state.authoring_mut(&bid);
            if let Some(cm) = &a.column_menu
                && cm.column_id != "title"
                && !db.columns.iter().any(|c| c.id == cm.column_id)
            {
                a.column_menu = None;
            }
            if let Some(ed) = &a.active_cell {
                let row_ok = db.rows.iter().any(|r| r.row_id == ed.row_id);
                let col_ok = ed.col_type == "title"
                    || db
                        .columns
                        .iter()
                        .any(|c| c.id == ed.column_id && c.column_type == ed.col_type);
                if !row_ok || !col_ok {
                    a.active_cell = None;
                }
            }
        }

        let Some(mut session) = self.database_input.take() else {
            return;
        };
        if !self
            .desired_database_inline_target()
            .is_some_and(|(desired, _, _)| session.target.same_slot(&desired))
        {
            // The layout of the session's block can show the preedit of the session.
            self.flow
                .database_state
                .mark_dirty(session.target.block_id());
            return;
        }
        if let Some((block_id, row_id, column_id, is_title)) = session.target.live_text() {
            let latest = self
                .database_snapshot_data(block_id)
                .and_then(|db| {
                    let row = db.rows.iter().find(|r| r.row_id == row_id)?;
                    if is_title {
                        Some(row.title.plain.clone())
                    } else {
                        match db.cells.get(&(row_id.to_string(), column_id.to_string())) {
                            Some(DatabaseCellValue::RichText(rt)) => Some(rt.plain.clone()),
                            Some(DatabaseCellValue::Text(s)) => Some(s.clone()),
                            _ => Some(String::new()),
                        }
                    }
                })
                .unwrap_or_default();
            session.anchored.reconcile_from_text(latest.clone(), |pos| {
                self.page()
                    .and_then(|p| {
                        p.resolve_database_cell_relative_position(
                            block_id, row_id, column_id, is_title, pos,
                        )
                        .ok()
                        .flatten()
                    })
                    .map(|off| off as usize)
            });
            if let Some(page) = self.page() {
                session.anchored.update_anchors(|off| {
                    page.encode_database_cell_relative_position(
                        block_id, row_id, column_id, is_title, off as u64,
                    )
                    .ok()
                    .flatten()
                });
            }
            if matches!(session.target, DatabaseInlineTarget::LiveRichCell { .. })
                && let Some(ed) = self
                    .flow
                    .database_state
                    .authoring_mut(block_id)
                    .active_cell
                    .as_mut()
            {
                ed.draft = latest;
            }
        }
        self.database_input = Some(session);
    }
}
