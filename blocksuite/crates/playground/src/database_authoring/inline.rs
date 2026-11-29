//! Unified `AnchoredInlineInput` session for all `affine:database` text inputs (`title` and
//! `rich-text` live `Y.Text` cells, validated scalar cells, column rename, select filter, and
//! filter value).

use blocksuite_editor::{
    database::{
        ActiveToolbarPanel, ParsedCellInput, filter_op_takes_no_arg,
        normalize_operator_for_column_type, parse_cell_draft,
    },
    inline_input::{AnchoredInlineInput, TextSplice},
};
use blocksuite_playground_doc::read::BlockContent;
use ui::{Context, Window};

use crate::{PlaygroundView, overlays::InlineTargetEnd};

/// Which database text field currently owns the unified [`AnchoredInlineInput`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DatabaseInlineTarget {
    /// Live `Y.Text` cell (`title` or `rich-text`): incremental UTF-16 splice preserving marks
    /// and `@reference` embeds, `Shift+Enter` newline, and 0 CRDT writes on no-op.
    LiveRichCell {
        block_id: String,
        row_id: String,
        column_id: String,
        is_title: bool,
    },
    /// Validated scalar cell (`number`, `date`, `progress`, `link`).
    ScalarCell {
        block_id: String,
        row_id: String,
        column_id: String,
        col_type: String,
        initial: String,
    },
    ColumnRename {
        block_id: String,
        column_id: String,
        initial: String,
    },
    SelectFilter {
        block_id: String,
        row_id: String,
        column_id: String,
    },
    FilterValue {
        block_id: String,
    },
}

impl DatabaseInlineTarget {
    pub(crate) fn block_id(&self) -> &str {
        match self {
            Self::LiveRichCell { block_id, .. }
            | Self::ScalarCell { block_id, .. }
            | Self::ColumnRename { block_id, .. }
            | Self::SelectFilter { block_id, .. }
            | Self::FilterValue { block_id } => block_id,
        }
    }

    pub(crate) fn is_live_rich_cell(&self) -> bool {
        matches!(self, Self::LiveRichCell { .. })
    }

    pub(crate) fn is_popover_field(&self) -> bool {
        matches!(
            self,
            Self::ColumnRename { .. } | Self::SelectFilter { .. } | Self::FilterValue { .. }
        )
    }

    pub(crate) fn same_slot(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::LiveRichCell {
                    block_id: b1,
                    row_id: r1,
                    column_id: c1,
                    is_title: t1,
                },
                Self::LiveRichCell {
                    block_id: b2,
                    row_id: r2,
                    column_id: c2,
                    is_title: t2,
                },
            ) => b1 == b2 && r1 == r2 && c1 == c2 && t1 == t2,
            (
                Self::ScalarCell {
                    block_id: b1,
                    row_id: r1,
                    column_id: c1,
                    col_type: ty1,
                    ..
                },
                Self::ScalarCell {
                    block_id: b2,
                    row_id: r2,
                    column_id: c2,
                    col_type: ty2,
                    ..
                },
            ) => b1 == b2 && r1 == r2 && c1 == c2 && ty1 == ty2,
            (
                Self::ColumnRename {
                    block_id: b1,
                    column_id: c1,
                    ..
                },
                Self::ColumnRename {
                    block_id: b2,
                    column_id: c2,
                    ..
                },
            ) => b1 == b2 && c1 == c2,
            (
                Self::SelectFilter {
                    block_id: b1,
                    row_id: r1,
                    column_id: c1,
                },
                Self::SelectFilter {
                    block_id: b2,
                    row_id: r2,
                    column_id: c2,
                },
            ) => b1 == b2 && r1 == r2 && c1 == c2,
            (Self::FilterValue { block_id: b1 }, Self::FilterValue { block_id: b2 }) => b1 == b2,
            _ => false,
        }
    }
}

/// Active inline editing session for a database cell or popover text field, backed directly by
/// [`AnchoredInlineInput`].
#[derive(Clone, Debug)]
pub(crate) struct DatabaseInlineSession {
    pub(crate) target: DatabaseInlineTarget,
    pub(crate) anchored: AnchoredInlineInput,
    pub(crate) dirty: bool,
}

