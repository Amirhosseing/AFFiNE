//! In-place live `prop:caption` editing glue for all captioned blocks on [`PlaygroundView`].

use std::{ops::Range, rc::Rc};

use blocksuite_editor::{
    block_flow::{CaptionDraft, FlowLayout, FlowRect, PAGE_SURFACE_ID, PageViewport},
    edgeless::{NOTE_CARD_PADDING, SpatialItemKind},
    inline_input::{TextSplice, utf16_len, utf16_to_byte},
    overlays::{
        InlineCaptionEditor, OverlayScreenTransform, TableCellDragMode, block_caption_text,
        find_parent,
    },
};
use blocksuite_playground_doc::schema::{BlockSpec, ParagraphType};
use ui::{
    AnyElement, Bounds, ClipboardItem, Context, KeyDownEvent, MouseButton, MouseMoveEvent, Pixels,
    Point, Window, div, point, prelude::*, px, size,
};

use crate::{
    PlaygroundMode, PlaygroundView, TOPBAR_HEIGHT,
    editor_session::{DocPoint, DocumentSelection},
    overlays::InlineTargetEnd,
    theme::Palette,
};

/// Normalize pasted text for single-line captions by replacing `\r\n`, `\r`, and `\n` with spaces.
pub(crate) fn normalize_caption_paste(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(' ');
            }
            '\n' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

impl PlaygroundView {
    /// Resolve the containing `FlowLayout` and screen-space affine transform for `block_id`'s
    /// caption slot in either Page mode or Edgeless mode (accounting for Note scale, rotation,
    /// and camera pan/zoom).
    fn caption_slot_screen_transform(
        &self,
        block_id: &str,
        w: &Window,
    ) -> Option<(Rc<FlowLayout>, OverlayScreenTransform)> {
        match self.mode {
            PlaygroundMode::Page => {
                let layout = self.flow_layout()?;
                layout.block(block_id)?.body.caption_slot.as_ref()?;
                let geom = self.current_page_geometry(f32::from(w.viewport_size().width));
                Some((
                    layout,
                    OverlayScreenTransform {
                        origin: (geom.column_x, TOPBAR_HEIGHT - self.scroll_y),
                        pivot: (0.0, 0.0),
                        scale: 1.0,
                        rotate_deg: 0.0,
                    },
                ))
            }
            PlaygroundMode::Edgeless => {
                let topbar = point(px(0.0), px(TOPBAR_HEIGHT));
                for item in self.edgeless.authoring.painted_items.iter().rev() {
                    if !matches!(
                        item.kind,
                        SpatialItemKind::Note | SpatialItemKind::EdgelessText
                    ) {
                        continue;
                    }
                    let is_note = item.kind == SpatialItemKind::Note;
                    let Some(layout) = self.edgeless.cached_block_layout(&item.id, is_note) else {
                        continue;
                    };
                    if layout
                        .block(block_id)
                        .and_then(|b| b.body.caption_slot.as_ref())
                        .is_none()
                    {
                        continue;
                    }
                    let pad = if is_note { NOTE_CARD_PADDING } else { 0.0 };
                    let origin_screen = self.edgeless.camera.world_to_screen(
                        point(
                            px(item.rect.x + pad * item.scale),
                            px(item.rect.y + pad * item.scale),
                        ),
                        topbar,
                    );
                    let (cx, cy) = item.rect.center();
                    let pivot_screen = self
                        .edgeless
                        .camera
                        .world_to_screen(point(px(cx), px(cy)), topbar);
                    return Some((
                        layout,
                        OverlayScreenTransform {
                            origin: (f32::from(origin_screen.x), f32::from(origin_screen.y)),
                            pivot: (f32::from(pivot_screen.x), f32::from(pivot_screen.y)),
                            scale: item.scale * self.edgeless.camera.zoom,
                            rotate_deg: item.rotate_deg,
                        },
                    ));
                }
                None
            }
        }
    }

    fn hit_caption_screen_point(
        &self,
        block_id: &str,
        sx: f32,
        sy: f32,
        text: &str,
        w: &Window,
    ) -> Option<usize> {
        let (layout, transform) = self.caption_slot_screen_transform(block_id, w)?;
        let block = layout.block(block_id)?;
        let slot = block.body.caption_slot.as_ref()?;
        let (wx, wy) = transform.screen_to_local(sx, sy);
        Some(slot.hit_text(wx - block.x, wy - block.y, text).utf16_offset as usize)
    }

