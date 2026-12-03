use std::{collections::HashMap, ops::Range};

use blocksuite_editor::scroll::{ScrollAxis, dominant_axis_delta, wheel_delta};
use ui::{
    App, BoxShadow, Context, CursorStyle, DispatchPhase, ElementId, Entity, FocusHandle,
    InteractiveElement, IntoElement, MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement,
    RenderOnce, SharedString, Styled, ViewElement, Window, canvas, div,
    prelude::FluentBuilder as _, px,
};
use ui_tokens::{Rgba, ThemeMode};

use crate::{
    CHEVRON_LEFT_SVG, CHEVRON_RIGHT_SVG, DesktopFlexExt, PLUS_ICON_SVG,
    split_view::{DocViewMode, PaneId},
};

use super::{
    APP_TABS_HEIGHT, ControlId, DesktopPalette, DesktopShellView, button, icon_button,
    interaction::{ResizeTarget, close_tab_button},
    sidebar_switch,
};

pub(in crate::workbench) fn render_app_tabs(
    shell: &DesktopShellView,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement + use<> {
    ViewElement::new(AppTabs {
        shell: cx.entity(),
        pane: shell.state.split.panes[0].id,
        palette,
    })
}

struct AppTabs {
    shell: Entity<DesktopShellView>,
    pane: PaneId,
    palette: DesktopPalette,
}

impl RenderOnce for AppTabs {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(
            ElementId::NamedInteger(
                SharedString::new_static("desktop.app_tabs.scroll"),
                self.pane,
            ),
            app,
            |_, cx| TabStripScroll::new(cx),
        );
        self.shell.update(app, |shell, cx| {
            render_strip(shell, self.palette, state, window, cx)
        })
    }
}

fn render_strip(
    shell: &DesktopShellView,
    palette: DesktopPalette,
    state: Entity<TabStripScroll>,
    window: &mut Window,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement + use<> {
    let active = shell.state.split.active();
    let new = state.read(cx).new.clone();
    let mut previous = None;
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
        let focus = window.use_state(cx, |_, cx| cx.focus_handle().tab_stop(true));
        let focus = focus.read(cx).clone();
        strip = strip
            .child(sidebar_switch("desktop.sidebar.collapse", palette, cx).track_focus(&focus));
        previous = Some(focus);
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
        let key = if back {
            "app-tab-back-focus"
        } else {
            "app-tab-forward-focus"
        };
        let focus = window.use_keyed_state(key, cx, |_, cx| cx.focus_handle().tab_stop(true));
        let focus = focus.read(cx).clone();
        let button = icon_button(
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
        );
        strip = strip.child(if disabled {
            button
        } else {
            previous = Some(focus.clone());
            button.track_focus(&focus)
        });
    }
    let labels = render_tab_labels(shell, palette, state.clone(), window, cx);
    let new_is_focused = new.is_focused(window);
    let new_button_focus = new.clone();
    let count = shell.state.split.panes[0].tabs.len();
    strip
        .on_key_down(move |event, window, app| {
            let key = &event.keystroke;
            if key.key != "tab"
                || key.modifiers.number_of_modifiers() != u8::from(key.modifiers.shift)
            {
                return;
            }
            let entry = if key.modifiers.shift {
                new.is_focused(window).then_some(&new)
            } else {
                previous
                    .as_ref()
                    .filter(|focus| focus.is_focused(window) && state.read(app).scroll_x > 0.0)
            };
            if let Some(from) = entry.filter(|_| count > 0) {
                state.update(app, |stored, cx| {
                    stored.entry = Some(TabEntry {
                        from: from.clone(),
                        reverse: key.modifiers.shift,
                    });
                    cx.notify();
                });
            } else if !key.modifiers.shift {
                window.focus_next(app);
            } else {
                let stored = state.read(app);
                let Some(focus) = window.focused(app) else {
                    return;
                };
                let Some(tab) = stored
                    .tabs
                    .values()
                    .find(|tab| tab.scope.contains(&focus, window))
                else {
                    return;
                };
                if focus != tab.title {
                    window.focus(&tab.title.clone(), app);
                } else if let Some(previous_tab) = stored
                    .tabs
                    .values()
                    .find(|other| other.index + 1 == tab.index)
                {
                    let title = previous_tab.title.clone();
                    window.focus(&title, app);
                    window.focus_next(app);
                } else if tab.index == 0
                    && let Some(previous) = &previous
                {
                    window.focus(previous, app);
                } else {
                    return;
                }
            }
            window.prevent_default();
            app.stop_propagation();
        })
        .child(labels)
        .child(
            icon_button(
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
            )
            .track_focus(&new_button_focus)
            .snapshot_focused(new_is_focused),
        )
}