impl PlaygroundView {
    /// Mutate the transient desktop authoring state for `block_id`, synchronize unified inline
    /// input state, and schedule a repaint.
    pub fn update_database_authoring(
        &mut self,
        block_id: &str,
        f: impl FnOnce(&mut blocksuite_editor::database::DatabaseAuthoringState),
        cx: &mut Context<Self>,
    ) {
        f(self.flow.database_state.authoring_mut(block_id));
        self.sync_database_authoring_input(None, cx);
        self.env_rev += 1;
        cx.notify();
    }

    /// Set the horizontal scroll offset of a wide `affine:database` block.
    pub fn scroll_database_x(&mut self, block_id: &str, scroll_x: f32, cx: &mut Context<Self>) {
        self.overlays.set_code_scroll_x(block_id, scroll_x);
        self.env_rev += 1;
        cx.notify();
    }

    /// Whether any active inline target (`table_cell` or `database_input`) is currently in an
    /// active IME composition preedit.
    pub(crate) fn has_inline_preedit(&self) -> bool {
        self.table_cell
            .as_ref()
            .is_some_and(|c| c.input.composing())
            || self
                .database_input
                .as_ref()
                .is_some_and(|d| d.anchored.input.composing())
    }

    /// Whether any active inline target (`table_cell` or `database_input`) has a live IME preedit
    /// patched into `snapshot`.
    pub(crate) fn apply_inline_preedit_to_snapshot(
        &self,
        snapshot: &mut blocksuite_playground_doc::read::PageSnapshot,
    ) -> bool {
        (self
            .table_cell
            .as_ref()
            .is_some_and(|c| c.input.composing())
            && self.apply_table_cell_preedit_to_snapshot(snapshot))
            || (self
                .database_input
                .as_ref()
                .is_some_and(|d| d.anchored.input.composing())
                && self.apply_database_cell_preedit_to_snapshot(snapshot))
    }

    /// Block id of whichever `affine:database` block currently has an open authoring popover or
    /// active inline editor.
    pub(crate) fn active_database_authoring_block(&self) -> Option<String> {
        if self.is_database_write_readonly() {
            return None;
        }
        if let Some(session) = &self.database_input {
            return Some(session.target.block_id().to_string());
        }
        for (block_id, st) in &self.flow.database_state.ui_states {
            let a = &st.authoring;
            if a.column_menu.is_some() || a.active_cell.is_some() || a.toolbar_panel.is_some() {
                return Some(block_id.clone());
            }
        }
        None
    }

