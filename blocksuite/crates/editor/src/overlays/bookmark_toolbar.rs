//! Floating / bottom-docked selection toolbar for `affine:bookmark` blocks
//! (`overlay.bookmark_toolbar`): `Open`, `Edit`, view switcher (`Inline` / active `Card` /
//! conditional `Embed`), Page-mode card style (`Horizontal` / `List`), `Caption`, `Copy`,
//! `Duplicate`, and `Delete`, aligned with BlockSuite `0.27.5` `bookmark/configs/toolbar.ts`.

use blocksuite_playground_doc::read::BlockContent;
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
    POPOVER_GAP, Placement, TOOLBAR_BUTTON, TOOLBAR_GAP, TOOLBAR_PADDING, TOOLBAR_RADIUS,
    embed_view_kind_for_url, emit, icon, place, place_popover,
};

/// Card visual style for `affine:bookmark` (`prop:style`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookmarkCardStyle {
    Horizontal,
    List,
    Vertical,
    Cube,
}

impl BookmarkCardStyle {
    pub const ALL: [Self; 4] = [Self::Horizontal, Self::List, Self::Vertical, Self::Cube];
    pub const PAGE_STYLES: [Self; 2] = [Self::Horizontal, Self::List];

    pub const fn wire_value(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::List => "list",
            Self::Vertical => "vertical",
            Self::Cube => "cube",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Horizontal => "Wide",
            Self::List => "Compact",
            Self::Vertical => "Vertical",
            Self::Cube => "Cube",
        }
    }

    pub fn from_wire(raw: Option<&str>) -> Self {
        match raw.unwrap_or("horizontal") {
            "list" => Self::List,
            "vertical" => Self::Vertical,
            "cube" => Self::Cube,
            _ => Self::Horizontal,
        }
    }

    /// Toggle between Page-mode bookmark styles (`horizontal` <-> `list`, matching JS
    /// `bookmark/configs/toolbar.ts:248-255` which filters out Edgeless-only `vertical`/`cube`).
    pub const fn next_in_page(self) -> Self {
        match self {
            Self::Horizontal => Self::List,
            Self::List | Self::Vertical | Self::Cube => Self::Horizontal,
        }
    }
}

/// Actions offered by `overlay.bookmark_toolbar`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookmarkToolbarAction {
    Open,
    Copy,
    Edit,
    ConvertToInline,
    ConvertToEmbed,
    SetStyle(BookmarkCardStyle),
    Caption,
    Duplicate,
    Delete,
}