    fn mark_caption_dirty(&mut self, block_id: String) {
        let mut dirty = self.dirty_text.take().unwrap_or_default();
        dirty.insert(block_id);
        self.dirty_text = Some(dirty);
        self.doc_rev += 1;
    }

    /// Active in-place caption editor, if a captioned block's caption is currently focused.
    pub fn active_caption_editor(&self) -> Option<&InlineCaptionEditor> {
        self.caption_editor.as_ref()
    }

    /// Close the active in-place caption editor, optionally committing any in-flight IME preedit.
    pub(crate) fn finish_caption_editor(
        &mut self,
        end: InlineTargetEnd,
        cx: Option<&mut Context<Self>>,
    ) -> bool {
        let Some(mut ed) = self.caption_editor.take() else {
            return false;
        };
        let block_id = ed.block_id.clone();
        if end == InlineTargetEnd::CommitPreedit && ed.input.unmark().is_some() {
            let now_ms = cx.as_ref().map(|cx| self.now_ms(cx) as u64).unwrap_or(0);
            let text = ed.input.text.clone();
            if let Ok(page) = self.page_mut()
                && let Ok(commit) = page.set_block_caption(&block_id, &text, now_ms)
                && let Some(commit) = commit
            {
                if let Some(page_id) = self.page_id.clone() {
                    self.send_page_update(&page_id, commit.update);
                }
                self.refresh_document();
            }
        }
        self.flow.caption_draft = None;
        self.mark_caption_dirty(block_id);
        true
    }

    /// Focus the in-place caption editor for `block_id` (from a toolbar Caption button or click).
    pub(crate) fn focus_caption(
        &mut self,
        block_id: String,
        screen_pos: Option<(f32, f32)>,
        click_count: usize,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if (self.mode == PlaygroundMode::Page && self.page_readonly)
            || (self.mode == PlaygroundMode::Edgeless && self.edgeless_readonly)
        {
            return;
        }
        let Some(initial) = self
            .snapshot
            .as_ref()
            .and_then(|snap| snap.block(&block_id))
            .and_then(|node| block_caption_text(&node.content))
            .map(str::to_string)
        else {
            return;
        };

        let same_block = self
            .caption_editor
            .as_ref()
            .is_some_and(|ed| ed.block_id == block_id);
        let apply_pointer_sel = |ed: &mut InlineCaptionEditor, off: usize, allow_shift: bool| {
            if click_count >= 3 {
                let len = utf16_len(&ed.input.text);
                ed.input.select(0..len);
                ed.drag_mode = TableCellDragMode::All;
            } else if click_count == 2 {
                let r = crate::editor_session::word_range(&ed.input.text, off as u64);
                let (s, e) = (r.start as usize, r.end as usize);
                ed.input.select(s..e);
                ed.drag_mode = TableCellDragMode::Word(s, e);
            } else if allow_shift && shift {
                ed.input.move_caret(off, true);
                ed.drag_mode = TableCellDragMode::Character;
            } else {
                ed.input.select(off..off);
                ed.drag_mode = TableCellDragMode::Character;
            }
            ed.dragging = true;
        };

        if same_block {
            if self
                .caption_editor
                .as_ref()
                .is_some_and(|ed| ed.input.composing())
            {
                let _ = self.caption_editor_edit(window, cx, |ed| ed.input.unmark());
            }
            if let Ok(page) = self.page_mut() {
                let _ = page.stop_capturing();
            }
            if let Some((sx, sy)) = screen_pos {
                if self.mode == PlaygroundMode::Page {
                    let col_w = self
                        .current_page_geometry(f32::from(window.viewport_size().width))
                        .column_width;
                    let _ = self.ensure_layout(col_w, window);
                }
                let text = self
                    .caption_editor
                    .as_ref()
                    .map(|ed| ed.input.text.clone())
                    .unwrap_or_default();
                if let Some(off) = self.hit_caption_screen_point(&block_id, sx, sy, &text, window)
                    && let Some(ed) = self.caption_editor.as_mut()
                {
                    apply_pointer_sel(ed, off, true);
                }
            } else if let Some(ed) = self.caption_editor.as_mut() {
                ed.dragging = false;
            }
        } else {
            self.finish_inline_targets(InlineTargetEnd::CommitPreedit, Some(window), Some(cx));
            let now_ms = self.now_ms(cx);
            self.overlays.pointer_pressed(now_ms);
            self.equation_snapshot = None;
            self.clear_body_selection(window, cx);

            let mut ed = InlineCaptionEditor::new(block_id.clone(), initial.clone());
            let end = utf16_len(&ed.input.text);
            ed.input.select(end..end);
            if let Some((sx, sy)) = screen_pos
                && let Some(off) =
                    self.hit_caption_screen_point(&block_id, sx, sy, &initial, window)
            {
                apply_pointer_sel(&mut ed, off, false);
            }
            self.flow.caption_draft = Some(CaptionDraft {
                block_id: block_id.clone(),
                text: ed.input.display_text(),
            });
            self.caption_editor = Some(ed);
            self.mark_caption_dirty(block_id);
        }
        self.keyboard_toolbar_dismissed = false;
        self.reset_caret_blink(cx);
        self.editor_focus.focus(window, cx);
        window.request_virtual_keyboard();
        window.notify_text_input_changed(&self.editor_focus);
        window.notify_text_selection_changed(&self.editor_focus);
        cx.notify();
    }

