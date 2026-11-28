//! Non-focus-stealing lightweight capsule for inline hyperlinks (`affine-link-popover`)
//! and `@reference` chips (`reference-popup`) on desktop and mobile.

use ui::{
    AnyElement, ClickEvent, Context, FontWeight, MouseButton, MouseDownEvent, SharedString, div,
    prelude::*, px,
};

use crate::{
    block_flow::FlowRect,
    theme::{Palette, TYPOGRAPHY},
};

use super::{
    OverlayEvent, OverlayHost, OverlayScene, Overlays, POPOVER_BORDER, POPOVER_EDGE_MARGIN,
    POPOVER_GAP, Placement, Presence, TOOLBAR_PADDING, TOOLBAR_RADIUS, emit, icon, place,
    place_popover,
};

/// Target inspected by the lightweight link / reference capsule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkPopupTarget {
    Link {
        block_id: String,
        start_utf16: usize,
        end_utf16: usize,
        url: String,
    },
    Reference {
        block_id: String,
        utf16_offset: usize,
        page_id: String,
        title: String,
    },
}

impl LinkPopupTarget {
    pub fn block_id(&self) -> &str {
        match self {
            Self::Link { block_id, .. } | Self::Reference { block_id, .. } => block_id,
        }
    }

    pub fn display_label(&self) -> &str {
        match self {
            Self::Link { url, .. } => url.as_str(),
            Self::Reference { title, .. } => {
                if title.is_empty() {
                    "Untitled"
                } else {
                    title.as_str()
                }
            }
        }
    }
}

/// Action triggered from the link / reference lightweight capsule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkPopupAction {
    Open,
    Edit,
    Copy,
    ConvertToCard,
    Unlink,
}

/// Open state of the non-focus-stealing link / reference capsule.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkPopupState {
    pub target: LinkPopupTarget,
    pub anchor_world: FlowRect,
    /// True when opened by desktop hover (dismisses when pointer leaves anchor + capsule).
    pub from_hover: bool,
    pub presence: Presence,
    pub rect: Option<FlowRect>,
}

impl Overlays {
    /// Active (non-closing) link / reference popup capsule.
    pub fn link_popup(&self) -> Option<&LinkPopupState> {
        self.link_popup
            .as_ref()
            .filter(|popup| !popup.presence.closing)
    }

    /// Open or update the lightweight link / reference capsule without stealing focus.
    pub fn open_link_popup(
        &mut self,
        target: LinkPopupTarget,
        anchor_world: FlowRect,
        from_hover: bool,
        now_ms: f64,
    ) {
        if let Some(existing) = self.link_popup.as_mut()
            && existing.target == target
            && !existing.presence.closing
        {
            existing.anchor_world = anchor_world;
            if !from_hover {
                existing.from_hover = false;
            }
            return;
        }
        let presence = match self.link_popup.take() {
            Some(prev) => prev.presence.reopened(now_ms),
            None => Presence::opening(now_ms),
        };
        self.link_popup = Some(LinkPopupState {
            target,
            anchor_world,
            from_hover,
            presence,
            rect: None,
        });
    }

    /// Dismiss the lightweight link / reference capsule.
    pub fn close_link_popup(&mut self, now_ms: f64) -> bool {
        match self
            .link_popup
            .as_mut()
            .filter(|popup| !popup.presence.closing)
        {
            Some(popup) => {
                popup.presence.close(now_ms);
                true
            }
            None => false,
        }
    }

    fn compute_link_popup_rect(popup: &LinkPopupState, scene: &OverlayScene<'_>) -> FlowRect {
        let anchor = scene.world_to_screen(&popup.anchor_world);
        let viewport = scene.popover_viewport();
        let touch = scene.form_factor != crate::block_flow::FormFactor::Desktop;
        let btn_h = if touch { 32.0 } else { 26.0 };
        let pad = TOOLBAR_PADDING;
        let is_ref = matches!(popup.target, LinkPopupTarget::Reference { .. });
        let label_text = popup.target.display_label();
        let est_label_w = (label_text.chars().count() as f32 * 7.6 + 20.0).clamp(64.0, 172.0);
        let actions_w = if is_ref {
            54.0 + 44.0 + 44.0 + 54.0 + 12.0
        } else {
            54.0 + 42.0 + 44.0 + 48.0 + 12.0
        };
        let raw_w = 2.0 * (pad + POPOVER_BORDER) + est_label_w + 13.0 + actions_w;
        let max_w = (viewport.w - 2.0 * POPOVER_EDGE_MARGIN).max(180.0);
        let width = raw_w.min(max_w).round();
        let height = (btn_h + 2.0 * (pad + POPOVER_BORDER)).round();
        place_popover(
            anchor,
            (width, height),
            viewport,
            Placement::BelowStart,
            POPOVER_GAP,
            POPOVER_EDGE_MARGIN,
        )
        .rect
    }