const TAB_WIDTH: f32 = 200.0;
const TAB_GAP: f32 = 4.0;
const TAB_STRIDE: f32 = TAB_WIDTH + TAB_GAP;
const TAB_OVERSCAN: usize = 2;
/// The active tab ring lies outside the tab: the clipped label area keeps this margin for it.
const TAB_RING: f32 = 1.0;

struct TabFocus {
    index: usize,
    scope: FocusHandle,
    title: FocusHandle,
}

#[derive(Clone)]
struct TabEntry {
    from: FocusHandle,
    reverse: bool,
}

struct TabStripScroll {
    scroll_x: f32,
    /// The content width and available width from the last layout.
    measured: Option<(f32, f32)>,
    active: Option<u64>,
    scrolled_away: bool,
    focused_tab: Option<u64>,
    tabs: HashMap<u64, TabFocus>,
    new: FocusHandle,
    entry: Option<TabEntry>,
}

impl TabStripScroll {
    fn new(app: &App) -> Self {
        Self {
            scroll_x: 0.0,
            measured: None,
            active: None,
            scrolled_away: false,
            focused_tab: None,
            tabs: HashMap::new(),
            new: app.focus_handle().tab_stop(true),
            entry: None,
        }
    }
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

/// Mount the tabs in the viewport and the overscan.
fn render_tab_labels(
    shell: &DesktopShellView,
    palette: DesktopPalette,
    state: Entity<TabStripScroll>,
    window: &mut Window,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement + use<> {
    let pane = &shell.state.split.panes[0];
    let count = pane.tabs.len();
    let active = pane.active_tab;
    let active_id = pane.active_tab().id;
    let content = content_width(count);
    let stored = state.read(cx);
    let viewport = match stored.measured {
        Some((measured_content, width)) if width < measured_content => width.min(content),
        Some((measured_content, _)) if content <= measured_content => content,
        _ => content.min(window.viewport_size().width.into()),
    };
    let focused = window.focused(cx).and_then(|focus| {
        stored.tabs.iter().find_map(|(&id, tab)| {
            tab.scope
                .contains(&focus, window)
                .then_some((id, tab.index))
        })
    });
    let focused_id = focused.map(|(id, _)| id);
    let focused_index = focused.and_then(|(id, index)| {
        if pane.tabs.get(index).is_some_and(|tab| tab.id == id) {
            Some(index)
        } else {
            pane.tabs.iter().position(|tab| tab.id == id)
        }
    });
    let active_changed = stored.active != Some(active_id);
    let focus_changed = focused_id != stored.focused_tab && focused_index.is_some();
    let scrolled_away = stored.scrolled_away && !active_changed && !focus_changed;
    let entry = stored
        .entry
        .clone()
        .filter(|entry| entry.from.is_focused(window));
    let entry_index = entry.as_ref().map(|entry| {
        if entry.reverse {
            count.saturating_sub(1)
        } else {
            0
        }
    });
    let reveal = entry_index
        .or(active_changed.then_some(active))
        .or(focused_index.filter(|_| focus_changed));
    let scroll_x = clamp_scroll(stored.scroll_x, count, viewport, reveal);
    let resize_reveal =
        reveal.or_else(|| (!scrolled_away).then_some(focused_index.unwrap_or(active)));
    let range = visible_tabs(count, scroll_x, viewport);
    // Keep the same handles while a tab stays mounted.
    let tabs = range
        .clone()
        .map(|index| {
            let id = pane.tabs[index].id;
            let (scope, title) = match stored.tabs.get(&id) {
                Some(tab) => (tab.scope.clone(), tab.title.clone()),
                None => (cx.focus_handle(), cx.focus_handle().tab_stop(true)),
            };
            (
                id,
                TabFocus {
                    index,
                    scope,
                    title,
                },
            )
        })
        .collect::<HashMap<_, _>>();
    let labels = render_tab_range(shell, range, &tabs, scroll_x, palette, window, cx);
    let pending_entry = entry.and_then(|entry| {
        let Some(tab) = entry_index
            .and_then(|index| pane.tabs.get(index))
            .and_then(|tab| tabs.get(&tab.id))
        else {
            return Some(entry);
        };
        let TabEntry { from, reverse } = entry;
        let title = tab.title.clone();
        // Mount the entry tab before it receives focus.
        window.defer(cx, move |window, app| {
            if from.is_focused(window) {
                window.focus(&title, app);
                if reverse && count > 1 {
                    window.focus_next(app);
                }
            }
        });
        None
    });
    state.update(cx, |stored, _| {
        stored.scroll_x = scroll_x;
        stored.active = Some(active_id);
        stored.scrolled_away = scrolled_away;
        stored.focused_tab = focused_id;
        stored.tabs = tabs;
        stored.entry = pending_entry;
    });

    let measure_state = state.clone();
    let measure = canvas(
        move |bounds, window, app| {
            let width = f32::from(bounds.size.width) - 2.0 * TAB_RING;
            if measure_state.read(app).measured != Some((content, width)) {
                window.defer(app, move |_, app| {
                    measure_state.update(app, |stored, cx| {
                        stored.measured = Some((content, width));
                        if width != viewport {
                            let reveal = resize_reveal.filter(|_| width < viewport);
                            stored.scroll_x = clamp_scroll(stored.scroll_x, count, width, reveal);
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
        .w(px(content + 2.0 * TAB_RING))
        .h(px(26.0 + 2.0 * TAB_RING))
        .min_w_0()
        .overflow_hidden()
        .on_scroll(move |event, _, app| {
            state.update(app, |stored, cx| {
                let (dx, dy) = wheel_delta(event, 0.0);
                let mut axis = ScrollAxis::new(stored.scroll_x, content - viewport);
                if axis.apply(dominant_axis_delta(dx, dy)) {
                    stored.scroll_x = axis.offset;
                    stored.scrolled_away =
                        clamp_scroll(axis.offset, count, viewport, Some(active)) != axis.offset;
                    cx.stop_propagation();
                    cx.notify();
                }
            });
        })
        .children(labels)
        .child(measure)
}

fn app_tab_background(mode: ThemeMode, active: bool) -> ui::Hsla {
    let (token, fallback) = if active {
        (
            "--affine-v2-tab-tabBackground-active",
            match mode {
                ThemeMode::Light => 0xffffff,
                ThemeMode::Dark => 0x414141,
            },
        )
    } else {
        (
            "--affine-v2-tab-tabBackground-default",
            match mode {
                ThemeMode::Light => 0xf3f3f3,
                ThemeMode::Dark => 0x252525,
            },
        )
    };
    crate::theme_tokens_for(mode)
        .color(token)
        .map_or_else(|| ui::rgb(fallback).into(), crate::rgba_to_hsla)
}

/// The `button/innerBlackBorder` ring around the active tab.
fn app_tab_border(mode: ThemeMode) -> ui::Hsla {
    let fallback = match mode {
        ThemeMode::Light => Rgba::new(0, 0, 0, 26),
        ThemeMode::Dark => Rgba::new(255, 255, 255, 13),
    };
    crate::theme_color(
        crate::theme_tokens_for(mode),
        "--affine-v2-button-innerBlackBorder",
        fallback,
    )
}

fn render_tab_range(
    shell: &DesktopShellView,
    range: Range<usize>,
    focus: &HashMap<u64, TabFocus>,
    scroll_x: f32,
    palette: DesktopPalette,
    window: &Window,
    cx: &mut Context<DesktopShellView>,
) -> Vec<ui::AnyElement> {
    let pane = &shell.state.split.panes[0];
    let can_close = pane.tabs.len() > 1;
    let pane_id = pane.id;
    let default_background = app_tab_background(shell.state.theme, false);
    let active_background = app_tab_background(shell.state.theme, true);
    let active_border = app_tab_border(shell.state.theme);
    let mut labels = Vec::with_capacity(range.len());
    for (idx, tab) in pane.tabs[range.clone()].iter().enumerate() {
        let idx = range.start + idx;
        let tab_id = tab.id;
        let Some(focus) = focus.get(&tab_id) else {
            continue;
        };
        let title: SharedString = std::iter::once(&tab.route)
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
            .join(" | ")
            .into();
        let mut label = div()
            .track_focus(&focus.scope)
            .absolute()
            .top(px(TAB_RING))
            .left(px(TAB_RING + idx as f32 * TAB_STRIDE - scroll_x))
            .flex()
            .items_center()
            .w(px(TAB_WIDTH))
            .h(px(26.0))
            .rounded(px(4.0))
            .bg(if idx == pane.active_tab {
                active_background
            } else {
                default_background
            })
            .when(idx == pane.active_tab, |label| {
                let ring =
                    BoxShadow::new(px(0.0), px(0.0), active_border).spread_radius(px(TAB_RING));
                label.shadow([ring].into_iter().collect())
            })
            .child(
                button(
                    // The runtime identity follows the tab, the snapshot ID its position.
                    ControlId::new(
                        ("desktop.app_tabs.tab", tab_id),
                        ui::snap_id!("desktop.app_tabs.tab.{idx}"),
                    ),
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
                .track_focus(&focus.title)
                .snapshot_text(title.clone())
                .snapshot_focused(focus.title.is_focused(window))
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

const SPLIT_RESIZE_GROUPS: [&str; 2] = ["split-resize-0", "split-resize-1"];
const RESIZE_HIT_WIDTH: f32 = 10.0;
const SPLIT_RESIZE_ID: u64 = 0x5350_4c49_5400_0000;
const RESIZE_LINE_WIDTH: f32 = 3.0;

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

fn split_divider(
    center: f32,
    top: f32,
    group: &'static str,
    primary: ui::Hsla,
    resizing: bool,
) -> ui::Div {
    let glow = BoxShadow::new(px(0.0), px(12.0), primary.opacity(0.15))
        .blur_radius(px(21.0))
        .spread_radius(px(4.0));
    let shadow = [glow].into_iter().collect();
    let line = div()
        .absolute()
        .top_0()
        .bottom(px(0.0))
        .left(px((RESIZE_HIT_WIDTH - RESIZE_LINE_WIDTH) / 2.0))
        .w(px(RESIZE_LINE_WIDTH))
        .rounded(px(RESIZE_LINE_WIDTH / 2.0));
    let line = if resizing {
        line.bg(primary).shadow(shadow)
    } else {
        line.group_hover(group, move |style| style.bg(primary).shadow(shadow))
    };
    div()
        .group(group)
        .absolute()
        .top(px(top))
        .bottom(px(0.0))
        .left(px((center - RESIZE_HIT_WIDTH / 2.0).max(0.0)))
        .w(px(RESIZE_HIT_WIDTH))
        .occlude()
        .cursor(CursorStyle::ResizeColumn)
        .child(line)
}

pub(in crate::workbench) fn render_split_dividers(
    shell: &DesktopShellView,
    x: f32,
    top: f32,
    width: f32,
    _palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> Vec<ui::AnyElement> {
    let pane_count = shell.state.split.panes.len();
    if width <= 0.0 || !matches!(pane_count, 2 | 3) {
        return Vec::new();
    }
    let widths = shell.state.split.pane_fractions();
    let primary = crate::theme_color(
        crate::theme_tokens_for(shell.state.theme),
        "--affine-v2-button-primary",
        Rgba::new(30, 150, 235, 255),
    );
    if pane_count == 2 {
        let center = x + width * widths[0];
        let resizing = shell
            .resize
            .is_some_and(|drag| matches!(drag.target, ResizeTarget::Split(_)));
        return vec![
            split_divider(center, top, "split-resize", primary, resizing)
                .id(SPLIT_RESIZE_ID)
                .snapshot(
                    ui::snap_id!("desktop.split.resize"),
                    Some("desktop.shell.root"),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, event: &ui::MouseDownEvent, _, cx| {
                        shell.start_resize(ResizeTarget::Split(width), center, event, cx);
                    }),
                )
                .into_any_element(),
        ];
    }
    let mut elements = Vec::new();
    for (index, ratio) in [widths[0], widths[0] + widths[1]].into_iter().enumerate() {
        let center = x + width * ratio;
        let resizing = shell
            .three_pane_drag
            .is_some_and(|drag| drag.index == index);
        elements.push(
            split_divider(center, top, SPLIT_RESIZE_GROUPS[index], primary, resizing)
                .id(SPLIT_RESIZE_ID + 1 + index as u64)
                .snapshot(
                    ui::snap_id!("desktop.split.resize.{index}"),
                    Some("desktop.shell.root"),
                )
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
    use super::*;
    use crate::{DesktopAppState, register_desktop_fonts};
    use ui::{
        AppContext, Application, ApplicationHandle, Bounds, HeadlessPlatform, HeadlessWindow,
        Keystroke, PlatformInput, PlatformWindow, ScrollDelta, ScrollEvent, WindowBounds,
        WindowHandle, WindowOptions, point, size,
    };

    const TABS: usize = 1_001;

    #[test]
    fn tab_backgrounds_match_the_web_tokens_in_both_themes() {
        for (mode, default, active) in [
            (ThemeMode::Light, 0xf3f3f3, 0xffffff),
            (ThemeMode::Dark, 0x252525, 0x414141),
        ] {
            assert_eq!(app_tab_background(mode, false), ui::rgb(default).into());
            assert_eq!(app_tab_background(mode, true), ui::rgb(active).into());
        }
    }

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
            Self::with_tabs_in(ThemeMode::Light, count, 0)
        }

        fn with_tabs_in(theme: ThemeMode, count: usize, active: usize) -> Self {
            let mut state = DesktopAppState::seed_showcase(theme, "2026-12-02");
            while state.split.panes[0].tabs.len() < count {
                state.open_app_tab(DocViewMode::Page);
            }
            state.split.panes[0].select_tab(active);
            Self::with_state(state)
        }

        fn with_state(state: DesktopAppState) -> Self {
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

        fn pointer(&self, position: ui::Point<ui::Pixels>, pressed: Option<MouseButton>) {
            self.window
                .dispatch_input(PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    pressed_button: pressed,
                    modifiers: ui::Modifiers::default(),
                }));
            self.frame();
        }

        fn button(&self, position: ui::Point<ui::Pixels>, down: bool) {
            self.window.dispatch_input(if down {
                PlatformInput::MouseDown(ui::MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: ui::Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                })
            } else {
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: ui::Modifiers::default(),
                    click_count: 1,
                })
            });
            self.frame();
        }

        fn image(&self) -> image::RgbaImage {
            self.update(|_, window, _| window.render_to_image().expect("frame image"))
        }

        fn focused_tab(&self) -> Option<String> {
            self.update(|_, window, _| {
                window
                    .frame_snapshot()
                    .elements
                    .iter()
                    .find_map(|(id, item)| {
                        (item.focused && id.starts_with("desktop.app_tabs.tab."))
                            .then(|| id.to_string())
                    })
            })
        }

        fn tab_ids(&self) -> Vec<u64> {
            self.update(|shell, _, _| {
                shell.state.split.panes[0]
                    .tabs
                    .iter()
                    .map(|tab| tab.id)
                    .collect()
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
        assert_eq!(last.x + last.width + 24.0 + TAB_RING, shell.strip_end());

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
        assert_eq!(end.x + end.width + 24.0 + TAB_RING, shell.strip_end());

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

    #[test]
    fn narrowing_the_window_reveals_the_active_tab_until_the_user_scrolls_away() {
        let shell = Shell::with_tabs(TABS);
        let first = "desktop.app_tabs.tab.0";
        let start = shell.bounds(first).expect("first tab").x;
        shell.update(|shell, _, cx| {
            shell.state.split.panes[0].select_tab(800);
            cx.notify();
        });
        let mut window = shell.window.clone();
        window.resize(size(px(900.0), px(800.0)));
        shell.frame();

        assert_eq!(shell.active(), (800, TABS));
        let active = shell
            .bounds("desktop.app_tabs.tab.800")
            .expect("active tab");
        assert!(
            active.x >= start && active.x + TAB_WIDTH <= shell.strip_end() + 0.5,
            "active tab at {}..{}, strip at {}..{}",
            active.x,
            active.x + TAB_WIDTH,
            start,
            shell.strip_end(),
        );

        shell.wheel(1_000_000.0, 0.0);
        assert_eq!(shell.bounds(first).expect("first tab").x, start);
        window.resize(size(px(860.0), px(800.0)));
        shell.frame();

        assert_eq!(shell.active(), (800, TABS));
        assert_eq!(shell.bounds(first).expect("first tab").x, start);
        assert!(shell.bounds("desktop.app_tabs.tab.800").is_none());
        assert!(shell.mounted_tabs().len() <= 16);
    }

    #[test]
    fn tab_from_sidebar_toggle_visits_every_title_and_close_button_after_scrolling_away() {
        let shell = Shell::with_tabs(20);
        let toggle = shell
            .bounds("desktop.sidebar.collapse")
            .expect("sidebar toggle");
        let position = point(
            px(toggle.x + toggle.width / 2.0),
            px(toggle.y + toggle.height / 2.0),
        );
        shell
            .window
            .dispatch_input(PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: ui::Modifiers::default(),
            }));
        shell
            .window
            .dispatch_input(PlatformInput::MouseDown(ui::MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: ui::Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }));
        let outside = point(px(1.0), px(1.0));
        shell
            .window
            .dispatch_input(PlatformInput::MouseMove(MouseMoveEvent {
                position: outside,
                pressed_button: Some(MouseButton::Left),
                modifiers: ui::Modifiers::default(),
            }));
        shell
            .window
            .dispatch_input(PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: outside,
                modifiers: ui::Modifiers::default(),
                click_count: 1,
            }));
        shell.frame();
        let before = shell.update(|_, window, cx| window.focused(cx).expect("toggle focus"));
        let strip_start = shell.bounds("desktop.app_tabs.tab.0").expect("first tab").x;
        shell.wheel(-1_000_000.0, 0.0);
        assert!(!shell.mounted_tabs().contains(&0));
        assert_eq!(shell.mounted_tabs().last(), Some(&19));
        assert!(shell.update(|_, window, _| before.is_focused(window)));

        let press_tab = || {
            shell
                .window
                .dispatch_input(PlatformInput::KeyDown(ui::KeyDownEvent {
                    keystroke: Keystroke::parse("tab").expect("tab key"),
                    is_held: false,
                    prefer_character_input: false,
                }));
            shell.frame();
        };
        let focused = |id: &str| {
            shell.update(|_, window, _| {
                window
                    .frame_snapshot()
                    .elements
                    .get(id)
                    .is_some_and(|element| element.focused)
            })
        };
        let close_focus = crate::palette_for(ThemeMode::Light).bg_active.into();
        for index in 0..20 {
            let title = format!("desktop.app_tabs.tab.{index}");
            press_tab();
            assert!(focused(&title), "expected focus on {title}");
            let bounds = shell.bounds(&title).expect("focused title bounds");
            assert!(
                bounds.x >= strip_start - 0.5 && bounds.x + TAB_WIDTH <= shell.strip_end() + 0.5
            );

            press_tab();
            let close = format!("desktop.pane.0.tab.{index}.close");
            let bounds = shell.bounds(&close).expect("close button bounds");
            assert!(!focused(&title), "focus stayed on {title}");
            assert!(
                shell.update(|_, window, _| {
                    window.rendered_scene().quads.iter().any(|quad| {
                        quad.background == close_focus
                            && (f64::from(quad.bounds.origin.x) - f64::from(bounds.x)).abs() < 0.5
                            && (f64::from(quad.bounds.origin.y) - f64::from(bounds.y)).abs() < 0.5
                            && f64::from(quad.bounds.size.width) == f64::from(bounds.width)
                            && f64::from(quad.bounds.size.height) == f64::from(bounds.height)
                    })
                }),
                "expected focus on {close}"
            );
        }
        press_tab();
        assert!(focused("desktop.app_tabs.new"));
        assert_eq!(shell.active(), (0, 20));
    }

    #[test]
    fn tab_and_shift_tab_visit_every_tab_in_order() {
        let shell = Shell::with_tabs(20);
        let tab_id = |index| format!("desktop.app_tabs.tab.{index}");
        let new = "desktop.app_tabs.new";
        let focused = || {
            shell.update(|_, window, _| {
                window
                    .frame_snapshot()
                    .elements
                    .iter()
                    .find_map(|(id, item)| {
                        (item.focused && (id.starts_with("desktop.app_tabs.tab.") || id == new))
                            .then(|| id.to_string())
                    })
            })
        };
        let press = |key| {
            shell
                .window
                .dispatch_input(PlatformInput::KeyDown(ui::KeyDownEvent {
                    keystroke: Keystroke::parse(key).expect("tab key"),
                    is_held: false,
                    prefer_character_input: false,
                }));
            shell.frame();
        };

        for _ in 0..32 {
            shell.update(|_, window, cx| window.focus_next(cx));
            shell.frame();
            if focused().as_deref() == Some("desktop.app_tabs.tab.0") {
                break;
            }
        }
        let mut forward = Vec::new();
        for _ in 0..41 {
            if let Some(id) = focused() {
                if id == new {
                    break;
                }
                forward.push(id);
            }
            press("tab");
        }
        assert_eq!(forward, (0..20).map(tab_id).collect::<Vec<_>>());
        assert_eq!(focused().as_deref(), Some(new));

        // Enter from the new tab button while the last tab is outside the mounted range.
        shell.wheel(1_000_000.0, 0.0);
        assert_eq!(focused().as_deref(), Some(new));
        assert!(!shell.mounted_tabs().contains(&19));

        let mut reverse = Vec::new();
        for _ in 0..40 {
            press("shift-tab");
            if let Some(id) = focused() {
                reverse.push(id);
            }
        }
        assert_eq!(reverse, (0..20).rev().map(tab_id).collect::<Vec<_>>());
        assert_eq!(shell.active(), (0, 20));
    }

    fn rgb(color: ui::Hsla) -> [f32; 3] {
        let color = ui::Rgba::from(color);
        [color.r * 255.0, color.g * 255.0, color.b * 255.0]
    }

    /// `top` with its alpha over the opaque `bottom`.
    fn over(top: ui::Hsla, bottom: [f32; 3]) -> [f32; 3] {
        let alpha = ui::Rgba::from(top).a;
        let top = rgb(top);
        std::array::from_fn(|i| top[i] * alpha + bottom[i] * (1.0 - alpha))
    }

    fn assert_pixel(image: &image::RgbaImage, (x, y): (f32, f32), expected: [f32; 3], what: &str) {
        let pixel = image.get_pixel(x as u32, y as u32).0;
        let close = (0..3).all(|i| (f32::from(pixel[i]) - expected[i]).abs() <= 2.0);
        assert!(
            close,
            "{what} at ({x}, {y}): {pixel:?}, expected {expected:?}"
        );
    }

    #[test]
    fn active_tab_ring_lies_outside_the_tab_in_both_themes() {
        for theme in [ThemeMode::Light, ThemeMode::Dark] {
            let shell = Shell::with_tabs_in(theme, 3, 1);
            let image = shell.image();
            let strip = rgb(crate::palette_for(theme).bg_sidebar);
            let ring = over(app_tab_border(theme), strip);
            let active = rgb(app_tab_background(theme, true));
            let inactive = rgb(app_tab_background(theme, false));
            let title = shell.bounds("desktop.app_tabs.tab.1").expect("active tab");
            // The close button fills the last 24px of the tab.
            let (left, right) = (title.x, title.x + title.width + 24.0);
            let (top, bottom) = (title.y, title.y + title.height);
            let middle = top + title.height / 2.0;
            let center = left + 100.0;
            for (point, expected, what) in [
                ((left, middle), active, "inner start edge"),
                ((right - 1.0, top + 6.0), active, "inner end edge"),
                ((center, top), active, "inner top edge"),
                ((left - 1.0, middle), ring, "outer start edge"),
                ((right, middle), ring, "outer end edge"),
                ((center, top - 1.0), ring, "outer top edge"),
                ((center, bottom), ring, "outer bottom edge"),
                ((left - 2.0, middle), strip, "gap before the tab"),
                ((right + 1.0, middle), strip, "gap after the tab"),
                ((center, top - 2.0), strip, "strip above the tab"),
                ((left - TAB_GAP - 1.0, middle), inactive, "inactive tab end"),
                (
                    (left - TAB_GAP, middle),
                    strip,
                    "no ring after the inactive tab",
                ),
            ] {
                assert_pixel(&image, point, expected, &format!("{theme:?} {what}"));
            }
        }
    }

    #[test]
    fn app_tab_focus_follows_its_tab_when_an_earlier_tab_closes_and_after_scrolling() {
        let shell = Shell::with_tabs(20);
        for _ in 0..32 {
            shell.update(|_, window, cx| window.focus_next(cx));
            shell.frame();
            if shell.focused_tab().as_deref() == Some("desktop.app_tabs.tab.5") {
                break;
            }
        }
        assert_eq!(
            shell.focused_tab().as_deref(),
            Some("desktop.app_tabs.tab.5")
        );
        let focused = shell.tab_ids()[5];

        // Close an earlier tab: the focus stays on the same tab at its new position.
        shell.update(|shell, _, cx| {
            assert!(shell.state.split.panes[0].close_tab(2));
            cx.notify();
        });
        shell.frame();
        assert_eq!(shell.tab_ids()[4], focused);
        assert_eq!(
            shell.focused_tab().as_deref(),
            Some("desktop.app_tabs.tab.4")
        );
        shell.update(|_, window, cx| window.focus_next(cx));
        shell.frame();
        shell.update(|_, window, cx| window.focus_next(cx));
        shell.frame();
        assert_eq!(
            shell.focused_tab().as_deref(),
            Some("desktop.app_tabs.tab.5")
        );

        // A tab that scrolls out and back keeps its identity: a click selects that tab.
        shell.wheel(-1_000_000.0, 0.0);
        assert!(!shell.mounted_tabs().contains(&4));
        shell.wheel(1_000_000.0, 0.0);
        shell.click("desktop.app_tabs.tab.4");
        let (active, count) = shell.active();
        assert_eq!((active, count), (4, 19));
        assert_eq!(shell.tab_ids()[active], focused);
    }

    #[test]
    fn three_pane_dividers_show_a_primary_line_and_glow_on_hover_and_while_resizing() {
        // `button/primary` of the web theme, the same in both themes.
        const PRIMARY: [f32; 3] = [30.0, 150.0, 235.0];
        for theme in [ThemeMode::Light, ThemeMode::Dark] {
            let mut state = DesktopAppState::seed_showcase(theme, "2026-12-02");
            state.open_doc_in_split("doc-sync");
            state.open_doc_in_split("doc-arch");
            assert_eq!(state.split.panes.len(), 3);
            let shell = Shell::with_state(state);
            let handle = shell.bounds("desktop.split.resize.0").expect("divider");
            assert_eq!(handle.width, RESIZE_HIT_WIDTH);
            let row = handle.y + 200.0;
            let center = point(px(handle.x + handle.width / 2.0), px(row));
            let pixel = |image: &image::RgbaImage, x: f32| image.get_pixel(x as u32, row as u32).0;
            let is_primary =
                |p: [u8; 4]| (0..3).all(|i| (f32::from(p[i]) - PRIMARY[i]).abs() <= 3.0);
            // Columns of the divider hit area that show the primary color.
            let line = |image: &image::RgbaImage, left: f32| {
                (0..RESIZE_HIT_WIDTH as u32)
                    .filter(|&dx| is_primary(pixel(image, left + dx as f32)))
                    .count()
            };
            // Whether the glow tints the column `dx` pixels past the hit area.
            let glow = |rest: &image::RgbaImage, image: &image::RgbaImage, left: f32, dx: f32| {
                let x = left + RESIZE_HIT_WIDTH + dx;
                let (a, b) = (pixel(rest, x), pixel(image, x));
                (0..3).any(|i| a[i] != b[i])
            };
            let changed = |a: &image::RgbaImage, b: &image::RgbaImage, left: f32| {
                (-30..38).any(|dx| pixel(a, left + dx as f32) != pixel(b, left + dx as f32))
            };

            shell.pointer(point(px(handle.x - 200.0), px(row)), None);
            let rest = shell.image();
            assert_eq!(line(&rest, handle.x), 0, "{theme:?} at rest");
            shell.pointer(center, None);
            let hovered = shell.image();
            let width = line(&hovered, handle.x);
            assert!((2..=3).contains(&width), "{theme:?} hover: {width} columns");
            assert!(glow(&rest, &hovered, handle.x, 4.0), "{theme:?} hover glow");

            // While the drag runs the capture layer covers the divider: the line stays.
            shell.button(center, true);
            let target = point(px(handle.x + handle.width / 2.0 + 40.0), px(row));
            shell.pointer(target, Some(MouseButton::Left));
            let moved = shell
                .bounds("desktop.split.resize.0")
                .expect("moved divider");
            assert!(moved.x > handle.x + 30.0, "{moved:?}");
            let dragging = shell.image();
            shell.button(target, false);
            shell.pointer(point(px(moved.x - 200.0), px(row)), None);
            let released = shell.image();
            let width = line(&dragging, moved.x);
            assert!((2..=3).contains(&width), "{theme:?} drag: {width} columns");
            assert!(
                glow(&released, &dragging, moved.x, 4.0),
                "{theme:?} drag glow"
            );
            assert_eq!(line(&released, moved.x), 0, "{theme:?} released");
            assert!(
                !changed(&released, &dragging, moved.x - 200.0),
                "{theme:?} glow bounds"
            );
            let beside = shell
                .bounds("desktop.split.resize.1")
                .expect("second divider");
            assert_eq!(line(&dragging, beside.x), 0, "{theme:?} second divider");
            assert!(
                !changed(&released, &dragging, beside.x),
                "{theme:?} the second divider stays plain"
            );
        }
    }
}
