//! Floating selection toolbar for `affine:embed-linked-doc`, `affine:embed-synced-doc`,
//! and external embed blocks (YouTube / Figma / GitHub / Loom / Web / Iframe / Html),
//! built on the shared `ToolbarChrome`.

use blocksuite_playground_doc::read::BlockContent;
use ui::{AnyElement, ClickEvent, Context, FontWeight, MouseButton, div, prelude::*, px};

use crate::{
    block_flow::FlowRect,
    theme::{Palette, TYPOGRAPHY},
};

use super::*;

/// Actions offered by `overlay.embed_toolbar`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmbedToolbarAction {
    Open,
    ConvertToInline,
    ConvertToCard,
    ConvertToEmbed,
    SetStyle(BookmarkCardStyle),
    Caption,
    Copy,
    Duplicate,
    Delete,
}

impl Overlays {
    pub(super) fn render_embed_toolbar<V: OverlayHost>(
        &mut self,
        scene: &OverlayScene<'_>,
        palette: &Palette,
        cx: &mut Context<V>,
    ) -> Vec<AnyElement> {
        self.embed_toolbar_rect = None;
        self.embed_submenu_rect = None;
        if scene.page_readonly {
            return Vec::new();
        }
        let Some(block_id) = scene.selected_embed_block else {
            return Vec::new();
        };
        if self
            .bookmark_prompt()
            .is_some_and(|p| p.block_id == block_id)
        {
            return Vec::new();
        }
        let Some(flow_block) = scene.layout.block(block_id) else {
            return Vec::new();
        };
        let block_world = flow_block.rect();
        if !scene.anchor_visible(&block_world) {
            return Vec::new();
        }
        let Some(node) = scene.snapshot.block(block_id) else {
            return Vec::new();
        };

        let (kind_tag, preview_label, has_caption, has_style) = match &node.content {
            BlockContent::EmbedLinkedDoc { caption, .. } => {
                let title = if !flow_block.body.plain.is_empty() {
                    flow_block.body.plain.clone()
                } else {
                    node.props
                        .get("prop:title")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Untitled")
                        .to_string()
                };
                ("linked", title, !caption.is_empty(), true)
            }
            BlockContent::EmbedSyncedDoc { caption, .. } => {
                ("synced", String::new(), !caption.is_empty(), false)
            }
            BlockContent::ExternalEmbed { url, caption, .. } => (
                "external",
                hostname_preview(url),
                !caption.is_empty(),
                false,
            ),
            _ => return Vec::new(),
        };

        let current_style =
            BookmarkCardStyle::from_wire(node.props.get("prop:style").and_then(|v| v.as_str()));
        let block_id_owned = block_id.to_string();
        let vp = scene.popover_viewport();
        let touch = scene.is_touch || scene.form_factor.is_touch_form_factor();
        let btn = if touch { 44.0 } else { TOOLBAR_CHROME_BTN };
        let group_gap = if touch || vp.w < 460.0 {
            2.0
        } else {
            TOOLBAR_CHROME_GAP
        };
        let sep_w = TOOLBAR_SEP_SLOT;
        let hover = palette.hover;

        let view_open = matches!(
            &self.block_submenu,
            Some(BlockToolbarSubmenu::EmbedView(id)) if id == block_id
        );
        let style_open = matches!(
            &self.block_submenu,
            Some(BlockToolbarSubmenu::EmbedStyle(id)) if id == block_id
        );
        let more_open = matches!(
            &self.block_submenu,
            Some(BlockToolbarSubmenu::EmbedMore(id)) if id == block_id
        );

        let view_label = if kind_tag == "linked" {
            "Card view"
        } else {
            "Embed view"
        };
        let preview_w = if preview_label.is_empty() {
            0.0
        } else {
            (preview_label.chars().count() as f32 * 6.8 + 16.0).clamp(60.0, 140.0)
        };
        let open_w = if kind_tag == "external" { 0.0 } else { 62.0 };
        let view_w = 88.0_f32;
        let style_w = if has_style { 68.0_f32 } else { 0.0 };

        let mut group_count = 0usize;
        let mut items_total = 0.0_f32;
        let mut add_group = |w: f32| {
            group_count += 1;
            items_total += w;
        };
        if open_w > 0.0 {
            add_group(open_w);
        }
        if preview_w > 0.0 {
            add_group(preview_w);
        }
        add_group(view_w);
        if style_w > 0.0 {
            add_group(style_w);
        }
        add_group(btn); // caption
        add_group(btn); // more

        let seps = group_count.saturating_sub(1);
        let slots = group_count + seps;
        let inner_w =
            items_total + seps as f32 * sep_w + slots.saturating_sub(1) as f32 * group_gap;
        let chrome_x = 2.0 * (TOOLBAR_CHROME_PX + TOOLBAR_CHROME_BORDER);
        let max_w = (vp.w - 2.0 * POPOVER_EDGE_MARGIN).max(1.0);
        let width = (inner_w + chrome_x).min(max_w).round();
        let height = btn.max(TOOLBAR_CHROME_HEIGHT) + 2.0 * TOOLBAR_CHROME_BORDER;

        let rect = if touch {
            super::helpers::place_touch_docked_toolbar(vp, width, height)
        } else {
            place_popover(
                scene.world_to_screen(&block_world),
                (width, height),
                vp,
                Placement::AboveStart,
                TOOLBAR_CHROME_OFFSET,
                POPOVER_EDGE_MARGIN,
            )
            .rect
        };
        self.embed_toolbar_rect = Some(rect);

        let mut groups: Vec<Vec<AnyElement>> = Vec::new();
        let mut cursor_x = rect.x + TOOLBAR_CHROME_BORDER + TOOLBAR_CHROME_PX;
        let btn_y = rect.y + (height - btn) * 0.5;

        if open_w > 0.0 {
            let open_ev = OverlayEvent::EmbedToolbarAction {
                block_id: block_id_owned.clone(),
                action: EmbedToolbarAction::Open,
            };
            let el = div()
                .id("embed-tb-open")
                .flex_none()
                .w(px(open_w))
                .h(px(btn))
                .px(px(6.0))
                .rounded(px(TOOLBAR_CHROME_BTN_RADIUS))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(4.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .text_size(px(TYPOGRAPHY.font_xs_px))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.text_primary)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(emit(cx, move |_: &ClickEvent| open_ev.clone()))
                .snapshot("overlay.embed_toolbar.open", Some("overlay.embed_toolbar"))
                .snapshot_text("Open")
                .child("Open")
                .child(chrome_icon(ChromeIcon::OpenInNew, 14.0, palette.icon))
                .into_any_element();
            groups.push(vec![el]);
            cursor_x += open_w + group_gap + sep_w + group_gap;
        }

        if preview_w > 0.0 {
            let open_ev = OverlayEvent::EmbedToolbarAction {
                block_id: block_id_owned.clone(),
                action: EmbedToolbarAction::Open,
            };
            let link_color = if kind_tag == "external" {
                chrome_link_color(palette)
            } else {
                palette.text_primary
            };
            let el = div()
                .id("embed-tb-preview")
                .flex_none()
                .w(px(preview_w))
                .h(px(btn))
                .px(px(6.0))
                .rounded(px(TOOLBAR_CHROME_BTN_RADIUS))
                .overflow_hidden()
                .flex()
                .items_center()
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .text_size(px(TYPOGRAPHY.font_sm_px))
                .text_color(link_color)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(emit(cx, move |_: &ClickEvent| open_ev.clone()))
                .snapshot(
                    "overlay.embed_toolbar.preview",
                    Some("overlay.embed_toolbar"),
                )
                .snapshot_text(&preview_label)
                .child(preview_label)
                .into_any_element();
            groups.push(vec![el]);
            cursor_x += preview_w + group_gap + sep_w + group_gap;
        }

        let toggle_view_ev = OverlayEvent::ToggleBlockSubmenu(BlockToolbarSubmenu::EmbedView(
            block_id_owned.clone(),
        ));
        let view_ink = if view_open {
            palette.brand
        } else {
            palette.text_primary
        };
        groups.push(vec![
            div()
                .id("embed-tb-view")
                .relative()
                .child(self.toolbar_bounds.measure("embed-tb-view", view_open))
                .flex_none()
                .w(px(view_w))
                .h(px(btn))
                .px(px(6.0))
                .rounded(px(TOOLBAR_CHROME_BTN_RADIUS))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(4.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .text_size(px(TYPOGRAPHY.font_xs_px))
                .font_weight(FontWeight::MEDIUM)
                .text_color(view_ink)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(emit(cx, move |_: &ClickEvent| toggle_view_ev.clone()))
                .snapshot("overlay.embed_toolbar.view", Some("overlay.embed_toolbar"))
                .snapshot_focused(view_open)
                .snapshot_text(view_label)
                .child(view_label)
                .child(chrome_icon(ChromeIcon::ChevronDown, 12.0, view_ink))
                .into_any_element(),
        ]);
        cursor_x += view_w + group_gap + sep_w + group_gap;

        if has_style {
            let toggle_style_ev = OverlayEvent::ToggleBlockSubmenu(
                BlockToolbarSubmenu::EmbedStyle(block_id_owned.clone()),
            );
            let style_ink = if style_open {
                palette.brand
            } else {
                palette.text_primary
            };
            groups.push(vec![
                div()
                    .id("embed-tb-style")
                    .relative()
                    .child(self.toolbar_bounds.measure("embed-tb-style", style_open))
                    .flex_none()
                    .w(px(style_w))
                    .h(px(btn))
                    .px(px(6.0))
                    .rounded(px(TOOLBAR_CHROME_BTN_RADIUS))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(4.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .text_size(px(TYPOGRAPHY.font_xs_px))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(style_ink)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| toggle_style_ev.clone()))
                    .snapshot("overlay.embed_toolbar.style", Some("overlay.embed_toolbar"))
                    .snapshot_focused(style_open)
                    .snapshot_text("Style")
                    .child("Style")
                    .child(chrome_icon(ChromeIcon::ChevronDown, 12.0, style_ink))
                    .into_any_element(),
            ]);
            cursor_x += style_w + group_gap + sep_w + group_gap;
        }

        let cap_ink = if has_caption {
            palette.brand
        } else {
            palette.icon
        };
        groups.push(vec![toolbar_icon_button(
            "embed-tb-caption",
            ui::snap_id!("overlay.embed_toolbar.caption"),
            "overlay.embed_toolbar",
            "Caption",
            FlowRect::new(cursor_x, btn_y, btn, btn),
            has_caption,
            true,
            chrome_icon(ChromeIcon::Caption, TOOLBAR_CHROME_ICON, cap_ink),
            OverlayEvent::EmbedToolbarAction {
                block_id: block_id_owned.clone(),
                action: EmbedToolbarAction::Caption,
            },
            palette,
            cx,
        )]);
        cursor_x += btn + group_gap + sep_w + group_gap;

        let more_ink = if more_open {
            palette.brand
        } else {
            palette.icon
        };
        let more = self.toolbar_bounds.button(
            "embed-tb-more",
            more_open,
            toolbar_icon_button(
                "embed-tb-more",
                ui::snap_id!("overlay.embed_toolbar.more"),
                "overlay.embed_toolbar",
                "More",
                FlowRect::new(cursor_x, btn_y, btn, btn),
                more_open,
                true,
                chrome_icon(ChromeIcon::MoreVertical, TOOLBAR_CHROME_ICON, more_ink),
                OverlayEvent::ToggleBlockSubmenu(BlockToolbarSubmenu::EmbedMore(
                    block_id_owned.clone(),
                )),
                palette,
                cx,
            ),
        );

        let pinned = btn + sep_w + 2.0 * group_gap;
        let strip = self.scroll_toolbar(
            "embed",
            (
                (width - chrome_x - pinned).max(1.0),
                height - 2.0 * TOOLBAR_CHROME_BORDER,
            ),
            inner_w - pinned,
            scene.direction.is_rtl(),
            append_toolbar_groups(
                div().flex().items_center().gap(px(group_gap)),
                groups,
                palette,
            ),
            cx,
        );
        let bar = toolbar_chrome_container(
            "embed-toolbar",
            rect,
            1.0,
            true,
            ui::snap_id!("overlay.embed_toolbar"),
            palette,
        )
        .child(
            self.toolbar_bounds
                .measure("embed", view_open || style_open || more_open),
        )
        .gap(px(group_gap))
        .child(strip)
        .child(super::toolbar_separator(palette))
        .child(more);
        let mut out = vec![bar.into_any_element()];

        if view_open {
            // Every view a block can convert to; the current one is the selected row. An
            // external embed converts only when its URL is a web link.
            let current = match kind_tag {
                "linked" => EmbedToolbarAction::ConvertToCard,
                _ => EmbedToolbarAction::ConvertToEmbed,
            };
            let convertible = match &node.content {
                BlockContent::ExternalEmbed { url, .. } => {
                    crate::clipboard::sanitize::sanitize_url(url)
                        .is_some_and(|u| !u.starts_with('#'))
                }
                _ => true,
            };
            let rows: Vec<(&str, &str, bool, EmbedToolbarAction)> = [
                ("inline", "Inline view", EmbedToolbarAction::ConvertToInline),
                ("card", "Card view", EmbedToolbarAction::ConvertToCard),
                ("embed", "Embed view", EmbedToolbarAction::ConvertToEmbed),
            ]
            .into_iter()
            .filter(|(_, _, action)| *action == current || convertible)
            .map(|(suffix, label, action)| (suffix, label, action == current, action))
            .collect();
            let menu_h = (2.0 * (TOOLBAR_MENU_PADDING + TOOLBAR_CHROME_BORDER)
                + rows.len() as f32 * TOOLBAR_MENU_ROW_H)
                .round();
            let menu_placed = place_popover(
                self.toolbar_bounds.anchor(
                    "embed",
                    "embed-tb-view",
                    rect,
                    TOOLBAR_MENU_MIN_W,
                    scene.direction,
                ),
                (TOOLBAR_MENU_MIN_W, menu_h),
                vp,
                Placement::BelowStart,
                4.0,
                POPOVER_EDGE_MARGIN,
            );
            self.embed_submenu_rect = Some(menu_placed.rect);
            let mut panel = toolbar_dropdown_panel(
                "embed-view-menu",
                menu_placed.rect,
                1.0,
                true,
                ui::snap_id!("overlay.embed_toolbar.view_menu"),
                "overlay.embed_toolbar",
                palette,
            );
            for (suffix, label, selected, action) in rows {
                panel = panel.child(toolbar_menu_row(
                    format!("embed-view-{suffix}"),
                    ui::snap_id!("overlay.embed_toolbar.view.{suffix}"),
                    "overlay.embed_toolbar.view_menu",
                    label,
                    chrome_icon(ChromeIcon::Bookmark, TOOLBAR_MENU_ICON, palette.icon),
                    selected,
                    MenuActionVariant::Normal,
                    true,
                    OverlayEvent::EmbedToolbarAction {
                        block_id: block_id_owned.clone(),
                        action,
                    },
                    palette,
                    cx,
                ));
            }
            out.push(dismiss_submenu_outside(panel, rect, cx).into_any_element());
        } else if style_open {
            let rows = [
                (
                    "horizontal",
                    "Large horizontal",
                    BookmarkCardStyle::Horizontal,
                ),
                ("list", "Small horizontal", BookmarkCardStyle::List),
            ];
            let menu_h = (2.0 * (TOOLBAR_MENU_PADDING + TOOLBAR_CHROME_BORDER)
                + rows.len() as f32 * TOOLBAR_MENU_ROW_H)
                .round();
            let menu_placed = place_popover(
                self.toolbar_bounds.anchor(
                    "embed",
                    "embed-tb-style",
                    rect,
                    TOOLBAR_MENU_MIN_W,
                    scene.direction,
                ),
                (TOOLBAR_MENU_MIN_W, menu_h),
                vp,
                Placement::BelowStart,
                4.0,
                POPOVER_EDGE_MARGIN,
            );
            self.embed_submenu_rect = Some(menu_placed.rect);
            let mut panel = toolbar_dropdown_panel(
                "embed-style-menu",
                menu_placed.rect,
                1.0,
                true,
                ui::snap_id!("overlay.embed_toolbar.style_menu"),
                "overlay.embed_toolbar",
                palette,
            );
            for (suffix, label, style) in rows {
                panel = panel.child(toolbar_menu_row(
                    format!("embed-style-{suffix}"),
                    ui::snap_id!("overlay.embed_toolbar.style.{suffix}"),
                    "overlay.embed_toolbar.style_menu",
                    label,
                    chrome_icon(ChromeIcon::Bookmark, TOOLBAR_MENU_ICON, palette.icon),
                    current_style == style,
                    MenuActionVariant::Normal,
                    true,
                    OverlayEvent::EmbedToolbarAction {
                        block_id: block_id_owned.clone(),
                        action: EmbedToolbarAction::SetStyle(style),
                    },
                    palette,
                    cx,
                ));
            }
            out.push(dismiss_submenu_outside(panel, rect, cx).into_any_element());
        } else if more_open {
            let menu_h = (2.0 * (TOOLBAR_MENU_PADDING + TOOLBAR_CHROME_BORDER)
                + 3.0 * TOOLBAR_MENU_ROW_H
                + 9.0)
                .round();
            let anchor = self.toolbar_bounds.anchor(
                "embed",
                "embed-tb-more",
                rect,
                TOOLBAR_MENU_MIN_W,
                scene.direction,
            );
            let menu_placed = place_popover(
                anchor,
                (TOOLBAR_MENU_MIN_W, menu_h),
                vp,
                Placement::BelowStart,
                4.0,
                POPOVER_EDGE_MARGIN,
            );
            self.embed_submenu_rect = Some(menu_placed.rect);
            let mut panel = toolbar_dropdown_panel(
                "embed-more-menu",
                menu_placed.rect,
                1.0,
                true,
                ui::snap_id!("overlay.embed_toolbar.more_menu"),
                "overlay.embed_toolbar",
                palette,
            );
            for (suffix, label, icon_name, action) in [
                ("copy", "Copy", "CopyIcon", EmbedToolbarAction::Copy),
                (
                    "duplicate",
                    "Duplicate",
                    "DuplicateIcon",
                    EmbedToolbarAction::Duplicate,
                ),
            ] {
                panel = panel.child(toolbar_menu_row(
                    format!("embed-more-{suffix}"),
                    ui::snap_id!("overlay.embed_toolbar.more.{suffix}"),
                    "overlay.embed_toolbar.more_menu",
                    label,
                    icon(icon_name, TOOLBAR_MENU_ICON, palette.icon).into_any_element(),
                    false,
                    MenuActionVariant::Normal,
                    true,
                    OverlayEvent::EmbedToolbarAction {
                        block_id: block_id_owned.clone(),
                        action,
                    },
                    palette,
                    cx,
                ));
            }
            panel = panel.child(menu_horizontal_separator(palette));
            panel = panel.child(toolbar_menu_row(
                "embed-more-delete",
                ui::snap_id!("overlay.embed_toolbar.more.delete"),
                "overlay.embed_toolbar.more_menu",
                "Delete",
                icon("DeleteIcon", TOOLBAR_MENU_ICON, palette.icon).into_any_element(),
                false,
                MenuActionVariant::Destructive,
                true,
                OverlayEvent::EmbedToolbarAction {
                    block_id: block_id_owned,
                    action: EmbedToolbarAction::Delete,
                },
                palette,
                cx,
            ));
            out.push(dismiss_submenu_outside(panel, rect, cx).into_any_element());
        }

        out
    }
}
