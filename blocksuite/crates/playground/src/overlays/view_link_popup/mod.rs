//! PlaygroundView glue for the non-focus-stealing `link-popup` / `reference-popup` capsule:
//! desktop 500ms hover + caret tracking, mobile edit-mode single-tap capsule (no accidental jumps),
//! and `Open` / `Edit` / `Alias` / `Copy` / `Card` / `Embed` / `Unlink` actions.

mod actions;

use blocksuite_editor::clipboard::sanitize::sanitize_url;
use ui::{Context, Window, point, px};
use y_octo::{Any, TextDeltaOp, TextInsert};

use crate::{
    FormFactor, PlaygroundMode, PlaygroundView,
    block_flow::{FlowBlock, FlowLayout, FlowRect, FlowTextLayout},
    rich_text::DecorationKind,
};

use super::{
    CONTEXT_TOAST_MS, LINK_HOVER_DELAY_MS, LinkPopupAction, LinkPopupTarget, MarkState,
    OverlayEvent, SelectionFormat, bounding_rect, card_embed_kind_for_url, embed_view_kind_for_url,
    find_parent,
};

/// Desktop hover transition of the link popup that waits for its delay.
pub(crate) enum LinkHoverPending {
    /// The pointer rests on a link or reference: open the popup after the enter delay.
    Enter(LinkPopupTarget, FlowRect),
    /// The pointer left the link and the popup: close the popup after the leave delay.
    Leave,
}

thread_local! {
    static LINK_HIT_TEXT_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn sanitize_external_url(raw: &str) -> Option<String> {
    let clean = sanitize_url(raw)?;
    if clean.starts_with('#') {
        return None;
    }
    Some(clean)
}

/// Find the contiguous UTF-16 range `[start, end)` and URL of an inline `link` mark at `offset`.
fn link_range_at(
    rich: &blocksuite_playground_doc::read::RichText,
    offset: usize,
) -> Option<(usize, usize, String)> {
    let mut pos = 0usize;
    let mut active_url: Option<String> = None;
    let mut run_start = 0usize;
    let mut run_end = 0usize;
    let mut found: Option<(usize, usize, String)> = None;

    for op in &rich.delta {
        let TextDeltaOp::Insert { insert, format } = op else {
            continue;
        };
        let len = match insert {
            TextInsert::Text(s) => s.encode_utf16().count(),
            TextInsert::Embed(_) => 1,
        };
        let op_url = format.as_ref().and_then(|attrs| match attrs.get("link") {
            Some(Any::String(u)) if !u.is_empty() => Some(u.clone()),
            _ => None,
        });
        if op_url == active_url && active_url.is_some() {
            run_end = pos + len;
        } else {
            if let Some(url) = active_url.take()
                && offset >= run_start
                && offset < run_end
            {
                found = Some((run_start, run_end, url));
                break;
            }
            if let Some(url) = op_url {
                active_url = Some(url);
                run_start = pos;
                run_end = pos + len;
            }
        }
        pos += len;
    }
    if found.is_none()
        && let Some(url) = active_url
        && offset >= run_start
        && offset < run_end
    {
        found = Some((run_start, run_end, url));
    }
    found
}

/// Collect all live UTF-16 sub-ranges inside `[clamp_start, clamp_end)` whose `link`
/// attribute equals `expected_url`.
pub(super) fn matching_link_subranges(
    rich: &blocksuite_playground_doc::read::RichText,
    clamp_start: usize,
    clamp_end: usize,
    expected_url: &str,
) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut pos = 0usize;
    for op in &rich.delta {
        let TextDeltaOp::Insert { insert, format } = op else {
            continue;
        };
        let len = match insert {
            TextInsert::Text(s) => s.encode_utf16().count(),
            TextInsert::Embed(_) => 1,
        };
        let next = pos + len;
        let matches_url = format.as_ref().is_some_and(
            |attrs| matches!(attrs.get("link"), Some(Any::String(u)) if u == expected_url),
        );
        if matches_url {
            let s = pos.max(clamp_start);
            let e = next.min(clamp_end);
            if s < e {
                if let Some(last) = out.last_mut()
                    && last.1 == s
                {
                    last.1 = e;
                } else {
                    out.push((s, e));
                }
            }
        }
        pos = next;
    }
    out
}

