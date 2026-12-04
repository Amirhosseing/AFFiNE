//! Sub-popovers anchored horizontally to their respective trigger button on
//! `chrome.edgeless_element_toolbar`: line-width rail, font-size dropdown, `4×2` Align grid +
//! Auto arrange, Shape type picker, Connector mode/caps, Text align, Mindmap style/layout,
//! and dispatch to `more_menu`, `note_style_panel`, and `media_toolbar`.

use blocksuite_playground_doc::read::{
    ConnectorMode, EndpointStyle, MindmapLayoutType, MindmapStyle, TextAlign,
};
use ui::{
    AnyElement, ClickEvent, Context, FontWeight, MouseButton, SharedString, canvas, div, point,
    prelude::*, px,
};

use crate::{
    block_flow::FlowRect,
    overlays::{PlacedPopover, Placement, align_glyph, place_popover},
    theme::{IconPaint, Palette, PlaygroundTheme, TYPOGRAPHY},
};

use super::{
    EDGELESS_VIEWPORT_ID, EdgelessAuthoringState, EdgelessCamera, EdgelessElementAction,
    EdgelessElementToolbarHost, ElementSubMenu, ElementToolbarSummary, ShapePreset,
    SpatialItemKind,
    align_and_pickers::{
        build_align_grid_popover, build_font_size_dropdown, build_line_width_panel,
    },
    media_toolbar::build_media_style_menu,
    more_menu::build_more_menu,
    note_style_panel::{build_note_style_panel, build_scale_dropdown},
    widgets::{attach_tooltip, isolate_floating_chrome, toolbar_chrome_tokens},
};

/// Place the floating toolbar with `top-start` horizontal alignment (or centered when `centered`),
/// flipping below when near the top edge and clearing any colliding Frame title pills.
pub(super) fn place_toolbar_rect(
    authoring: &EdgelessAuthoringState,
    camera: EdgelessCamera,
    vp_origin: ui::Point<ui::Pixels>,
    anchor: FlowRect,
    bar_size: (f32, f32),
    vp_rect: FlowRect,
    centered: bool,
) -> PlacedPopover {
    let place = |a: FlowRect| -> PlacedPopover {
        let mut p = place_popover(a, bar_size, vp_rect, Placement::Above, 10.0, 10.0);
        if !centered {
            let max_x = (vp_rect.right() - bar_size.0 - 10.0).max(vp_rect.x + 10.0);
            p.rect.x = a.x.clamp(vp_rect.x + 10.0, max_x).round();
        }
        p
    };
    let placed = place(anchor);
    let mut min_clear_y: Option<f32> = None;
    for item in authoring.painted_items.iter() {
        if item.kind != SpatialItemKind::Frame {
            continue;
        }
        let ftl = camera.world_to_screen(point(px(item.rect.x), px(item.rect.y)), vp_origin);
        let fbr = camera.world_to_screen(
            point(px(item.rect.right()), px(item.rect.bottom())),
            vp_origin,
        );
        let fx0 = f32::from(ftl.x);
        let fy0 = f32::from(ftl.y);
        let fx1 = f32::from(fbr.x);
        let mut clear_top = fy0;
        let mut collides = placed.rect.x < fx1
            && placed.rect.right() > fx0
            && placed.rect.y < fy0 + 36.0
            && placed.rect.bottom() > fy0 - 4.0;
        if let Some(pill) = item.title_pill_rect {
            let ptl = camera.world_to_screen(point(px(pill.x), px(pill.y)), vp_origin);
            let pbr = camera.world_to_screen(point(px(pill.right()), px(pill.bottom())), vp_origin);
            let pill_top = f32::from(ptl.y);
            clear_top = clear_top.min(pill_top);
            let px0 = f32::from(ptl.x) - 2.0;
            let py0 = pill_top - 2.0;
            let px1 = f32::from(pbr.x) + 2.0;
            let py1 = f32::from(pbr.y) + 2.0;
            if placed.rect.x < px1
                && placed.rect.right() > px0
                && placed.rect.y < py1
                && placed.rect.bottom() > py0
            {
                collides = true;
            }
        }
        if collides {
            min_clear_y = Some(min_clear_y.map_or(clear_top, |cur| cur.min(clear_top)));
        }
    }
    if let Some(clear_top) = min_clear_y
        && clear_top < anchor.y
    {
        let lift = anchor.y - clear_top;
        let lifted = FlowRect::new(anchor.x, clear_top, anchor.w, anchor.h + lift);
        return place(lifted);
    }
    placed
}

