//! PlaygroundView glue for desktop Page-mode thin scrollbar thumb dragging, track clicks,
//! and window-root pointer move/up dispatch.

use ui::{Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Window};

use crate::{PlaygroundMode, PlaygroundView, TOPBAR_HEIGHT};

use super::{OverlayEvent, ScrollbarDrag, ScrollbarMetrics};

impl PlaygroundView {
    pub(crate) fn root_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode == PlaygroundMode::Page {
            if self.database_authoring_mouse_move(event, window, cx) {
                return;
            }
            if event.pressed_button != Some(MouseButton::Left) {
                if self.scrollbar_drag.take().is_some() {
                    cx.notify();
                }
            } else if self.update_scrollbar_drag(f32::from(event.position.y), window, cx) {
                return;
            }
        }
        let (mx, my, pressed) = (
            f32::from(event.position.x),
            f32::from(event.position.y),
            event.pressed_button == Some(MouseButton::Left),
        );
        self.dispatch_overlay(
            OverlayEvent::PointerMoved {
                x: mx,
                y: my,
                pressed,
            },
            window,
            cx,
        );
        self.sync_link_popup_for_hover(mx, my, pressed, window, cx);
        if self.mode == PlaygroundMode::Edgeless {
            self.on_edgeless_pointer_move(event, window, cx);
            return;
        }
        if self.mode == PlaygroundMode::Page && self.update_image_resize_drag(mx, pressed, cx) {
            return;
        }
        if self.mode == PlaygroundMode::Page && self.overlays.dragged_block().is_none() {
            if self.table_cell.as_ref().is_some_and(|c| c.dragging) {
                self.table_cell_mouse_move(event, window, cx);
                return;
            }
            let selecting = self.editor.dragging;
            self.editor_mouse_move(event, window, cx);
            if selecting && !self.editor.dragging {
                cx.notify();
            }
        }
    }

    pub(crate) fn root_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.scrollbar_drag.take().is_some() {
            cx.notify();
        }
        let _ = self.database_authoring_mouse_up(window, cx);
        self.finish_image_resize_drag(window, cx);
        if let Some(cell) = self.table_cell.as_mut() {
            cell.dragging = false;
        }
        if self.mode == PlaygroundMode::Edgeless {
            self.on_edgeless_left_up(event, window, cx);
        }
        self.editor.drag_moved = false;
        self.editor.drag_mode = crate::editor_session::DragSelectionMode::Character;
        // The selection is finished: the formatting toolbar may open over it.
        if std::mem::take(&mut self.editor.dragging) {
            cx.notify();
        }
        self.dispatch_overlay(OverlayEvent::PointerUp, window, cx);
    }
    /// Handle left mouse-down on the desktop Page scrollbar (thumb drag or track page-jump).
    pub(crate) fn on_scrollbar_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        let now_ms = self.now_ms(cx);
        self.overlays.close_context_menu(now_ms);
        let vp_w = self.window_size.0;
        let vp_h = (self.window_size.1 - TOPBAR_HEIGHT).max(0.0);
        let Some(metrics) = ScrollbarMetrics::compute(
            vp_w,
            vp_h,
            self.scroll_y,
            self.max_scroll,
            window.layout_direction(),
            self.form_factor.is_touch_form_factor() || self.edgeless_readonly,
        ) else {
            return;
        };
        let local_y = f32::from(event.position.y) - TOPBAR_HEIGHT;
        if metrics.hits_thumb(local_y) {
            self.scrollbar_drag = Some(ScrollbarDrag {
                grab_offset_y: local_y - metrics.thumb_top,
            });
            self.editor.dragging = false;
        } else {
            self.scroll_y =
                metrics.scroll_y_for_track_click(local_y, self.scroll_y, vp_h, self.max_scroll);
        }
        cx.notify();
    }

    /// Update `scroll_y` while dragging the desktop Page scrollbar thumb.
    pub(crate) fn update_scrollbar_drag(
        &mut self,
        y: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(drag) = self.scrollbar_drag else {
            return false;
        };
        let vp_w = self.window_size.0;
        let vp_h = (self.window_size.1 - TOPBAR_HEIGHT).max(0.0);
        let Some(metrics) = ScrollbarMetrics::compute(
            vp_w,
            vp_h,
            self.scroll_y,
            self.max_scroll,
            window.layout_direction(),
            self.form_factor.is_touch_form_factor() || self.edgeless_readonly,
        ) else {
            self.scrollbar_drag = None;
            return false;
        };
        let local_y = y - TOPBAR_HEIGHT;
        let next = metrics.scroll_y_for_thumb_drag(local_y, drag.grab_offset_y, self.max_scroll);
        if (next - self.scroll_y).abs() > 0.5 {
            self.scroll_y = next;
            cx.notify();
        }
        true
    }

    /// Reconcile every active HTML code preview and active `ExternalEmbedKind::Html` iframe
    /// against `#embed-layer` on every frame.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn reconcile_wasm_html_embeds(&self, viewport_width: f32, viewport_height: f32) {
        use blocksuite_playground_doc::read::{BlockContent, ExternalEmbedKind};

        use crate::{
            block_flow::{CODE_PADDING, CodePreviewKind, EmbedCardState},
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

        let mut push_mount = |id: String,
                              html: String,
                              b: &crate::block_flow::FlowBlock,
                              pad_x: f32,
                              pad_y: f32,
                              header_h: f32| {
            let top = (TOPBAR_HEIGHT + b.y + header_h - self.scroll_y).max(vp_top);
            let bot = (TOPBAR_HEIGHT + b.y + b.body.height - pad_y - self.scroll_y).min(vp_bottom);
            let (w, h) = ((b.body.width - pad_x * 2.0).max(0.0), (bot - top).max(0.0));
            mounts.push(HtmlEmbedMount {
                id,
                html,
                x: geom.column_x + b.x + pad_x,
                y: top,
                w,
                h,
                visible: !self.flow.embeds_shielded && w > 0.0 && h > 0.0,
            });
        };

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
                    push_mount(
                        format!("code-html-{}", b.block_id),
                        text.clone(),
                        b,
                        pad_x,
                        pad_y,
                        34.0,
                    );
                }
                BlockContent::ExternalEmbed {
                    kind: ExternalEmbedKind::Html,
                    html,
                    ..
                } if self.flow.embed_states.get(&b.block_id) == Some(&EmbedCardState::Active) => {
                    push_mount(
                        format!("ext-html-{}", b.block_id),
                        html.clone().unwrap_or_default(),
                        b,
                        14.0,
                        14.0,
                        48.0,
                    );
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
