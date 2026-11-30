//! Fullscreen image preview Lightbox (`overlay.image_lightbox`) opened by double-clicking
//! an `affine:image` block, with uniform aspect-preserving zoom (`25%..400%`), viewport clipping
//! and pan, mouse-wheel zoom, caption bar, and modal key capture.

use blocksuite_playground_doc::read::BlockContent;
use ui::{
    AnyElement, ClickEvent, Context, FontWeight, MouseButton, ScrollDelta, ScrollEvent,
    SharedString, div, img, prelude::*, px,
};

use crate::{
    block_flow::{FlowRect, ImageSlot},
    theme::{Palette, TYPOGRAPHY},
};

use super::{
    OverlayEvent, OverlayHost, OverlayScene, Overlays, Presence, emit, icon_rotated, place,
};

/// Active fullscreen image Lightbox state.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageLightboxState {
    pub block_id: String,
    pub zoom: f32,
    pub pan: (f32, f32),
    pub presence: Presence,
}

impl Overlays {
    /// Active (non-closing) image Lightbox, if open.
    pub fn image_lightbox(&self) -> Option<&ImageLightboxState> {
        self.image_lightbox
            .as_ref()
            .filter(|lb| !lb.presence.closing)
    }

    /// Open the fullscreen image Lightbox for `block_id` at `1.0x` zoom.
    pub fn open_image_lightbox(&mut self, block_id: String, now_ms: f64) {
        self.close_slash(now_ms);
        self.close_linked_doc(now_ms);
        self.close_link_popup(now_ms);
        self.close_context_menu(now_ms);
        self.close_block_menu(now_ms);
        let presence = match self.image_lightbox.take() {
            Some(prev) => prev.presence.reopened(now_ms),
            None => Presence::opening(now_ms),
        };
        self.image_lightbox = Some(ImageLightboxState {
            block_id,
            zoom: 1.0,
            pan: (0.0, 0.0),
            presence,
        });
    }

    /// Adjust the Lightbox zoom factor (clamped to `[0.25, 4.0]`; `0.0` resets to `1.0` and clears pan).
    pub fn set_image_lightbox_zoom(&mut self, delta: f32) -> bool {
        let Some(lb) = self
            .image_lightbox
            .as_mut()
            .filter(|lb| !lb.presence.closing)
        else {
            return false;
        };
        let next = if delta == 0.0 {
            1.0
        } else {
            (lb.zoom + delta).clamp(0.25, 4.0)
        };
        let reset_pan = delta == 0.0 || next <= 1.0;
        let changed = (next - lb.zoom).abs() > 0.001 || (reset_pan && lb.pan != (0.0, 0.0));
        lb.zoom = next;
        if reset_pan {
            lb.pan = (0.0, 0.0);
        }
        changed
    }

    /// Pan the zoomed Lightbox image by `(dx, dy)` in logical px.
    pub fn pan_image_lightbox(&mut self, dx: f32, dy: f32) -> bool {
        let Some(lb) = self
            .image_lightbox
            .as_mut()
            .filter(|lb| !lb.presence.closing)
        else {
            return false;
        };
        if (dx.abs() + dy.abs()) < 0.01 {
            return false;
        }
        lb.pan.0 += dx;
        lb.pan.1 += dy;
        true
    }

    /// Close the image Lightbox with a fade-out transition.
    pub fn close_image_lightbox(&mut self, now_ms: f64) -> bool {
        match self
            .image_lightbox
            .as_mut()
            .filter(|lb| !lb.presence.closing)
        {
            Some(lb) => {
                lb.presence.close(now_ms);
                true
            }
            None => false,
        }
    }

