use blocksuite_playground_doc::read::{PageSnapshot, StrokeStyle};
use ui::{
    AnyElement, BorderStyle, Bounds, Context, Corners, Edges, FontWeight, MouseButton,
    SharedString, canvas, div, point, prelude::*, px, size,
};

use crate::{
    block_flow::FlowRect,
    overlays::{Placement, place_popover},
    theme::{IconPaint, Palette, PlaygroundTheme, TYPOGRAPHY},
};

use super::{
    EDGELESS_VIEWPORT_ID, EdgelessAuthoringState, EdgelessCamera, EdgelessElementAction,
    EdgelessElementToolbarHost, ElementColorSlot, FILL_PALETTE, FONT_SIZE_TIERS, STROKE_PALETTE,
    STROKE_WIDTH_TIERS, ShapePreset, summarize_element_toolbar,
};

fn next_stroke_style(current: StrokeStyle) -> StrokeStyle {
    match current {
        StrokeStyle::Solid => StrokeStyle::Dash,
        StrokeStyle::Dash => StrokeStyle::None,
        StrokeStyle::None => StrokeStyle::Solid,
    }
}

fn next_tier(current: f64, tiers: &[f64]) -> f64 {
    tiers
        .iter()
        .copied()
        .find(|&t| t > current + 0.5)
        .unwrap_or(tiers[0])
}

fn shape_preset_icon(preset: ShapePreset) -> &'static str {
    match preset {
        ShapePreset::Rect => "SquareIcon",
        ShapePreset::Ellipse => "ShapeIcon",
        ShapePreset::Diamond => "DiamondIcon",
        ShapePreset::Triangle => "TriangleIcon",
        ShapePreset::RoundedRect => "RoundedRectangleIcon",
    }
}