    fn rect_or_bridge_contains(rect: FlowRect, anchor: FlowRect, x: f32, y: f32) -> bool {
        let pad = 10.0;
        let expanded = FlowRect::new(
            rect.x - pad,
            rect.y - pad,
            rect.w + 2.0 * pad,
            rect.h + 2.0 * pad,
        );
        if expanded.contains(x, y) {
            return true;
        }
        let bridge_top = anchor.y.min(rect.y) - 4.0;
        let bridge_bottom = anchor.bottom().max(rect.bottom()) + 4.0;
        let bridge_left = anchor.x.min(rect.x) - 4.0;
        let bridge_right = anchor.right().max(rect.right()) + 4.0;
        x >= bridge_left && x <= bridge_right && y >= bridge_top && y <= bridge_bottom
    }

    /// True if `(x, y)` is inside the open link popup rect or the small hover bridge
    /// connecting it to its anchor rect (computing placement on the fly if `rect` has not yet
    /// painted its first frame). If the popup just started fading from hover and the pointer
    /// re-enters it while still visible, promotes it back to open so clicks never fall through.
    pub fn retain_or_reopen_link_popup_on_hover(
        &mut self,
        scene: &OverlayScene<'_>,
        x: f32,
        y: f32,
        now_ms: f64,
    ) -> bool {
        let Some(popup) = self.link_popup.as_mut() else {
            return false;
        };
        if popup.presence.gone(now_ms) {
            return false;
        }
        let rect = popup
            .rect
            .unwrap_or_else(|| Self::compute_link_popup_rect(popup, scene));
        let anchor = scene.world_to_screen(&popup.anchor_world);
        if !Self::rect_or_bridge_contains(rect, anchor, x, y) {
            return false;
        }
        if popup.presence.closing {
            popup.presence = popup.presence.reopened(now_ms);
        }
        true
    }

    /// True if `(x, y)` is inside the open link popup rect or the small hover bridge
    /// connecting it to its anchor rect.
    pub fn link_popup_contains_hover(&self, scene: &OverlayScene<'_>, x: f32, y: f32) -> bool {
        let Some(popup) = self.link_popup() else {
            return false;
        };
        let rect = popup
            .rect
            .unwrap_or_else(|| Self::compute_link_popup_rect(popup, scene));
        let anchor = scene.world_to_screen(&popup.anchor_world);
        Self::rect_or_bridge_contains(rect, anchor, x, y)
    }

