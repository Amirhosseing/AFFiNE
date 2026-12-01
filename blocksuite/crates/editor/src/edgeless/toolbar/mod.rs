//! Screen-space Edgeless authoring toolbar, shape picker popover, and zoom controls.

mod motion;
mod presets;
mod zoom_bar;

use ui::{
    AnyElement, Context, MouseButton, PathBuilder, Window, canvas, div, point, prelude::*, px,
};

pub(super) use super::BRUSH_LINE_WIDTHS;
pub(super) use super::brush_panel::BrushPanelMotion;
pub(super) use super::{
    EDGELESS_VIEWPORT_ID, HIGHLIGHTER_LINE_WIDTHS, ZOOM_BAR_MARGIN, ZOOM_BAR_PAD, ZOOM_BAR_RADIUS,
    ZOOM_BTN_HEIGHT, ZOOM_BTN_RADIUS, brush_panel,
};
pub(super) use crate::block_flow::FlowRect;
pub(super) use crate::overlays::{
    EaseOut, HoverController, OVERLAY_MOTION_MS, Placement, Presence, TOOLTIP_OFFSET, place_popover,
};
pub(super) use crate::theme::{FONT_SANS, IconPaint, Palette, PlaygroundTheme};

pub(crate) use motion::{EdgelessChromeMotionState, bind_chrome_button};
use motion::{chrome_motion_for_view, chrome_tooltip_element, chrome_viewport_probe};
use presets::TooltipOwner;
pub(crate) use presets::{BRUSH_TOOL_SWATCH_SPECS, ChromeHoverTarget};
pub use zoom_bar::build_zoom_controls;
use zoom_bar::{zoom_bar_height, zoom_bar_stacks_above_toolbar};

/// Shape variant selectable in the Edgeless Shape tool subpanel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ShapePreset {
    #[default]
    Rect,
    Ellipse,
    Diamond,
    Triangle,
    RoundedRect,
}

impl ShapePreset {
    pub const ALL: [Self; 5] = [
        Self::Rect,
        Self::Ellipse,
        Self::Diamond,
        Self::Triangle,
        Self::RoundedRect,
    ];

    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&p| p == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|&p| p == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    pub fn as_spec_str(self) -> &'static str {
        match self {
            Self::Rect => "rect",
            Self::Ellipse => "ellipse",
            Self::Diamond => "diamond",
            Self::Triangle => "triangle",
            Self::RoundedRect => "rounded",
        }
    }
}

