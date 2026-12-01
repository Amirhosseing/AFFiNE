//! PlaygroundView glue for desktop Page-mode thin scrollbar thumb dragging, track clicks,
//! and window-root pointer move/up dispatch.

use ui::{AnyElement, Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Window};

use crate::{PlaygroundMode, PlaygroundView, theme::Palette};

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
            if event.pressed_button.is_none()
                && self.database_layer_shields_point(event.position, window)
            {
                if self.overlays.hovered_block().is_some() {
                    self.overlays.hide_hover();
                    cx.notify();
                }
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
        let (lx, ly) = self.window_to_canvas_local(event.position);
        self.dispatch_overlay(
            OverlayEvent::PointerMoved {
                x: lx,
                y: ly + self.topbar_height(),
                pressed,
            },
            window,
            cx,
        );
        if self.overlays.is_hscroll_dragging() {
            return;
        }
        self.sync_link_popup_for_hover(mx, my, pressed, window, cx);
        if self.caption_editor.as_ref().is_some_and(|ed| ed.dragging) {
            self.caption_editor_mouse_move(event, window, cx);
            return;
        }
        if self.mode == PlaygroundMode::Edgeless {
            self.on_edgeless_pointer_move(event, window, cx);
            return;
        }
        if self.mode == PlaygroundMode::Page
            && self
                .image_resize_drag
                .as_ref()
                .is_some_and(|d| !d.via_touch)
            && self.update_image_resize_drag(mx, pressed, cx)
        {
            return;
        }
        if self.mode == PlaygroundMode::Page
            && self.overlays.dragged_block().is_none()
            && !self.overlays.marquee_active()
        {
            if self.overlays.table_hover.add_drag.is_some()
                || self
                    .table_cell
                    .as_ref()
                    .is_some_and(|c| c.dragging || c.col_resize_drag.is_some())
            {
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

    /// Whether an open database popover or record peek covers `pos`, so the blocks under it
    /// show no hover handle.
    fn database_layer_shields_point(&self, pos: ui::Point<ui::Pixels>, window: &Window) -> bool {
        if self.database_record_sheet.is_some() {
            return true;
        }
        let (x, y) = (f32::from(pos.x), f32::from(pos.y));
        self.flow_layout().is_some_and(|layout| {
            self.database_popover_overlay(&layout, window)
                .is_some_and(|(_, overlay)| overlay.bounds.contains(x, y))
        })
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
        if self
            .image_resize_drag
            .as_ref()
            .is_some_and(|d| !d.via_touch)
        {
            self.finish_image_resize_drag(window, cx);
        }
        self.finish_table_add_drag(window, cx);
        self.finish_table_col_resize_drag(window, cx);
        if let Some(cell) = self.table_cell.as_mut() {
            cell.dragging = false;
        }
        if let Some(ed) = self.caption_editor.as_mut() {
            ed.dragging = false;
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
        let (origin, canvas_size) = self.canvas_rect(window);
        let vp_w = f32::from(canvas_size.width);
        let vp_h = f32::from(canvas_size.height).max(0.0);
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
        let local_y = f32::from(event.position.y) - f32::from(origin.y);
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
        let (origin, canvas_size) = self.canvas_rect(window);
        let vp_w = f32::from(canvas_size.width);
        let vp_h = f32::from(canvas_size.height).max(0.0);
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
        let local_y = y - f32::from(origin.y);
        let next = metrics.scroll_y_for_thumb_drag(local_y, drag.grab_offset_y, self.max_scroll);
        if (next - self.scroll_y).abs() > 0.5 {
            self.scroll_y = next;
            cx.notify();
        }
        true
    }

    /// Screen-space popovers of the Page view (plus desktop context overlays in any mode),
    /// drawn above the whole window.
    pub(crate) fn overlay_popovers(
        &mut self,
        palette: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let now_ms = self.now_ms(cx);
        let local_collapsed = self.flow.local_collapsed.clone();
        let mut elements = if let Some((snapshot, layout, transform)) = self.active_overlay_target()
        {
            if self.mode == PlaygroundMode::Edgeless {
                let selection = (!self.edgeless_readonly && !self.editor.dragging)
                    .then(|| self.selection_format(&layout))
                    .flatten();
                let scene = self.overlay_scene_with_transform(
                    &snapshot,
                    &layout,
                    window.layout_direction(),
                    selection.as_ref(),
                    transform,
                    &local_collapsed,
                );
                let input = self.link_input_state();
                self.overlays.reconcile_edgeless(&scene, now_ms, window);
                if input != self.link_input_state() {
                    window.notify_text_input_changed(&self.editor_focus);
                    window.notify_text_selection_changed(&self.editor_focus);
                }
                if self.overlays.slash_menu().is_none() {
                    self.editor.slash_trigger = None;
                }
                let mut els = self.overlays.popovers(&scene, palette, now_ms, window, cx);
                els.extend(self.render_edgeless_table_toolbar(&layout, transform, palette, cx));
                els
            } else {
                let scene = self.overlay_scene_with_transform(
                    &snapshot,
                    &layout,
                    window.layout_direction(),
                    None,
                    transform,
                    &local_collapsed,
                );
                let mut out = self.overlays.popovers(&scene, palette, now_ms, window, cx);
                out.extend(self.overlays.render_lightbox(
                    &scene,
                    &self.images,
                    palette,
                    now_ms,
                    cx,
                ));
                out
            }
        } else {
            Vec::new()
        };
        elements.extend(self.overlays.context_overlays(
            self.window_size,
            palette,
            now_ms,
            window,
            cx,
        ));
        elements
    }
}