impl Overlays {
    pub(super) fn render_bookmark_toolbar<V: OverlayHost>(
        &mut self,
        scene: &OverlayScene<'_>,
        palette: &Palette,
        cx: &mut Context<V>,
    ) -> Option<AnyElement> {
        self.bookmark_toolbar_rect = None;
        if scene.page_readonly {
            return None;
        }
        let block_id = scene.selected_bookmark_block?;
        if self
            .bookmark_prompt()
            .is_some_and(|p| p.block_id == block_id)
        {
            return None;
        }
        let flow_block = scene.layout.block(block_id)?;
        let block_world = flow_block.rect();
        if !scene.anchor_visible(&block_world) {
            return None;
        }
        let node = scene.snapshot.block(block_id)?;
        let (url, has_caption) = match &node.content {
            BlockContent::Bookmark { url, caption, .. } => (url.as_str(), !caption.is_empty()),
            _ => return None,
        };
        let can_embed = embed_view_kind_for_url(url).is_some();
        let current_style =
            BookmarkCardStyle::from_wire(node.props.get("prop:style").and_then(|v| v.as_str()));
        let touch = scene.form_factor != crate::block_flow::FormFactor::Desktop;
        let btn_h = if touch { 44.0 } else { TOOLBAR_BUTTON };
        let vp = scene.popover_viewport();
        let pad = TOOLBAR_PADDING;
        let max_w = (vp.w - 2.0 * POPOVER_EDGE_MARGIN).max(200.0);
        let compact_touch = touch && max_w < 410.0;
        let gap = if compact_touch { 1.0 } else { TOOLBAR_GAP };
        let icon_w = if compact_touch {
            34.0
        } else if touch {
            42.0
        } else {
            TOOLBAR_BUTTON
        };
        let desktop_raw = if can_embed { 462.0_f32 } else { 414.0_f32 };
        let width = if touch { max_w } else { desktop_raw.min(max_w) }.round();
        let height = (btn_h + 2.0 * (pad + POPOVER_BORDER)).round();

        let rect = if touch {
            FlowRect::new(
                (vp.x + (vp.w - width) * 0.5).round(),
                (vp.bottom() - height - POPOVER_EDGE_MARGIN).round(),
                width,
                height,
            )
        } else {
            place_popover(
                scene.world_to_screen(&block_world),
                (width, height),
                vp,
                Placement::Above,
                POPOVER_GAP,
                POPOVER_EDGE_MARGIN,
            )
            .rect
        };
        self.bookmark_toolbar_rect = Some(rect);

        let hover_bg = palette.hover;
        let danger = palette
            .theme
            .css_var("--affine-error-color")
            .unwrap_or(palette.icon);
        let make_text_btn = |suffix: &'static str,
                             label: &'static str,
                             w: f32,
                             touch_compact_w: f32,
                             accent: bool,
                             active: bool,
                             action: Option<BookmarkToolbarAction>,
                             cx: &mut Context<V>| {
            let eff_w = if compact_touch {
                touch_compact_w
            } else if touch {
                w.max(40.0)
            } else {
                w
            };
            let mut el = div()
                .id(SharedString::from(format!("bm-tb-{suffix}")))
                .flex_none()
                .w(px(eff_w))
                .h(px(btn_h))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(TYPOGRAPHY.font_xs_px))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if accent || active {
                    palette.brand
                } else {
                    palette.text_primary
                })
                .when(active, |el| el.bg(palette.brand.opacity(0.14)))
                .snapshot(
                    SharedString::from(format!("overlay.bookmark_toolbar.{suffix}")),
                    Some("overlay.bookmark_toolbar"),
                )
                .snapshot_focused(active)
                .snapshot_text(label)
                .child(label);
            if let Some(act) = action {
                let ev = OverlayEvent::BookmarkToolbarAction {
                    block_id: block_id.to_string(),
                    action: act,
                };
                el = el
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| ev.clone()));
            }
            el.into_any_element()
        };
        let make_icon_btn = |suffix: &'static str,
                             icon_name: &'static str,
                             active: bool,
                             is_danger: bool,
                             action: BookmarkToolbarAction,
                             cx: &mut Context<V>| {
            let ev = OverlayEvent::BookmarkToolbarAction {
                block_id: block_id.to_string(),
                action,
            };
            let color = if is_danger {
                danger
            } else if active {
                palette.brand
            } else {
                palette.icon
            };
            div()
                .id(SharedString::from(format!("bm-tb-{suffix}")))
                .flex_none()
                .w(px(icon_w))
                .h(px(btn_h))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .when(active, |el| el.bg(palette.brand.opacity(0.14)))
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(emit(cx, move |_: &ClickEvent| ev.clone()))
                .snapshot(
                    SharedString::from(format!("overlay.bookmark_toolbar.{suffix}")),
                    Some("overlay.bookmark_toolbar"),
                )
                .snapshot_focused(active)
                .child(icon(icon_name, 16.0, color))
                .into_any_element()
        };

        let mut row = div()
            .flex()
            .items_center()
            .gap(px(gap))
            .child(make_text_btn(
                "open",
                if compact_touch {
                    "Open"
                } else {
                    "Open \u{2197}"
                },
                50.0,
                38.0,
                true,
                false,
                Some(BookmarkToolbarAction::Open),
                cx,
            ))
            .child(make_text_btn(
                "edit",
                "Edit",
                36.0,
                32.0,
                false,
                false,
                Some(BookmarkToolbarAction::Edit),
                cx,
            ))
            .child(make_text_btn(
                "inline",
                "Inline",
                40.0,
                36.0,
                false,
                false,
                Some(BookmarkToolbarAction::ConvertToInline),
                cx,
            ))
            .child(make_text_btn(
                "card", "Card", 38.0, 34.0, false, true, None, cx,
            ));
        if can_embed {
            row = row.child(make_text_btn(
                "embed",
                "Embed",
                46.0,
                40.0,
                false,
                false,
                Some(BookmarkToolbarAction::ConvertToEmbed),
                cx,
            ));
        }
        row = row
            .child(make_text_btn(
                "style",
                if compact_touch {
                    match current_style {
                        BookmarkCardStyle::List => "List",
                        _ => "Wide",
                    }
                } else {
                    current_style.label()
                },
                56.0,
                36.0,
                false,
                false,
                Some(BookmarkToolbarAction::SetStyle(
                    current_style.next_in_page(),
                )),
                cx,
            ))
            .child(make_icon_btn(
                "caption",
                "AddTextIcon",
                has_caption,
                false,
                BookmarkToolbarAction::Caption,
                cx,
            ))
            .child(make_icon_btn(
                "copy",
                "CopyIcon",
                false,
                false,
                BookmarkToolbarAction::Copy,
                cx,
            ));
        if !touch {
            row = row.child(make_icon_btn(
                "duplicate",
                "DuplicateIcon",
                false,
                false,
                BookmarkToolbarAction::Duplicate,
                cx,
            ));
        }
        row = row.child(make_icon_btn(
            "delete",
            "DeleteIcon",
            false,
            true,
            BookmarkToolbarAction::Delete,
            cx,
        ));

        let root = place(rect)
            .id("bookmark-toolbar")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(|_: &MouseDownEvent, _, _| {})
            .p(px(pad))
            .rounded(px(TOOLBAR_RADIUS))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .shadow(palette.theme.shadows("--affine-toolbar-shadow").into())
            .flex()
            .items_center()
            .justify_center()
            .snapshot("overlay.bookmark_toolbar", Some("root.canvas"))
            .child(row);
        Some(root.into_any_element())
    }
}