/// Build the floating Edgeless `Element Toolbar` anchored above the selected rotated AABB
/// (flipping below when near the top edge of the viewport).
#[allow(clippy::too_many_arguments)]
pub fn build_edgeless_element_toolbar<V: EdgelessElementToolbarHost>(
    snapshot: &PageSnapshot,
    authoring: &EdgelessAuthoringState,
    camera: EdgelessCamera,
    viewport_width: f32,
    viewport_height: f32,
    open_color_picker: Option<ElementColorSlot>,
    palette: &Palette,
    theme: PlaygroundTheme,
    cx: &mut Context<V>,
) -> Option<AnyElement> {
    if authoring.inline_edit.is_some() || authoring.gesture.is_some() {
        return None;
    }
    let summary = summarize_element_toolbar(snapshot, authoring, theme, palette)?;
    // Use rotated world AABB so rotated elements never have corners overlapped by the bar.
    let sel_box = authoring.selection_world_aabb()?;
    let vp_origin = point(px(0.0), px(0.0));
    let tl = camera.world_to_screen(point(px(sel_box.x), px(sel_box.y)), vp_origin);
    let br = camera.world_to_screen(point(px(sel_box.right()), px(sel_box.bottom())), vp_origin);
    let has_rotate = authoring
        .single_selected()
        .is_some_and(|s| s.kind.is_rotatable());
    let top_pad = if has_rotate { 28.0 } else { 0.0 };
    let anchor = FlowRect::new(
        f32::from(tl.x),
        f32::from(tl.y) - top_pad,
        (f32::from(br.x) - f32::from(tl.x)).max(2.0),
        (f32::from(br.y) - f32::from(tl.y)).max(2.0) + top_pad,
    );

    const PAD: f32 = 4.0;
    const BTN: f32 = 28.0;
    const WIDE_BTN: f32 = 34.0;
    const NOTE_BTN: f32 = 46.0;
    const GAP: f32 = 2.0;
    const SEP_W: f32 = 9.0;
    const RADIUS: f32 = 8.0;
    const BTN_RADIUS: f32 = 4.0;

    let mut content_w = 2.0 * PAD + 2.0;
    let mut item_count = 0usize;
    let mut add_w = |w: f32| {
        if item_count > 0 {
            content_w += GAP;
        }
        content_w += w;
        item_count += 1;
    };
    if summary.has_shape_type {
        add_w(BTN);
    }
    if summary.has_fill {
        add_w(BTN);
    }
    if summary.has_stroke {
        add_w(BTN);
    }
    if summary.has_stroke_style {
        add_w(BTN);
    }
    if summary.has_stroke_width {
        add_w(WIDE_BTN);
    }
    if summary.has_rough_style {
        add_w(BTN);
    }
    if summary.has_font_size {
        add_w(WIDE_BTN);
    }
    if summary.has_note_display {
        add_w(NOTE_BTN);
    }
    // Common trailing actions: separator + Z-order (2) + Duplicate + Delete.
    add_w(SEP_W);
    add_w(BTN);
    add_w(BTN);
    add_w(BTN);
    add_w(BTN);

    let max_bar_w = (viewport_width - 16.0).max(80.0);
    let wraps = content_w > max_bar_w;
    let bar_w = content_w.min(max_bar_w).ceil();
    let rows = if wraps {
        (content_w / (max_bar_w - 2.0 * PAD).max(BTN))
            .ceil()
            .max(2.0)
    } else {
        1.0
    };
    let bar_h = rows * BTN + (rows - 1.0) * GAP + 2.0 * PAD + 2.0;
    let vp_rect = FlowRect::new(0.0, 0.0, viewport_width, viewport_height);
    let placed = place_popover(anchor, (bar_w, bar_h), vp_rect, Placement::Above, 10.0, 8.0);

    let shadows = theme.shadows("--affine-toolbar-shadow");
    let hover_bg = palette.hover;
    let border_col = palette.border;
    let danger_col = theme
        .css_color("--affine-error-color")
        .unwrap_or(palette.text_primary);

    let mut bar = div()
        .absolute()
        .left(px(placed.rect.x))
        .top(px(placed.rect.y))
        .p(px(PAD))
        .rounded(px(RADIUS))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border)
        .flex()
        .items_center()
        .gap(px(GAP));
    if wraps {
        bar = bar.w(px(bar_w)).flex_wrap();
    }
    let mut bar = bar
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .snapshot(
            "chrome.edgeless_element_toolbar",
            Some(EDGELESS_VIEWPORT_ID),
        );

    if summary.has_shape_type {
        let next_preset = summary.shape_preset.next();
        let icon_name = shape_preset_icon(summary.shape_preset);
        let icon_color = palette.icon;
        bar = bar.child(icon_action_btn(
            "el-tb-shape-type",
            "chrome.edgeless_element_toolbar.shape_type",
            summary.shape_preset.as_spec_str(),
            icon_name,
            icon_color,
            hover_bg,
            EdgelessElementAction::SetShapeType(next_preset),
            cx,
        ));
    }

    if summary.has_fill {
        let active = open_color_picker == Some(ElementColorSlot::Fill);
        let fill = summary.fill_color;
        bar = bar.child(swatch_btn(
            "el-tb-fill",
            "chrome.edgeless_element_toolbar.fill",
            "Fill",
            active,
            hover_bg,
            palette.brand,
            ElementColorSlot::Fill,
            move |bounds, window| {
                let inset = 5.0;
                let side = (f32::from(bounds.size.width) - 2.0 * inset).max(10.0);
                let dot = Bounds::new(
                    point(bounds.origin.x + px(inset), bounds.origin.y + px(inset)),
                    size(px(side), px(side)),
                );
                window.paint_quad(ui::quad(
                    dot,
                    Corners::all(px(side * 0.5)),
                    fill,
                    Edges::all(px(1.0)),
                    border_col,
                    BorderStyle::Solid,
                ));
            },
            cx,
        ));
    }

    if summary.has_stroke {
        let active = open_color_picker == Some(ElementColorSlot::Stroke);
        let stroke = summary.stroke_color;
        let bg = palette.panel;
        bar = bar.child(swatch_btn(
            "el-tb-stroke",
            "chrome.edgeless_element_toolbar.stroke",
            "Stroke",
            active,
            hover_bg,
            palette.brand,
            ElementColorSlot::Stroke,
            move |bounds, window| {
                let inset = 5.0;
                let side = (f32::from(bounds.size.width) - 2.0 * inset).max(10.0);
                let ring = Bounds::new(
                    point(bounds.origin.x + px(inset), bounds.origin.y + px(inset)),
                    size(px(side), px(side)),
                );
                window.paint_quad(ui::quad(
                    ring,
                    Corners::all(px(side * 0.5)),
                    bg,
                    Edges::all(px(2.5)),
                    stroke,
                    BorderStyle::Solid,
                ));
            },
            cx,
        ));
    }

    if summary.has_stroke_style {
        let style = summary.stroke_style;
        let next_style = next_stroke_style(style);
        let icon_color = palette.icon;
        let style_label = match style {
            StrokeStyle::Solid => "Solid",
            StrokeStyle::Dash => "Dash",
            StrokeStyle::None => "None",
        };
        bar = bar.child(
            div()
                .id("el-tb-stroke-style")
                .w(px(BTN))
                .h(px(BTN))
                .rounded(px(BTN_RADIUS))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.edgeless_element_action(
                            EdgelessElementAction::SetStrokeStyle(next_style),
                            window,
                            cx,
                        );
                    }),
                )
                .snapshot(
                    "chrome.edgeless_element_toolbar.stroke_style",
                    Some("chrome.edgeless_element_toolbar"),
                )
                .snapshot_text(style_label)
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let cy =
                                f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                            let x0 = f32::from(bounds.origin.x) + 2.0;
                            let w = (f32::from(bounds.size.width) - 4.0).max(8.0);
                            match style {
                                StrokeStyle::Solid => {
                                    window.paint_quad(ui::fill(
                                        Bounds::new(
                                            point(px(x0), px(cy - 1.0)),
                                            size(px(w), px(2.0)),
                                        ),
                                        icon_color,
                                    ));
                                }
                                StrokeStyle::Dash => {
                                    for i in 0..3 {
                                        let sx = x0 + i as f32 * 5.0;
                                        window.paint_quad(ui::fill(
                                            Bounds::new(
                                                point(px(sx), px(cy - 1.0)),
                                                size(px(3.5), px(2.0)),
                                            ),
                                            icon_color,
                                        ));
                                    }
                                }
                                StrokeStyle::None => {
                                    window.paint_quad(ui::quad(
                                        Bounds::new(
                                            point(px(x0 + 2.0), px(cy - 5.0)),
                                            size(px(10.0), px(10.0)),
                                        ),
                                        Corners::all(px(5.0)),
                                        ui::transparent_black(),
                                        Edges::all(px(1.25)),
                                        icon_color.opacity(0.5),
                                        BorderStyle::Dashed,
                                    ));
                                }
                            }
                        },
                    )
                    .w(px(18.0))
                    .h(px(16.0)),
                ),
        );
    }

    if summary.has_stroke_width {
        let next_w = next_tier(summary.stroke_width, &STROKE_WIDTH_TIERS);
        let width_label = format!("{}px", summary.stroke_width.round() as i32);
        bar = bar.child(text_action_btn(
            "el-tb-stroke-width",
            "chrome.edgeless_element_toolbar.stroke_width",
            width_label,
            WIDE_BTN,
            false,
            palette,
            EdgelessElementAction::SetStrokeWidth(next_w),
            cx,
        ));
    }

    if summary.has_rough_style {
        let scribbled = summary.scribbled;
        let icon_name = if scribbled { "PenIcon" } else { "SquareIcon" };
        let icon_color = if scribbled {
            palette.brand
        } else {
            palette.icon
        };
        let label = if scribbled { "Scribbled" } else { "General" };
        bar = bar.child(
            icon_action_btn(
                "el-tb-rough",
                "chrome.edgeless_element_toolbar.rough_style",
                label,
                icon_name,
                icon_color,
                hover_bg,
                EdgelessElementAction::ToggleRoughStyle,
                cx,
            )
            .when(scribbled, |el| el.bg(palette.brand.opacity(0.14))),
        );
    }

    if summary.has_font_size {
        let next_fs = next_tier(summary.font_size, &FONT_SIZE_TIERS);
        let fs_label = format!("{}px", summary.font_size.round() as i32);
        bar = bar.child(text_action_btn(
            "el-tb-font-size",
            "chrome.edgeless_element_toolbar.font_size",
            fs_label,
            WIDE_BTN,
            false,
            palette,
            EdgelessElementAction::SetFontSize(next_fs),
            cx,
        ));
    }

    if summary.has_note_display {
        let label = if summary.note_in_page {
            "Page"
        } else {
            "Board"
        };
        bar = bar.child(text_action_btn(
            "el-tb-note-display",
            "chrome.edgeless_element_toolbar.note_display",
            label.to_string(),
            NOTE_BTN,
            summary.note_in_page,
            palette,
            EdgelessElementAction::ToggleNoteDisplayMode,
            cx,
        ));
    }

    // Trailing separator + common Z-order / Duplicate / Delete actions.
    bar = bar
        .child(div().w(px(1.0)).h(px(16.0)).mx(px(3.0)).bg(palette.border))
        .child(text_action_btn(
            "el-tb-z-back",
            "chrome.edgeless_element_toolbar.send_backward",
            "\u{2193}".to_string(),
            BTN,
            false,
            palette,
            EdgelessElementAction::SendBackward,
            cx,
        ))
        .child(text_action_btn(
            "el-tb-z-front",
            "chrome.edgeless_element_toolbar.bring_forward",
            "\u{2191}".to_string(),
            BTN,
            false,
            palette,
            EdgelessElementAction::BringForward,
            cx,
        ))
        .child(icon_action_btn(
            "el-tb-duplicate",
            "chrome.edgeless_element_toolbar.duplicate",
            "Duplicate",
            "DuplicateIcon",
            palette.icon,
            hover_bg,
            EdgelessElementAction::Duplicate,
            cx,
        ))
        .child(icon_action_btn(
            "el-tb-delete",
            "chrome.edgeless_element_toolbar.delete",
            "Delete",
            "DeleteIcon",
            danger_col,
            hover_bg,
            EdgelessElementAction::Delete,
            cx,
        ));

    if !shadows.is_empty() {
        bar = bar.shadow(shadows.clone().into());
    }

    let mut wrapper = div().size_full().child(bar);
    if let Some(slot) = open_color_picker
        && ((slot == ElementColorSlot::Fill && summary.has_fill)
            || (slot == ElementColorSlot::Stroke && summary.has_stroke))
    {
        wrapper = wrapper.child(build_color_picker_pill(
            slot,
            placed.rect,
            viewport_width,
            viewport_height,
            palette,
            theme,
            shadows,
            cx,
        ));
    }
    Some(wrapper.into_any_element())
}