/// Find an inline `LinkedPage` reference chip at UTF-16 `offset` (or immediately before caret).
pub(super) fn reference_at(
    rich: &blocksuite_playground_doc::read::RichText,
    offset: usize,
) -> Option<(usize, String)> {
    let mut pos = 0usize;
    for op in &rich.delta {
        let TextDeltaOp::Insert { insert, format } = op else {
            continue;
        };
        let len = match insert {
            TextInsert::Text(s) => s.encode_utf16().count(),
            TextInsert::Embed(_) => 1,
        };
        if let Some(Any::Object(obj)) = format.as_ref().and_then(|a| a.get("reference"))
            && matches!(obj.get("type"), Some(Any::String(t)) if t == "LinkedPage")
            && let Some(Any::String(pid)) = obj.get("pageId")
            && !pid.is_empty()
            && offset >= pos
            && offset < pos + len
        {
            return Some((pos, pid.clone()));
        }
        pos += len;
    }
    None
}

/// Read and clone the live `reference` `Any::Object` at exact `utf16_offset` if its `pageId` matches.
pub(super) fn reference_object_at(
    rich: &blocksuite_playground_doc::read::RichText,
    utf16_offset: usize,
    expected_page_id: &str,
) -> Option<y_octo::AHashMap<String, Any>> {
    let mut pos = 0usize;
    for op in &rich.delta {
        let TextDeltaOp::Insert { insert, format } = op else {
            continue;
        };
        let len = match insert {
            TextInsert::Text(s) => s.encode_utf16().count(),
            TextInsert::Embed(_) => 1,
        };
        if pos == utf16_offset
            && len == 1
            && let Some(Any::Object(obj)) = format.as_ref().and_then(|a| a.get("reference"))
            && matches!(obj.get("type"), Some(Any::String(t)) if t == "LinkedPage")
            && matches!(obj.get("pageId"), Some(Any::String(pid)) if pid == expected_page_id)
        {
            return Some((**obj).clone());
        }
        pos += len;
    }
    None
}

fn has_block_or_element_params(ref_obj: &y_octo::AHashMap<String, Any>) -> bool {
    let Some(Any::Object(params)) = ref_obj.get("params") else {
        return false;
    };
    let non_empty = |key: &str| match params.get(key) {
        Some(Any::Array(a)) => !a.is_empty(),
        Some(Any::String(s)) => !s.is_empty(),
        _ => false,
    };
    non_empty("blockIds") || non_empty("elementIds")
}

fn block_has_ancestor_flavour(
    node: &blocksuite_playground_doc::read::BlockNode,
    target_id: &str,
    flavours: &[&str],
) -> bool {
    fn walk(
        cur: &blocksuite_playground_doc::read::BlockNode,
        target_id: &str,
        flavours: &[&str],
        in_match: bool,
    ) -> Option<bool> {
        let now_match = in_match || flavours.contains(&cur.flavour.as_str());
        if cur.id == target_id {
            return Some(now_match);
        }
        for child in &cur.children {
            if let Some(found) = walk(child, target_id, flavours, now_match) {
                return Some(found);
            }
        }
        None
    }
    walk(node, target_id, flavours, false).unwrap_or(false)
}

