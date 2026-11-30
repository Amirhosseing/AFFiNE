//! Desktop `FormatToolbar` action handlers (`BlockSelection` format reading, dual-field
//! `Text`+`Link` editing, `InlineEquation`, `CreateLinkedDoc`, and `More: Copy/Duplicate/Delete`).

use blocksuite_playground_doc::{
    DocError, DocResult, read::TextAlign as BlockAlign, schema::BlockSpec,
};
use ui::{Context, Window};
use y_octo::{Any, SessionValue, TextAttributes, TextDeltaOp, TextInsert};

use crate::{
    PlaygroundView,
    block_flow::{FlowKind, FlowLayout, FlowRect},
    editor_session::{DocPoint, DocumentSelection},
};

use super::{
    BlockFormatCache, BlockMenuAction, EquationTarget, FormatCache, FormatMoreAction,
    LayoutCacheKey, MarkState, OverlayEvent, SelectionFormat, bounding_rect, marks_in_range,
};

fn slice_utf16(text: &str, start: usize, end: usize) -> String {
    if start >= end || text.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let mut u16_pos = 0usize;
    let mut slice_start_byte: Option<usize> = None;
    let mut slice_end_byte = text.len();
    let mut trailing_replacement = false;

    for (byte_idx, ch) in text.char_indices() {
        let len = ch.len_utf16();
        let next_u16 = u16_pos + len;
        if next_u16 <= start {
            u16_pos = next_u16;
            continue;
        }
        if u16_pos >= end {
            if slice_start_byte.is_some() {
                slice_end_byte = byte_idx;
            }
            break;
        }
        if u16_pos < start {
            out.push('\u{FFFD}');
            if next_u16 >= end {
                return out;
            }
            slice_start_byte = Some(byte_idx + ch.len_utf8());
        } else if next_u16 > end {
            if slice_start_byte.is_some() {
                slice_end_byte = byte_idx;
            }
            trailing_replacement = true;
            break;
        } else if slice_start_byte.is_none() {
            slice_start_byte = Some(byte_idx);
        }
        u16_pos = next_u16;
    }
    if let Some(sb) = slice_start_byte
        && sb < slice_end_byte
    {
        out.push_str(&text[sb..slice_end_byte]);
    }
    if trailing_replacement {
        out.push('\u{FFFD}');
    }
    out
}

fn merge_shared_alignment(shared: &mut Option<Option<BlockAlign>>, own: BlockAlign) {
    *shared = Some(match *shared {
        None => Some(own),
        Some(all) => all.filter(|all| *all == own),
    });
}

fn intersect_marks(marks: Option<MarkState>, slice: MarkState) -> MarkState {
    match marks {
        None => slice,
        Some(all) => MarkState {
            bold: all.bold && slice.bold,
            italic: all.italic && slice.italic,
            underline: all.underline && slice.underline,
            strike: all.strike && slice.strike,
            code: all.code && slice.code,
            link: all.link.filter(|l| Some(l) == slice.link.as_ref()),
            color: all.color.filter(|c| Some(c) == slice.color.as_ref()),
            background: all
                .background
                .filter(|bg| Some(bg) == slice.background.as_ref()),
        },
    }
}

impl PlaygroundView {
    /// What the formatting toolbar shows for the editor's selection: `None` unless the
    /// selection is non-empty, no composition is running, and it covers paragraph or list
    /// text only (or a whole-block `BlockSelection` covering paragraph/list blocks).
    /// Marks, alignment, and single-block selected text are cached per selection and revision.
    pub(crate) fn selection_format(
        &mut self,
        layout: &std::rc::Rc<FlowLayout>,
    ) -> Option<SelectionFormat> {
        let Some(selection) = self.editor.selection.clone().filter(|s| !s.empty()) else {
            if self.editor.composing() {
                return None;
            }
            return self.block_selection_format(layout);
        };
        if self.editor.composing() {
            return None;
        }
        let fresh = self.overlays.format_cache.as_ref().is_some_and(|cache| {
            cache.key.matches(self.doc_rev, layout) && cache.selection == selection
        });
        if !fresh {
            let value = self
                .read_selection_format(&selection, layout)
                .map(|(marks, align)| {
                    let selected_text = self
                        .single_block_selected_text(&selection, layout)
                        .map(ui::SharedString::from);
                    (marks, align, selected_text)
                });
            self.overlays.format_cache = Some(FormatCache {
                key: LayoutCacheKey::new(self.doc_rev, layout),
                selection: selection.clone(),
                value,
            });
        }
        let (marks, align, selected_text) = self.overlays.format_cache.as_ref()?.value.clone()?;
        Some(SelectionFormat {
            anchor_world: bounding_rect(&self.selection_rects(layout))?,
            marks,
            align,
            selected_text,
        })
    }