    pub(super) fn render_link_popup<V: OverlayHost>(
        &mut self,
        scene: &OverlayScene<'_>,
        palette: &Palette,
        now_ms: f64,
        cx: &mut Context<V>,
    ) -> Option<AnyElement> {
        // Suppress while format toolbar, slash menu, or text field owns the anchor.
        if self.open_toolbar().is_some()
            || self.slash_menu().is_some()
            || self.linked_doc_menu().is_some()
            || self.active_text_field().is_some()
        {
            return None;
        }
        let popup = self.link_popup.as_mut()?;
        popup.rect = None;
        let progress = popup.presence.progress(now_ms);
        if popup.presence.closing && progress <= 0.0 {
            return None;
        }
        let interactive = !popup.presence.closing;
        let progress = if interactive {
            progress.max(0.01)
        } else {
            progress
        };
        if !scene.anchor_visible(&popup.anchor_world) {
            if popup.from_hover {
                self.link_popup = None;
            }
            return None;
        }
        let touch = scene.form_factor != crate::block_flow::FormFactor::Desktop;
        let btn_h = if touch { 32.0 } else { 26.0 };
        let pad = TOOLBAR_PADDING;
        let is_ref = matches!(popup.target, LinkPopupTarget::Reference { .. });
        let label_text = popup.target.display_label().to_string();
        let actions_w = if is_ref {
            54.0 + 44.0 + 44.0 + 54.0 + 12.0
        } else {
            54.0 + 42.0 + 44.0 + 48.0 + 12.0
        };
        let placed_rect = Self::compute_link_popup_rect(popup, scene);
        let label_w = (placed_rect.w - 2.0 * (pad + POPOVER_BORDER) - 13.0 - actions_w).max(36.0);
        popup.rect = Some(placed_rect);

        let hover = palette.hover;
        let radius = TOOLBAR_RADIUS - TOOLBAR_PADDING;
        let make_btn = |id: &'static str,
                        snap_suffix: &'static str,
                        text: &'static str,
                        w: f32,
                        action: LinkPopupAction,
                        cx: &mut Context<V>| {
            let mut el = div()
                .id(id)
                .flex_none()
                .w(px(w))
                .h(px(btn_h))
                .rounded(px(radius))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(TYPOGRAPHY.font_xs_px))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if action == LinkPopupAction::Open {
                    palette.brand
                } else {
                    palette.text_primary
                })
                .snapshot(
                    SharedString::from(format!("overlay.link_popup.{snap_suffix}")),
                    Some("overlay.link_popup"),
                )
                .snapshot_text(text)
                .child(text);
            if interactive {
                el = el
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| {
                        OverlayEvent::LinkPopupAction(action)
                    }));
            }
            el
        };

        let mut root = place(placed_rect)
            .id("link-popup")
            .flex()
            .items_center()
            .gap(px(4.0))
            .p(px(pad))
            .rounded(px(TOOLBAR_RADIUS))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .shadow(palette.theme.shadows("--affine-toolbar-shadow").into())
            .opacity(progress)
            .snapshot("overlay.link_popup", Some("root.canvas"))
            .snapshot_focused(interactive)
            .snapshot_text(label_text.clone());
        if interactive {
            root = root
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(emit(cx, |_: &MouseDownEvent| OverlayEvent::CloseLinkPopup));
        }

        let icon_name = if is_ref { "LinkedPageIcon" } else { "LinkIcon" };
        root = root
            .child(
                div()
                    .flex_none()
                    .w(px(label_w))
                    .h(px(btn_h))
                    .px(px(4.0))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .overflow_hidden()
                    .snapshot("overlay.link_popup.label", Some("overlay.link_popup"))
                    .snapshot_text(label_text.clone())
                    .child(icon(icon_name, 14.0, palette.icon))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(px(TYPOGRAPHY.font_xs_px))
                            .text_color(palette.text_secondary)
                            .child(label_text),
                    ),
            )
            .child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(palette.border))
            .child(make_btn(
                "link-popup-open",
                "open",
                "Open \u{2197}",
                54.0,
                LinkPopupAction::Open,
                cx,
            ));

        if is_ref {
            root = root
                .child(make_btn(
                    "link-popup-copy",
                    "copy",
                    "Copy",
                    44.0,
                    LinkPopupAction::Copy,
                    cx,
                ))
                .child(make_btn(
                    "link-popup-card",
                    "card",
                    "Card",
                    44.0,
                    LinkPopupAction::ConvertToCard,
                    cx,
                ))
                .child(make_btn(
                    "link-popup-unlink",
                    "unlink",
                    "Remove",
                    54.0,
                    LinkPopupAction::Unlink,
                    cx,
                ));
        } else {
            root = root
                .child(make_btn(
                    "link-popup-edit",
                    "edit",
                    "Edit",
                    42.0,
                    LinkPopupAction::Edit,
                    cx,
                ))
                .child(make_btn(
                    "link-popup-copy",
                    "copy",
                    "Copy",
                    44.0,
                    LinkPopupAction::Copy,
                    cx,
                ))
                .child(make_btn(
                    "link-popup-unlink",
                    "unlink",
                    "Unlink",
                    48.0,
                    LinkPopupAction::Unlink,
                    cx,
                ));
        }

        Some(root.into_any_element())
    }
}