#[allow(clippy::too_many_arguments)]
fn swatch_btn<V: EdgelessElementToolbarHost>(
    id: &'static str,
    snap_id: &'static str,
    label: &'static str,
    active: bool,
    hover_bg: ui::Hsla,
    brand: ui::Hsla,
    slot: ElementColorSlot,
    paint: impl Fn(Bounds<ui::Pixels>, &mut ui::Window) + 'static,
    cx: &mut Context<V>,
) -> ui::Stateful<ui::Div> {
    div()
        .id(id)
        .w(px(28.0))
        .h(px(28.0))
        .rounded(px(4.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .when(active, |el| el.bg(brand.opacity(0.14)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.edgeless_element_action(
                    EdgelessElementAction::ToggleColorPicker(slot),
                    window,
                    cx,
                );
            }),
        )
        .snapshot(snap_id, Some("chrome.edgeless_element_toolbar"))
        .snapshot_text(label)
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| paint(bounds, window),
            )
            .w(px(26.0))
            .h(px(26.0)),
        )
}

#[allow(clippy::too_many_arguments)]
fn icon_action_btn<V: EdgelessElementToolbarHost>(
    id: &'static str,
    snap_id: &'static str,
    label: &'static str,
    icon_name: &'static str,
    icon_color: ui::Hsla,
    hover_bg: ui::Hsla,
    action: EdgelessElementAction,
    cx: &mut Context<V>,
) -> ui::Stateful<ui::Div> {
    div()
        .id(id)
        .w(px(28.0))
        .h(px(28.0))
        .rounded(px(4.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.edgeless_element_action(action.clone(), window, cx);
            }),
        )
        .snapshot(snap_id, Some("chrome.edgeless_element_toolbar"))
        .snapshot_text(label)
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    IconPaint::named(icon_name).paint(bounds, icon_color, window, cx);
                },
            )
            .w(px(16.0))
            .h(px(16.0)),
        )
}

