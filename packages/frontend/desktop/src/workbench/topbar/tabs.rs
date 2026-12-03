use std::ops::Range;

use blocksuite_editor::scroll::{ScrollAxis, dominant_axis_delta, wheel_delta};
use ui::{
    App, Context, CursorStyle, DispatchPhase, ElementId, Entity, InteractiveElement, IntoElement,
    MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, RenderOnce, SharedString, Styled,
    ViewElement, Window, canvas, div, px,
};

use crate::{
    CHEVRON_LEFT_SVG, CHEVRON_RIGHT_SVG, DesktopFlexExt, PLUS_ICON_SVG,
    split_view::{DocViewMode, PaneId},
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
    strip
        .child(ViewElement::new(AppTabLabels {
            shell: cx.entity(),
            pane: pane.id,
            palette,
        }))
        .child(icon_button(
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

const TAB_WIDTH: f32 = 200.0;
const TAB_GAP: f32 = 4.0;
const TAB_STRIDE: f32 = TAB_WIDTH + TAB_GAP;
const TAB_OVERSCAN: usize = 2;

/// Horizontal scroll state of the app tab strip of one pane.
#[derive(Default)]
struct TabStripScroll {
    scroll_x: f32,
    /// Width of the tab area when the last paint showed it narrower than its tabs.
    /// `None` when the tabs fitted, or before the first paint.
    available: Option<f32>,
    /// Content width at the last paint.
    painted_content: Option<f32>,
    /// Active tab that the strip last scrolled into view. Closing another tab
    /// keeps the scroll position.
    revealed: Option<u64>,
}

fn content_width(count: usize) -> f32 {
    count as f32 * TAB_WIDTH + count.saturating_sub(1) as f32 * TAB_GAP
}

/// Clamps `scroll_x` to the content and, for `reveal`, moves the least distance
/// that shows that whole tab in `viewport`.
fn clamp_scroll(scroll_x: f32, count: usize, viewport: f32, reveal: Option<usize>) -> f32 {
    let mut scroll_x = scroll_x;
    if let Some(index) = reveal {
        let start = index as f32 * TAB_STRIDE;
        if start < scroll_x {
            scroll_x = start;
        } else if start + TAB_WIDTH > scroll_x + viewport {
            scroll_x = start + TAB_WIDTH - viewport;
        }
    }
    scroll_x.clamp(0.0, (content_width(count) - viewport).max(0.0))
}

/// Tabs that intersect `[scroll_x, scroll_x + viewport]`, with `TAB_OVERSCAN` tabs on each side.
fn visible_tabs(count: usize, scroll_x: f32, viewport: f32) -> Range<usize> {
    if count == 0 || viewport <= 0.0 {
        return 0..0;
    }
    let first = (scroll_x / TAB_STRIDE).floor() as usize;
    let end = ((scroll_x + viewport) / TAB_STRIDE).ceil() as usize;
    first.saturating_sub(TAB_OVERSCAN).min(count)..end.saturating_add(TAB_OVERSCAN).min(count)
}

/// The app tabs of the first pane. Only the tabs in the visible range and the
/// overscan mount; a wheel or a trackpad scrolls the strip sideways.
struct AppTabLabels {
    shell: Entity<DesktopShellView>,
    pane: PaneId,
    palette: DesktopPalette,
}

impl RenderOnce for AppTabLabels {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(
            ElementId::NamedInteger(
                SharedString::new_static("desktop.app_tabs.scroll"),
                self.pane,
            ),
            app,
            |_, _| TabStripScroll::default(),
        );
        let pane = &self.shell.read(app).state.split.panes[0];
        let count = pane.tabs.len();
        let active = pane.active_tab;
        let revealed = pane.active_tab().id;
        let content = content_width(count);
        let stored = state.read(app);
        let available = stored.available;
        // The tab area is as wide as its tabs until it reaches the space beside the
        // buttons. When the last paint does not tell that width, the window width
        // bounds it from above.
        let (viewport, exact) = match (available, stored.painted_content) {
            (Some(available), _) => (available.min(content), true),
            (None, Some(painted)) if content <= painted => (content, true),
            _ => (content.min(window.viewport_size().width.into()), false),
        };
        let reveal = (stored.revealed != Some(revealed)).then_some(active);
        let scroll_x = clamp_scroll(stored.scroll_x, count, viewport, reveal);
        if scroll_x != stored.scroll_x || (reveal.is_some() && exact) {
            state.update(app, |stored, _| {
                stored.scroll_x = scroll_x;
                if exact {
                    stored.revealed = Some(revealed);
                }
            });
        }
        let range = visible_tabs(count, scroll_x, viewport);
        let palette = self.palette;
        let labels = self.shell.update(app, |shell, cx| {
            render_tab_range(shell, range, scroll_x, palette, cx)
        });

        let measure_state = state.clone();
        let measure = canvas(
            move |bounds, window, app| {
                let width = f32::from(bounds.size.width);
                let painted = (width + 0.5 < content).then_some(width);
                if painted != available || !exact {
                    window.defer(app, move |_, app| {
                        measure_state.update(app, |stored, cx| {
                            stored.painted_content = Some(content);
                            if stored.available != painted {
                                stored.available = painted;
                                cx.notify();
                            }
                        });
                    });
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();

        div()
            .id("desktop.app_tabs.labels")
            .relative()
            .w(px(content))
            .h(px(26.0))
            .min_w_0()
            .overflow_hidden()
            .on_scroll(move |event, _, app| {
                state.update(app, |stored, cx| {
                    let (dx, dy) = wheel_delta(event, 0.0);
                    let mut axis = ScrollAxis::new(stored.scroll_x, content - viewport);
                    if axis.apply(dominant_axis_delta(dx, dy)) {
                        stored.scroll_x = axis.offset;
                        cx.stop_propagation();
                        cx.notify();
                    }
                });
            })
            .children(labels)
            .child(measure)
    }
}

fn render_tab_range(
    shell: &DesktopShellView,
    range: Range<usize>,
    scroll_x: f32,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> Vec<ui::AnyElement> {
    let pane = &shell.state.split.panes[0];
    let can_close = pane.tabs.len() > 1;
    let pane_id = pane.id;
    let mut labels = Vec::with_capacity(range.len());
    for (idx, tab) in pane.tabs[range.clone()].iter().enumerate() {
        let idx = range.start + idx;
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
        let mut label = div()
            .absolute()
            .top(px(0.0))
            .left(px(idx as f32 * TAB_STRIDE - scroll_x))
            .flex()
            .items_center()
            .w(px(TAB_WIDTH))
            .h(px(26.0))
            .rounded(px(4.0))
            .bg(if idx == pane.active_tab {
                palette.bg_elevated
            } else {
                palette.bg_pill
            })
            .child(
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
        labels.push(label.into_any_element());
    }
    labels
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

#[cfg(test)]
mod tests {
    use ui::{
        AppContext, Application, ApplicationHandle, Bounds, HeadlessPlatform, HeadlessWindow,
        PlatformInput, ScrollDelta, ScrollEvent, WindowBounds, WindowHandle, WindowOptions, point,
        size,
    };
    use ui_tokens::ThemeMode;

    use super::*;
    use crate::{DesktopAppState, register_desktop_fonts};

    const TABS: usize = 1_001;

    #[test]
    fn tab_strip_geometry_clamps_reveals_and_bounds_the_mounted_range() {
        assert_eq!(content_width(0), 0.0);
        assert_eq!(content_width(1), 200.0);
        assert_eq!(content_width(3), 608.0);
        for (scroll_x, count, viewport, reveal, expected) in [
            (0.0, 3, 1000.0, None, 0.0),
            (500.0, 3, 1000.0, None, 0.0),
            (-20.0, 10, 500.0, None, 0.0),
            (9_000.0, 10, 500.0, None, 1536.0),
            (0.0, 10, 500.0, Some(9), 1536.0),
            (0.0, 10, 500.0, Some(2), 108.0),
            (1000.0, 10, 500.0, Some(2), 408.0),
            (300.0, 10, 500.0, Some(2), 300.0),
        ] {
            assert_eq!(
                clamp_scroll(scroll_x, count, viewport, reveal),
                expected,
                "{scroll_x} {count} {viewport} {reveal:?}"
            );
        }
        for (count, scroll_x, viewport, expected) in [
            (0, 0.0, 800.0, 0..0),
            (5, 0.0, 0.0, 0..0),
            (3, 0.0, 800.0, 0..3),
            (TABS, 0.0, 1000.0, 0..7),
            (TABS, 204.0 * 500.0 + 10.0, 1000.0, 498..507),
            (TABS, content_width(TABS) - 1000.0, 1000.0, 994..TABS),
        ] {
            assert_eq!(
                visible_tabs(count, scroll_x, viewport),
                expected,
                "{count} {scroll_x} {viewport}"
            );
        }
    }

    struct Shell {
        app: ApplicationHandle,
        handle: WindowHandle<DesktopShellView>,
        window: HeadlessWindow,
    }

    impl Shell {
        fn with_tabs(count: usize) -> Self {
            let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
            while state.split.panes[0].tabs.len() < count {
                state.open_app_tab(DocViewMode::Page);
            }
            state.split.panes[0].select_tab(0);
            let platform = HeadlessPlatform::new(1280, 800, 1.0);
            let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
            let handle = app.update(|cx| {
                register_desktop_fonts(cx).expect("desktop fonts");
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.0), px(0.0)),
                            size(px(1280.0), px(800.0)),
                        ))),
                        ..WindowOptions::default()
                    },
                    |_, cx| cx.new(|cx| DesktopShellView::new(state, cx)),
                )
                .expect("desktop window")
            });
            let window = platform
                .windows()
                .into_iter()
                .next()
                .expect("headless window");
            let shell = Self {
                app,
                handle,
                window,
            };
            shell.frame();
            shell
        }

        fn frame(&self) {
            // The second frame shows the visible width that the first frame measured.
            self.window.request_frame();
            self.window.request_frame();
        }

        fn update<T>(
            &self,
            f: impl FnOnce(&mut DesktopShellView, &mut Window, &mut Context<DesktopShellView>) -> T,
        ) -> T {
            self.app
                .update(|cx| self.handle.update(cx, f).expect("desktop view"))
        }

        fn bounds(&self, id: &str) -> Option<ui::SnapshotRect> {
            self.update(|_, window, _| {
                window
                    .frame_snapshot()
                    .elements
                    .get(id)
                    .map(|element| element.bounds)
            })
        }

        fn mounted_tabs(&self) -> Vec<usize> {
            let mut tabs: Vec<usize> = self.update(|_, window, _| {
                window
                    .frame_snapshot()
                    .elements
                    .keys()
                    .filter_map(|id| id.strip_prefix("desktop.app_tabs.tab.")?.parse().ok())
                    .collect()
            });
            tabs.sort_unstable();
            tabs
        }

        fn click(&self, id: &str) {
            let b = self.bounds(id).expect(id);
            self.window
                .simulate_click(point(px(b.x + b.width / 2.0), px(b.y + b.height / 2.0)));
            self.frame();
        }

        fn wheel(&self, dx: f32, dy: f32) {
            // Overscan tabs lie under the buttons beside the visible area: aim inside its end.
            let b = self.bounds("desktop.app_tabs").expect("tab strip");
            let x = self.strip_end() - TAB_WIDTH / 2.0;
            self.window
                .dispatch_input(PlatformInput::Scroll(ScrollEvent {
                    position: point(px(x), px(b.y + b.height / 2.0)),
                    delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
                    modifiers: ui::Modifiers::default(),
                    touch_phase: ui::TouchPhase::Moved,
                    source: ui::ScrollSource::Pointer,
                }));
            self.frame();
        }

        fn active(&self) -> (usize, usize) {
            self.update(|shell, _, _| {
                let pane = &shell.state.split.panes[0];
                (pane.active_tab, pane.tabs.len())
            })
        }

        /// Right edge of the visible tab area: the new tab button follows it after one gap.
        fn strip_end(&self) -> f32 {
            self.bounds("desktop.app_tabs.new").expect("new tab").x - TAB_GAP
        }
    }

    #[test]
    fn thousand_tabs_mount_a_bounded_range_scroll_close_by_pane_index_and_reveal_the_active_tab() {
        let shell = Shell::with_tabs(TABS);
        let first = shell.bounds("desktop.app_tabs.tab.0").expect("first tab");
        let start = first.x;
        assert!(
            shell.mounted_tabs().len() <= 16,
            "{:?}",
            shell.mounted_tabs()
        );
        assert_eq!(shell.mounted_tabs()[0], 0);

        // A vertical wheel and a horizontal trackpad delta both scroll the strip.
        for (dx, dy) in [(0.0, -1_000_000.0), (1_000_000.0, 0.0), (-1_000_000.0, 0.0)] {
            shell.wheel(dx, dy);
            let mounted = shell.mounted_tabs();
            assert!(mounted.len() <= 16, "{mounted:?}");
            let last = mounted.last() == Some(&(TABS - 1));
            assert_eq!(last, dx <= 0.0, "{dx} {dy}: {mounted:?}");
            assert_eq!(mounted[0] == 0, dx > 0.0, "{dx} {dy}: {mounted:?}");
        }
        let last = shell
            .bounds(&format!("desktop.app_tabs.tab.{}", TABS - 1))
            .expect("last tab");
        assert!(last.x >= start);
        assert_eq!(last.x + last.width + 24.0, shell.strip_end());

        // A mounted tab far from the start keeps its index in the pane: its close
        // button removes that tab and no other.
        let ids = |shell: &Shell| -> Vec<u64> {
            shell.update(|shell, _, _| {
                shell.state.split.panes[0]
                    .tabs
                    .iter()
                    .map(|tab| tab.id)
                    .collect()
            })
        };
        let mut expected = ids(&shell);
        let closed = expected.remove(TABS - 3);
        shell.click(&format!("desktop.pane.0.tab.{}.close", TABS - 3));
        assert_eq!(ids(&shell), expected);
        assert!(!ids(&shell).contains(&closed));
        assert_eq!(shell.active(), (0, TABS - 1));

        shell.click(&format!("desktop.app_tabs.tab.{}", TABS - 2));
        assert_eq!(shell.active(), (TABS - 2, TABS - 1));

        // Closing the last tab clamps the scroll: no empty space after the new last tab.
        shell.click(&format!("desktop.pane.0.tab.{}.close", TABS - 2));
        assert_eq!(shell.active(), (TABS - 3, TABS - 2));
        let end = shell
            .bounds(&format!("desktop.app_tabs.tab.{}", TABS - 3))
            .expect("new last tab");
        assert_eq!(end.x + end.width + 24.0, shell.strip_end());

        // Selecting a tab outside the visible range scrolls it into view.
        shell.update(|shell, _, cx| {
            shell.state.split.panes[0].select_tab(0);
            cx.notify();
        });
        shell.frame();
        assert_eq!(shell.active(), (0, TABS - 2));
        assert_eq!(
            shell.bounds("desktop.app_tabs.tab.0").expect("first tab").x,
            start
        );
        shell.update(|shell, _, cx| {
            shell.state.split.panes[0].select_tab(500);
            cx.notify();
        });
        shell.frame();
        let middle = shell
            .bounds("desktop.app_tabs.tab.500")
            .expect("middle tab");
        assert!(middle.x >= start && middle.x + middle.width + 24.0 <= shell.strip_end());
        assert!(
            shell.mounted_tabs().len() <= 16,
            "{:?}",
            shell.mounted_tabs()
        );
    }
}