/// Host callbacks required by the Edgeless creation toolbar.
pub trait EdgelessToolbarHost: 'static + Sized {
    fn edgeless_active_tool(&self) -> EdgelessTool;
    fn edgeless_active_shape_type(&self) -> ShapePreset;
    fn edgeless_toggle_shape_picker(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn edgeless_select_tool(
        &mut self,
        tool: EdgelessTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
    fn edgeless_set_brush_color(
        &mut self,
        highlighter: bool,
        color: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
    fn edgeless_set_brush_width(
        &mut self,
        highlighter: bool,
        width: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
}

/// Active tool selected in `chrome.edgeless_toolbar`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum EdgelessTool {
    #[default]
    Select,
    Hand,
    Note,
    Shape(ShapePreset),
    Connector,
    Brush,
    Highlighter,
    Text,
    Frame,
}

impl EdgelessTool {
    pub fn is_shape(self) -> bool {
        matches!(self, Self::Shape(_))
    }
}

/// Animated visual state of the Edgeless Shape tool subpanel (`chrome.edgeless_toolbar.shape_picker`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapePickerVisualState {
    pub active_shape: ShapePreset,
    /// Closed-form ease-out progress (`0.0` hidden ..= `1.0` fully open).
    pub progress: f32,
    /// `true` while opening or open (interactive from Frame 1); `false` while closing.
    pub interactive: bool,
}

pub(super) const TOOLBAR_TOTAL_W: f32 = 9.0 * 28.0 + 8.0 * 2.0 + 2.0 * 4.0;
pub(super) const TOOLBAR_TOTAL_H: f32 = 28.0 + 2.0 * 4.0;

fn active_pill_opacity(theme: PlaygroundTheme) -> f32 {
    if theme == PlaygroundTheme::Dark {
        0.22
    } else {
        0.14
    }
}

/// Bottom screen-space creation toolbar (`chrome.edgeless_toolbar`).
/// Concentric radii: outer `8px`, padding `4px`, buttons `4px` (`28×28`, `2px` gap).
#[allow(clippy::too_many_arguments)]
pub fn build_edgeless_toolbar<V: EdgelessToolbarHost>(
    tool: EdgelessTool,
    shape_picker_state: Option<ShapePickerVisualState>,
    brush_style: (&str, f64),
    viewport_width: f32,
    touch_mode: bool,
    palette: &Palette,
    theme: PlaygroundTheme,
    cx: &mut Context<V>,
) -> AnyElement {
    const BAR_MARGIN: f32 = 12.0;
    const BAR_PAD: f32 = 4.0;
    const BAR_RADIUS: f32 = 8.0;
    const BTN_SIZE: f32 = 28.0;
    const BTN_RADIUS: f32 = 4.0;
    const BTN_GAP: f32 = 2.0;

    let motion = chrome_motion_for_view(cx);
    let shape_picker_open = shape_picker_state.as_ref().is_some_and(|s| s.interactive);
    motion.update(cx, |s, cx| {
        s.sync_toolbar_state(tool, shape_picker_open, cx);
    });

    let shadows = theme.shadows("--affine-toolbar-shadow");
    let tools: [(&'static str, &'static str, &'static str, EdgelessTool); 9] = [
        (
            "edgeless-tool-select",
            "chrome.edgeless_toolbar.select",
            "SelectIcon",
            EdgelessTool::Select,
        ),
        (
            "edgeless-tool-hand",
            "chrome.edgeless_toolbar.hand",
            "HandIcon",
            EdgelessTool::Hand,
        ),
        (
            "edgeless-tool-note",
            "chrome.edgeless_toolbar.note",
            "NoteShadowDuotoneIcon",
            EdgelessTool::Note,
        ),
        (
            "edgeless-tool-shape",
            "chrome.edgeless_toolbar.shape",
            "ShapeIcon",
            EdgelessTool::Shape(ShapePreset::Rect),
        ),
        (
            "edgeless-tool-connector",
            "chrome.edgeless_toolbar.connector",
            "ConnectorEIcon",
            EdgelessTool::Connector,
        ),
        (
            "edgeless-tool-brush",
            "chrome.edgeless_toolbar.brush",
            "PenIcon",
            EdgelessTool::Brush,
        ),
        (
            "edgeless-tool-highlighter",
            "chrome.edgeless_toolbar.highlighter",
            "BrushIcon",
            EdgelessTool::Highlighter,
        ),
        (
            "edgeless-tool-text",
            "chrome.edgeless_toolbar.text",
            "AddTextIcon",
            EdgelessTool::Text,
        ),
        (
            "edgeless-tool-frame",
            "chrome.edgeless_toolbar.frame",
            "FrameIcon",
            EdgelessTool::Frame,
        ),
    ];

    let bar_w = tools.len() as f32 * BTN_SIZE + (tools.len() - 1) as f32 * BTN_GAP + 2.0 * BAR_PAD;
    let bar_left = ((viewport_width - bar_w) * 0.5).max(8.0).round();

    let mut bar = div()
        .absolute()
        .left(px(bar_left))
        .bottom(px(BAR_MARGIN))
        .p(px(BAR_PAD))
        .rounded(px(BAR_RADIUS))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border)
        .cursor_default()
        .flex()
        .items_center()
        .gap(px(BTN_GAP))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .snapshot("chrome.edgeless_toolbar", Some(EDGELESS_VIEWPORT_ID));

    for (idx, (el_id, snap_id, icon_name, target_tool)) in tools.into_iter().enumerate() {
        let active = match (tool, target_tool) {
            (EdgelessTool::Shape(_), EdgelessTool::Shape(_)) => true,
            (a, b) => a == b,
        };
        let target = ChromeHoverTarget::Tool(idx);
        let m_down = motion.clone();
        let icon_color = if active { palette.brand } else { palette.icon };
        let mut btn = div()
            .id(el_id)
            .w(px(BTN_SIZE))
            .h(px(BTN_SIZE))
            .rounded(px(BTN_RADIUS))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .snapshot(snap_id, Some("chrome.edgeless_toolbar"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    m_down.update(cx, |s, cx| s.on_mouse_down(target, cx));
                    let chosen = match target_tool {
                        EdgelessTool::Shape(_) => {
                            if this.edgeless_active_tool().is_shape() {
                                this.edgeless_toggle_shape_picker(window, cx);
                                return;
                            }
                            EdgelessTool::Shape(this.edgeless_active_shape_type())
                        }
                        other => other,
                    };
                    this.edgeless_select_tool(chosen, window, cx);
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        IconPaint::named(icon_name).paint(bounds, icon_color, window, cx);
                    },
                )
                .w(px(18.0))
                .h(px(18.0)),
            );
        if active {
            btn = btn.bg(palette.brand.opacity(active_pill_opacity(theme)));
        }
        btn = bind_chrome_button(btn, target, &motion, cx, active, palette, theme);
        bar = bar.child(btn);
    }

    if !shadows.is_empty() {
        bar = bar.shadow(shadows.clone().into());
    }

    let zoom_stacked = zoom_bar_stacks_above_toolbar(viewport_width, touch_mode, true);
    let base_bottom = BAR_MARGIN + TOOLBAR_TOTAL_H + 8.0;
    let target_bottom = if zoom_stacked {
        base_bottom + zoom_bar_height(touch_mode) + 8.0
    } else {
        base_bottom
    };

    let (brush_motion, brush_is_hl) = {
        let now_instant = cx.background_executor().now();
        let reduce_motion = cx.reduce_motion();
        let st = motion.read(cx);
        let now_ms = st.peek_now_ms(now_instant);
        let hl = tool == EdgelessTool::Highlighter
            || (!matches!(tool, EdgelessTool::Brush | EdgelessTool::Highlighter)
                && st
                    .brush_panel_motion(now_ms, reduce_motion)
                    .is_some_and(|m| m.highlighter_blend >= 0.5));
        (st.brush_panel_motion(now_ms, reduce_motion), hl)
    };

    let brush_sub = brush_motion.map(|bm| {
        let (active_color, active_width) = brush_style;
        brush_panel::build_brush_panel(
            brush_is_hl,
            active_color,
            active_width,
            viewport_width,
            target_bottom,
            bm,
            &motion,
            palette,
            theme,
            shadows.clone(),
            cx,
        )
    });

    let shape_sub = shape_picker_state.map(|picker| {
        const SLIDE_OFFSET_PX: f32 = 12.0;
        let clamped = picker.progress.clamp(0.0, 1.0);
        let opacity = if picker.interactive {
            clamped.max(0.01)
        } else {
            clamped
        };
        let bottom = (target_bottom - (1.0 - clamped) * SLIDE_OFFSET_PX).round();

        let variants: [(
            &'static str,
            &'static str,
            Option<&'static str>,
            ShapePreset,
        ); 5] = [
            (
                "shape-rect",
                "chrome.edgeless_toolbar.shape.rect",
                Some("SquareIcon"),
                ShapePreset::Rect,
            ),
            (
                "shape-ellipse",
                "chrome.edgeless_toolbar.shape.ellipse",
                None,
                ShapePreset::Ellipse,
            ),
            (
                "shape-diamond",
                "chrome.edgeless_toolbar.shape.diamond",
                Some("DiamondIcon"),
                ShapePreset::Diamond,
            ),
            (
                "shape-triangle",
                "chrome.edgeless_toolbar.shape.triangle",
                Some("TriangleIcon"),
                ShapePreset::Triangle,
            ),
            (
                "shape-rounded-rect",
                "chrome.edgeless_toolbar.shape.rounded_rect",
                Some("RoundedRectangleIcon"),
                ShapePreset::RoundedRect,
            ),
        ];
        let sub_w = variants.len() as f32 * BTN_SIZE
            + (variants.len() - 1) as f32 * BTN_GAP
            + 2.0 * BAR_PAD;
        let sub_left = ((viewport_width - sub_w) * 0.5).max(8.0).round();
        let mut sub = div()
            .absolute()
            .left(px(sub_left))
            .bottom(px(bottom))
            .p(px(BAR_PAD))
            .rounded(px(BAR_RADIUS))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .cursor_default()
            .flex()
            .items_center()
            .gap(px(BTN_GAP))
            .opacity(opacity)
            .snapshot(
                "chrome.edgeless_toolbar.shape_picker",
                Some(EDGELESS_VIEWPORT_ID),
            );
        if picker.interactive {
            sub = sub.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        }
        if !shadows.is_empty() {
            sub = sub.shadow(shadows.into());
        }
        for (idx, (el_id, snap_id, icon_name, shape_kind)) in variants.into_iter().enumerate() {
            let active = picker.active_shape == shape_kind;
            let icon_color = if active { palette.brand } else { palette.icon };
            let mut btn = div()
                .id(el_id)
                .w(px(BTN_SIZE))
                .h(px(BTN_SIZE))
                .rounded(px(BTN_RADIUS))
                .flex()
                .items_center()
                .justify_center()
                .snapshot(snap_id, Some("chrome.edgeless_toolbar.shape_picker"))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            if let Some(name) = icon_name {
                                IconPaint::named(name).paint(bounds, icon_color, window, cx);
                            } else {
                                paint_ellipse_icon(bounds, icon_color, window);
                            }
                        },
                    )
                    .w(px(16.0))
                    .h(px(16.0)),
                );
            if active {
                btn = btn.bg(palette.brand.opacity(active_pill_opacity(theme)));
            }
            if picker.interactive {
                let target = ChromeHoverTarget::Shape(idx);
                let m_down = motion.clone();
                btn = bind_chrome_button(btn, target, &motion, cx, active, palette, theme)
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            m_down.update(cx, |s, cx| s.on_mouse_down(target, cx));
                            this.edgeless_select_tool(EdgelessTool::Shape(shape_kind), window, cx);
                        }),
                    );
            }
            sub = sub.child(btn);
        }
        sub
    });

    let fallback_anchor = FlowRect::new(
        bar_left + BAR_PAD,
        (720.0 - BAR_MARGIN - TOOLBAR_TOTAL_H).max(8.0),
        BTN_SIZE,
        BTN_SIZE,
    );
    let toolbar_tooltip = chrome_tooltip_element(
        motion.clone(),
        TooltipOwner::Toolbar,
        *palette,
        theme,
        viewport_width,
        fallback_anchor,
    );

    div()
        .absolute()
        .inset_0()
        .child(chrome_viewport_probe(&motion))
        .children(brush_sub)
        .children(shape_sub)
        .child(bar)
        .child(toolbar_tooltip)
        .into_any_element()
}

