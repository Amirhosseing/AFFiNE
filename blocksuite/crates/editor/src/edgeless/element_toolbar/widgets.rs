//! Reusable button primitives for `chrome.edgeless_element_toolbar`.

use blocksuite_playground_doc::read::{StrokeStyle, TextAlign};
use ui::{
    BorderStyle, Bounds, Context, Corners, Edges, FontWeight, MouseButton, canvas, div, point,
    prelude::*, px, size,
};

use crate::{
    overlays::align_glyph,
    theme::{IconPaint, Palette, TYPOGRAPHY},
};

use super::{EdgelessElementAction, EdgelessElementToolbarHost, ElementColorSlot};

pub(super) fn stroke_style_btn<V: EdgelessElementToolbarHost>(
    style: StrokeStyle,
    next_style: StrokeStyle,
    icon_color: ui::Hsla,
    hover_bg: ui::Hsla,
    cx: &mut Context<V>,
) -> ui::Stateful<ui::Div> {
    let style_label = match style {
        StrokeStyle::Solid => "Solid",
        StrokeStyle::Dash => "Dash",
        StrokeStyle::None => "None",
    };
    div()
        .id("el-tb-stroke-style")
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
                    let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                    let x0 = f32::from(bounds.origin.x) + 2.0;
                    let w = (f32::from(bounds.size.width) - 4.0).max(8.0);
                    match style {
                        StrokeStyle::Solid => {
                            window.paint_quad(ui::fill(
                                Bounds::new(point(px(x0), px(cy - 1.0)), size(px(w), px(2.0))),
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
        )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn swatch_btn<V: EdgelessElementToolbarHost>(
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
pub(super) fn icon_action_btn<V: EdgelessElementToolbarHost>(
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
pub(super) fn text_action_btn<V: EdgelessElementToolbarHost>(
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

pub(super) fn align_action_btn<V: EdgelessElementToolbarHost>(
    align: TextAlign,
    next_align: TextAlign,
    icon_color: ui::Hsla,
    hover_bg: ui::Hsla,
    cx: &mut Context<V>,
) -> ui::Stateful<ui::Div> {
    let label = match align {
        TextAlign::Left => "Align Left",
        TextAlign::Center => "Align Center",
        TextAlign::Right => "Align Right",
    };
    div()
        .id("el-tb-text-align")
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
                this.edgeless_element_action(
                    EdgelessElementAction::SetTextAlign(next_align),
                    window,
                    cx,
                );
            }),
        )
        .snapshot(
            "chrome.edgeless_element_toolbar.text_align",
            Some("chrome.edgeless_element_toolbar"),
        )
        .snapshot_text(label)
        .child(align_glyph(align, icon_color))
}

pub(super) fn text_color_btn<V: EdgelessElementToolbarHost>(
    active: bool,
    text_color: ui::Hsla,
    palette: &Palette,
    cx: &mut Context<V>,
) -> ui::Stateful<ui::Div> {
    let hover_bg = palette.hover;
    div()
        .id("el-tb-text-color")
        .w(px(28.0))
        .h(px(28.0))
        .rounded(px(4.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(1.0))
        .text_size(px(11.0))
        .line_height(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(palette.text_primary)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .when(active, |el| el.bg(palette.brand.opacity(0.14)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.edgeless_element_action(
                    EdgelessElementAction::ToggleColorPicker(ElementColorSlot::Text),
                    window,
                    cx,
                );
            }),
        )
        .snapshot(
            "chrome.edgeless_element_toolbar.text_color",
            Some("chrome.edgeless_element_toolbar"),
        )
        .snapshot_text("A")
        .child("A")
        .child(div().w(px(13.0)).h(px(2.5)).rounded(px(1.0)).bg(text_color))
}