    pub(super) fn render_image_lightbox<V: OverlayHost>(
        &mut self,
        scene: &OverlayScene<'_>,
        images: &std::collections::HashMap<String, ImageSlot>,
        palette: &Palette,
        now_ms: f64,
        cx: &mut Context<V>,
    ) -> Option<AnyElement> {
        let lb_mut = self.image_lightbox.as_mut()?;
        let progress = lb_mut.presence.progress(now_ms);
        if lb_mut.presence.closing && progress <= 0.0 {
            return None;
        }
        let interactive = !lb_mut.presence.closing;
        let progress = if interactive {
            progress.max(0.01)
        } else {
            progress
        };
        let block_id = lb_mut.block_id.clone();
        let zoom = lb_mut.zoom;
        let (source_id, caption) =
            scene
                .snapshot
                .block(&block_id)
                .and_then(|n| match &n.content {
                    BlockContent::Image {
                        source_id, caption, ..
                    } => Some((source_id.as_str(), caption.as_str())),
                    _ => None,
                })?;
        let Some(ImageSlot::Ready(render_img)) = images.get(source_id) else {
            return None;
        };
        let (win_w, win_h) = scene.window;
        let touch = scene.form_factor != crate::block_flow::FormFactor::Desktop;
        let ctrl_h = if touch { 44.0 } else { 30.0 };
        let ctrl_min_w = if touch { 44.0 } else { 30.0 };
        let natural = render_img.size(0);
        let nw = (natural.width.0 as f32).max(1.0);
        let nh = (natural.height.0 as f32).max(1.0);
        let fit_max_w = (win_w - 96.0).max(120.0);
        let fit_max_h = (win_h - 140.0).max(120.0);
        let fit = (fit_max_w / nw).min(fit_max_h / nh).min(1.0);
        // Single uniform scale factor preserves exact aspect ratio across all zoom levels.
        let min_scale = 48.0 / nw.max(nh);
        let scale = (fit * zoom).max(min_scale);
        let img_w = (nw * scale).round().max(1.0);
        let img_h = (nh * scale).round().max(1.0);
        let clip_max_w = (win_w - 24.0).max(120.0);
        let clip_max_h = (win_h - 108.0).max(120.0);
        let viewport_w = img_w.min(clip_max_w).round();
        let viewport_h = img_h.min(clip_max_h).round();
        let max_pan_x = ((img_w - viewport_w).max(0.0)) * 0.5;
        let max_pan_y = ((img_h - viewport_h).max(0.0)) * 0.5;
        lb_mut.pan.0 = lb_mut.pan.0.clamp(-max_pan_x, max_pan_x);
        lb_mut.pan.1 = lb_mut.pan.1.clamp(-max_pan_y, max_pan_y);
        let (pan_x, pan_y) = lb_mut.pan;
        let img_left = ((viewport_w - img_w) * 0.5 + pan_x).round();
        let img_top = ((viewport_h - img_h) * 0.5 + pan_y).round();
        let pct_label = format!("{}%", (zoom * 100.0).round() as i32);

        let make_ctrl = |id: &'static str,
                         snap_suffix: &'static str,
                         label: String,
                         ev: OverlayEvent,
                         cx: &mut Context<V>| {
            let mut el = div()
                .id(id)
                .flex_none()
                .min_w(px(ctrl_min_w))
                .px(px(10.0))
                .h(px(ctrl_h))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(TYPOGRAPHY.font_xs_px))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.text_primary)
                .snapshot(
                    SharedString::from(format!("overlay.image_lightbox.{snap_suffix}")),
                    Some("overlay.image_lightbox"),
                )
                .snapshot_text(label.clone())
                .child(label);
            if interactive {
                let hover = palette.hover;
                el = el
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| ev.clone()));
            }
            el
        };

        let controls = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .p(px(4.0))
            .rounded(px(8.0))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .shadow(palette.theme.shadows("--affine-toolbar-shadow").into())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(make_ctrl(
                "lightbox-zoom-out",
                "zoom_out",
                "\u{2212}".into(),
                OverlayEvent::ImageLightboxZoom(-0.25),
                cx,
            ))
            .child(make_ctrl(
                "lightbox-zoom-reset",
                "zoom_reset",
                pct_label,
                OverlayEvent::ImageLightboxZoom(0.0),
                cx,
            ))
            .child(make_ctrl(
                "lightbox-zoom-in",
                "zoom_in",
                "+".into(),
                OverlayEvent::ImageLightboxZoom(0.25),
                cx,
            ))
            .child(
                div()
                    .id("lightbox-close")
                    .flex_none()
                    .w(px(ctrl_min_w))
                    .h(px(ctrl_h))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover({
                        let hover = palette.hover;
                        move |s| s.bg(hover)
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, |_: &ClickEvent| OverlayEvent::CloseImageLightbox))
                    .snapshot(
                        "overlay.image_lightbox.close",
                        Some("overlay.image_lightbox"),
                    )
                    .snapshot_text("Close")
                    .child(icon_rotated(
                        "PlusIcon",
                        16.0,
                        std::f32::consts::FRAC_PI_4,
                        palette.icon,
                    )),
            );

        let image_el = div()
            .id("image-lightbox-viewport")
            .relative()
            .w(px(viewport_w))
            .h(px(viewport_h))
            .rounded(px(6.0))
            .overflow_hidden()
            .snapshot(
                "overlay.image_lightbox.viewport",
                Some("overlay.image_lightbox"),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_: &ClickEvent, _, cx| cx.stop_propagation())
            .child(
                div()
                    .absolute()
                    .left(px(img_left))
                    .top(px(img_top))
                    .w(px(img_w))
                    .h(px(img_h))
                    .snapshot(
                        "overlay.image_lightbox.image",
                        Some("overlay.image_lightbox.viewport"),
                    )
                    .child(img(render_img.clone()).w(px(img_w)).h(px(img_h))),
            );

        let mut backdrop = place(FlowRect::new(0.0, 0.0, win_w, win_h))
            .id("image-lightbox")
            .bg(ui::hsla(0.0, 0.0, 0.0, 0.72 * progress))
            .opacity(progress)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.0))
            .snapshot("overlay.image_lightbox", Some("root.canvas"))
            .snapshot_focused(interactive)
            .child(image_el)
            .when(!caption.is_empty(), |el| {
                el.child(
                    div()
                        .px(px(12.0))
                        .py(px(4.0))
                        .rounded(px(6.0))
                        .bg(palette.panel.opacity(0.92))
                        .text_size(px(TYPOGRAPHY.font_xs_px))
                        .text_color(palette.text_primary)
                        .child(caption.to_string()),
                )
            })
            .child(controls);
        if interactive {
            backdrop = backdrop
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll(cx.listener(|view: &mut V, ev: &ScrollEvent, w, cx| {
                    cx.stop_propagation();
                    let dy = match ev.delta {
                        ScrollDelta::Pixels(p) => f32::from(p.y),
                        ScrollDelta::Lines(l) => l.y * 24.0,
                    };
                    if dy.abs() > 0.1 {
                        let step = if dy > 0.0 { 0.25 } else { -0.25 };
                        view.dispatch_overlay(OverlayEvent::ImageLightboxZoom(step), w, cx);
                    }
                }))
                .on_click(emit(cx, |_: &ClickEvent| OverlayEvent::CloseImageLightbox));
        }
        Some(backdrop.into_any_element())
    }
}