#[allow(clippy::too_many_arguments)]
fn text_action_btn<V: EdgelessElementToolbarHost>(
    id: &'static str,
    snap_id: &'static str,
    label: String,
    width: f32,
    active: bool,
    palette: &Palette,
    action: EdgelessElementAction,
    cx: &mut Context<V>,
) -> ui::Stateful<ui::Div> {
    let hover_bg = palette.hover;
    let text_col = if active {
        palette.brand
    } else {
        palette.text_primary
    };
    div()
        .id(id)
        .w(px(width))
        .h(px(28.0))
        .rounded(px(4.0))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(TYPOGRAPHY.font_xs_px))
        .font_weight(FontWeight::MEDIUM)
        .text_color(text_col)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .when(active, |el| el.bg(palette.brand.opacity(0.14)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.edgeless_element_action(action.clone(), window, cx);
            }),
        )
        .snapshot(snap_id, Some("chrome.edgeless_element_toolbar"))
        .snapshot_text(label.clone())
        .child(label)
}

#[allow(clippy::too_many_arguments)]
fn build_color_picker_pill<V: EdgelessElementToolbarHost>(
    slot: ElementColorSlot,
    bar_rect: FlowRect,
    viewport_width: f32,
    viewport_height: f32,
    palette: &Palette,
    theme: PlaygroundTheme,
    shadows: Vec<ui::BoxShadow>,
    cx: &mut Context<V>,
) -> AnyElement {
    let swatches = match slot {
        ElementColorSlot::Fill => &FILL_PALETTE,
        ElementColorSlot::Stroke => &STROKE_PALETTE,
    };
    let sub_w = swatches.len() as f32 * 24.0 + (swatches.len() - 1) as f32 * 4.0 + 12.0;
    let sub_h = 34.0;
    let vp_rect = FlowRect::new(0.0, 0.0, viewport_width, viewport_height);
    let placed_sub = place_popover(
        bar_rect,
        (sub_w, sub_h),
        vp_rect,
        Placement::Above,
        6.0,
        8.0,
    );
    let hover_bg = palette.hover;
    let border_col = palette.border;
    let mut sub = div()
        .absolute()
        .left(px(placed_sub.rect.x))
        .top(px(placed_sub.rect.y))
        .p(px(5.0))
        .rounded(px(8.0))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border)
        .flex()
        .items_center()
        .gap(px(4.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .snapshot(
            "chrome.edgeless_element_toolbar.color_picker",
            Some(EDGELESS_VIEWPORT_ID),
        );
    for (name, token) in swatches {
        let color = theme.css_color(token).unwrap_or(palette.brand);
        let token_owned = (*token).to_string();
        let snap_id = SharedString::from(format!(
            "chrome.edgeless_element_toolbar.color.{}.{name}",
            match slot {
                ElementColorSlot::Fill => "fill",
                ElementColorSlot::Stroke => "stroke",
            }
        ));
        sub = sub.child(
            div()
                .id(SharedString::from(format!("el-tb-swatch-{name}")))
                .w(px(24.0))
                .h(px(24.0))
                .rounded(px(12.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        let act = match slot {
                            ElementColorSlot::Fill => {
                                EdgelessElementAction::SetFillColor(token_owned.clone())
                            }
                            ElementColorSlot::Stroke => {
                                EdgelessElementAction::SetStrokeColor(token_owned.clone())
                            }
                        };
                        this.edgeless_element_action(act, window, cx);
                    }),
                )
                .snapshot(
                    snap_id,
                    Some("chrome.edgeless_element_toolbar.color_picker"),
                )
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let inset = 3.0;
                            let side = (f32::from(bounds.size.width) - 2.0 * inset).max(12.0);
                            window.paint_quad(ui::quad(
                                Bounds::new(
                                    point(bounds.origin.x + px(inset), bounds.origin.y + px(inset)),
                                    size(px(side), px(side)),
                                ),
                                Corners::all(px(side * 0.5)),
                                color,
                                Edges::all(px(1.0)),
                                border_col,
                                BorderStyle::Solid,
                            ));
                        },
                    )
                    .w(px(22.0))
                    .h(px(22.0)),
                ),
        );
    }
    if !shadows.is_empty() {
        sub = sub.shadow(shadows.into());
    }
    sub.into_any_element()
}