    /// Apply a live edit to the focused caption editor, immediately writing `prop:caption`
    /// (untrimmed, `""` when empty) within the 500 ms undo coalescing window and re-laying out
    /// only the single captioned block.
    pub(crate) fn caption_editor_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut InlineCaptionEditor) -> Option<TextSplice>,
    ) -> Option<()> {
        let ed = self.caption_editor.as_mut()?;
        let splice = edit(ed);
        let block_id = ed.block_id.clone();
        let new_text = ed.input.text.clone();
        let display_text = ed.input.display_text();

        self.flow.caption_draft = Some(CaptionDraft {
            block_id: block_id.clone(),
            text: display_text,
        });

        if splice.is_some() {
            let now_ms = self.now_ms(cx) as u64;
            let commit = self
                .page_mut()
                .ok()
                .and_then(|page| page.set_block_caption(&block_id, &new_text, now_ms).ok())
                .flatten();
            if let Some(commit) = commit {
                if let Some(page_id) = self.page_id.clone() {
                    self.send_page_update(&page_id, commit.update);
                }
                self.refresh_document();
            }
        }
        self.mark_caption_dirty(block_id);
        self.reset_caret_blink(cx);
        window.notify_text_input_changed(&self.editor_focus);
        window.notify_text_selection_changed(&self.editor_focus);
        cx.notify();
        Some(())
    }

    /// Apply a selection or IME preedit update on the focused caption editor without writing CRDT.
    pub(crate) fn caption_editor_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        op: impl FnOnce(&mut InlineCaptionEditor),
    ) -> Option<()> {
        let ed = self.caption_editor.as_mut()?;
        op(ed);
        let block_id = ed.block_id.clone();
        let display_text = ed.input.display_text();
        self.flow.caption_draft = Some(CaptionDraft {
            block_id: block_id.clone(),
            text: display_text,
        });
        self.mark_caption_dirty(block_id);
        self.reset_caret_blink(cx);
        window.notify_text_input_changed(&self.editor_focus);
        window.notify_text_selection_changed(&self.editor_focus);
        cx.notify();
        Some(())
    }

    /// Reconcile the focused caption editor against the latest document snapshot.
    /// Keeps the field open during remote edits unless the block itself was deleted.
    pub(crate) fn sync_caption_editor_from_snapshot(&mut self) {
        let Some(ed) = self.caption_editor.as_mut() else {
            return;
        };
        let live = self
            .snapshot
            .as_ref()
            .and_then(|snap| snap.block(&ed.block_id))
            .and_then(|node| block_caption_text(&node.content))
            .map(str::to_string);
        match live {
            Some(live_text) => {
                if !ed.input.composing() && ed.input.text != live_text {
                    let len = utf16_len(&live_text);
                    ed.input.text = live_text;
                    let s = ed.input.selection.start.min(len);
                    let e = ed.input.selection.end.min(len);
                    ed.input.select(s..e);
                }
                self.flow.caption_draft = Some(CaptionDraft {
                    block_id: ed.block_id.clone(),
                    text: ed.input.display_text(),
                });
            }
            None => {
                self.finish_caption_editor(InlineTargetEnd::DiscardPreedit, None);
            }
        }
    }

    /// Handle keyboard events while an in-place caption editor is focused.
    /// Returns `true` when the key was handled (stopping propagation to editor hotkeys).
    pub(crate) fn caption_editor_key_down(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(composing) = self.caption_editor.as_ref().map(|ed| ed.input.composing()) else {
            return false;
        };
        if composing {
            return false;
        }
        let m = e.keystroke.modifiers;
        let cmd = m.secondary(cx);
        let shift = m.shift;
        let key = e.keystroke.key.as_str();

        if cmd && (key == "z" || key == "y") {
            let redo = key == "y" || shift;
            if let Ok(page) = self.page_mut() {
                let res = if redo { page.redo() } else { page.undo() };
                if let Ok(Some(commit)) = res {
                    if let Some(page_id) = self.page_id.clone() {
                        self.send_page_update(&page_id, commit.update);
                    }
                    self.refresh_document();
                    self.sync_caption_editor_from_snapshot();
                    window.notify_text_input_changed(&self.editor_focus);
                    window.notify_text_selection_changed(&self.editor_focus);
                    cx.notify();
                }
            }
            return true;
        }
        if cmd && key == "a" {
            let _ = self.caption_editor_input(window, cx, |ed| {
                let len = utf16_len(&ed.input.text);
                ed.input.select(0..len);
            });
            return true;
        }
        if cmd && (key == "c" || key == "x") {
            let selected = self.caption_editor.as_ref().map(|ed| {
                let r = ed.input.selection.clone();
                let s = utf16_to_byte(&ed.input.text, r.start);
                let e = utf16_to_byte(&ed.input.text, r.end);
                ed.input.text[s..e].to_string()
            });
            if let Some(text) = selected
                && !text.is_empty()
            {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                if key == "x" {
                    let _ = self.caption_editor_edit(window, cx, |ed| ed.input.replace(None, ""));
                }
            }
            return true;
        }
        if cmd && key == "v" {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                let normalized = normalize_caption_paste(&text);
                let _ =
                    self.caption_editor_edit(window, cx, |ed| ed.input.replace(None, &normalized));
                return true;
            }
            // Let Web / platform hosts without synchronous clipboard reads deliver their native paste event.
            return false;
        }

        match key {
            "escape" => {
                self.finish_inline_targets(InlineTargetEnd::CommitPreedit, Some(window), Some(cx));
                true
            }
            "enter" => {
                if self.mode == PlaygroundMode::Page {
                    self.split_caption_into_paragraph(window, cx);
                } else {
                    self.finish_inline_targets(
                        InlineTargetEnd::CommitPreedit,
                        Some(window),
                        Some(cx),
                    );
                }
                true
            }
            _ => {
                let word = (m.alt || m.control) && !m.platform;
                let handled = self
                    .caption_editor
                    .as_mut()
                    .and_then(|ed| ed.input.key_with_word(key, shift, cmd, word));
                match handled {
                    Some(Some(splice)) => {
                        let _ = self.caption_editor_edit(window, cx, |_| Some(splice));
                        true
                    }
                    Some(None) => {
                        let _ = self.caption_editor_input(window, cx, |_| {});
                        true
                    }
                    None => {
                        // Allow printable text input through to EntityInputHandler; swallow editor hotkeys.
                        cmd || m.control || m.alt
                    }
                }
            }
        }
    }

    fn split_caption_into_paragraph(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = self.caption_editor.as_ref() else {
            return;
        };
        let block_id = ed.block_id.clone();
        // Match JS block-caption.ts: split at selectionStart, preserving any selected text in the new paragraph.
        let split_byte = utf16_to_byte(&ed.input.text, ed.input.selection.start);
        let before_caption = ed.input.text[..split_byte].to_string();
        let after_text = ed.input.text[split_byte..].to_string();

        let Some((parent_id, insert_idx)) = self
            .snapshot
            .as_ref()
            .and_then(|snap| snap.root.as_ref())
            .and_then(|root| find_parent(root, &block_id))
            .map(|(parent, idx)| (parent.id.clone(), idx + 1))
        else {
            self.finish_inline_targets(InlineTargetEnd::CommitPreedit, Some(window), Some(cx));
            return;
        };

        let new_id = self.fresh_block_id();
        let now_ms = self.now_ms(cx) as u64;
        let before_sel = self.selection_snapshot();
        let bid = block_id.clone();
        let pid = parent_id.clone();
        let nid = new_id.clone();
        let cap_before = before_caption.clone();
        let para_after = after_text.clone();

        let commit = self.page_mut().ok().and_then(|page| {
            let c = page
                .structural_edit(now_ms, move |page| {
                    page.set_block_caption(&bid, &cap_before, now_ms)?;
                    let spec = BlockSpec::Paragraph {
                        paragraph_type: ParagraphType::Text,
                        text: para_after.clone(),
                    };
                    page.add_block(
                        nid.clone(),
                        spec,
                        Some(&pid),
                        Some(insert_idx as u64),
                        now_ms,
                    )?;
                    Ok(())
                })
                .ok()
                .flatten();
            if c.is_some()
                && let Some(before_sel) = before_sel
            {
                let _ = page.set_undo_selection_snapshot(before_sel);
            }
            c
        });

        if commit.is_some() {
            self.caption_editor = None;
            self.flow.caption_draft = None;
            self.editor.selection = Some(DocumentSelection::caret(DocPoint::new(&new_id, 0)));
            self.editor.last_typing = None;
            self.did_edit(commit, None, window, cx);
            window.notify_text_input_changed(&self.editor_focus);
            window.notify_text_selection_changed(&self.editor_focus);
        }
    }

    /// Extend the active caption editor's selection while dragging with the primary button.
    pub(crate) fn caption_editor_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.pressed_button != Some(MouseButton::Left) {
            if let Some(ed) = self.caption_editor.as_mut() {
                ed.dragging = false;
            }
            return;
        }
        let Some((block_id, drag_mode, text)) = self
            .caption_editor
            .as_ref()
            .filter(|ed| ed.dragging)
            .map(|ed| (ed.block_id.clone(), ed.drag_mode, ed.input.text.clone()))
        else {
            return;
        };
        let Some(off) = self.hit_caption_screen_point(
            &block_id,
            f32::from(event.position.x),
            f32::from(event.position.y),
            &text,
            window,
        ) else {
            return;
        };
        if let Some(ed) = self.caption_editor.as_mut() {
            match drag_mode {
                TableCellDragMode::Character => {
                    ed.input.move_caret(off, true);
                }
                TableCellDragMode::Word(a_start, a_end) => {
                    let r = crate::editor_session::word_range(&text, off as u64);
                    let (f_start, f_end) = (r.start as usize, r.end as usize);
                    if f_start >= a_start {
                        ed.input.select(a_start..f_end);
                    } else {
                        ed.input.select(a_end..a_end);
                        ed.input.move_caret(f_start, true);
                    }
                }
                TableCellDragMode::All => {
                    let len = utf16_len(&text);
                    ed.input.select(0..len);
                }
            }
        }
        self.reset_caret_blink(cx);
        window.notify_text_selection_changed(&self.editor_focus);
        cx.notify();
    }

    /// Map a screen-space pointer location to a UTF-16 offset inside the focused caption slot.
    pub(crate) fn caption_character_index_for_point(
        &self,
        p: Point<Pixels>,
        w: &Window,
    ) -> Option<usize> {
        let ed = self.caption_editor.as_ref()?;
        self.hit_caption_screen_point(
            &ed.block_id,
            f32::from(p.x),
            f32::from(p.y),
            &ed.input.text,
            w,
        )
    }

    /// Screen-space bounds for a UTF-16 range inside the focused caption slot (IME / selection).
    pub(crate) fn caption_selection_bounds(
        &self,
        r: Range<usize>,
        w: &Window,
    ) -> Vec<Bounds<Pixels>> {
        let Some(ed) = self.caption_editor.as_ref() else {
            return Vec::new();
        };
        let Some((layout, transform)) = self.caption_slot_screen_transform(&ed.block_id, w) else {
            return Vec::new();
        };
        let Some(block) = layout.block(&ed.block_id) else {
            return Vec::new();
        };
        let Some(slot) = block.body.caption_slot.as_ref() else {
            return Vec::new();
        };
        let origin_x = block.x + slot.text_origin.0;
        let origin_y = block.y + slot.text_origin.1;
        let lh = slot.layout.line_height.max(22.0);
        let to_bounds = |local: FlowRect| {
            let s = transform.rect_to_screen(&local);
            Bounds::new(point(px(s.x), px(s.y)), size(px(s.w), px(s.h)))
        };
        if slot.is_placeholder || r.start == r.end {
            let (cx, line) = if slot.is_placeholder {
                slot.layout.caret(0)
            } else {
                slot.layout.caret(r.start)
            };
            return vec![to_bounds(FlowRect::new(
                origin_x + cx,
                origin_y + line as f32 * lh,
                1.5,
                lh,
            ))];
        }
        slot.layout
            .selection_spans(r.start, r.end)
            .into_iter()
            .map(|(line, x0, x1)| {
                to_bounds(FlowRect::new(
                    origin_x + x0,
                    origin_y + line as f32 * lh,
                    (x1 - x0).max(1.0),
                    lh,
                ))
            })
            .collect()
    }

    /// Paint the focused caption slot's selection highlight, IME preedit underline, and blinking caret.
    pub(crate) fn caption_selection_elements(
        &self,
        layout: &FlowLayout,
        viewport: PageViewport,
        palette: &Palette,
        caret_alpha: f32,
    ) -> Vec<AnyElement> {
        let Some(ed) = self.caption_editor.as_ref() else {
            return Vec::new();
        };
        let Some(block) = layout.block(&ed.block_id) else {
            return Vec::new();
        };
        let Some(slot) = block.body.caption_slot.as_ref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let slot_world = slot.rect.translated(block.x, block.y);
        if !viewport.intersects(&slot_world) {
            return out;
        }
        let placed = |r: &FlowRect| {
            let loc = viewport.to_local(r);
            div()
                .absolute()
                .left(px(loc.x))
                .top(px(loc.y))
                .w(px(loc.w))
                .h(px(loc.h))
        };
        out.push(
            placed(&slot_world)
                .snapshot("page.caption_focus", Some(PAGE_SURFACE_ID))
                .snapshot_focused(true)
                .snapshot_text(ed.input.display_text())
                .into_any_element(),
        );

        let (sel, _) = ed.input.shown_selection();
        let lh = slot.layout.line_height.max(22.0);
        let text_world_x = block.x + slot.text_origin.0;
        let text_world_y = block.y + slot.text_origin.1;

        if !slot.is_placeholder && sel.start < sel.end {
            for (line, x0, x1) in slot.layout.selection_spans(sel.start, sel.end) {
                let r = FlowRect::new(
                    text_world_x + x0,
                    text_world_y + line as f32 * lh,
                    (x1 - x0).max(1.0),
                    lh,
                );
                if viewport.intersects(&r) {
                    out.push(
                        placed(&r)
                            .bg(palette.brand.opacity(0.22))
                            .into_any_element(),
                    );
                }
            }
        }

        if let Some(marked) = ed.input.marked_range()
            && !slot.is_placeholder
        {
            for (line, x0, x1) in slot.layout.selection_spans(marked.start, marked.end) {
                let r = FlowRect::new(
                    text_world_x + x0,
                    text_world_y + (line + 1) as f32 * lh - 2.0,
                    (x1 - x0).max(1.0),
                    1.5,
                );
                if viewport.intersects(&r) {
                    out.push(placed(&r).bg(palette.brand).into_any_element());
                }
            }
        }

        if sel.start == sel.end && caret_alpha > 0.01 {
            let (cx, line) = if slot.is_placeholder {
                slot.layout.caret(0)
            } else {
                slot.layout.caret(sel.end)
            };
            let caret_h = 16.0_f32.min(lh);
            let caret_world = FlowRect::new(
                text_world_x + cx,
                text_world_y + line as f32 * lh + (lh - caret_h) * 0.5,
                1.5,
                caret_h,
            );
            if viewport.intersects(&caret_world) {
                out.push(
                    placed(&caret_world)
                        .bg(palette.brand.opacity(caret_alpha))
                        .snapshot("page.caption_caret", Some(PAGE_SURFACE_ID))
                        .into_any_element(),
                );
            }
        }

        out
    }
}