fn paint_ellipse_icon(bounds: ui::Bounds<ui::Pixels>, color: ui::Hsla, window: &mut Window) {
    const K: f32 = 0.552_284_75;
    let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
    let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
    let rx = f32::from(bounds.size.width) * 0.38;
    let ry = f32::from(bounds.size.height) * 0.38;
    let mut pb = PathBuilder::stroke(px(1.25));
    pb.move_to(point(px(cx), px(cy - ry)));
    pb.cubic_bezier_to(
        point(px(cx + rx), px(cy)),
        point(px(cx + rx * K), px(cy - ry)),
        point(px(cx + rx), px(cy - ry * K)),
    );
    pb.cubic_bezier_to(
        point(px(cx), px(cy + ry)),
        point(px(cx + rx), px(cy + ry * K)),
        point(px(cx + rx * K), px(cy + ry)),
    );
    pb.cubic_bezier_to(
        point(px(cx - rx), px(cy)),
        point(px(cx - rx * K), px(cy + ry)),
        point(px(cx - rx), px(cy + ry * K)),
    );
    pb.cubic_bezier_to(
        point(px(cx), px(cy - ry)),
        point(px(cx - rx), px(cy - ry * K)),
        point(px(cx - rx * K), px(cy - ry)),
    );
    pb.close();
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use ui::{
        Application, HeadlessPlatform, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput,
        Render,
    };

    use super::*;

    struct ToolbarView {
        theme: PlaygroundTheme,
        tool: EdgelessTool,
    }

    impl EdgelessToolbarHost for ToolbarView {
        fn edgeless_active_tool(&self) -> EdgelessTool {
            self.tool
        }

        fn edgeless_active_shape_type(&self) -> ShapePreset {
            ShapePreset::Rect
        }

        fn edgeless_toggle_shape_picker(&mut self, _: &mut Window, _: &mut Context<Self>) {}

        fn edgeless_select_tool(&mut self, _: EdgelessTool, _: &mut Window, _: &mut Context<Self>) {
        }

        fn edgeless_set_brush_color(
            &mut self,
            _: bool,
            _: String,
            _: &mut Window,
            _: &mut Context<Self>,
        ) {
        }

        fn edgeless_set_brush_width(
            &mut self,
            _: bool,
            _: f64,
            _: &mut Window,
            _: &mut Context<Self>,
        ) {
        }
    }

    impl Render for ToolbarView {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = self.theme.palette();
            div()
                .size_full()
                .bg(palette.panel)
                .child(build_edgeless_toolbar(
                    self.tool,
                    self.tool.is_shape().then_some(ShapePickerVisualState {
                        active_shape: ShapePreset::Rect,
                        progress: 1.0,
                        interactive: true,
                    }),
                    (brush_panel::DEFAULT_BRUSH_COLOR, BRUSH_LINE_WIDTHS[0]),
                    800.0,
                    false,
                    &palette,
                    self.theme,
                    cx,
                ))
                .child(build_zoom_controls(
                    1.0,
                    800.0,
                    true,
                    false,
                    ui::Direction::Ltr,
                    0.0,
                    0.0,
                    &palette,
                    self.theme,
                    |_, _, _, _| {},
                    |_, _, _, _| {},
                    |_, _, _, _| {},
                    |_, _, _, _| {},
                    cx,
                ))
        }
    }

    #[test]
    fn hovered_edgeless_buttons_show_pressed_pixels_until_release() {
        let cases: &[(EdgelessTool, &[&str])] = &[
            (
                EdgelessTool::Select,
                &[
                    "chrome.edgeless_zoom.in",
                    "chrome.edgeless_zoom.out",
                    "chrome.edgeless_zoom.reset",
                    "chrome.edgeless_zoom.fit",
                    "chrome.edgeless_toolbar.select",
                    "chrome.edgeless_toolbar.hand",
                ],
            ),
            (
                EdgelessTool::Shape(ShapePreset::Rect),
                &["chrome.edgeless_toolbar.shape.rect"],
            ),
            (
                EdgelessTool::Brush,
                &[
                    "chrome.edgeless_toolbar.brush_color.black",
                    "chrome.edgeless_toolbar.brush_width.2",
                ],
            ),
        ];
        for theme in [PlaygroundTheme::Light, PlaygroundTheme::Dark] {
            let platform = HeadlessPlatform::new(800, 240, 1.0);
            let app = Application::with_platform(platform.clone()).run_embedded(|cx| {
                crate::register_bundled_fonts(cx).unwrap();
            });
            let win = app
                .update(|cx| {
                    cx.open_window(ui::WindowOptions::default(), |_, cx| {
                        cx.new(|_| ToolbarView {
                            theme,
                            tool: EdgelessTool::Select,
                        })
                    })
                })
                .unwrap();
            let hw = platform.windows().into_iter().next().unwrap();

            for &(tool, ids) in cases {
                app.update(|cx| {
                    win.update(cx, |view, _, cx| {
                        view.tool = tool;
                        cx.notify();
                    })
                    .unwrap();
                });
                hw.request_frame();
                platform.advance_clock(Duration::from_millis(300));
                platform.run_until_parked();
                hw.request_frame();
                let snapshot = app
                    .update(|cx| win.update(cx, |_, window, _| window.frame_snapshot().clone()))
                    .unwrap();

                for &id in ids {
                    let b = snapshot.elements[id].bounds;
                    let position = point(px(b.x + b.width / 2.0), px(b.y + b.height / 2.0));
                    let move_pointer = |position| {
                        hw.dispatch_input(PlatformInput::MouseMove(MouseMoveEvent {
                            position,
                            pressed_button: None,
                            modifiers: Default::default(),
                        }));
                    };
                    let sample = || {
                        hw.request_frame();
                        platform.run_until_parked();
                        let image = app
                            .update(|cx| win.update(cx, |_, window, _| window.render_to_image()))
                            .unwrap()
                            .unwrap();
                        image::imageops::crop_imm(
                            &image,
                            b.x as u32,
                            b.y as u32,
                            b.width as u32,
                            b.height as u32,
                        )
                        .to_image()
                    };

                    move_pointer(point(px(1.0), px(1.0)));
                    let idle = sample();
                    move_pointer(position);
                    let hovered = sample();
                    hw.dispatch_input(PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        modifiers: Default::default(),
                        click_count: 1,
                        first_mouse: false,
                    }));
                    let pressed = sample();
                    hw.dispatch_input(PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        modifiers: Default::default(),
                        click_count: 1,
                    }));
                    let released = sample();

                    assert!(idle != hovered, "{theme:?} {id} must show hover feedback");
                    assert!(
                        hovered != pressed,
                        "{theme:?} {id} must show pressed feedback during hover"
                    );
                    assert!(released == hovered, "{theme:?} {id} must restore hover");
                }
            }
        }
    }
}
