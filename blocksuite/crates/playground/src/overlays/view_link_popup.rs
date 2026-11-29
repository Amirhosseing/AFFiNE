//! PlaygroundView glue for the non-focus-stealing `link-popup` / `reference-popup` capsule:
//! desktop hover + caret tracking, mobile edit-mode single-tap capsule (no accidental jumps),
//! and `Open` / `Edit` / `Copy` / `Card` / `Unlink` actions.

use blocksuite_editor::clipboard::sanitize::sanitize_url;
use blocksuite_playground_doc::schema::BlockSpec;
use ui::{ClipboardItem, Context, Window, point, px};
use y_octo::{Any, TextAttributes, TextDeltaOp, TextInsert};

use crate::{
    FormFactor, PlaygroundMode, PlaygroundView, TOPBAR_HEIGHT,
    block_flow::{FlowBlock, FlowLayout, FlowRect, FlowTextLayout},
    editor_session::{DocPoint, DocumentSelection},
    rich_text::DecorationKind,
};

use super::{CONTEXT_TOAST_MS, LinkPopupAction, LinkPopupTarget, OverlayEvent, find_parent};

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
fn reference_at(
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
        let page = self.page()?;
        let (doc_text, _) = page.read_editable_text(&block.block_id).ok()?;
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
                    return Some((
                        LinkPopupTarget::Reference {
                            block_id: block.block_id.clone(),
                            utf16_offset: off,
                            page_id: r.page_id.clone(),
                            title,
                        },
                        world_rect,
                    ));
                }
                DecorationKind::Link(url) if !url.is_empty() => {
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
        let geom = self.current_page_geometry(f32::from(window.viewport_size().width));
        let wx = x - geom.column_x;
        let wy = y - TOPBAR_HEIGHT + self.scroll_y;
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
            if self
                .overlays
                .retain_or_reopen_link_popup_on_hover(&scene, x, y, now_ms)
            {
                cx.notify();
                return;
            }
        }
        if let Some((target, anchor_world)) = self.hit_link_popup_target_at(x, y, window) {
            self.overlays
                .open_link_popup(target, anchor_world, true, now_ms);
            cx.notify();
        } else if self.overlays.link_popup().is_some_and(|p| p.from_hover) {
            self.overlays.close_link_popup(now_ms);
            cx.notify();
        }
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
        let Some(page) = self.page() else {
            return;
        };
        let Ok((doc_text, _)) = page.read_editable_text(block_id) else {
            return;
        };
        let Some(block) = layout.block(block_id) else {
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
                self.overlays.open_link_popup(
                    LinkPopupTarget::Reference {
                        block_id: block_id.clone(),
                        utf16_offset: ref_off,
                        page_id,
                        title,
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

    /// Handle actions emitted by the lightweight link / `@reference` capsule.
    pub(super) fn handle_link_popup_event(
        &mut self,
        event: &OverlayEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let OverlayEvent::LinkPopupAction(action) = event else {
            return false;
        };
        let Some(target) = self.overlays.link_popup().map(|p| p.target.clone()) else {
            return true;
        };
        let now_ms = self.now_ms(cx);
        match (action, target) {
            (LinkPopupAction::Open, LinkPopupTarget::Link { url, .. }) => {
                self.overlays.close_link_popup(now_ms);
                if let Some(clean) = sanitize_external_url(&url) {
                    self.last_opened_link_url = Some(clean.clone());
                    cx.open_url(&clean);
                }
                cx.notify();
            }
            (LinkPopupAction::Open, LinkPopupTarget::Reference { page_id, .. }) => {
                self.overlays.close_link_popup(now_ms);
                self.open_linked_doc(&page_id, Some(window), cx);
            }
            (
                LinkPopupAction::Edit,
                LinkPopupTarget::Link {
                    block_id,
                    start_utf16,
                    end_utf16,
                    url,
                },
            ) => {
                self.overlays.close_link_popup(now_ms);
                if self.page_readonly {
                    return true;
                }
                let live_spans = self
                    .page()
                    .and_then(|p| p.read_editable_text(&block_id).ok())
                    .map(|(doc_text, _)| {
                        matching_link_subranges(&doc_text, start_utf16, end_utf16, &url)
                    })
                    .unwrap_or_default();
                let caret_off = self
                    .editor
                    .selection
                    .as_ref()
                    .filter(|s| s.focus.block_id == block_id)
                    .map(|s| s.focus.offset() as usize);
                let Some((live_start, live_end)) = caret_off
                    .and_then(|off| {
                        live_spans
                            .iter()
                            .copied()
                            .find(|(s, e)| off >= *s && off <= *e)
                    })
                    .or_else(|| live_spans.first().copied())
                else {
                    cx.notify();
                    return true;
                };
                self.select_document_range(
                    DocumentSelection {
                        anchor: DocPoint::new(&block_id, live_start as u64),
                        focus: DocPoint::new(&block_id, live_end as u64),
                    },
                    window,
                    cx,
                );
                if let Some(layout) = self.flow_layout() {
                    if let Some(mut fmt) = self.selection_format(&layout) {
                        fmt.marks.link = Some(url);
                        self.overlays.open_link_field(&fmt, now_ms);
                    } else if let Some(anchor_world) =
                        super::bounding_rect(&self.selection_rects(&layout))
                    {
                        let fmt = super::SelectionFormat {
                            anchor_world,
                            marks: super::MarkState {
                                link: Some(url),
                                ..Default::default()
                            },
                            align: None,
                        };
                        self.overlays
                            .open_link_field_for_block(&fmt, Some(block_id), now_ms);
                    }
                }
                cx.notify();
            }
            (LinkPopupAction::Copy, LinkPopupTarget::Link { url, .. }) => {
                cx.write_to_clipboard(ClipboardItem::new_string(url));
                self.show_timed_context_toast("Link copied", cx);
                cx.notify();
            }
            (LinkPopupAction::Copy, LinkPopupTarget::Reference { page_id, .. }) => {
                cx.write_to_clipboard(ClipboardItem::new_string(format!("affine://doc/{page_id}")));
                self.show_timed_context_toast("Link copied", cx);
                cx.notify();
            }
            (
                LinkPopupAction::ConvertToCard,
                LinkPopupTarget::Reference {
                    block_id,
                    utf16_offset,
                    page_id,
                    ..
                },
            ) => {
                self.overlays.close_link_popup(now_ms);
                if self.page_readonly {
                    return true;
                }
                let still_matches = self
                    .page()
                    .and_then(|p| p.read_editable_text(&block_id).ok())
                    .is_some_and(|(doc_text, _)| {
                        reference_at(&doc_text, utf16_offset).as_ref()
                            == Some(&(utf16_offset, page_id.clone()))
                    });
                if !still_matches {
                    cx.notify();
                    return true;
                }
                let Some(snapshot) = self.snapshot.clone() else {
                    return true;
                };
                let Some((parent, slot)) = snapshot
                    .root
                    .as_ref()
                    .and_then(|root| find_parent(root, &block_id))
                else {
                    return true;
                };
                let prop_key = self.editable_prop_for_block(&block_id);
                let parent_id = parent.id.clone();
                let new_id = self.fresh_block_id();
                let before = self.selection_snapshot();
                let now = now_ms as u64;
                if let Ok(page) = self.page_mut()
                    && let Ok(commit) = page.structural_edit(now, |page| {
                        page.remove_text(&block_id, prop_key, utf16_offset as u64, 1, now)?;
                        page.add_block(
                            &new_id,
                            BlockSpec::EmbedLinkedDoc {
                                page_id,
                                style: "horizontal".to_string(),
                                caption: String::new(),
                            },
                            Some(&parent_id),
                            Some(slot as u64 + 1),
                            now,
                        )?;
                        Ok(())
                    })
                {
                    if commit.is_some()
                        && let Some(before) = before
                    {
                        let _ = page.set_undo_selection_snapshot(before);
                    }
                    self.editor.last_typing = None;
                    self.did_edit(commit, None, window, cx);
                }
            }
            (
                LinkPopupAction::Unlink,
                LinkPopupTarget::Link {
                    block_id,
                    start_utf16,
                    end_utf16,
                    url,
                },
            ) => {
                self.overlays.close_link_popup(now_ms);
                if self.page_readonly {
                    return true;
                }
                let live_spans = self
                    .page()
                    .and_then(|p| p.read_editable_text(&block_id).ok())
                    .map(|(doc_text, _)| {
                        matching_link_subranges(&doc_text, start_utf16, end_utf16, &url)
                    })
                    .unwrap_or_default();
                if live_spans.is_empty() {
                    cx.notify();
                    return true;
                }
                let prop_key = self.editable_prop_for_block(&block_id);
                let before = self.selection_snapshot();
                let now = now_ms as u64;
                if let Ok(page) = self.page_mut()
                    && let Ok(commit) = page.structural_edit(now, |page| {
                        for (seg_start, seg_end) in &live_spans {
                            let seg_len = seg_end.saturating_sub(*seg_start) as u64;
                            if seg_len > 0 {
                                page.format_text(
                                    &block_id,
                                    prop_key,
                                    *seg_start as u64,
                                    seg_len,
                                    TextAttributes::from([("link".to_string(), Any::Null)]),
                                    now,
                                )?;
                            }
                        }
                        Ok(())
                    })
                {
                    if commit.is_some()
                        && let Some(before) = before
                    {
                        let _ = page.set_undo_selection_snapshot(before);
                    }
                    self.editor.last_typing = None;
                    self.did_edit(commit, Some(&block_id), window, cx);
                }
            }
            (
                LinkPopupAction::Unlink,
                LinkPopupTarget::Reference {
                    block_id,
                    utf16_offset,
                    page_id,
                    ..
                },
            ) => {
                self.overlays.close_link_popup(now_ms);
                if self.page_readonly {
                    return true;
                }
                let still_matches = self
                    .page()
                    .and_then(|p| p.read_editable_text(&block_id).ok())
                    .is_some_and(|(doc_text, _)| {
                        reference_at(&doc_text, utf16_offset).as_ref()
                            == Some(&(utf16_offset, page_id.clone()))
                    });
                if !still_matches {
                    cx.notify();
                    return true;
                }
                let prop_key = self.editable_prop_for_block(&block_id);
                let before = self.selection_snapshot();
                let now = now_ms as u64;
                if let Ok(page) = self.page_mut()
                    && let Ok(commit) = page.structural_edit(now, |page| {
                        page.remove_text(&block_id, prop_key, utf16_offset as u64, 1, now)?;
                        Ok(())
                    })
                {
                    if commit.is_some()
                        && let Some(before) = before
                    {
                        let _ = page.set_undo_selection_snapshot(before);
                    }
                    self.editor.selection = Some(DocumentSelection::caret(DocPoint::new(
                        &block_id,
                        utf16_offset as u64,
                    )));
                    self.editor.last_typing = None;
                    self.did_edit(commit, Some(&block_id), window, cx);
                }
            }
            _ => {}
        }
        true
    }
}
