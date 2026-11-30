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
    POPOVER_GAP, Placement, Presence, TOOLBAR_PADDING, TOOLBAR_RADIUS, embed_view_kind_for_url,
    emit, icon, place, place_popover,
};

/// Desktop hover delay before opening the inline link / `@reference` floating capsule (ms).
pub const LINK_HOVER_DELAY_MS: f64 = 500.0;

/// Compact domain + path preview for an inline URL (`https://www.affine.pro/docs/` -> `affine.pro/docs`).
pub fn domain_preview(url: &str) -> String {
    let trimmed = url.trim();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let without_www = without_scheme
        .strip_prefix("www.")
        .unwrap_or(without_scheme);
    let clean = without_www.trim_end_matches('/');
    if clean.is_empty() {
        trimmed.to_string()
    } else {
        clean.to_string()
    }
}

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
        /// False when inside `affine:table` or `affine:database` (`reference/configs/toolbar.ts:220`).
        can_convert: bool,
        /// False when self-referencing, targeting a node (`params`), or inside `edgeless-text` / `embed-synced-doc`.
        can_embed: bool,
    },
}

impl LinkPopupTarget {
    pub fn block_id(&self) -> &str {
        match self {
            Self::Link { block_id, .. } | Self::Reference { block_id, .. } => block_id,
        }
    }