    pub(super) fn read_selection_format(
        &self,
        selection: &DocumentSelection,
        layout: &FlowLayout,
    ) -> Option<(MarkState, Option<BlockAlign>)> {
        let (start, end, a, b, _) = selection.ordered(layout)?;
        let page = self.page()?;
        let fallback_align = if layout.direction == ui::Direction::Rtl {
            BlockAlign::Right
        } else {
            BlockAlign::Left
        };
        let mut marks: Option<MarkState> = None;
        let mut marks_absorbed = false;
        // Every paragraph and list block the selection touches is aligned, empty ones too.
        let mut shared_align: Option<Option<BlockAlign>> = None;
        for block in &layout.blocks[a..=b] {
            let id = block.block_id.as_str();
            let is_text_block =
                matches!(block.body.kind, FlowKind::Paragraph(_) | FlowKind::List(_));
            if is_text_block {
                let own = block
                    .body
                    .text
                    .as_ref()
                    .map_or(fallback_align, |t| t.layout.block_align());
                merge_shared_alignment(&mut shared_align, own);
            }
            let from = if id == start.block_id {
                start.offset()
            } else {
                0
            };
            let to = if id == end.block_id {
                end.offset()
            } else {
                block.body.plain.encode_utf16().count() as u64
            };
            if !block.editable() || to <= from {
                continue;
            }
            // The title and code carry no inline marks; skip non-text blocks in cross-block
            // selections so the desktop Format Bar stays mounted for the text blocks.
            if !is_text_block {
                if a == b {
                    return None;
                }
                continue;
            }
            if marks_absorbed {
                continue;
            }
            let (text, _) = page.read_editable_text(id).ok()?;
            let slice = marks_in_range(&text, from as usize, to as usize);
            let next = intersect_marks(marks, slice);
            if next.is_all_cleared() {
                marks_absorbed = true;
            }
            marks = Some(next);
        }
        let marks = marks?;
        Some((marks, shared_align.flatten()))
    }

    /// Extract plain selected text for single-block selections so dual-field `LinkBar`
    /// pre-fills its `Text` input.
    pub(super) fn single_block_selected_text(
        &self,
        selection: &DocumentSelection,
        layout: &FlowLayout,
    ) -> Option<String> {
        if selection.anchor.block_id != selection.focus.block_id {
            return None;
        }
        let block = layout.block(&selection.anchor.block_id)?;
        let from = selection.anchor.offset().min(selection.focus.offset()) as usize;
        let to = selection.anchor.offset().max(selection.focus.offset()) as usize;
        if to <= from {
            return None;
        }
        Some(slice_utf16(&block.body.plain, from, to))
    }

    /// Build a [`SelectionFormat`] for whole-block `BlockSelection` covering paragraph or list
    /// blocks so the desktop Format Bar mounts on `Esc` / block selection.
    pub(super) fn block_selection_format(
        &mut self,
        layout: &std::rc::Rc<FlowLayout>,
    ) -> Option<SelectionFormat> {
        if self.editor.block_selection.is_empty() {
            return None;
        }
        let cache_hit = self.overlays.block_format_cache.as_ref().is_some_and(|c| {
            c.key.matches(self.doc_rev, layout)
                && c.selected_ids.as_slice() == self.editor.block_selection.as_slice()
        });
        if !cache_hit {
            let computed = self.compute_block_selection_format(layout);
            self.overlays.block_format_cache = Some(BlockFormatCache {
                key: LayoutCacheKey::new(self.doc_rev, layout),
                selected_ids: self.editor.block_selection.clone(),
                value: computed,
            });
        }
        let (anchor_world, marks, align) = self
            .overlays
            .block_format_cache
            .as_ref()?
            .value
            .as_ref()?
            .clone();
        Some(SelectionFormat {
            anchor_world,
            marks,
            align,
            selected_text: None,
        })
    }

