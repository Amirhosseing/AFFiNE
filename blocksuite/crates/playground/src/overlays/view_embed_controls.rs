use ui::{Context, Window};

#[cfg(target_arch = "wasm32")]
use crate::block_flow::EmbedCardState;
use crate::{
    ImageResizeDrag, PlaygroundView,
    block_flow::{FlowKind, FlowLayout},
};

use super::{
    BlockMenuAction, DocEdit, ImageResizeSide, ImageToolbarAction, OverlayEvent, find_parent,
};

fn sniff_image_mime_and_ext(bytes: &[u8]) -> (&'static str, &'static str) {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        ("image/png", "png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        ("image/jpeg", "jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        ("image/gif", "gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        ("image/webp", "webp")
    } else {
        ("image/png", "png")
    }
}

impl PlaygroundView {
    /// Reset whole-block selection state (`block_selection`, anchor/focus, and return-caret state)
    /// without firing extra platform input notifications when a higher-level handler already owns them.
    pub(crate) fn clear_block_selection_fields(&mut self) {
        self.editor.block_selection.clear();
        self.editor.block_selection_anchor = None;
        self.editor.block_selection_focus = None;
        self.keep_keyboard_on_block_selection = false;
        self.block_selection_return_caret = None;
    }

    /// Scroll a code block sideways so the caret at world x `caret_x` stays in view.
    pub(crate) fn reveal_code_caret(&mut self, block_id: &str, caret_x: f32) {
        let Some(layout) = self.flow_layout() else {
            return;
        };
        if let Some(block) = layout.block(block_id)
            && let Some(code) = block.body.code_scroll
        {
            self.overlays
                .reveal_code_x(block_id, caret_x - block.x - code.area.x, code);
        }
    }

    pub(crate) fn sync_embeds_shielded(&mut self) {
        let embeds_shielded = self.doc_panel_tab.is_some()
            || self.overlays.slash_menu().is_some()
            || self.overlays.linked_doc_menu().is_some()
            || self.overlays.equation_editor().is_some()
            || self.overlays.bookmark_prompt().is_some()
            || self.overlays.context_menu().is_some()
            || self.overlays.active_text_field().is_some()
            || self.overlays.dragged_block().is_some()
            || self.image_resize_drag.is_some()
            || self.scrollbar_drag.is_some()
            || self.editor.dragging
            || self.touch_selection_menu_open;
        if self.flow.embeds_shielded != embeds_shielded {
            self.flow.embeds_shielded = embeds_shielded;
            self.env_rev += 1;
            #[cfg(target_arch = "wasm32")]
            crate::wasm_preview::sync_embed_shield(embeds_shielded);
        }
    }

    /// Block id of the currently focused or selected code block, if any, so its
    /// floating toolbar stays visible while editing or inspecting it.
    pub(super) fn focused_code_block_id<'a>(&self, layout: &'a FlowLayout) -> Option<&'a str> {
        self.editor
            .selection
            .as_ref()
            .and_then(|sel| layout.block(&sel.focus.block_id))
            .filter(|b| matches!(b.body.kind, FlowKind::Code))
            .or_else(|| {
                self.editor
                    .block_selection
                    .iter()
                    .find_map(|id| layout.block(id))
                    .filter(|b| matches!(b.body.kind, FlowKind::Code))
            })
            .map(|b| b.block_id.as_str())
    }

    /// Block id of a singly selected `affine:image` block in Page mode, if any.
    pub(super) fn selected_image_block_id<'a>(&self, layout: &'a FlowLayout) -> Option<&'a str> {
        if self.editor.selection.is_some() || self.editor.block_selection.len() != 1 {
            return None;
        }
        layout
            .block(&self.editor.block_selection[0])
            .filter(|b| matches!(b.body.kind, FlowKind::Image))
            .map(|b| b.block_id.as_str())
    }

    pub(crate) fn cancel_image_resize_drag(&mut self) {
        if self.image_resize_drag.take().is_some()
            || self.flow.image_resize_preview.take().is_some()
        {
            self.flow.image_resize_preview = None;
            self.env_rev += 1;
        }
    }

    pub(crate) fn update_image_resize_drag(
        &mut self,
        mx: f32,
        pressed: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        const MIN_IMAGE_WIDTH: f32 = 50.0;
        let Some(drag) = self.image_resize_drag.as_mut() else {
            return false;
        };
        if !pressed {
            self.cancel_image_resize_drag();
            cx.notify();
            return false;
        }
        let dx = mx - drag.start_x;
        if dx.abs() >= 1.0 {
            drag.moved = true;
        }
        let delta_w = match (drag.align, drag.side) {
            (blocksuite_playground_doc::read::TextAlign::Center, ImageResizeSide::Right) => {
                2.0 * dx
            }
            (blocksuite_playground_doc::read::TextAlign::Center, ImageResizeSide::Left) => {
                -2.0 * dx
            }
            (_, ImageResizeSide::Right) => dx,
            (_, ImageResizeSide::Left) => -dx,
        };
        let min_w = MIN_IMAGE_WIDTH.min(drag.max_w);
        let new_w = (drag.start_w + delta_w).clamp(min_w, drag.max_w).round();
        let new_h = (new_w * drag.aspect).round().max(1.0);
        if (new_w, new_h) != (drag.preview_w, drag.preview_h) {
            drag.preview_w = new_w;
            drag.preview_h = new_h;
            self.flow.image_resize_preview = Some((drag.block_id.clone(), new_w, new_h));
            self.env_rev += 1;
            cx.notify();
        }
        true
    }

    pub(crate) fn finish_image_resize_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.image_resize_drag.take() else {
            return;
        };
        self.flow.image_resize_preview = None;
        self.env_rev += 1;
        if !drag.moved || (self.mode == crate::PlaygroundMode::Page && self.page_readonly) {
            cx.notify();
            return;
        }
        let now = self.now_ms(cx) as u64;
        let before = self.selection_snapshot();
        let commit = self.page_mut().ok().and_then(|page| {
            let _ = page.stop_capturing();
            let c = page
                .set_image_size(
                    &drag.block_id,
                    f64::from(drag.preview_w),
                    f64::from(drag.preview_h),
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
        self.editor.last_typing = None;
        self.did_edit(commit, None, window, cx);
        self.editor.reveal = false;
        self.set_block_selection(vec![drag.block_id], false, window, cx);
    }

    fn convert_image_to_card_view(
        &mut self,
        block_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> blocksuite_playground_doc::DocResult {
        use blocksuite_playground_doc::{DocError, read::BlockContent, schema::BlockSpec};

        if self.mode == crate::PlaygroundMode::Page && self.page_readonly {
            return Ok(());
        }
        let snapshot = self
            .snapshot
            .clone()
            .ok_or_else(|| DocError::InvalidState("missing page".into()))?;
        let Some((parent, slot)) = snapshot
            .root
            .as_ref()
            .and_then(|root| find_parent(root, block_id))
        else {
            return Ok(());
        };
        let (source_id, caption) = match &parent.children[slot].content {
            BlockContent::Image {
                source_id, caption, ..
            } if !source_id.is_empty() => (source_id.clone(), caption.clone()),
            _ => return Ok(()),
        };
        let (size, mime_type, ext) = match self.state.blobs.get(&source_id) {
            Some(bytes) => {
                let (m, e) = sniff_image_mime_and_ext(bytes);
                (bytes.len() as i64, m.to_string(), e)
            }
            None => (0, "image/png".to_string(), "png"),
        };
        let name = if caption.trim().is_empty() {
            format!("image.{ext}")
        } else {
            caption.trim().to_string()
        };
        let parent_id = parent.id.clone();
        let fresh = self.fresh_block_id();
        let spec = BlockSpec::Attachment {
            name,
            size,
            mime_type,
            source_id,
            embed: false,
            caption,
        };
        let before = self.selection_snapshot();
        let now = self.now_ms(cx) as u64;
        let page = self.page_mut()?;
        page.stop_capturing()?;
        let commit = page.structural_edit(now, |page| {
            page.add_block(&fresh, spec, Some(&parent_id), Some(slot as u64 + 1), now)?;
            page.delete_block_subtree(&parent_id, block_id, now)?;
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
        self.editor.reveal = false;
        self.set_block_selection(vec![fresh], false, window, cx);
        Ok(())
    }

    /// Stores and uploads an arbitrary file blob under its base64url SHA-256 `sourceId` and inserts
    /// an `affine:attachment` card (`embed: true` for valid PDFs, `false` for general attachments).
    pub fn insert_picked_attachment_bytes(
        &mut self,
        bytes: &[u8],
        name: &str,
        mime_type: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> blocksuite_playground_doc::DocResult {
        use blocksuite_playground_doc::schema::BlockSpec;

        if bytes.is_empty() || bytes.len() > 64 * 1024 * 1024 {
            return Ok(());
        }
        let trimmed_name = name.trim();
        let trimmed_mime = mime_type.trim();
        let is_pdf = bytes.len() >= 5
            && bytes.starts_with(b"%PDF-")
            && (trimmed_mime.eq_ignore_ascii_case("application/pdf")
                || trimmed_name.to_ascii_lowercase().ends_with(".pdf"));
        let resolved_name = if trimmed_name.is_empty() {
            if is_pdf {
                "document.pdf".to_string()
            } else {
                "attachment".to_string()
            }
        } else {
            trimmed_name.to_string()
        };
        let resolved_mime = if is_pdf {
            "application/pdf".to_string()
        } else if trimmed_mime.is_empty() {
            "application/octet-stream".to_string()
        } else {
            trimmed_mime.to_string()
        };
        let source_id = super::sha256_base64url(bytes);
        let shared_bytes = std::sync::Arc::new(bytes.to_vec());
        self.state
            .blobs
            .insert(source_id.clone(), shared_bytes.clone());
        self.queue_blob_upload(source_id.clone(), shared_bytes, cx);
        let spec = BlockSpec::Attachment {
            name: resolved_name,
            size: bytes.len() as i64,
            mime_type: resolved_mime,
            source_id,
            embed: is_pdf,
            caption: String::new(),
        };
        if let Some((anchor_id, remove_empty)) = self.pending_media_anchor.take()
            && self
                .snapshot
                .as_ref()
                .and_then(|s| s.block(&anchor_id))
                .is_some()
        {
            if let Some(fresh) =
                self.insert_sibling_after_block(&anchor_id, spec, false, remove_empty, window, cx)?
                && remove_empty
            {
                self.set_block_selection(vec![fresh], false, window, cx);
            }
            return Ok(());
        }
        if self.editor.selection.is_some() {
            let _ = self.insert_sibling_block(spec, false, false, window, cx)?;
            return Ok(());
        }
        let Some(anchor_id) = self.snapshot.as_ref().and_then(|snap| {
            let root = snap.root.as_ref()?;
            let note = root.children.iter().find(|c| {
                matches!(
                    c.content,
                    blocksuite_playground_doc::read::BlockContent::Note { .. }
                )
            })?;
            note.children.first().map(|c| c.id.clone())
        }) else {
            return Ok(());
        };
        let _ = self.insert_sibling_after_block(&anchor_id, spec, false, false, window, cx)?;
        Ok(())
    }

    /// Stores and uploads a PDF blob under its base64url SHA-256 `sourceId` and inserts an
    /// embedded `affine:attachment` block (`embed: true`) so Hayro renders its pages in-document.
    pub fn insert_picked_pdf_bytes(
        &mut self,
        bytes: &[u8],
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> blocksuite_playground_doc::DocResult {
        if bytes.len() < 5 || bytes.len() > 64 * 1024 * 1024 || !bytes.starts_with(b"%PDF-") {
            return Ok(());
        }
        let pdf_name = if name.trim().is_empty() {
            "document.pdf"
        } else {
            name.trim()
        };
        self.insert_picked_attachment_bytes(bytes, pdf_name, "application/pdf", window, cx)
    }

    /// Handle code-block preview toggling, image selection/resize/toolbar, and external embed
    /// block selection / URL open. Returns `true` when the event was consumed.
    pub(super) fn handle_embed_and_code_event(
        &mut self,
        event: &OverlayEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use blocksuite_playground_doc::read::{BlockContent, ExternalEmbedKind, TextAlign};

        match event {
            OverlayEvent::SelectImageBlock(block_id) => {
                self.finish_inline_targets(
                    super::InlineTargetEnd::CommitPreedit,
                    Some(window),
                    Some(cx),
                );
                self.editor_focus.focus(window, cx);
                self.set_block_selection(vec![block_id.clone()], false, window, cx);
                true
            }
            OverlayEvent::ImageResizeStart {
                block_id,
                side,
                start_x,
            } => {
                if self.mode == crate::PlaygroundMode::Page && self.page_readonly {
                    return true;
                }
                let Some(layout) = self.flow_layout() else {
                    return true;
                };
                let Some(flow_block) = layout
                    .block(block_id)
                    .filter(|b| b.body.is_resizable_image())
                else {
                    return true;
                };
                let Some(img_box) = flow_block.body.image_box() else {
                    return true;
                };
                let align = self
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.block(block_id))
                    .and_then(|n| match &n.content {
                        BlockContent::Image { text_align, .. } => *text_align,
                        _ => None,
                    })
                    .unwrap_or(TextAlign::Center);
                let start_w = img_box.w.max(1.0);
                let start_h = img_box.h.max(1.0);
                self.image_resize_drag = Some(ImageResizeDrag {
                    block_id: block_id.clone(),
                    side: *side,
                    start_x: *start_x,
                    start_w,
                    max_w: flow_block.body.width.max(50.0),
                    aspect: (start_h / start_w).max(0.05),
                    align,
                    preview_w: start_w,
                    preview_h: start_h,
                    moved: false,
                });
                self.flow.image_resize_preview = Some((block_id.clone(), start_w, start_h));
                self.env_rev += 1;
                self.set_block_selection(vec![block_id.clone()], false, window, cx);
                true
            }
            OverlayEvent::ImageToolbarAction { block_id, action } => {
                match action {
                    ImageToolbarAction::Caption => {
                        self.dispatch_overlay(
                            OverlayEvent::OpenCaptionPrompt {
                                block_id: block_id.clone(),
                            },
                            window,
                            cx,
                        );
                    }
                    ImageToolbarAction::Align(align) => {
                        let _ = self.run_overlay_edit(
                            DocEdit::SetProp {
                                block_id: block_id.clone(),
                                key: "prop:textAlign",
                                value: y_octo::Any::String(align.as_str().to_string()),
                            },
                            window,
                            cx,
                        );
                    }
                    ImageToolbarAction::Copy => {
                        let _ = self.execute_block_menu_action(
                            block_id,
                            BlockMenuAction::Copy,
                            window,
                            cx,
                        );
                    }
                    ImageToolbarAction::Duplicate => {
                        let _ = self.execute_block_menu_action(
                            block_id,
                            BlockMenuAction::Duplicate,
                            window,
                            cx,
                        );
                    }
                    ImageToolbarAction::TurnIntoCardView => {
                        let _ = self.convert_image_to_card_view(block_id, window, cx);
                    }
                    ImageToolbarAction::Delete => {
                        let _ = self.execute_block_menu_action(
                            block_id,
                            BlockMenuAction::Delete,
                            window,
                            cx,
                        );
                    }
                }
                true
            }
            OverlayEvent::ToggleCodePreview(block_id) => {
                let supported = self
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.block(block_id))
                    .and_then(|n| match &n.content {
                        BlockContent::Code { language, .. } => {
                            crate::block_flow::CodePreviewKind::from_language(language)
                        }
                        _ => None,
                    })
                    .is_some_and(crate::block_flow::code_preview_supported);
                if !supported {
                    return true;
                }
                let id = block_id.clone();
                if !self.flow.code_preview_blocks.remove(&id) {
                    self.flow.code_preview_blocks.insert(id);
                }
                self.env_rev += 1;
                cx.notify();
                true
            }
            OverlayEvent::ExternalEmbedInteract { block_id, activate } => {
                // Real block selection (aligns with Image / Bookmark blocks: clears text caret,
                // highlights block with the standard selection ring, and Backspace deletes it).
                self.finish_inline_targets(
                    super::InlineTargetEnd::CommitPreedit,
                    Some(window),
                    Some(cx),
                );
                self.set_block_selection(vec![block_id.clone()], false, window, cx);

                if *activate
                    && let Some(node) = self.snapshot.as_ref().and_then(|s| s.block(block_id))
                    && let BlockContent::ExternalEmbed { kind, url, .. } = &node.content
                {
                    if *kind == ExternalEmbedKind::Html {
                        #[cfg(target_arch = "wasm32")]
                        {
                            let current = self
                                .flow
                                .embed_states
                                .get(block_id)
                                .copied()
                                .unwrap_or_default();
                            let next = if current == EmbedCardState::Active {
                                EmbedCardState::Idle
                            } else {
                                EmbedCardState::Active
                            };
                            self.flow.embed_states.insert(block_id.clone(), next);
                            self.env_rev += 1;
                        }
                    } else {
                        let trimmed = url.trim();
                        if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
                            self.last_opened_link_url = Some(trimmed.to_string());
                            cx.open_url(trimmed);
                        }
                    }
                }
                cx.notify();
                true
            }
            OverlayEvent::JumpToSurfaceRef { reference } => {
                let target_bounds = self
                    .snapshot
                    .as_deref()
                    .and_then(|snap| crate::block_flow::surface_ref_target_bounds(snap, reference));
                self.set_mode(crate::PlaygroundMode::Edgeless, window, cx);
                if let Some((x, y, w, h)) = target_bounds {
                    let vp = window.viewport_size();
                    let vp_size = ui::size(
                        vp.width.max(ui::px(1.0)),
                        (vp.height - ui::px(crate::TOPBAR_HEIGHT)).max(ui::px(1.0)),
                    );
                    self.edgeless.camera_initialized = true;
                    self.edgeless_camera_transition = None;
                    self.edgeless.camera.fit_to_bounds(
                        crate::edgeless::WorldRect { x, y, w, h },
                        vp_size,
                        64.0,
                    );
                    cx.notify();
                }
                true
            }
            _ => false,
        }
    }

    /// Reconcile every active HTML code preview and active `ExternalEmbedKind::Html` iframe
    /// against `#embed-layer` on every frame (keeps coordinates synced on scroll/resize,
    /// leaves top control bars uncovered, hides offscreen entries, and unmounts stale/Edgeless
    /// entries while revoking their `blob:` URLs).
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn reconcile_wasm_html_embeds(&self, viewport_width: f32, viewport_height: f32) {
        use blocksuite_playground_doc::read::{BlockContent, ExternalEmbedKind};

        use crate::{
            PlaygroundMode, TOPBAR_HEIGHT,
            block_flow::{CODE_PADDING, CodePreviewKind},
            wasm_preview::{HtmlEmbedMount, reconcile_html_embeds},
        };

        if self.mode != PlaygroundMode::Page {
            reconcile_html_embeds(&[]);
            return;
        }
        let (Some(snap), Some(layout)) = (self.snapshot.as_ref(), self.flow_layout()) else {
            reconcile_html_embeds(&[]);
            return;
        };

        let geom = self.current_page_geometry(viewport_width);
        let vp_top = TOPBAR_HEIGHT;
        let vp_bottom = TOPBAR_HEIGHT + viewport_height;
        let mut mounts = Vec::new();

        for b in &layout.blocks {
            let Some(node) = snap.block(&b.block_id) else {
                continue;
            };
            match &node.content {
                BlockContent::Code { language, text, .. }
                    if self.flow.code_preview_blocks.contains(&b.block_id)
                        && CodePreviewKind::from_language(language)
                            == Some(CodePreviewKind::Html) =>
                {
                    let (pad_x, pad_y) = CODE_PADDING;
                    let header_h = 34.0;
                    let raw_top = TOPBAR_HEIGHT + b.y + header_h - self.scroll_y;
                    let raw_bottom = TOPBAR_HEIGHT + b.y + b.body.height - pad_y - self.scroll_y;
                    let clipped_top = raw_top.max(vp_top);
                    let clipped_bottom = raw_bottom.min(vp_bottom);
                    let w = (b.body.width - pad_x * 2.0).max(0.0);
                    let h = (clipped_bottom - clipped_top).max(0.0);
                    mounts.push(HtmlEmbedMount {
                        id: format!("code-html-{}", b.block_id),
                        html: text.clone(),
                        x: geom.column_x + b.x + pad_x,
                        y: clipped_top,
                        w,
                        h,
                        visible: !self.flow.embeds_shielded && w > 0.0 && h > 0.0,
                    });
                }
                BlockContent::ExternalEmbed {
                    kind: ExternalEmbedKind::Html,
                    html,
                    ..
                } if self.flow.embed_states.get(&b.block_id) == Some(&EmbedCardState::Active) => {
                    let pad = 14.0;
                    let header_h = 48.0;
                    let raw_top = TOPBAR_HEIGHT + b.y + header_h - self.scroll_y;
                    let raw_bottom = TOPBAR_HEIGHT + b.y + b.body.height - pad - self.scroll_y;
                    let clipped_top = raw_top.max(vp_top);
                    let clipped_bottom = raw_bottom.min(vp_bottom);
                    let w = (b.body.width - pad * 2.0).max(0.0);
                    let h = (clipped_bottom - clipped_top).max(0.0);
                    mounts.push(HtmlEmbedMount {
                        id: format!("ext-html-{}", b.block_id),
                        html: html.clone().unwrap_or_default(),
                        x: geom.column_x + b.x + pad,
                        y: clipped_top,
                        w,
                        h,
                        visible: !self.flow.embeds_shielded && w > 0.0 && h > 0.0,
                    });
                }
                _ => {}
            }
        }
        use std::cell::RefCell;
        thread_local! {
            static LAST_RECONCILED_JSON: RefCell<String> = const { RefCell::new(String::new()) };
        }
        let next_json = if mounts.is_empty() {
            "[]".to_string()
        } else {
            serde_json::to_string(&mounts).unwrap_or_else(|_| "[]".to_string())
        };
        let changed = LAST_RECONCILED_JSON.with(|slot| {
            let mut prev = slot.borrow_mut();
            if *prev == next_json {
                false
            } else {
                *prev = next_json;
                true
            }
        });
        if changed {
            reconcile_html_embeds(&mounts);
        }
    }
}
