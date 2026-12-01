//! PlaygroundView glue for multi-level tree DnD: `+` quick-insert below block,
//! Page-margin marquee selection (`PageDraggingArea`), and frame-driven `<50px` edge auto-scroll.

use blocksuite_playground_doc::{
    DocError, DocResult,
    read::slot_after_collapsed_heading,
    schema::{BlockSpec, ParagraphType},
};
use ui::{Context, Window};
use y_octo::{Any, SessionValue};

use crate::{
    PlaygroundMode, PlaygroundView,
    block_flow::FlowLayout,
    editor_session::{DocPoint, DocumentSelection},
};

use super::{
    OverlayEvent, covering_collapsed_headings_for_slot, edge_auto_scroll_delta, find_parent,
};

impl PlaygroundView {
    /// Insert an empty sibling paragraph below `block_id` in the same parent (`index + 1`,
    /// matching Web `drag-handle.ts`) as one undo step and focus the new caret. For a collapsed
    /// heading, inserts after the entire collapsed heading section and expands all covering
    /// collapsed ancestor headings in the same undo step so the new paragraph and its caret are
    /// immediately visible for typing.
    pub(super) fn insert_paragraph_below(
        &mut self,
        block_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DocResult {
        if self.mode == PlaygroundMode::Page && self.page_readonly {
            return Ok(());
        }
        let snapshot = self
            .snapshot
            .clone()
            .ok_or_else(|| DocError::InvalidState("missing page".into()))?;
        let root = snapshot
            .root
            .as_ref()
            .ok_or_else(|| DocError::InvalidState("missing root".into()))?;
        let (parent, slot) = find_parent(root, block_id)
            .ok_or_else(|| DocError::BlockNotFound(block_id.to_string()))?;
        let target_parent_id = parent.id.as_str();
        let insert_index = slot_after_collapsed_heading(parent, slot);
        let covering_headings =
            covering_collapsed_headings_for_slot(&parent.children, insert_index, None, |_| false);
        let before = self.selection_snapshot();
        let new_id = self.fresh_block_id();
        let now = self.now_ms(cx) as u64;
        let page = self.page_mut()?;
        page.stop_capturing()?;
        let commit = if !covering_headings.is_empty() {
            page.structural_edit(now, |page| {
                for hid in &covering_headings {
                    page.set_block_prop(hid, "prop:collapsed", SessionValue::Any(Any::False), now)?;
                }
                page.add_block(
                    &new_id,
                    BlockSpec::Paragraph {
                        paragraph_type: ParagraphType::Text,
                        text: String::new(),
                    },
                    Some(target_parent_id),
                    Some(insert_index as u64),
                    now,
                )?;
                Ok(())
            })?
        } else {
            page.add_block(
                &new_id,
                BlockSpec::Paragraph {
                    paragraph_type: ParagraphType::Text,
                    text: String::new(),
                },
                Some(target_parent_id),
                Some(insert_index as u64),
                now,
            )?
        };
        if commit.is_some()
            && let Some(before) = before
        {
            page.set_undo_selection_snapshot(before)?;
        }
        page.stop_capturing()?;
        self.editor.last_typing = None;
        self.did_edit(commit, None, window, cx);
        self.select_document_range(
            DocumentSelection::caret(DocPoint::new(&new_id, 0)),
            window,
            cx,
        );
        Ok(())
    }

    /// Whether a desktop Page press at `world_x` lies in the left or right page margin outside
    /// the document column where a drag exceeding 6 px initiates marquee selection.
    pub(super) fn is_in_page_margin(&self, world_x: f32, layout_width: f32) -> bool {
        self.mode == PlaygroundMode::Page
            && !self.page_readonly
            && !self.is_touch_host()
            && (world_x < -4.0 || world_x > layout_width + 4.0)
    }

    /// Arm a pending Page-margin marquee selection (`PageDraggingArea`) without clearing the
    /// body caret; marquee block selection activates only once pointer movement exceeds 6 px.
    pub(super) fn arm_page_marquee(
        &mut self,
        screen_x: f32,
        screen_y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.dragging = false;
        self.dispatch_overlay(
            OverlayEvent::MarqueeStart {
                x: screen_x,
                y: screen_y,
            },
            window,
            cx,
        );
    }

    /// When local-only collapse hides children of `block_id`, move the caret back onto
    /// `block_id` if the current text selection lies inside a newly hidden descendant.
    pub(super) fn rehome_caret_if_hidden_by_collapse(
        &mut self,
        block_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.flow.local_collapsed.contains(block_id) {
            return;
        }
        let Some(sel) = self.editor.selection.as_ref() else {
            return;
        };
        let Some(snap) = self.snapshot.as_ref() else {
            return;
        };
        let Some(parent) = snap.block(block_id) else {
            return;
        };
        let hidden = parent.children.iter().any(|child| {
            child
                .walk()
                .any(|n| n.id == sel.anchor.block_id || n.id == sel.focus.block_id)
        });
        if !hidden {
            return;
        }
        let end_utf16 =
            super::block_text(parent).map_or(0, |t| t.plain.encode_utf16().count() as u64);
        self.select_document_range(
            DocumentSelection::caret(DocPoint::new(block_id, end_utf16)),
            window,
            cx,
        );
    }

    /// Advance vertical scroll strictly once per frame when an active block drag or page marquee
    /// holds the pointer within 50 px of (or past) the top or bottom page viewport edge, updating
    /// pure drop-target / marquee geometry without re-entrant overlay dispatch or notifications.
    pub(crate) fn tick_edge_auto_scroll(
        &mut self,
        layout: &FlowLayout,
        now_ms: f64,
        window: &mut Window,
    ) {
        if self.mode != PlaygroundMode::Page || self.max_scroll <= 0.0 {
            return;
        }
        let Some((_, py)) = self.overlays.edge_scroll_pointer() else {
            return;
        };
        let (origin, canvas_size) = self.canvas_rect(window);
        let vp_top = f32::from(origin.y);
        let vp_bottom =
            (vp_top + f32::from(canvas_size.height) - self.ime_insets.last_bottom).max(vp_top);
        let delta = edge_auto_scroll_delta(py, vp_top, vp_bottom);
        if delta.abs() <= 0.05 {
            return;
        }
        let next = (self.scroll_y + delta).clamp(0.0, self.max_scroll);
        if (next - self.scroll_y).abs() <= 0.05 {
            return;
        }
        self.scroll_y = next;
        if let Some(snapshot) = self.snapshot.clone() {
            let local_collapsed = self.flow.local_collapsed.clone();
            let scene = self.overlay_scene(
                &snapshot,
                layout,
                window.layout_direction(),
                None,
                &local_collapsed,
            );
            if let Some(ids) = self.overlays.refresh_edge_scroll_geometry(&scene, now_ms) {
                self.editor.selection = None;
                self.editor.block_selection_anchor = ids.first().cloned();
                self.editor.block_selection_focus = ids.last().cloned();
                self.editor.block_selection = ids;
            }
        }
        let can_continue =
            ((self.scroll_y + delta).clamp(0.0, self.max_scroll) - self.scroll_y).abs() > 0.05;
        if can_continue {
            window.request_animation_frame();
        }
    }
}