    fn compute_block_selection_format(
        &self,
        layout: &FlowLayout,
    ) -> Option<(FlowRect, MarkState, Option<BlockAlign>)> {
        let page = self.page()?;
        let mut selected: std::collections::HashSet<&str> = self
            .editor
            .block_selection
            .iter()
            .map(String::as_str)
            .collect();
        let fallback_align = if layout.direction == ui::Direction::Rtl {
            BlockAlign::Right
        } else {
            BlockAlign::Left
        };
        let mut bounds: Option<(f32, f32, f32, f32)> = None;
        let mut shared_align: Option<Option<BlockAlign>> = None;
        let mut marks: Option<MarkState> = None;
        let mut marks_absorbed = false;

        for block in &layout.blocks {
            if !selected.remove(block.block_id.as_str()) {
                continue;
            }
            if matches!(block.body.kind, FlowKind::Paragraph(_) | FlowKind::List(_)) {
                let r = block.rect();
                bounds = Some(match bounds {
                    None => (r.x, r.y, r.right(), r.bottom()),
                    Some((l, t, rb, b)) => {
                        (l.min(r.x), t.min(r.y), rb.max(r.right()), b.max(r.bottom()))
                    }
                });
                let own = block
                    .body
                    .text
                    .as_ref()
                    .map_or(fallback_align, |t| t.layout.block_align());
                merge_shared_alignment(&mut shared_align, own);

                if !marks_absorbed && !block.body.plain.is_empty() {
                    let len = block.body.plain.encode_utf16().count();
                    if len > 0
                        && let Ok((text, _)) = page.read_editable_text(&block.block_id)
                    {
                        let slice = marks_in_range(&text, 0, len);
                        let next = intersect_marks(marks, slice);
                        if next.is_all_cleared() {
                            marks_absorbed = true;
                        }
                        marks = Some(next);
                    }
                }
            }
            if selected.is_empty() {
                break;
            }
        }
        let (left, top, right, bottom) = bounds?;
        let anchor_world = FlowRect::new(left, top, right - left, bottom - top);
        Some((
            anchor_world,
            marks.unwrap_or_default(),
            shared_align.flatten(),
        ))
    }