#[allow(clippy::too_many_arguments)]
fn build_icon_strip_menu<V: EdgelessElementToolbarHost>(
    items: Vec<(
        &'static str,
        &'static str,
        &'static str,
        bool,
        EdgelessElementAction,
    )>,
    trigger_rect: FlowRect,
    viewport_width: f32,
    viewport_height: f32,
    palette: &Palette,
    theme: PlaygroundTheme,
    cx: &mut Context<V>,
) -> (AnyElement, FlowRect) {
    let (panel_bg, border_col, shadows) = toolbar_chrome_tokens(palette, theme);
    const BTN: f32 = 28.0;
    const GAP: f32 = 4.0;
    const PAD: f32 = 6.0;
    let sub_w =
        items.len() as f32 * BTN + items.len().saturating_sub(1) as f32 * GAP + 2.0 * PAD + 2.0;
    let sub_h = BTN + 2.0 * PAD + 2.0;
    let vp_rect = FlowRect::new(0.0, 0.0, viewport_width, viewport_height);
    let placed = place_popover(
        trigger_rect,
        (sub_w, sub_h),
        vp_rect,
        Placement::Above,
        8.0,
        10.0,
    );
    let hover_bg = palette.hover;
    let mut sub = isolate_floating_chrome(
        div()
            .absolute()
            .left(px(placed.rect.x))
            .top(px(placed.rect.y))
            .p(px(PAD))
            .rounded(px(8.0))
            .bg(panel_bg)
            .border(px(0.5))
            .border_color(border_col)
            .flex()
            .items_center()
            .gap(px(GAP)),
    )
    .snapshot(
        "chrome.edgeless_element_toolbar.sub_menu",
        Some(EDGELESS_VIEWPORT_ID),
    );

    for (id, label, icon_name, active, action) in items {
        let icon_col = if active { palette.brand } else { palette.icon };
        let btn = div()
            .id(SharedString::from(format!("el-tb-strip-{id}")))
            .w(px(BTN))
            .h(px(BTN))
            .rounded(px(4.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .when(active, |el| el.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.edgeless_element_action(action.clone(), window, cx);
            }))
            .snapshot(
                format_args!("chrome.edgeless_element_toolbar.sub.{id}"),
                Some("chrome.edgeless_element_toolbar.sub_menu"),
            )
            .snapshot_text(label)
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        IconPaint::named(icon_name).paint(bounds, icon_col, window, cx);
                    },
                )
                .w(px(20.0))
                .h(px(20.0)),
            );
        sub = sub.child(attach_tooltip(btn, label, palette));
    }
    if !shadows.is_empty() {
        sub = sub.shadow(shadows.into());
    }
    (sub.into_any_element(), placed.rect)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_sub_menu_pill<V: EdgelessElementToolbarHost>(
    menu: ElementSubMenu,
    summary: &ElementToolbarSummary,
    more_doc_actions: super::EdgelessMoreDocActions,
    trigger_rect: FlowRect,
    viewport_width: f32,
    viewport_height: f32,
    palette: &Palette,
    theme: PlaygroundTheme,
    cx: &mut Context<V>,
) -> Option<(AnyElement, FlowRect)> {
    match menu {
        ElementSubMenu::FontFamily | ElementSubMenu::FontWeight => {
            summary.typography.as_ref().map(|style| {
                super::typography::build_font_menu(
                    menu,
                    style,
                    trigger_rect,
                    FlowRect::new(0.0, 0.0, viewport_width, viewport_height),
                    palette,
                    theme,
                    cx,
                )
            })
        }
        ElementSubMenu::More => Some(build_more_menu(
            summary,
            more_doc_actions,
            trigger_rect,
            viewport_width,
            viewport_height,
            palette,
            theme,
            cx,
        )),
        ElementSubMenu::NoteStyle | ElementSubMenu::NoteShadow if summary.has_note_shadow => {
            Some(build_note_style_panel(
                summary,
                trigger_rect,
                viewport_width,
                viewport_height,
                palette,
                theme,
                cx,
            ))
        }
        ElementSubMenu::NoteScale if summary.has_note_shadow => Some(build_scale_dropdown(
            summary.note_scale,
            false,
            trigger_rect,
            viewport_width,
            viewport_height,
            palette,
            theme,
            cx,
        )),
        ElementSubMenu::MediaScale => summary.surface_block.as_ref().map(|sb| {
            build_scale_dropdown(
                sb.scale,
                true,
                trigger_rect,
                viewport_width,
                viewport_height,
                palette,
                theme,
                cx,
            )
        }),
        ElementSubMenu::MediaStyle => summary.surface_block.as_ref().map(|sb| {
            build_media_style_menu(
                sb,
                trigger_rect,
                viewport_width,
                viewport_height,
                palette,
                theme,
                cx,
            )
        }),
        ElementSubMenu::LineWidth if summary.has_stroke_width => Some(build_line_width_panel(
            summary,
            trigger_rect,
            viewport_width,
            viewport_height,
            palette,
            theme,
            cx,
        )),
        ElementSubMenu::FontSize if summary.has_font_size => Some(build_font_size_dropdown(
            summary,
            trigger_rect,
            viewport_width,
            viewport_height,
            palette,
            theme,
            cx,
        )),
        ElementSubMenu::Align if summary.can_align => Some(build_align_grid_popover(
            summary,
            trigger_rect,
            viewport_width,
            viewport_height,
            palette,
            theme,
            cx,
        )),
        ElementSubMenu::ShapeType if summary.has_shape_type => {
            let items = vec![
                (
                    "rect",
                    "Rectangle",
                    "SquareIcon",
                    summary.shape_preset == ShapePreset::Rect,
                    EdgelessElementAction::SetShapeType(ShapePreset::Rect),
                ),
                (
                    "ellipse",
                    "Ellipse",
                    "ShapeIcon",
                    summary.shape_preset == ShapePreset::Ellipse,
                    EdgelessElementAction::SetShapeType(ShapePreset::Ellipse),
                ),
                (
                    "diamond",
                    "Diamond",
                    "DiamondIcon",
                    summary.shape_preset == ShapePreset::Diamond,
                    EdgelessElementAction::SetShapeType(ShapePreset::Diamond),
                ),
                (
                    "triangle",
                    "Triangle",
                    "TriangleIcon",
                    summary.shape_preset == ShapePreset::Triangle,
                    EdgelessElementAction::SetShapeType(ShapePreset::Triangle),
                ),
                (
                    "rounded_rect",
                    "Rounded rectangle",
                    "RoundedRectangleIcon",
                    summary.shape_preset == ShapePreset::RoundedRect,
                    EdgelessElementAction::SetShapeType(ShapePreset::RoundedRect),
                ),
            ];
            Some(build_icon_strip_menu(
                items,
                trigger_rect,
                viewport_width,
                viewport_height,
                palette,
                theme,
                cx,
            ))
        }
        ElementSubMenu::ConnectorMode if summary.has_connector_props => {
            let items = vec![
                (
                    "curve",
                    "Curve",
                    "ConnectorCIcon",
                    summary.connector_mode == ConnectorMode::Curve,
                    EdgelessElementAction::SetConnectorMode(ConnectorMode::Curve),
                ),
                (
                    "elbowed",
                    "Elbowed",
                    "ConnectorEIcon",
                    summary.connector_mode == ConnectorMode::Orthogonal,
                    EdgelessElementAction::SetConnectorMode(ConnectorMode::Orthogonal),
                ),
                (
                    "straight",
                    "Straight",
                    "ConnectorLIcon",
                    summary.connector_mode == ConnectorMode::Straight,
                    EdgelessElementAction::SetConnectorMode(ConnectorMode::Straight),
                ),
            ];
            Some(build_icon_strip_menu(
                items,
                trigger_rect,
                viewport_width,
                viewport_height,
                palette,
                theme,
                cx,
            ))
        }
        ElementSubMenu::TextAlign if summary.has_text_align => {
            let (panel_bg, border_col, shadows) = toolbar_chrome_tokens(palette, theme);
            let sub_w = 3.0 * 28.0 + 2.0 * 4.0 + 14.0;
            let sub_h = 28.0 + 14.0;
            let vp_rect = FlowRect::new(0.0, 0.0, viewport_width, viewport_height);
            let placed = place_popover(
                trigger_rect,
                (sub_w, sub_h),
                vp_rect,
                Placement::Above,
                8.0,
                10.0,
            );
            let hover_bg = palette.hover;
            let mut sub = isolate_floating_chrome(
                div()
                    .absolute()
                    .left(px(placed.rect.x))
                    .top(px(placed.rect.y))
                    .p(px(6.0))
                    .rounded(px(8.0))
                    .bg(panel_bg)
                    .border(px(0.5))
                    .border_color(border_col)
                    .flex()
                    .items_center()
                    .gap(px(4.0)),
            )
            .snapshot(
                "chrome.edgeless_element_toolbar.sub_menu",
                Some(EDGELESS_VIEWPORT_ID),
            );
            for (id, label, align) in [
                ("left", "Align left", TextAlign::Left),
                ("center", "Align center", TextAlign::Center),
                ("right", "Align right", TextAlign::Right),
            ] {
                let active = summary.text_align == align;
                let col = if active { palette.brand } else { palette.icon };
                let btn = div()
                    .id(SharedString::from(format!("el-tb-ta-{id}")))
                    .w(px(28.0))
                    .h(px(28.0))
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .when(active, |el| el.bg(hover_bg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.edgeless_element_action(
                            EdgelessElementAction::SetTextAlign(align),
                            window,
                            cx,
                        );
                    }))
                    .snapshot(
                        format_args!("chrome.edgeless_element_toolbar.sub.ta_{id}"),
                        Some("chrome.edgeless_element_toolbar.sub_menu"),
                    )
                    .snapshot_text(label)
                    .child(align_glyph(align, col));
                sub = sub.child(attach_tooltip(btn, label, palette));
            }
            if !shadows.is_empty() {
                sub = sub.shadow(shadows.into());
            }
            Some((sub.into_any_element(), placed.rect))
        }
        _ => build_text_chip_submenu(
            menu,
            summary,
            trigger_rect,
            viewport_width,
            viewport_height,
            palette,
            theme,
            cx,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_text_chip_submenu<V: EdgelessElementToolbarHost>(
    menu: ElementSubMenu,
    summary: &ElementToolbarSummary,
    trigger_rect: FlowRect,
    viewport_width: f32,
    viewport_height: f32,
    palette: &Palette,
    theme: PlaygroundTheme,
    cx: &mut Context<V>,
) -> Option<(AnyElement, FlowRect)> {
    let (panel_bg, border_col, shadows) = toolbar_chrome_tokens(palette, theme);
    let hover_bg = palette.hover;
    let items: Vec<(&'static str, &'static str, bool, EdgelessElementAction)> = match menu {
        ElementSubMenu::ConnectorCaps if summary.has_connector_props => {
            let next_ep = |cur: EndpointStyle| match cur {
                EndpointStyle::None => EndpointStyle::Arrow,
                EndpointStyle::Arrow => EndpointStyle::Triangle,
                EndpointStyle::Triangle => EndpointStyle::Circle,
                EndpointStyle::Circle => EndpointStyle::Diamond,
                EndpointStyle::Diamond => EndpointStyle::None,
            };
            vec![
                (
                    "front",
                    "Start",
                    summary.front_endpoint != EndpointStyle::None,
                    EdgelessElementAction::SetConnectorFrontEndpoint(next_ep(
                        summary.front_endpoint,
                    )),
                ),
                (
                    "flip",
                    "Flip",
                    false,
                    EdgelessElementAction::FlipConnectorDirection,
                ),
                (
                    "rear",
                    "End",
                    summary.rear_endpoint != EndpointStyle::None,
                    EdgelessElementAction::SetConnectorRearEndpoint(next_ep(summary.rear_endpoint)),
                ),
            ]
        }
        ElementSubMenu::MindmapStyle => {
            let mm = summary.mindmap.as_ref()?;
            let cur = mm.style;
            vec![
                (
                    "s1",
                    "Style 1",
                    cur == MindmapStyle::One,
                    EdgelessElementAction::SetMindmapStyle(MindmapStyle::One),
                ),
                (
                    "s4",
                    "Style 4",
                    cur == MindmapStyle::Four,
                    EdgelessElementAction::SetMindmapStyle(MindmapStyle::Four),
                ),
                (
                    "s3",
                    "Style 3",
                    cur == MindmapStyle::Three,
                    EdgelessElementAction::SetMindmapStyle(MindmapStyle::Three),
                ),
                (
                    "s2",
                    "Style 2",
                    cur == MindmapStyle::Two,
                    EdgelessElementAction::SetMindmapStyle(MindmapStyle::Two),
                ),
            ]
        }
        ElementSubMenu::MindmapLayout => {
            let mm = summary.mindmap.as_ref()?;
            let cur = mm.layout_type;
            vec![
                (
                    "left",
                    "Left",
                    cur == MindmapLayoutType::Left,
                    EdgelessElementAction::SetMindmapLayout(MindmapLayoutType::Left),
                ),
                (
                    "balance",
                    "Radial",
                    cur == MindmapLayoutType::Balance,
                    EdgelessElementAction::SetMindmapLayout(MindmapLayoutType::Balance),
                ),
                (
                    "right",
                    "Right",
                    cur == MindmapLayoutType::Right,
                    EdgelessElementAction::SetMindmapLayout(MindmapLayoutType::Right),
                ),
            ]
        }
        _ => return None,
    };

    let btn_w = 54.0_f32;
    let sub_w = (items.len() as f32 * btn_w + items.len().saturating_sub(1) as f32 * 4.0 + 14.0)
        .min((viewport_width - 20.0).max(80.0));
    let sub_h = 36.0;
    let vp_rect = FlowRect::new(0.0, 0.0, viewport_width, viewport_height);
    let placed = place_popover(
        trigger_rect,
        (sub_w, sub_h),
        vp_rect,
        Placement::Above,
        8.0,
        10.0,
    );
    let mut sub = isolate_floating_chrome(
        div()
            .absolute()
            .left(px(placed.rect.x))
            .top(px(placed.rect.y))
            .p(px(5.0))
            .rounded(px(8.0))
            .bg(panel_bg)
            .border(px(0.5))
            .border_color(border_col)
            .flex()
            .items_center()
            .gap(px(4.0)),
    )
    .snapshot(
        "chrome.edgeless_element_toolbar.sub_menu",
        Some(EDGELESS_VIEWPORT_ID),
    );
    for (id, label, active, action) in items {
        let text_col = if active {
            palette.brand
        } else {
            palette.text_primary
        };
        sub = sub.child(
            div()
                .id(SharedString::from(format!("el-tb-sub-{id}")))
                .px(px(6.0))
                .h(px(26.0))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(TYPOGRAPHY.font_xs_px))
                .font_weight(FontWeight::MEDIUM)
                .text_color(text_col)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .when(active, |el| el.bg(hover_bg))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.edgeless_element_action(action.clone(), window, cx);
                }))
                .snapshot(
                    format_args!("chrome.edgeless_element_toolbar.sub.{id}"),
                    Some("chrome.edgeless_element_toolbar.sub_menu"),
                )
                .snapshot_text(label)
                .child(label),
        );
    }
    if !shadows.is_empty() {
        sub = sub.shadow(shadows.into());
    }
    Some((sub.into_any_element(), placed.rect))
}