    pub fn display_label(&self) -> String {
        match self {
            Self::Link { url, .. } => domain_preview(url),
            Self::Reference { title, .. } => {
                if title.is_empty() {
                    "Untitled".to_string()
                } else {
                    title.clone()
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
    EditAlias,
    Copy,
    ConvertToCard,
    ConvertToEmbed,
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

    fn actions_width_for_target(target: &LinkPopupTarget, readonly: bool, touch: bool) -> f32 {
        if readonly {
            // Open (54) + Copy (42) + gap
            return 54.0 + 42.0 + 6.0;
        }
        match target {
            LinkPopupTarget::Reference {
                can_convert,
                can_embed,
                ..
            } => {
                let mut w = 54.0 + 42.0 + 42.0 + 54.0 + 14.0;
                if !touch && *can_convert {
                    w += 42.0 + 4.0;
                    if *can_embed {
                        w += 48.0 + 4.0;
                    }
                }
                w
            }
            LinkPopupTarget::Link { url, .. } => {
                let mut w = 54.0 + 38.0 + 42.0 + 48.0 + 14.0;
                if !touch {
                    w += 42.0 + 4.0;
                    if embed_view_kind_for_url(url).is_some() {
                        w += 48.0 + 4.0;
                    }
                }
                w
            }
        }
    }

    fn compute_link_popup_rect(popup: &LinkPopupState, scene: &OverlayScene<'_>) -> FlowRect {
        let anchor = scene.world_to_screen(&popup.anchor_world);
        let viewport = scene.popover_viewport();
        let touch = scene.form_factor != crate::block_flow::FormFactor::Desktop;
        let btn_h = if touch { 32.0 } else { 26.0 };
        let pad = TOOLBAR_PADDING;
        let label_text = popup.target.display_label();
        let est_label_w = (label_text.chars().count() as f32 * 7.6 + 20.0).clamp(64.0, 160.0);
        let actions_w = Self::actions_width_for_target(&popup.target, scene.page_readonly, touch);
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
    /// connecting it to its anchor rect.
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
        let label_text = popup.target.display_label();
        let actions_w = Self::actions_width_for_target(&popup.target, scene.page_readonly, touch);
        let placed_rect = Self::compute_link_popup_rect(popup, scene);
        let label_w = (placed_rect.w - 2.0 * (pad + POPOVER_BORDER) - 13.0 - actions_w).max(36.0);
        popup.rect = Some(placed_rect);
        let target_clone = popup.target.clone();

        let hover_bg = palette.hover;
        let make_btn = |id: &'static str,
                        snap_suffix: &'static str,
                        label: &'static str,
                        btn_w: f32,
                        action: LinkPopupAction,
                        cx: &mut Context<V>| {
            let mut el = div()
                .id(id)
                .flex_none()
                .w(px(btn_w))
                .h(px(btn_h))
                .rounded(px(4.0))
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
                .snapshot_text(label)
                .child(label);
            if interactive {
                el = el
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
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
            .gap(px(2.0))
            .p(px(pad))
            .rounded(px(TOOLBAR_RADIUS))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .shadow(palette.theme.shadows("--affine-toolbar-shadow").into())
            .opacity(progress)
            .snapshot("overlay.link_popup", Some("root.canvas"))
            .snapshot_focused(interactive);

        if interactive {
            root = root
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(emit(cx, |_: &MouseDownEvent| OverlayEvent::CloseLinkPopup));
        }

        let leading_icon = if is_ref { "LinkedPageIcon" } else { "LinkIcon" };
        root = root
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(6.0))
                    .w(px(label_w))
                    .h(px(btn_h))
                    .overflow_hidden()
                    .snapshot("overlay.link_popup.label", Some("overlay.link_popup"))
                    .snapshot_text(label_text.clone())
                    .child(icon(leading_icon, 14.0, palette.icon))
                    .child(
                        div()
                            .flex_1()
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

        if scene.page_readonly {
            root = root.child(make_btn(
                "link-popup-copy",
                "copy",
                "Copy",
                42.0,
                LinkPopupAction::Copy,
                cx,
            ));
            return Some(root.into_any_element());
        }

        match target_clone {
            LinkPopupTarget::Reference {
                can_convert,
                can_embed,
                ..
            } => {
                root = root
                    .child(make_btn(
                        "link-popup-alias",
                        "alias",
                        "Alias",
                        42.0,
                        LinkPopupAction::EditAlias,
                        cx,
                    ))
                    .child(make_btn(
                        "link-popup-copy",
                        "copy",
                        "Copy",
                        42.0,
                        LinkPopupAction::Copy,
                        cx,
                    ));
                if !touch && can_convert {
                    root = root.child(make_btn(
                        "link-popup-card",
                        "card",
                        "Card",
                        42.0,
                        LinkPopupAction::ConvertToCard,
                        cx,
                    ));
                    if can_embed {
                        root = root.child(make_btn(
                            "link-popup-embed",
                            "embed",
                            "Embed",
                            48.0,
                            LinkPopupAction::ConvertToEmbed,
                            cx,
                        ));
                    }
                }
                root = root.child(make_btn(
                    "link-popup-unlink",
                    "unlink",
                    "Remove",
                    54.0,
                    LinkPopupAction::Unlink,
                    cx,
                ));
            }
            LinkPopupTarget::Link { url, .. } => {
                root = root
                    .child(make_btn(
                        "link-popup-edit",
                        "edit",
                        "Edit",
                        38.0,
                        LinkPopupAction::Edit,
                        cx,
                    ))
                    .child(make_btn(
                        "link-popup-copy",
                        "copy",
                        "Copy",
                        42.0,
                        LinkPopupAction::Copy,
                        cx,
                    ));
                if !touch {
                    root = root.child(make_btn(
                        "link-popup-card",
                        "card",
                        "Card",
                        42.0,
                        LinkPopupAction::ConvertToCard,
                        cx,
                    ));
                    if embed_view_kind_for_url(&url).is_some() {
                        root = root.child(make_btn(
                            "link-popup-embed",
                            "embed",
                            "Embed",
                            48.0,
                            LinkPopupAction::ConvertToEmbed,
                            cx,
                        ));
                    }
                }
                root = root.child(make_btn(
                    "link-popup-unlink",
                    "unlink",
                    "Unlink",
                    48.0,
                    LinkPopupAction::Unlink,
                    cx,
                ));
            }
        }

        Some(root.into_any_element())
    }
}