impl PlaygroundView {
    /// Show a scheduler-timed transient context toast (2.2s), reusing the single `context_toast`.
    pub(crate) fn show_timed_context_toast(&mut self, message: &str, cx: &mut Context<Self>) {
        let generation = self.overlays.show_context_toast(message);
        self.context_toast_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(CONTEXT_TOAST_MS))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.overlays.context_toast_expired(generation) {
                    cx.notify();
                }
            });
        }));
    }

    fn resolve_ref_title(&self, page_id: &str, fallback: &str) -> String {
        self.page_titles
            .get(page_id)
            .filter(|t| !t.is_empty())
            .cloned()
            .unwrap_or_else(|| {
                if fallback.is_empty() {
                    "Untitled".to_string()
                } else {
                    fallback.to_string()
                }
            })
    }

    /// How many times the calling thread read the CRDT text of a block to resolve the link
    /// or the reference under a pointer. Text without one under the pointer adds nothing.
    pub fn link_hit_text_reads() -> u64 {
        LINK_HIT_TEXT_READS.with(std::cell::Cell::get)
    }

    /// CRDT text of `block_id`, which locates the link or the reference under a pointer.
    fn link_hit_text(&self, block_id: &str) -> Option<blocksuite_playground_doc::read::RichText> {
        LINK_HIT_TEXT_READS.with(|reads| reads.set(reads.get() + 1));
        Some(self.page()?.read_editable_text(block_id).ok()?.0)
    }

    fn link_or_ref_in_block(
        &self,
        block: &FlowBlock,
        wx: f32,
        wy: f32,
    ) -> Option<(LinkPopupTarget, FlowRect)> {
        let text = block.body.text.as_ref()?;
        let FlowTextLayout::Rich(rich) = &text.layout else {
            return None;
        };
        let lx = wx - block.x - text.x;
        let ly = wy - block.y - text.y;
        let pt = point(px(lx), px(ly));

        for deco in rich.inline_decorations() {
            if !deco.bounds.contains(&pt) {
                continue;
            }
            let world_rect = FlowRect::new(
                block.x + text.x + f32::from(deco.bounds.origin.x),
                block.y + text.y + f32::from(deco.bounds.origin.y),
                f32::from(deco.bounds.size.width),
                f32::from(deco.bounds.size.height),
            );
            match &deco.kind {
                DecorationKind::ReferenceChip(r) if !r.page_id.is_empty() => {
                    let doc_text = self.link_hit_text(&block.block_id)?;
                    let match_ref = |o: usize| {
                        reference_at(&doc_text, o)
                            .filter(|(_, pid)| pid == &r.page_id)
                            .map(|(pos, _)| pos)
                    };
                    let off = match_ref(deco.source_utf16.start as usize).or_else(|| {
                        let hit = block.hit_text(wx, wy)?;
                        let o = hit.utf16_offset as usize;
                        match_ref(o).or_else(|| o.checked_sub(1).and_then(match_ref))
                    })?;
                    let title =
                        self.resolve_ref_title(&r.page_id, r.title.as_deref().unwrap_or(""));
                    let (can_convert, can_embed) = self.reference_conversion_flags(
                        &block.block_id,
                        &r.page_id,
                        &doc_text,
                        off,
                    );
                    return Some((
                        LinkPopupTarget::Reference {
                            block_id: block.block_id.clone(),
                            utf16_offset: off,
                            page_id: r.page_id.clone(),
                            title,
                            can_convert,
                            can_embed,
                        },
                        world_rect,
                    ));
                }
                DecorationKind::Link(url) if !url.is_empty() => {
                    let doc_text = self.link_hit_text(&block.block_id)?;
                    let match_link =
                        |o: usize| link_range_at(&doc_text, o).filter(|(_, _, u)| u == url);
                    let (start, end, resolved_url) = match_link(deco.source_utf16.start as usize)
                        .or_else(|| {
                        let hit = block.hit_text(wx, wy)?;
                        let o = hit.utf16_offset as usize;
                        match_link(o).or_else(|| o.checked_sub(1).and_then(match_link))
                    })?;
                    return Some((
                        LinkPopupTarget::Link {
                            block_id: block.block_id.clone(),
                            start_utf16: start,
                            end_utf16: end,
                            url: resolved_url,
                        },
                        world_rect,
                    ));
                }
                _ => {}
            }
        }
        None
    }

    pub(super) fn reference_conversion_flags(
        &self,
        block_id: &str,
        page_id: &str,
        doc_text: &blocksuite_playground_doc::read::RichText,
        utf16_offset: usize,
    ) -> (bool, bool) {
        let root = self.snapshot.as_ref().and_then(|s| s.root.as_ref());
        let in_table_or_db = root.is_some_and(|r| {
            block_has_ancestor_flavour(r, block_id, &["affine:table", "affine:database"])
        });
        let can_convert = !in_table_or_db;
        let in_edgeless_or_synced = root.is_some_and(|r| {
            block_has_ancestor_flavour(
                r,
                block_id,
                &["affine:edgeless-text", "affine:embed-synced-doc"],
            )
        });
        let links_to_node = reference_object_at(doc_text, utf16_offset, page_id)
            .is_some_and(|obj| has_block_or_element_params(&obj));
        let can_embed = can_convert
            && Some(page_id) != self.page_id.as_deref()
            && !in_edgeless_or_synced
            && !links_to_node;
        (can_convert, can_embed)
    }

    pub(super) fn editable_prop_for_block(&self, block_id: &str) -> &'static str {
        if self
            .snapshot
            .as_ref()
            .and_then(|s| s.root.as_ref())
            .is_some_and(|r| r.id == block_id)
        {
            "prop:title"
        } else {
            "prop:text"
        }
    }

    pub(super) fn standalone_link_selection_format(
        &self,
        layout: &FlowLayout,
    ) -> Option<super::SelectionFormat> {
        let block_id = self.overlays.standalone_link_block_id()?;
        let selection = self.editor.selection.as_ref()?;
        if selection.empty()
            || self.editor.composing()
            || selection.anchor.block_id != block_id
            || selection.focus.block_id != block_id
        {
            return None;
        }
        let anchor_world = super::bounding_rect(&self.selection_rects(layout))?;
        let from = selection.anchor.offset().min(selection.focus.offset()) as usize;
        let to = selection.anchor.offset().max(selection.focus.offset()) as usize;
        let marks = self
            .page()
            .and_then(|p| p.read_editable_text(block_id).ok())
            .map(|(text, _)| super::marks_in_range(&text, from, to))
            .unwrap_or_default();
        Some(super::SelectionFormat {
            anchor_world,
            marks,
            align: None,
            selected_text: None,
            current_turn_into_id: None,
            can_create_table: false,
        })
    }

    /// Hit-test an inline link or `@reference` chip at screen `(x, y)` for the lightweight capsule.
    pub(crate) fn hit_link_popup_target_at(
        &self,
        x: f32,
        y: f32,
        window: &Window,
    ) -> Option<(LinkPopupTarget, FlowRect)> {
        if self.mode != PlaygroundMode::Page {
            return None;
        }
        let layout = self.flow_layout()?;
        let (_, canvas_size) = self.canvas_rect(window);
        let geom = self.current_page_geometry(f32::from(canvas_size.width));
        let (wx, wy) = self.window_to_page_world(point(px(x), px(y)), geom.column_x);
        for block in &layout.blocks {
            if !block.rect().contains(wx, wy) {
                continue;
            }
            if let Some(hit) = self.link_or_ref_in_block(block, wx, wy) {
                return Some(hit);
            }
        }
        None
    }

    /// Sync desktop hover-triggered link/reference popup on pointer move (non-focus-stealing).
    pub(crate) fn sync_link_popup_for_hover(
        &mut self,
        x: f32,
        y: f32,
        pressed: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode != PlaygroundMode::Page || self.form_factor != FormFactor::Desktop || pressed {
            return;
        }
        if self.overlays.slash_menu().is_some()
            || self.overlays.linked_doc_menu().is_some()
            || self.overlays.format_toolbar_open()
            || self.overlays.context_menu().is_some()
            || self.overlays.active_text_field().is_some()
        {
            return;
        }
        let now_ms = self.now_ms(cx);
        if let Some((snapshot, layout, transform)) = self.active_overlay_target() {
            let local_collapsed = self.flow.local_collapsed.clone();
            let scene = self.overlay_scene_with_transform(
                &snapshot,
                &layout,
                window.layout_direction(),
                None,
                transform,
                &local_collapsed,
            );
            let (lx, ly) = self.window_to_canvas_local(point(px(x), px(y)));
            if self.overlays.retain_or_reopen_link_popup_on_hover(
                &scene,
                lx,
                ly + self.topbar_height(),
                now_ms,
            ) {
                self.link_hover_pending = None;
                self.link_hover_timer = None;
                cx.notify();
                return;
            }
        }
        let pending = match self.hit_link_popup_target_at(x, y, window) {
            Some((target, _))
                if self
                    .overlays
                    .link_popup()
                    .is_some_and(|p| p.target == target) =>
            {
                None
            }
            Some((target, anchor_world)) => Some(LinkHoverPending::Enter(target, anchor_world)),
            None if self.overlays.link_popup().is_some_and(|p| p.from_hover) => {
                Some(LinkHoverPending::Leave)
            }
            None => None,
        };
        let unchanged = match (&self.link_hover_pending, &pending) {
            (Some(LinkHoverPending::Enter(a, _)), Some(LinkHoverPending::Enter(b, _))) => a == b,
            (Some(LinkHoverPending::Leave), Some(LinkHoverPending::Leave)) => true,
            _ => false,
        };
        if unchanged {
            return;
        }
        let delay_ms = match &pending {
            Some(LinkHoverPending::Enter(..)) => LINK_HOVER_DELAY_MS,
            Some(LinkHoverPending::Leave) => super::HOVER_LEAVE_DELAY_MS,
            None => {
                self.link_hover_pending = None;
                self.link_hover_timer = None;
                return;
            }
        };
        self.link_hover_pending = pending;
        // Replacing the task cancels the previous one, so only the latest transition fires.
        self.link_hover_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(delay_ms as u64))
                .await;
            let _ = this.update(cx, |this, cx| {
                let now_ms = this.now_ms(cx);
                match this.link_hover_pending.take() {
                    Some(LinkHoverPending::Enter(target, anchor)) => {
                        this.overlays.open_link_popup(target, anchor, true, now_ms);
                    }
                    Some(LinkHoverPending::Leave)
                        if this.overlays.link_popup().is_some_and(|p| p.from_hover) =>
                    {
                        this.overlays.close_link_popup(now_ms);
                    }
                    _ => return,
                }
                cx.notify();
            });
        }));
    }

    /// Sync caret-triggered link/reference popup when a collapsed caret lands on a link or chip,
    /// and re-validate any open hover/caret popup whenever the document revision advances.
    pub(crate) fn sync_link_popup_for_caret(&mut self, layout: &FlowLayout, now_ms: f64) {
        if self.mode != PlaygroundMode::Page {
            return;
        }
        let page_rev = self.page().map_or(0, |p| p.revision());
        if let Some(existing) = self
            .overlays
            .link_popup()
            .map(|p| (p.target.clone(), p.from_hover))
            && existing.1
        {
            let still_valid = self
                .page()
                .and_then(|page| page.read_editable_text(existing.0.block_id()).ok())
                .is_some_and(|(doc_text, _)| match &existing.0 {
                    LinkPopupTarget::Link {
                        start_utf16,
                        end_utf16,
                        url,
                        ..
                    } => {
                        let spans =
                            matching_link_subranges(&doc_text, *start_utf16, *end_utf16, url);
                        spans.len() == 1 && spans[0] == (*start_utf16, *end_utf16)
                    }
                    LinkPopupTarget::Reference {
                        utf16_offset,
                        page_id,
                        ..
                    } => {
                        reference_at(&doc_text, *utf16_offset).as_ref()
                            == Some(&(*utf16_offset, page_id.clone()))
                    }
                });
            if !still_valid {
                self.overlays.close_link_popup(now_ms);
            }
        }
        let Some(sel) = self.editor.selection.as_ref().filter(|s| s.empty()) else {
            self.last_link_popup_caret = None;
            if self.overlays.link_popup().is_some_and(|p| !p.from_hover) {
                self.overlays.close_link_popup(now_ms);
            }
            return;
        };
        let caret_key = (sel.focus.clone(), page_rev);
        if self.last_link_popup_caret.as_ref() == Some(&caret_key) {
            return;
        }
        self.last_link_popup_caret = Some(caret_key);
        let block_id = &sel.focus.block_id;
        let offset = sel.focus.offset() as usize;
        let Some(block) = layout.block(block_id) else {
            return;
        };
        let may_have_links_or_refs = block.body.text.as_ref().is_some_and(|t| match &t.layout {
            FlowTextLayout::Rich(r) => !r.inline_decorations().is_empty(),
            FlowTextLayout::Plain(_) => true,
        });
        if !may_have_links_or_refs {
            if self.overlays.link_popup().is_some_and(|p| !p.from_hover) {
                self.overlays.close_link_popup(now_ms);
            }
            return;
        }
        let Some(page) = self.page() else {
            return;
        };
        let Ok((doc_text, _)) = page.read_editable_text(block_id) else {
            return;
        };
        let Some(anchor_world) = block.caret_rect(sel.focus.caret) else {
            return;
        };

        let deco_world = |range: std::ops::Range<usize>| -> FlowRect {
            block
                .body
                .text
                .as_ref()
                .and_then(|t| match &t.layout {
                    FlowTextLayout::Rich(r) => r
                        .inline_decorations()
                        .iter()
                        .find(|d| {
                            (d.source_utf16.start as usize) < range.end
                                && range.start < (d.source_utf16.end as usize)
                        })
                        .map(|d| {
                            FlowRect::new(
                                block.x + t.x + f32::from(d.bounds.origin.x),
                                block.y + t.y + f32::from(d.bounds.origin.y),
                                f32::from(d.bounds.size.width),
                                f32::from(d.bounds.size.height),
                            )
                        }),
                    _ => None,
                })
                .unwrap_or(anchor_world)
        };
        let auto_open = !self.is_touch_host();
        if let Some((ref_off, page_id)) = reference_at(&doc_text, offset).or_else(|| {
            offset
                .checked_sub(1)
                .and_then(|o| reference_at(&doc_text, o))
        }) {
            if auto_open {
                let title = self.resolve_ref_title(&page_id, "");
                let (can_convert, can_embed) =
                    self.reference_conversion_flags(block_id, &page_id, &doc_text, ref_off);
                self.overlays.open_link_popup(
                    LinkPopupTarget::Reference {
                        block_id: block_id.clone(),
                        utf16_offset: ref_off,
                        page_id,
                        title,
                        can_convert,
                        can_embed,
                    },
                    deco_world(ref_off..ref_off + 1),
                    false,
                    now_ms,
                );
            }
        } else if let Some((start, end, url)) = link_range_at(&doc_text, offset) {
            if auto_open {
                self.overlays.open_link_popup(
                    LinkPopupTarget::Link {
                        block_id: block_id.clone(),
                        start_utf16: start,
                        end_utf16: end,
                        url,
                    },
                    deco_world(start..end),
                    false,
                    now_ms,
                );
            }
        } else if self.overlays.link_popup().is_some_and(|p| !p.from_hover) {
            self.overlays.close_link_popup(now_ms);
        }
    }
}
