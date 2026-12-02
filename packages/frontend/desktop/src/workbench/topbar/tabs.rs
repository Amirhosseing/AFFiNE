use ui::{
    Context, CursorStyle, DispatchPhase, InteractiveElement, IntoElement, MouseButton,
    MouseMoveEvent, MouseUpEvent, ParentElement, Styled, canvas, div, px,
};

use crate::{
    CHEVRON_LEFT_SVG, CHEVRON_RIGHT_SVG, DesktopFlexExt, PLUS_ICON_SVG, split_view::DocViewMode,
};

use super::{
    APP_TABS_HEIGHT, DesktopPalette, DesktopShellView, button, icon_button,
    interaction::{ResizeTarget, close_tab_button, resize_handle},
    sidebar_switch,
};

pub(in crate::workbench) fn render_app_tabs(
    shell: &DesktopShellView,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement + use<> {
    let active = shell.state.split.active();
    let pane = &shell.state.split.panes[0];
    let mut strip = div()
        .id("desktop.app_tabs")
        .snapshot("desktop.app_tabs", Some("desktop.shell.root"))
        .h(px(APP_TABS_HEIGHT))
        .flex_shrink(0.0)
        .w_full()
        .flex()
        .items_center()
        .gap(px(4.0))
        .px(px(8.0))
        .bg(palette.bg_sidebar);
    if shell.state.sidebar.open && shell.docked_sidebar_open.is_none() {
        strip = strip.child(sidebar_switch("desktop.sidebar.collapse", palette, cx));
    }
    for (back, id, icon, disabled) in [
        (
            true,
            "desktop.topbar.nav_back",
            CHEVRON_LEFT_SVG,
            !active.can_go_back(),
        ),
        (
            false,
            "desktop.topbar.nav_forward",
            CHEVRON_RIGHT_SVG,
            !active.can_go_forward(),
        ),
    ] {
        strip = strip.child(icon_button(
            id,
            icon,
            disabled,
            palette,
            cx.listener(move |shell, _, _, cx| {
                shell.sync_editors(cx);
                let pane = shell.state.split.active_mut();
                if if back {
                    pane.go_back()
                } else {
                    pane.go_forward()
                } {
                    cx.notify();
                }
            }),
        ));
    }
    let can_close = pane.tabs.len() > 1;
    let mut labels = div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .min_w_0()
        .overflow_hidden();
    for (idx, tab) in pane.tabs.iter().enumerate() {
        let mut label = div()
            .flex()
            .items_center()
            .min_w_0()
            .w(px(200.0))
            .h(px(26.0))
            .rounded(px(4.0))
            .bg(if idx == pane.active_tab {
                palette.bg_elevated
            } else {
                palette.bg_pill
            });
        let tab_id = tab.id;
        let title = std::iter::once(&tab.route)
            .chain(
                shell
                    .state
                    .split
                    .app_tab_split_panes(tab_id)
                    .iter()
                    .map(|pane| pane.active_route()),
            )
            .map(|route| shell.state.route_title(route))
            .collect::<Vec<_>>()
            .join(" | ");
        let pane_id = pane.id;
        label = label.child(
            button(
                format!("desktop.app_tabs.tab.{idx}"),
                false,
                palette,
                cx.listener(move |shell, _, window, cx| {
                    shell.sync_editors(cx);
                    if let Some(pane) = shell
                        .state
                        .split
                        .panes
                        .iter_mut()
                        .find(|pane| pane.id == pane_id)
                        && let Some(index) = pane.tabs.iter().position(|tab| tab.id == tab_id)
                    {
                        pane.select_tab(index);
                        window.focus(&shell.focus_handle, cx);
                        cx.notify();
                    }
                }),
            )
            .flex_1()
            .flex_shrink(1.0)
            .h(px(26.0))
            .min_w_0()
            .px(px(8.0))
            .text_size(px(13.0))
            .text_color(palette.text_primary)
            .child(div().w_full().truncate().child(title)),
        );
        if can_close {
            label = label.child(close_tab_button(0, idx, palette, cx));
        }
        labels = labels.child(label);
    }
    strip.child(labels).child(icon_button(
        "desktop.app_tabs.new",
        PLUS_ICON_SVG,
        false,
        palette,
        cx.listener(|shell, _, window, cx| {
            shell.sync_editors(cx);
            shell.state.open_app_tab(DocViewMode::Page);
            window.focus(&shell.focus_handle, cx);
            cx.notify();
        }),
    ))
}

#[derive(Clone, Copy)]
pub(in crate::workbench) struct ThreePaneDrag {
    index: usize,
    origin: f32,
    width: f32,
    offset: f32,
}

impl ThreePaneDrag {
    fn update(self, x: f32, shell: &mut DesktopShellView) {
        shell
            .state
            .split
            .move_three_pane_divider(self.index, (x - self.origin - self.offset) / self.width);
    }
}

pub(in crate::workbench) fn render_split_dividers(
    shell: &DesktopShellView,
    x: f32,
    top: f32,
    width: f32,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> Vec<ui::AnyElement> {
    if width <= 0.0 {
        return Vec::new();
    }
    let widths = shell.state.split.pane_fractions();
    if shell.state.split.panes.len() == 2 {
        return vec![
            resize_handle(
                ResizeTarget::Split(width),
                x + width * widths[0],
                top,
                palette,
                cx,
            )
            .into_any_element(),
        ];
    }
    if shell.state.split.panes.len() != 3 {
        return Vec::new();
    }
    let mut elements = Vec::new();
    for (index, ratio) in [widths[0], widths[0] + widths[1]].into_iter().enumerate() {
        let center = x + width * ratio;
        let id = ui::SharedString::from(format!("desktop.split.resize.{index}"));
        elements.push(
            div()
                .id(id.clone())
                .snapshot(id, Some("desktop.shell.root"))
                .absolute()
                .top(px(top))
                .bottom(px(0.0))
                .left(px((center - 4.0).max(0.0)))
                .w(px(8.0))
                .occlude()
                .cursor(CursorStyle::ResizeColumn)
                .hover(move |s| s.bg(palette.accent_soft))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, event: &ui::MouseDownEvent, _, cx| {
                        shell.three_pane_drag = Some(ThreePaneDrag {
                            index,
                            origin: x,
                            width,
                            offset: f32::from(event.position.x) - center,
                        });
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .into_any_element(),
        );
    }
    if shell.three_pane_drag.is_some() {
        let on_move = cx.listener(|shell, event: &MouseMoveEvent, _, cx| {
            if let Some(drag) = shell.three_pane_drag {
                if event.pressed_button == Some(MouseButton::Left) {
                    drag.update(event.position.x.into(), shell);
                } else {
                    shell.three_pane_drag = None;
                }
                cx.stop_propagation();
                cx.notify();
            }
        });
        let on_up = cx.listener(|shell, event: &MouseUpEvent, _, cx| {
            if let Some(drag) = shell.three_pane_drag.take() {
                drag.update(event.position.x.into(), shell);
                cx.stop_propagation();
                cx.notify();
            }
        });
        elements.push(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .cursor(CursorStyle::ResizeColumn)
                .child(
                    canvas(
                        |_, _, _| (),
                        move |_, (), window, _| {
                            window.on_mouse_event(
                                move |event: &MouseMoveEvent, phase, window, cx| {
                                    if phase == DispatchPhase::Capture {
                                        on_move(event, window, cx);
                                    }
                                },
                            );
                            window.on_mouse_event(
                                move |event: &MouseUpEvent, phase, window, cx| {
                                    if phase == DispatchPhase::Capture
                                        && event.button == MouseButton::Left
                                    {
                                        on_up(event, window, cx);
                                    }
                                },
                            );
                        },
                    )
                    .absolute(),
                )
                .into_any_element(),
        );
    }
    elements
}