    /// Apply dual-field `Text` + `Link` edit: replaces display text (if modified on a single-block
    /// selection) and sets the `link` mark in one atomic undo step.
    pub(super) fn apply_link_with_display_text(
        &mut self,
        url: Option<String>,
        expected_prev_url: Option<String>,
        expected_prev_text: Option<String>,
        display_text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DocResult {
        let Some(new_text) = display_text else {
            return self.format_selection(None, Some((url, expected_prev_url)), window, cx);
        };
        let Some(url_str) = url.clone() else {
            return self.format_selection(None, Some((url, expected_prev_url)), window, cx);
        };
        let Some(selection) = self.editor.selection.clone() else {
            return Ok(());
        };
        if selection.anchor.block_id != selection.focus.block_id {
            return self.format_selection(None, Some((url, expected_prev_url)), window, cx);
        }
        let block_id = selection.anchor.block_id.clone();
        let raw_from = selection.anchor.offset().min(selection.focus.offset()) as usize;
        let raw_to = selection.anchor.offset().max(selection.focus.offset()) as usize;
        if raw_to <= raw_from {
            return Ok(());
        }
        let Some((doc_text, _)) = self
            .page()
            .and_then(|p| p.read_editable_text(&block_id).ok())
        else {
            return Ok(());
        };
        let live_len: usize = doc_text
            .delta
            .iter()
            .map(|op| match op {
                TextDeltaOp::Insert {
                    insert: TextInsert::Text(s),
                    ..
                } => s.encode_utf16().count(),
                TextDeltaOp::Insert {
                    insert: TextInsert::Embed(_),
                    ..
                } => 1,
                _ => 0,
            })
            .sum();
        if raw_to > live_len {
            return Ok(());
        }
        if let Some(prev_text) = expected_prev_text.as_deref()
            && slice_utf16(&doc_text.plain, raw_from, raw_to) != prev_text
        {
            return Ok(());
        }
        let (from, to) = if let Some(prev_url) = expected_prev_url.as_deref() {
            let spans = super::view_link_popup::matching_link_subranges(
                &doc_text, raw_from, raw_to, prev_url,
            );
            if spans.as_slice() != [(raw_from, raw_to)] {
                return Ok(());
            }
            (raw_from as u64, raw_to as u64)
        } else {
            (raw_from as u64, raw_to as u64)
        };

        // Preserve shared inline formatting attributes across `[from, to)` while updating `link`.
        let shared = marks_in_range(&doc_text, from as usize, to as usize);
        let mut attrs = TextAttributes::new();
        for (on, k) in [
            (shared.bold, "bold"),
            (shared.italic, "italic"),
            (shared.underline, "underline"),
            (shared.strike, "strike"),
            (shared.code, "code"),
        ] {
            if on {
                attrs.insert(k.to_string(), Any::True);
            }
        }
        if let Some(c) = shared.color {
            attrs.insert("color".to_string(), Any::String(c));
        }
        if let Some(bg) = shared.background {
            attrs.insert("background".to_string(), Any::String(bg));
        }
        attrs.insert("link".to_string(), Any::String(url_str));

        let prop_key = self.editable_prop_for_block(&block_id);
        let new_len = new_text.encode_utf16().count() as u64;
        let now = self.now_ms(cx) as u64;
        let before = self.selection_snapshot();
        let page = self.page_mut()?;
        page.stop_capturing()?;
        let mut delta = Vec::new();
        if from > 0 {
            delta.push(TextDeltaOp::Retain {
                retain: from,
                format: None,
            });
        }
        delta.push(TextDeltaOp::Delete { delete: to - from });
        delta.push(TextDeltaOp::Insert {
            insert: TextInsert::Text(new_text),
            format: Some(attrs),
        });
        let commit = page.apply_text_delta(&block_id, prop_key, &delta, now)?;
        if commit.is_some()
            && let Some(before) = before
        {
            page.set_undo_selection_snapshot(before)?;
        }
        page.stop_capturing()?;
        self.editor.selection = Some(DocumentSelection {
            anchor: DocPoint::new(&block_id, from),
            focus: DocPoint::new(&block_id, from + new_len),
        });
        self.editor.last_typing = None;
        self.did_edit(commit, Some(&block_id), window, cx);
        Ok(())
    }

    /// Convert the current text selection into an inline LaTeX equation chip (`latex` attribute on a
    /// single space) and open `EquationEditor` pre-filled with the selected text.
    pub(super) fn run_inline_equation_from_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DocResult {
        let Some(selection) = self.editor.selection.clone() else {
            return Ok(());
        };
        if selection.empty() || selection.anchor.block_id != selection.focus.block_id {
            return Ok(());
        }
        let block_id = selection.anchor.block_id.clone();
        let from = selection.anchor.offset().min(selection.focus.offset());
        let to = selection.anchor.offset().max(selection.focus.offset());
        let initial = self
            .flow_layout()
            .and_then(|layout| self.single_block_selected_text(&selection, &layout))
            .unwrap_or_default();
        let prop_key = self.editable_prop_for_block(&block_id);
        let Some((doc_text, _)) = self
            .page()
            .and_then(|p| p.read_editable_text(&block_id).ok())
        else {
            return Ok(());
        };
        let live_len = doc_text.plain.encode_utf16().count() as u64;
        let to = to.min(live_len);
        if from > to {
            return Ok(());
        }
        let now = self.now_ms(cx) as u64;
        let before = self.selection_snapshot();
        let page = self.page_mut()?;
        page.stop_capturing()?;
        let mut delta = Vec::new();
        if from > 0 {
            delta.push(TextDeltaOp::Retain {
                retain: from,
                format: None,
            });
        }
        if to > from {
            delta.push(TextDeltaOp::Delete { delete: to - from });
        }
        delta.push(TextDeltaOp::Insert {
            insert: TextInsert::Text(" ".to_string()),
            format: Some(TextAttributes::from([(
                "latex".to_string(),
                Any::String(initial.clone()),
            )])),
        });
        let commit = page.apply_text_delta(&block_id, prop_key, &delta, now)?;
        if commit.is_some()
            && let Some(before) = before
        {
            page.set_undo_selection_snapshot(before)?;
        }
        page.stop_capturing()?;
        self.editor.selection = Some(DocumentSelection::caret(DocPoint::new(&block_id, from + 1)));
        self.editor.last_typing = None;
        self.did_edit(commit, Some(&block_id), window, cx);
        self.dispatch_overlay_event(
            OverlayEvent::OpenEquationEditor {
                target: EquationTarget::Inline {
                    block_id,
                    utf16_offset: from,
                },
                initial,
            },
            window,
            cx,
        );
        Ok(())
    }

    /// Create a linked document titled with the selected text and replace the selection with an
    /// inline `@reference` (`LinkedPage`) chip in one atomic undo step.
    pub(super) fn run_create_linked_doc_from_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DocResult {
        let Some(selection) = self.editor.selection.clone() else {
            return Ok(());
        };
        if selection.empty() || selection.anchor.block_id != selection.focus.block_id {
            return Ok(());
        }
        let block_id = selection.anchor.block_id.clone();
        let from = selection.anchor.offset().min(selection.focus.offset());
        let to = selection.anchor.offset().max(selection.focus.offset());
        let title = self
            .flow_layout()
            .and_then(|layout| self.single_block_selected_text(&selection, &layout))
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Untitled".to_string());
        let summary = self
            .doc_directory_mut()
            .create_linked_doc(&title, crate::directory::EditorDocMode::Page, None)
            .map_err(|err| DocError::InvalidState(err.to_string()))?;
        let now = self.now_ms(cx) as u64;
        self.ensure_workspace_page_and_broadcast(&summary, now)
            .map_err(|err| DocError::InvalidState(err.to_string()))?;
        self.insert_inline_reference_chip(
            &block_id,
            from,
            to - from,
            summary.id.as_str(),
            window,
            cx,
        )
    }

    /// Execute `Copy` / `Duplicate` / `Delete` from the desktop Format Bar's `More (...)` menu.
    pub(super) fn run_format_more(
        &mut self,
        action: FormatMoreAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DocResult {
        let target_block = self
            .editor
            .selection
            .as_ref()
            .map(|s| s.focus.block_id.clone())
            .or_else(|| self.editor.block_selection.first().cloned());
        let Some(block_id) = target_block else {
            return Ok(());
        };
        let mapped = match action {
            FormatMoreAction::Copy => BlockMenuAction::Copy,
            FormatMoreAction::Duplicate => BlockMenuAction::Duplicate,
            FormatMoreAction::Delete => BlockMenuAction::Delete,
        };
        self.execute_block_menu_action(&block_id, mapped, window, cx)
    }

    /// Apply alignment to `Paragraph` and `List` blocks in `block_selection` when no text selection is active.
    pub(super) fn align_block_selection(
        &mut self,
        align: BlockAlign,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DocResult {
        let Some(layout) = self.flow_layout() else {
            return Ok(());
        };
        let ids: Vec<String> = self
            .editor
            .block_selection
            .iter()
            .filter(|id| {
                layout.block(id).is_some_and(|b| {
                    matches!(b.body.kind, FlowKind::Paragraph(_) | FlowKind::List(_))
                })
            })
            .cloned()
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        let before = self.selection_snapshot();
        let now = self.now_ms(cx) as u64;
        let page = self.page_mut()?;
        page.stop_capturing()?;
        let commit = page.structural_edit(now, |page| {
            for id in &ids {
                page.set_block_prop(
                    id,
                    "prop:textAlign",
                    SessionValue::Any(Any::String(align.as_str().to_string())),
                    now,
                )?;
            }
            Ok(())
        })?;
        if commit.is_some()
            && let Some(before) = before
        {
            page.set_undo_selection_snapshot(before)?;
        }
        page.stop_capturing()?;
        self.editor.last_typing = None;
        self.did_edit(commit, None, window, cx);
        Ok(())
    }

    /// Create an empty child paragraph inside an empty `affine:callout` and focus the caret in it.
    pub(crate) fn focus_or_create_callout_child(
        &mut self,
        callout_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.page_readonly {
            return false;
        }
        let first_child = self
            .snapshot
            .as_ref()
            .and_then(|s| s.block(callout_id))
            .and_then(|n| n.children.first().map(|c| c.id.clone()));
        if let Some(child_id) = first_child {
            self.select_document_range(
                DocumentSelection::caret(DocPoint::new(&child_id, 0)),
                window,
                cx,
            );
            return true;
        }
        let new_id = self.fresh_block_id();
        let now = self.now_ms(cx) as u64;
        let before = self.selection_snapshot();
        let commit = self.page_mut().ok().and_then(|page| {
            let _ = page.stop_capturing();
            let c = page
                .add_block(
                    &new_id,
                    BlockSpec::Paragraph {
                        paragraph_type: blocksuite_playground_doc::schema::ParagraphType::Text,
                        text: String::new(),
                    },
                    Some(callout_id),
                    Some(0),
                    now,
                )
                .ok()
                .flatten();
            if c.is_some()
                && let Some(before) = before
            {
                let _ = page.set_undo_selection_snapshot(before);
            }
            let _ = page.stop_capturing();
            c
        });
        if commit.is_some() {
            self.did_edit(commit, None, window, cx);
            self.select_document_range(
                DocumentSelection::caret(DocPoint::new(&new_id, 0)),
                window,
                cx,
            );
            return true;
        }
        false
    }
}

impl PlaygroundView {
    /// Focus a trailing empty paragraph or append a new empty paragraph below the last block
    /// when the user clicks empty canvas space below the page's final block.
    pub(super) fn handle_click_below_last_block(
        &mut self,
        last: &crate::block_flow::FlowBlock,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page_readonly {
            return;
        }
        self.commit_active_preedit(window, cx);
        if matches!(last.body.kind, FlowKind::Paragraph(_)) && last.body.plain.is_empty() {
            self.select_document_range(
                DocumentSelection::caret(DocPoint::new(&last.block_id, 0)),
                window,
                cx,
            );
            window.request_virtual_keyboard();
            return;
        }
        let note_id = self.snapshot.as_ref().and_then(|snap| {
            let root = snap.root.as_ref()?;
            root.children
                .iter()
                .find(|c| c.is_page_visible_note() && c.walk().any(|n| n.id == last.block_id))
                .or_else(|| root.children.iter().find(|c| c.is_page_visible_note()))
                .map(|c| c.id.clone())
        });
        let Some(note_id) = note_id else {
            return;
        };
        let before = self.selection_snapshot();
        let new_id = self.fresh_block_id();
        let now_ms = self.now_ms(cx) as u64;
        let commit = self.page_mut().ok().and_then(|page| {
            let _ = page.stop_capturing();
            let commit = page
                .add_block(
                    &new_id,
                    BlockSpec::Paragraph {
                        paragraph_type: blocksuite_playground_doc::schema::ParagraphType::Text,
                        text: String::new(),
                    },
                    Some(&note_id),
                    None,
                    now_ms,
                )
                .ok()
                .flatten();
            if commit.is_some()
                && let Some(before) = before
            {
                let _ = page.set_undo_selection_snapshot(before);
            }
            let _ = page.stop_capturing();
            commit
        });
        if commit.is_some() {
            self.did_edit(commit, None, window, cx);
            self.select_document_range(
                DocumentSelection::caret(DocPoint::new(&new_id, 0)),
                window,
                cx,
            );
            window.request_virtual_keyboard();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use blocksuite_playground_doc::{
        read::TextAlign as BlockAlign,
        schema::{BlockSpec, ParagraphType},
    };
    use ui::{
        AppContext as _, Application, Bounds, Direction, HeadlessPlatform, WindowBounds,
        WindowHandle, WindowOptions, point, px, size,
    };
    use y_octo::{Any, SessionValue};

    use super::slice_utf16;
    use crate::{
        DocState, PlaygroundOptions, PlaygroundView,
        editor_session::{DocPoint, DocumentSelection},
        theme::register_bundled_fonts,
    };

    fn ref_slice_utf16(text: &str, start: usize, end: usize) -> String {
        let units: Vec<u16> = text.encode_utf16().collect();
        let s = start.min(units.len());
        let e = end.min(units.len());
        if s >= e {
            String::new()
        } else {
            String::from_utf16_lossy(&units[s..e])
        }
    }

    #[test]
    fn slice_utf16_matches_encode_utf16_across_bmp_surrogates_and_bounds() {
        let samples = [
            "",
            "hello world",
            "a😀b",
            "😀😀",
            "中文🚀测试✨end",
            "x\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}y",
        ];
        for sample in samples {
            let max_u16 = sample.encode_utf16().count();
            for start in 0..=(max_u16 + 2) {
                for end in 0..=(max_u16 + 2) {
                    assert_eq!(
                        slice_utf16(sample, start, end),
                        ref_slice_utf16(sample, start, end),
                        "sample={sample:?} start={start} end={end}"
                    );
                }
            }
        }
    }

    fn with_view(
        direction: Direction,
        f: impl FnOnce(&ui::ApplicationHandle, &WindowHandle<PlaygroundView>, &ui::HeadlessWindow),
    ) {
        let platform = HeadlessPlatform::new(960, 640, 1.0);
        let handle_cell: Rc<RefCell<Option<WindowHandle<PlaygroundView>>>> =
            Rc::new(RefCell::new(None));
        let handle_out = handle_cell.clone();
        let app = Application::with_platform(platform.clone()).run_embedded(move |cx| {
            register_bundled_fonts(cx).expect("fonts");
            let window = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.0), px(0.0)),
                            size(px(960.0), px(640.0)),
                        ))),
                        ..Default::default()
                    },
                    |window, cx| {
                        window.set_root_layout_direction(direction);
                        cx.new(|cx| PlaygroundView::with_options(PlaygroundOptions::default(), cx))
                    },
                )
                .expect("open window");
            *handle_out.borrow_mut() = Some(window);
        });
        let window = handle_cell.borrow_mut().take().expect("window");
        let headless_win = platform.windows().into_iter().next().expect("headless win");
        f(&app, &window, &headless_win);
    }

    #[test]
    fn selection_format_reads_inherited_ltr_rtl_and_absorbing_block_selection_alignment() {
        let cases = [
            (Direction::Ltr, Some("center"), None, BlockAlign::Center),
            (Direction::Rtl, None, None, BlockAlign::Right),
            (Direction::Rtl, None, Some("left"), BlockAlign::Left),
        ];
        for (dir, parent_align, child_align, expected) in cases {
            with_view(dir, |app, window, headless_win| {
                let mut doc = DocState::new("align-doc", 91).expect("doc");
                doc.workspace
                    .create_page("align-doc", "Align", 1)
                    .expect("create page");
                let page = doc.workspace.page_mut("align-doc").expect("page");
                page.add_block(
                    "root",
                    BlockSpec::Page {
                        title: "Align".into(),
                    },
                    None,
                    None,
                    1,
                )
                .expect("root");
                page.add_block(
                    "note",
                    BlockSpec::Note { xywh: None },
                    Some("root"),
                    None,
                    2,
                )
                .expect("note");
                page.add_block(
                    "parent",
                    BlockSpec::Paragraph {
                        paragraph_type: ParagraphType::Text,
                        text: "Parent text".into(),
                    },
                    Some("note"),
                    None,
                    3,
                )
                .expect("parent");
                if let Some(a) = parent_align {
                    page.set_block_prop(
                        "parent",
                        "prop:textAlign",
                        SessionValue::Any(Any::String(a.into())),
                        4,
                    )
                    .expect("parent align");
                }
                page.add_block(
                    "child",
                    BlockSpec::Paragraph {
                        paragraph_type: ParagraphType::Text,
                        text: "Child text".into(),
                    },
                    Some("parent"),
                    None,
                    5,
                )
                .expect("child");
                if let Some(a) = child_align {
                    page.set_block_prop(
                        "child",
                        "prop:textAlign",
                        SessionValue::Any(Any::String(a.into())),
                        6,
                    )
                    .expect("child align");
                }
                // Extra trailing empty block with opposite alignment to test absorbing-state loop
                // does not skip alignment/anchor computation for remaining blocks.
                page.add_block(
                    "tail_empty",
                    BlockSpec::Paragraph {
                        paragraph_type: ParagraphType::Text,
                        text: String::new(),
                    },
                    Some("note"),
                    None,
                    7,
                )
                .expect("tail");
                let opposite = match expected {
                    BlockAlign::Center => "right",
                    BlockAlign::Right => "center",
                    BlockAlign::Left => "center",
                };
                page.set_block_prop(
                    "tail_empty",
                    "prop:textAlign",
                    SessionValue::Any(Any::String(opposite.into())),
                    8,
                )
                .expect("tail align");

                app.update(|cx| {
                    window
                        .update(cx, |view, w, cx| {
                            view.set_document(doc, cx);
                            view.change_selection(
                                DocumentSelection {
                                    anchor: DocPoint::new("child", 0),
                                    focus: DocPoint::new("child", 5),
                                },
                                w,
                                cx,
                            );
                        })
                        .expect("setup");
                });
                headless_win.request_frame();

                app.update(|cx| {
                    window
                        .update(cx, |view, w, cx| {
                            let layout = view.flow_layout().expect("layout");
                            let text_fmt = view.selection_format(&layout).expect("text format");
                            assert_eq!(
                                text_fmt.align,
                                Some(expected),
                                "dir={dir:?} parent={parent_align:?} child={child_align:?} text"
                            );
                            assert_eq!(text_fmt.selected_text.as_deref(), Some("Child"));

                            // Whole-block selection on `child` alone matches expected alignment.
                            view.set_block_selection(vec!["child".into()], false, w, cx);
                            let blk_fmt = view.selection_format(&layout).expect("block format");
                            assert_eq!(blk_fmt.align, Some(expected), "dir={dir:?} block single");

                            // Adding `tail_empty` (different alignment) after plain `child` (which
                            // already reaches mark absorbing state) must clear shared alignment
                            // and expand anchor_world to include `tail_empty`.
                            let child_rect = layout.block("child").unwrap().rect();
                            let tail_rect = layout.block("tail_empty").unwrap().rect();
                            view.set_block_selection(
                                vec!["child".into(), "tail_empty".into()],
                                false,
                                w,
                                cx,
                            );
                            let multi_fmt =
                                view.selection_format(&layout).expect("multi block format");
                            assert_eq!(
                                multi_fmt.align, None,
                                "mixed alignment must become None even after marks absorb"
                            );
                            assert!(
                                multi_fmt.anchor_world.bottom() >= tail_rect.bottom() - 0.1
                                    && multi_fmt.anchor_world.y <= child_rect.y + 0.1
                            );
                        })
                        .expect("verify");
                });
            });
        }
    }

    #[test]
    fn layout_cache_key_misses_new_rc_with_same_shape_and_duplicate_id_uses_first_row() {
        with_view(Direction::Ltr, |app, window, headless_win| {
            let mut doc = DocState::new("cache-doc", 92).expect("doc");
            doc.workspace
                .create_page("cache-doc", "Cache", 1)
                .expect("create page");
            let page = doc.workspace.page_mut("cache-doc").expect("page");
            page.add_block(
                "root",
                BlockSpec::Page {
                    title: "Cache".into(),
                },
                None,
                None,
                1,
            )
            .expect("root");
            page.add_block(
                "note",
                BlockSpec::Note { xywh: None },
                Some("root"),
                None,
                2,
            )
            .expect("note");
            page.add_block(
                "p1",
                BlockSpec::Paragraph {
                    paragraph_type: ParagraphType::Text,
                    text: "Hello world".into(),
                },
                Some("note"),
                None,
                3,
            )
            .expect("p1");

            app.update(|cx| {
                window
                    .update(cx, |view, w, cx| {
                        view.set_document(doc, cx);
                        view.set_block_selection(vec!["p1".into()], false, w, cx);
                    })
                    .expect("setup");
            });
            headless_win.request_frame();

            app.update(|cx| {
                window
                    .update(cx, |view, w, _cx| {
                        let base_layout = view.flow_layout().expect("layout");
                        let p1_orig = base_layout.block("p1").expect("p1");
                        let make_p1 = |x: f32, y: f32| crate::block_flow::FlowBlock {
                            block_id: "p1".to_string(),
                            snapshot_id: p1_orig.snapshot_id.clone(),
                            x,
                            y,
                            has_gutter_chevron: false,
                            body: std::rc::Rc::clone(&p1_orig.body),
                        };
                        let layout_a = std::rc::Rc::new(crate::block_flow::FlowLayout {
                            blocks: vec![make_p1(10.0, 20.0)],
                            width: 800.0,
                            height: 200.0,
                            direction: Direction::Ltr,
                            stats: Default::default(),
                        });
                        let fmt_a = view.selection_format(&layout_a).expect("fmt a");
                        assert_eq!(fmt_a.align, Some(BlockAlign::Left));
                        assert!((fmt_a.anchor_world.x - 10.0).abs() < 0.01);

                        // Drop layout_a before allocating layout_b with identical width, height,
                        // blocks.len(), and doc_rev to verify Weak<FlowLayout> ABA immunity.
                        drop(layout_a);
                        let layout_b = std::rc::Rc::new(crate::block_flow::FlowLayout {
                            blocks: vec![make_p1(58.0, 20.0)],
                            width: 800.0,
                            height: 200.0,
                            direction: Direction::Ltr,
                            stats: Default::default(),
                        });
                        let fmt_b = view.selection_format(&layout_b).expect("fmt b");
                        assert!((fmt_b.anchor_world.x - 58.0).abs() < 0.01);

                        // Flip direction to RTL at the same doc_rev: fresh layout updates align.
                        w.set_root_layout_direction(Direction::Rtl);
                        let layout_rtl = view.ensure_layout(800.0, w).expect("rtl layout");
                        let fmt_rtl = view.selection_format(&layout_rtl).expect("fmt rtl");
                        assert_eq!(fmt_rtl.align, Some(BlockAlign::Right));

                        // Duplicate block_id in layout: first matching row wins for anchor_world.
                        let layout_dup = std::rc::Rc::new(crate::block_flow::FlowLayout {
                            blocks: vec![make_p1(58.0, 20.0), make_p1(999.0, 999.0)],
                            width: 800.0,
                            height: 200.0,
                            direction: Direction::Ltr,
                            stats: Default::default(),
                        });
                        let fmt_dup = view.selection_format(&layout_dup).expect("fmt dup");
                        assert!((fmt_dup.anchor_world.x - 58.0).abs() < 0.01);
                        assert!((fmt_dup.anchor_world.y - 20.0).abs() < 0.01);
                        assert!(fmt_dup.anchor_world.right() < 900.0);

                        // Overlays::reset drops all caches.
                        view.overlays.reset();
                        assert!(view.overlays.format_cache.is_none());
                        assert!(view.overlays.block_format_cache.is_none());
                        assert!(view.overlays.block_selection_rects_cache.is_none());
                    })
                    .expect("verify");
            });
        });
    }
}