    pub(super) fn desired_database_inline_target(
        &self,
    ) -> Option<(DatabaseInlineTarget, String, bool)> {
        if self.is_database_write_readonly() {
            return None;
        }
        for (block_id, st) in &self.flow.database_state.ui_states {
            let a = &st.authoring;
            if let Some(menu) = &a.column_menu {
                return Some((
                    DatabaseInlineTarget::ColumnRename {
                        block_id: block_id.clone(),
                        column_id: menu.column_id.clone(),
                        initial: menu.rename_draft.clone(),
                    },
                    menu.rename_draft.clone(),
                    false,
                ));
            }
            if let Some(ed) = &a.active_cell {
                if matches!(ed.col_type.as_str(), "select" | "multi-select") {
                    return Some((
                        DatabaseInlineTarget::SelectFilter {
                            block_id: block_id.clone(),
                            row_id: ed.row_id.clone(),
                            column_id: ed.column_id.clone(),
                        },
                        ed.select_filter.clone(),
                        false,
                    ));
                }
                if matches!(ed.col_type.as_str(), "title" | "rich-text") {
                    return Some((
                        DatabaseInlineTarget::LiveRichCell {
                            block_id: block_id.clone(),
                            row_id: ed.row_id.clone(),
                            column_id: ed.column_id.clone(),
                            is_title: ed.col_type == "title",
                        },
                        ed.draft.clone(),
                        true,
                    ));
                }
                return Some((
                    DatabaseInlineTarget::ScalarCell {
                        block_id: block_id.clone(),
                        row_id: ed.row_id.clone(),
                        column_id: ed.column_id.clone(),
                        col_type: ed.col_type.clone(),
                        initial: ed.draft.clone(),
                    },
                    ed.draft.clone(),
                    false,
                ));
            }
            if a.toolbar_panel == Some(ActiveToolbarPanel::Filter) {
                let col_type = self
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.block(block_id))
                    .and_then(|b| match &b.content {
                        BlockContent::Database(db) => db
                            .columns
                            .iter()
                            .find(|c| c.id == a.filter_draft.column_id)
                            .map(|c| c.column_type.as_str()),
                        _ => None,
                    })
                    .unwrap_or("title");
                let op = normalize_operator_for_column_type(
                    col_type,
                    &a.filter_draft.function,
                    &a.filter_draft.value,
                );
                if !filter_op_takes_no_arg(&op) {
                    return Some((
                        DatabaseInlineTarget::FilterValue {
                            block_id: block_id.clone(),
                        },
                        a.filter_draft.value.clone(),
                        false,
                    ));
                }
            }
        }
        None
    }

    /// Synchronize `self.database_input` with the active database authoring state and notify
    /// platform IME/text-input listeners whenever the active target opens, switches, or closes.
    pub(crate) fn sync_database_authoring_input(
        &mut self,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let desired = self.desired_database_inline_target();
        let changed = match (&self.database_input, desired) {
            (Some(cur), Some((target, text, _))) if cur.target.same_slot(&target) => {
                if !target.is_live_rich_cell()
                    && !cur.anchored.input.composing()
                    && cur.anchored.input.text != text
                    && let Some(cur_mut) = self.database_input.as_mut()
                {
                    cur_mut.anchored =
                        AnchoredInlineInput::new(text, cur_mut.anchored.input.multiline);
                    true
                } else {
                    false
                }
            }
            (_, Some((target, text, multiline))) => {
                if self.editor.selection.is_some() || !self.editor.block_selection.is_empty() {
                    if let Some(w) = window.as_deref_mut() {
                        self.clear_body_selection(w, cx);
                    } else {
                        self.editor.selection = None;
                        self.editor.block_selection.clear();
                    }
                }
                let mut anchored = AnchoredInlineInput::new(text, multiline);
                if let DatabaseInlineTarget::LiveRichCell {
                    ref block_id,
                    ref row_id,
                    ref column_id,
                    is_title,
                } = target
                    && let Some(page) = self.page()
                {
                    anchored.update_anchors(|off| {
                        page.encode_database_cell_relative_position(
                            block_id, row_id, column_id, is_title, off as u64,
                        )
                        .ok()
                        .flatten()
                    });
                }
                self.database_input = Some(DatabaseInlineSession {
                    target,
                    anchored,
                    dirty: false,
                });
                true
            }
            (Some(_), None) => {
                self.database_input = None;
                true
            }
            (None, None) => false,
        };
        if changed {
            self.reset_caret_blink(cx);
            if let Some(w) = window {
                if self.database_input.is_some() {
                    w.request_virtual_keyboard();
                }
                w.notify_text_input_changed(&self.editor_focus);
                w.notify_text_selection_changed(&self.editor_focus);
            }
            cx.notify();
        }
    }

    /// Apply a pure buffer mutation `f` to the active database inline [`AnchoredInlineInput`].
    /// For `LiveRichCell`, any returned [`TextSplice`] is immediately spliced into the live
    /// `Y.Text` (preserving all untouched formatting marks and `@reference` embeds).
    pub(crate) fn database_authoring_input_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut AnchoredInlineInput) -> Option<TextSplice>,
    ) -> bool {
        let Some(session) = self.database_input.as_mut() else {
            return false;
        };
        let splice = f(&mut session.anchored);
        let display = session.anchored.input.display_text();
        let committed = session.anchored.input.text.clone();
        let target = session.target.clone();
        if splice.is_some() {
            session.dirty = true;
        }

        match &target {
            DatabaseInlineTarget::LiveRichCell {
                block_id,
                row_id,
                column_id,
                is_title,
            } => {
                let mut pending_sync: Option<Option<Vec<u8>>> = None;
                if let Some((start, del, insert)) = splice {
                    let now_ms = self.now_ms(cx) as u64;
                    let before_sv = self.page().and_then(|p| p.encode_state_vector_v1().ok());
                    let mutated = if let Ok(page) = self.page_mut() {
                        let res = if *is_title {
                            page.splice_database_row_title(
                                block_id,
                                row_id,
                                start as u64,
                                del as u64,
                                &insert,
                                now_ms,
                            )
                        } else {
                            page.splice_database_cell_text(
                                block_id,
                                row_id,
                                column_id,
                                start as u64,
                                del as u64,
                                &insert,
                                now_ms,
                            )
                        };
                        res.ok().flatten().is_some()
                    } else {
                        false
                    };
                    if mutated {
                        pending_sync = Some(before_sv);
                    }
                }
                if let Some(session) = self.database_input.as_mut()
                    && let Some(page) = self
                        .page_id
                        .as_deref()
                        .and_then(|id| self.state.workspace.page(id))
                {
                    session.anchored.update_anchors(|off| {
                        page.encode_database_cell_relative_position(
                            block_id, row_id, column_id, *is_title, off as u64,
                        )
                        .ok()
                        .flatten()
                    });
                }
                if let Some(before_sv) = pending_sync {
                    self.sync_after_database_mutation(before_sv, cx);
                }
                let auth = self.flow.database_state.authoring_mut(block_id);
                if let Some(ed) = auth.active_cell.as_mut() {
                    ed.draft = display;
                    ed.error = None;
                }
            }
            DatabaseInlineTarget::ScalarCell {
                block_id, initial, ..
            } => {
                if let Some(session) = self.database_input.as_mut() {
                    session.dirty = committed != *initial;
                }
                let auth = self.flow.database_state.authoring_mut(block_id);
                if let Some(ed) = auth.active_cell.as_mut() {
                    ed.draft = display;
                    ed.error = None;
                }
            }
            DatabaseInlineTarget::ColumnRename {
                block_id, initial, ..
            } => {
                if let Some(session) = self.database_input.as_mut() {
                    session.dirty = committed != *initial;
                }
                let auth = self.flow.database_state.authoring_mut(block_id);
                if let Some(menu) = auth.column_menu.as_mut() {
                    menu.rename_draft = display;
                }
            }
            DatabaseInlineTarget::SelectFilter { block_id, .. } => {
                let auth = self.flow.database_state.authoring_mut(block_id);
                if let Some(ed) = auth.active_cell.as_mut() {
                    ed.select_filter = display;
                }
            }
            DatabaseInlineTarget::FilterValue { block_id } => {
                let auth = self.flow.database_state.authoring_mut(block_id);
                auth.filter_draft.value = display;
            }
        }

        self.reset_caret_blink(cx);
        self.env_rev += 1;
        window.notify_text_input_changed(&self.editor_focus);
        window.notify_text_selection_changed(&self.editor_focus);
        cx.notify();
        true
    }

    /// Exit any active database inline editing target cleanly (called from
    /// `PlaygroundView::finish_inline_targets`).
    ///
    /// - `CommitPreedit`: commits any in-flight IME preedit; commits dirty `ScalarCell` drafts
    ///   (writing 0 CRDT updates when `!dirty`); closes `active_cell` and popover fields.
    /// - `DiscardPreedit`: cancels preedit and closes without writing any CRDT updates.
    pub(crate) fn finish_database_inline_session(
        &mut self,
        end: InlineTargetEnd,
        cx: Option<&mut Context<Self>>,
    ) -> bool {
        let Some(mut session) = self.database_input.take() else {
            return false;
        };
        let block_id = session.target.block_id().to_string();
        if end == InlineTargetEnd::DiscardPreedit {
            session.anchored.input.cancel_preedit();
            if !self.is_database_write_readonly() {
                let now_ms = cx.as_ref().map(|c| self.now_ms(c) as u64).unwrap_or(0);
                let offset_at = self.utc_offset_resolver();
                match &session.target {
                    DatabaseInlineTarget::ScalarCell {
                        block_id,
                        row_id,
                        column_id,
                        col_type,
                        initial,
                    } => {
                        let final_text = session.anchored.input.text();
                        if final_text != initial.as_str()
                            && let Ok(ParsedCellInput::Cell(spec)) =
                                parse_cell_draft(col_type, final_text, &offset_at)
                        {
                            let before_sv =
                                self.page().and_then(|p| p.encode_state_vector_v1().ok());
                            let mutated = if let Ok(page) = self.page_mut() {
                                page.set_database_cell_value(
                                    block_id, row_id, column_id, spec, now_ms,
                                )
                                .ok()
                                .flatten()
                                .is_some()
                            } else {
                                false
                            };
                            if mutated && let Some(cx_ref) = cx {
                                self.sync_after_database_mutation(before_sv, cx_ref);
                            } else if mutated {
                                self.refresh_document();
                            }
                        }
                    }
                    DatabaseInlineTarget::ColumnRename {
                        block_id,
                        column_id,
                        initial,
                    } => {
                        let trimmed = session.anchored.input.text().trim();
                        if !trimmed.is_empty() && trimmed != initial.as_str() {
                            let before_sv =
                                self.page().and_then(|p| p.encode_state_vector_v1().ok());
                            let mutated = if let Ok(page) = self.page_mut() {
                                page.rename_database_column(block_id, column_id, trimmed, now_ms)
                                    .ok()
                                    .flatten()
                                    .is_some()
                            } else {
                                false
                            };
                            if mutated && let Some(cx_ref) = cx {
                                self.sync_after_database_mutation(before_sv, cx_ref);
                            } else if mutated {
                                self.refresh_document();
                            }
                        }
                    }
                    _ => {}
                }
            }
        } else if end == InlineTargetEnd::CommitPreedit {
            let unmark_splice = session.anchored.input.unmark();
            if unmark_splice.is_some() {
                session.dirty = true;
            }
            let now_ms = cx.as_ref().map(|c| self.now_ms(c) as u64).unwrap_or(0);
            let offset_at = self.utc_offset_resolver();
            match &session.target {
                DatabaseInlineTarget::LiveRichCell {
                    block_id,
                    row_id,
                    column_id,
                    is_title,
                } => {
                    if let Some((start, del, insert)) = unmark_splice {
                        let before_sv = self.page().and_then(|p| p.encode_state_vector_v1().ok());
                        let mutated = if let Ok(page) = self.page_mut() {
                            let res = if *is_title {
                                page.splice_database_row_title(
                                    block_id,
                                    row_id,
                                    start as u64,
                                    del as u64,
                                    &insert,
                                    now_ms,
                                )
                            } else {
                                page.splice_database_cell_text(
                                    block_id,
                                    row_id,
                                    column_id,
                                    start as u64,
                                    del as u64,
                                    &insert,
                                    now_ms,
                                )
                            };
                            res.ok().flatten().is_some()
                        } else {
                            false
                        };
                        if mutated && let Some(cx_ref) = cx {
                            self.sync_after_database_mutation(before_sv, cx_ref);
                        } else if mutated {
                            self.refresh_document();
                        }
                    }
                }
                DatabaseInlineTarget::ScalarCell {
                    block_id,
                    row_id,
                    column_id,
                    col_type,
                    initial,
                } => {
                    let final_text = session.anchored.input.text();
                    if (session.dirty || final_text != initial.as_str())
                        && let Ok(ParsedCellInput::Cell(spec)) =
                            parse_cell_draft(col_type, final_text, &offset_at)
                    {
                        let before_sv = self.page().and_then(|p| p.encode_state_vector_v1().ok());
                        let mutated = if let Ok(page) = self.page_mut() {
                            page.set_database_cell_value(block_id, row_id, column_id, spec, now_ms)
                                .ok()
                                .flatten()
                                .is_some()
                        } else {
                            false
                        };
                        if mutated && let Some(cx_ref) = cx {
                            self.sync_after_database_mutation(before_sv, cx_ref);
                        } else if mutated {
                            self.refresh_document();
                        }
                    }
                }
                DatabaseInlineTarget::ColumnRename {
                    block_id,
                    column_id,
                    initial,
                } => {
                    let trimmed = session.anchored.input.text().trim();
                    if !self.is_database_write_readonly()
                        && !trimmed.is_empty()
                        && trimmed != initial.as_str()
                    {
                        let before_sv = self.page().and_then(|p| p.encode_state_vector_v1().ok());
                        let mutated = if let Ok(page) = self.page_mut() {
                            page.rename_database_column(block_id, column_id, trimmed, now_ms)
                                .ok()
                                .flatten()
                                .is_some()
                        } else {
                            false
                        };
                        if mutated && let Some(cx_ref) = cx {
                            self.sync_after_database_mutation(before_sv, cx_ref);
                        } else if mutated {
                            self.refresh_document();
                        }
                    }
                }
                _ => {}
            }
        }
        self.flow
            .database_state
            .authoring_mut(&block_id)
            .dismiss_popovers();
        self.env_rev += 1;
        true
    }
}
