//! Shared `Open ▾` dropdown menu, host capability registry, and viewport split probe
//! for `@reference` (`link_popup`) and `EmbedLinkedDoc` / Page `EmbedSyncedDoc` (`embed_toolbar`).

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
};

use ui::{
    AnyElement, ClickEvent, Context, FontWeight, MouseButton, ScrollEvent, SharedString,
    SnapshotId, canvas, div, prelude::*, px,
};

use crate::{
    block_flow::FlowRect,
    theme::{Palette, TYPOGRAPHY},
};

use super::{
    OpenTarget,
    open_target::{OPEN_CHEVRON_BUTTON_WIDTH, OPEN_SPLIT_GAP},
    *,
};

/// Minimum window width (`px`) required to offer `Open in split view`.
pub(crate) const SPLIT_VIEW_MIN_VIEWPORT_WIDTH: f32 = 640.0;
/// Dropdown menu width matching JS `0.27.5` `OpenDocDropdownMenu` (`264px`).
pub(crate) const OPEN_DOC_MENU_WIDTH: f32 = 264.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OpenDocHostCapabilities {
    pub desktop_open_menu: bool,
    pub new_tab: bool,
    pub split_view: bool,
    pub center_peek: bool,
}

#[derive(Default)]
struct OpenDocMenuState {
    caps: OpenDocHostCapabilities,
    viewport_split_allowed: Option<bool>,
    embed_open_menu_block: Option<String>,
    link_open_menu_open: bool,
    link_target_mode: Option<String>,
    /// Scroll offset of the open menu rows, and its limit when the window is too short.
    menu_scroll: f32,
    menu_max_scroll: f32,
}

struct OpenDocRegistryEntry {
    alive: Weak<Cell<f32>>,
    state: OpenDocMenuState,
}

thread_local! {
    static OPEN_DOC_STATES: RefCell<HashMap<usize, OpenDocRegistryEntry>> =
        RefCell::new(HashMap::new());
}

fn overlay_key(overlays: &Overlays) -> usize {
    Rc::as_ptr(&overlays.table_axis_scroll) as usize
}

fn with_open_doc_state<R>(overlays: &Overlays, f: impl FnOnce(&mut OpenDocMenuState) -> R) -> R {
    let key = overlay_key(overlays);
    OPEN_DOC_STATES.with(|cell| {
        let mut map = cell.borrow_mut();
        if let Some(entry) = map.get_mut(&key)
            && entry.alive.strong_count() > 0
        {
            return f(&mut entry.state);
        }
        map.retain(|_, entry| entry.alive.strong_count() > 0);
        let entry = map.entry(key).or_insert_with(|| OpenDocRegistryEntry {
            alive: Rc::downgrade(&overlays.table_axis_scroll),
            state: OpenDocMenuState::default(),
        });
        f(&mut entry.state)
    })
}

fn read_open_doc_state<R>(overlays: &Overlays, f: impl FnOnce(&OpenDocMenuState) -> R) -> R {
    let key = overlay_key(overlays);
    OPEN_DOC_STATES.with(|cell| {
        let map = cell.borrow();
        if let Some(entry) = map.get(&key)
            && entry.alive.strong_count() > 0
        {
            f(&entry.state)
        } else {
            f(&OpenDocMenuState::default())
        }
    })
}

pub(crate) fn embed_open_menu_flag(overlays: &Overlays, block_id: &str) -> bool {
    read_open_doc_state(overlays, |s| {
        s.embed_open_menu_block.as_deref() == Some(block_id)
    })
}

pub(crate) fn clear_embed_open_menu_if_not(overlays: &Overlays, active_block: Option<&str>) {
    with_open_doc_state(overlays, |s| {
        if active_block.is_none_or(|id| s.embed_open_menu_block.as_deref() != Some(id)) {
            s.embed_open_menu_block = None;
        }
    });
}

pub(crate) fn link_open_menu_flag(overlays: &Overlays) -> bool {
    read_open_doc_state(overlays, |s| s.link_open_menu_open)
}

pub(crate) fn clear_link_open_menu(overlays: &Overlays) {
    with_open_doc_state(overlays, |s| s.link_open_menu_open = false);
}

pub(crate) fn link_target_mode(overlays: &Overlays) -> Option<String> {
    read_open_doc_state(overlays, |s| s.link_target_mode.clone())
}

pub(crate) fn reference_target_mode_from_scene(
    overlays: &Overlays,
    scene: &OverlayScene<'_>,
) -> Option<String> {
    overlays.link_popup.as_ref().and_then(|p| match &p.target {
        LinkPopupTarget::Reference {
            block_id,
            utf16_offset,
            page_id,
            ..
        } => {
            let offset = *utf16_offset as u64;
            scene
                .layout
                .block(block_id)
                .and_then(|b| b.body.text.as_ref())
                .and_then(|t| match &t.layout {
                    crate::block_flow::FlowTextLayout::Rich(rich) => rich
                        .inline_decorations()
                        .iter()
                        .find(|d| {
                            matches!(
                                &d.kind,
                                crate::rich_text::DecorationKind::ReferenceChip(r)
                                    if r.page_id == *page_id
                                        && (d.source_utf16.start == offset
                                            || d.source_utf16.contains(&offset))
                            )
                        })
                        .and_then(|d| match &d.kind {
                            crate::rich_text::DecorationKind::ReferenceChip(r) => {
                                r.params.as_ref().and_then(|pm| pm.mode.clone())
                            }
                            _ => None,
                        }),
                    crate::block_flow::FlowTextLayout::Plain(_) => None,
                })
                .or_else(|| link_target_mode(overlays))
        }
        LinkPopupTarget::Link { .. } => None,
    })
}

pub(crate) fn build_link_popup_open_dropdown<V: OverlayHost>(
    overlays: &Overlays,
    scene: &OverlayScene<'_>,
    placed_rect: FlowRect,
    raw_progress: f32,
    same_doc: bool,
    palette: &Palette,
    cx: &mut Context<V>,
) -> (FlowRect, AnyElement) {
    render_open_doc_dropdown(
        overlays,
        scene,
        "link",
        "link-popup-open-menu",
        placed_rect,
        raw_progress.max(0.01),
        true,
        same_doc,
        "overlay.link_popup",
        "overlay.link_popup.open_menu_panel",
        OpenDocMenuConfig {
            target: OpenTarget::Doc,
            panel_id: "link-popup-open-menu-panel",
            row_prefix: "link-popup-open",
            panel_snap: ui::snap_id!("overlay.link_popup.open_menu_panel"),
            active_snap: ui::snap_id!("overlay.link_popup.open_menu.active_view"),
            new_tab_snap: ui::snap_id!("overlay.link_popup.open_menu.new_tab"),
            split_snap: ui::snap_id!("overlay.link_popup.open_menu.split_view"),
            peek_snap: ui::snap_id!("overlay.link_popup.open_menu.center_peek"),
            active_event: OverlayEvent::LinkPopupAction(LinkPopupAction::Open),
            new_tab_event: OverlayEvent::LinkPopupAction(LinkPopupAction::OpenInNewTab),
            split_event: OverlayEvent::LinkPopupAction(LinkPopupAction::OpenInSplitView),
            peek_event: OverlayEvent::LinkPopupAction(LinkPopupAction::OpenInCenterPeek),
        },
        palette,
        cx,
    )
}

pub(crate) fn clear_link_target_mode(overlays: &Overlays) {
    with_open_doc_state(overlays, |s| s.link_target_mode = None);
}

impl Overlays {
    /// Configure desktop open-doc menu capabilities (`new_tab`, `split_view`, `center_peek`).
    pub fn set_open_doc_capabilities(
        &mut self,
        desktop_open_menu: bool,
        new_tab: bool,
        split_view: bool,
        center_peek: bool,
        _in_peek: bool,
    ) {
        with_open_doc_state(self, |s| {
            s.caps = OpenDocHostCapabilities {
                desktop_open_menu,
                new_tab,
                split_view,
                center_peek,
            };
        });
    }

    /// Record optional target mode (`"page"` / `"edgeless"`) for the active `@reference` popup.
    pub fn set_link_popup_target_mode(&mut self, mode: Option<String>) {
        with_open_doc_state(self, |s| {
            s.link_target_mode = mode;
        });
    }

    /// Whether the `Open ▾` dropdown is currently open for embed `block_id`.
    pub fn is_embed_open_menu_open(&self, block_id: &str) -> bool {
        matches!(
            &self.block_submenu,
            Some(BlockToolbarSubmenu::EmbedView(id)) if id == block_id
        ) && embed_open_menu_flag(self, block_id)
    }

    /// Toggle the `Open ▾` dropdown for embed `block_id`.
    pub fn toggle_embed_open_menu(&mut self, block_id: &str) -> bool {
        if self.is_embed_open_menu_open(block_id) {
            self.close_block_submenu();
            clear_embed_open_menu_if_not(self, None);
            false
        } else {
            self.hovered_tooltip = None;
            with_open_doc_state(self, |s| {
                s.embed_open_menu_block = Some(block_id.to_owned());
                s.menu_scroll = 0.0;
            });
            self.block_submenu = Some(BlockToolbarSubmenu::EmbedView(block_id.to_owned()));
            true
        }
    }

    /// Switch from `Open ▾` to the embed view conversion dropdown for `block_id`.
    pub fn open_embed_view_menu(&mut self, block_id: &str) {
        self.hovered_tooltip = None;
        clear_embed_open_menu_if_not(self, None);
        self.block_submenu = Some(BlockToolbarSubmenu::EmbedView(block_id.to_owned()));
    }

    /// Whether the `Open ▾` dropdown is currently open on the `@reference` capsule.
    pub fn is_link_open_menu_open(&self) -> bool {
        self.block_submenu == Some(BlockToolbarSubmenu::LinkPopupView) && link_open_menu_flag(self)
    }

    /// Toggle the `Open ▾` dropdown on the `@reference` capsule.
    pub fn toggle_link_open_menu(&mut self) -> bool {
        if self.is_link_open_menu_open() {
            self.close_block_submenu();
            clear_link_open_menu(self);
            false
        } else {
            self.hovered_tooltip = None;
            with_open_doc_state(self, |s| {
                s.link_open_menu_open = true;
                s.menu_scroll = 0.0;
            });
            self.block_submenu = Some(BlockToolbarSubmenu::LinkPopupView);
            true
        }
    }

    /// Scroll the rows of an `Open ▾` menu that a short window clips by a wheel `delta`.
    pub fn scroll_open_doc_menu(&mut self, delta: f32) -> bool {
        with_open_doc_state(self, |s| {
            let previous = s.menu_scroll;
            s.menu_scroll = (previous - delta).clamp(0.0, s.menu_max_scroll);
            previous != s.menu_scroll
        })
    }

    /// Switch from `@reference` `Open ▾` to the inline/card/embed view dropdown.
    pub fn switch_link_open_menu_to_view(&mut self) {
        self.hovered_tooltip = None;
        clear_link_open_menu(self);
        self.block_submenu = Some(BlockToolbarSubmenu::LinkPopupView);
    }
}

pub(crate) fn viewport_split_probe(overlays: &Overlays, split_rendered: bool) -> AnyElement {
    let key = overlay_key(overlays);
    let alive = Rc::downgrade(&overlays.table_axis_scroll);
    canvas(
        move |_, window, _| {
            let allowed = f32::from(window.viewport_size().width) >= SPLIT_VIEW_MIN_VIEWPORT_WIDTH;
            let changed = OPEN_DOC_STATES.with(|cell| {
                if alive.strong_count() == 0 {
                    return false;
                }
                let mut map = cell.borrow_mut();
                if let Some(entry) = map.get_mut(&key) {
                    let prev = entry.state.viewport_split_allowed.replace(allowed);
                    prev.is_none_or(|p| p != allowed) && allowed != split_rendered
                } else {
                    false
                }
            });
            if changed {
                window.refresh();
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// Whether the desktop split `Open | ▾` dropdown menu is active for this scene/host.
pub(crate) fn desktop_open_menu_active(overlays: &Overlays, scene: &OverlayScene<'_>) -> bool {
    if scene.is_touch || scene.form_factor.is_touch_form_factor() {
        return false;
    }
    read_open_doc_state(overlays, |s| {
        s.caps.desktop_open_menu && (s.caps.new_tab || s.caps.split_view || s.caps.center_peek)
    })
}

/// Returns `(new_tab, split_view, center_peek)` allowed for the current host and viewport.
pub(crate) fn desktop_open_items_available(
    overlays: &Overlays,
    scene: &OverlayScene<'_>,
) -> (bool, bool, bool) {
    if scene.is_touch || scene.form_factor.is_touch_form_factor() {
        return (false, false, false);
    }
    read_open_doc_state(overlays, |s| {
        if !s.caps.desktop_open_menu {
            return (false, false, false);
        }
        let vp_wide = s.viewport_split_allowed.unwrap_or_else(|| {
            f32::from(scene.pane_origin.x) + scene.window.0 >= SPLIT_VIEW_MIN_VIEWPORT_WIDTH
        });
        (
            s.caps.new_tab,
            s.caps.split_view && vp_wide,
            s.caps.center_peek,
        )
    })
}

pub(crate) fn is_same_open_doc(
    scene: &OverlayScene<'_>,
    target_doc_id: &str,
    target_mode: Option<&str>,
) -> bool {
    if target_doc_id != scene.snapshot.doc_id {
        return false;
    }
    let current_is_edgeless = scene.screen_transform.is_some();
    match target_mode {
        Some(m) if m.eq_ignore_ascii_case("edgeless") => current_is_edgeless,
        Some(m) if m.eq_ignore_ascii_case("page") => !current_is_edgeless,
        _ => true,
    }
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_open_doc_single_button<V: OverlayHost>(
    id: &'static str,
    snap_id: SnapshotId,
    snap_parent: &'static str,
    target: OpenTarget,
    same_doc: bool,
    interactive: bool,
    height: f32,
    on_open_event: OverlayEvent,
    palette: &Palette,
    cx: &mut Context<V>,
) -> AnyElement {
    render_open_doc_single_button_inner(
        id,
        target,
        same_doc,
        interactive,
        height,
        on_open_event,
        palette,
        cx,
    )
    .snapshot(snap_id, Some(snap_parent))
    .snapshot_focused(false)
    .snapshot_text(target.button_label())
    .into_any_element()
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_open_doc_split_button<V: OverlayHost>(
    open_id: &'static str,
    menu_id: &'static str,
    open_snap: SnapshotId,
    menu_snap: SnapshotId,
    snap_parent: &'static str,
    target: OpenTarget,
    same_doc: bool,
    menu_open: bool,
    interactive: bool,
    height: f32,
    on_open_event: OverlayEvent,
    on_toggle_menu_event: OverlayEvent,
    measure: AnyElement,
    palette: &Palette,
    cx: &mut Context<V>,
) -> AnyElement {
    let left = render_open_doc_single_button_inner(
        open_id,
        target,
        same_doc,
        interactive,
        height,
        on_open_event,
        palette,
        cx,
    )
    .snapshot(open_snap, Some(snap_parent))
    .snapshot_focused(false)
    .snapshot_text(target.button_label());
    let right = render_open_doc_chevron_inner(
        menu_id,
        menu_open,
        interactive,
        height,
        on_toggle_menu_event,
        palette,
        cx,
    )
    .snapshot(menu_snap, Some(snap_parent))
    .snapshot_focused(menu_open)
    .snapshot_text("Open menu");
    div()
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(OPEN_SPLIT_GAP))
        .child(measure)
        .child(left)
        .child(right)
        .into_any_element()
}

fn render_open_doc_single_button_inner<V: OverlayHost>(
    id: &'static str,
    target: OpenTarget,
    same_doc: bool,
    interactive: bool,
    height: f32,
    on_open_event: OverlayEvent,
    palette: &Palette,
    cx: &mut Context<V>,
) -> ui::Stateful<ui::Div> {
    let ink = if same_doc {
        palette
            .theme
            .css_var("--affine-text-disable-color")
            .unwrap_or(palette.text_secondary.opacity(0.45))
    } else {
        palette.text_primary
    };
    let hover = palette.hover;
    let mut el = div()
        .id(id)
        .flex_none()
        .w(px(target.button_width()))
        .h(px(height))
        .px(px(6.0))
        .rounded(px(TOOLBAR_CHROME_BTN_RADIUS))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(4.0))
        .text_size(px(TYPOGRAPHY.font_xs_px))
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink)
        .child(icon("ExpandFullIcon", 14.0, ink).into_any_element())
        .child(target.button_label());
    if interactive && !same_doc {
        el = el
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(emit(cx, move |_: &ClickEvent| on_open_event.clone()));
    } else if interactive {
        el = el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    }
    el
}

fn render_open_doc_chevron_inner<V: OverlayHost>(
    id: &'static str,
    menu_open: bool,
    interactive: bool,
    height: f32,
    on_toggle_menu_event: OverlayEvent,
    palette: &Palette,
    cx: &mut Context<V>,
) -> ui::Stateful<ui::Div> {
    let ink = if menu_open {
        palette.brand
    } else {
        palette.icon
    };
    let hover = palette.hover;
    let mut el = div()
        .id(id)
        .flex_none()
        .w(px(OPEN_CHEVRON_BUTTON_WIDTH))
        .h(px(height))
        .rounded(px(TOOLBAR_CHROME_BTN_RADIUS))
        .when(menu_open, |s| s.bg(hover))
        .flex()
        .items_center()
        .justify_center()
        .child(chrome_icon(ChromeIcon::ChevronDown, 12.0, ink));
    if interactive {
        el = el
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(emit(cx, move |_: &ClickEvent| on_toggle_menu_event.clone()));
    }
    el
}

pub(crate) struct OpenDocMenuConfig {
    pub target: OpenTarget,
    pub panel_id: &'static str,
    pub row_prefix: &'static str,
    pub panel_snap: SnapshotId,
    pub active_snap: SnapshotId,
    pub new_tab_snap: SnapshotId,
    pub split_snap: SnapshotId,
    pub peek_snap: SnapshotId,
    pub active_event: OverlayEvent,
    pub new_tab_event: OverlayEvent,
    pub split_event: OverlayEvent,
    pub peek_event: OverlayEvent,
}

struct MenuRowSpec {
    suffix: &'static str,
    snap_id: SnapshotId,
    label: &'static str,
    shortcut: &'static str,
    icon_name: &'static str,
    disabled: bool,
    event: OverlayEvent,
}

fn prepare_open_doc_menu(
    overlays: &Overlays,
    scene: &OverlayScene<'_>,
    bar_snap: &'static str,
    button_snap: &'static str,
    bar_rect: FlowRect,
    same_doc: bool,
    config: &OpenDocMenuConfig,
) -> (FlowRect, Vec<MenuRowSpec>) {
    let (allow_tab, allow_split, allow_peek) = desktop_open_items_available(overlays, scene);
    let mut rows = vec![MenuRowSpec {
        suffix: "active-view",
        snap_id: config.active_snap.clone(),
        label: config.target.menu_label(),
        shortcut: "",
        icon_name: "ExpandFullIcon",
        disabled: same_doc,
        event: config.active_event.clone(),
    }];
    if allow_split {
        rows.push(MenuRowSpec {
            suffix: "split-view",
            snap_id: config.split_snap.clone(),
            label: "Open in split view",
            shortcut: "⌘ + ⌥ + click",
            icon_name: "SplitViewIcon",
            disabled: false,
            event: config.split_event.clone(),
        });
    }
    if allow_tab {
        rows.push(MenuRowSpec {
            suffix: "new-tab",
            snap_id: config.new_tab_snap.clone(),
            label: "Open in new tab",
            shortcut: "⌘ + click",
            icon_name: "OpenInNewIcon",
            disabled: false,
            event: config.new_tab_event.clone(),
        });
    }
    if allow_peek {
        rows.push(MenuRowSpec {
            suffix: "center-peek",
            snap_id: config.peek_snap.clone(),
            label: "Open in center peek",
            shortcut: "⇧ + click",
            icon_name: "CenterPeekIcon",
            disabled: false,
            event: config.peek_event.clone(),
        });
    }
    // A window too short for every row clips the menu to its edge margins and scrolls the rows.
    let vp = scene.popover_viewport();
    let chrome_h = 2.0 * (TOOLBAR_MENU_PADDING + TOOLBAR_CHROME_BORDER);
    let menu_h = (chrome_h + rows.len() as f32 * TOOLBAR_MENU_ROW_H)
        .min((vp.h - 2.0 * POPOVER_EDGE_MARGIN).max(chrome_h + TOOLBAR_MENU_ROW_H))
        .round();
    let anchor = overlays.toolbar_bounds.anchor(
        bar_snap,
        button_snap,
        bar_rect,
        OPEN_DOC_MENU_WIDTH,
        scene.direction,
    );
    let placed = place_popover(
        anchor,
        (OPEN_DOC_MENU_WIDTH, menu_h),
        vp,
        Placement::BelowStart,
        4.0,
        POPOVER_EDGE_MARGIN,
    );
    (placed.rect, rows)
}

#[allow(clippy::too_many_arguments)]
fn open_menu_row_inner<V: OverlayHost>(
    id: SharedString,
    label: SharedString,
    shortcut: &'static str,
    icon_name: &'static str,
    disabled: bool,
    interactive: bool,
    on_click_event: OverlayEvent,
    palette: &Palette,
    cx: &mut Context<V>,
) -> ui::Stateful<ui::Div> {
    let disabled_fg = palette
        .theme
        .css_var("--affine-text-disable-color")
        .unwrap_or(palette.text_secondary.opacity(0.45));
    let fg = if disabled {
        disabled_fg
    } else {
        palette.text_primary
    };
    let icon_fg = if disabled { disabled_fg } else { palette.icon };
    let mut item = div()
        .id(id)
        .flex_none()
        .w_full()
        .h(px(TOOLBAR_MENU_ROW_H))
        .px(px(8.0))
        .rounded(px(TOOLBAR_CHROME_BTN_RADIUS))
        .flex()
        .items_center()
        .gap(px(8.0))
        .text_size(px(TYPOGRAPHY.font_sm_px))
        .text_color(fg)
        .child(icon(icon_name, TOOLBAR_MENU_ICON, icon_fg).into_any_element())
        .child(
            div()
                .flex_1()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(div().flex_1().child(label))
                .when(!shortcut.is_empty(), |row| {
                    row.child(
                        div()
                            .flex_none()
                            .text_size(px(TYPOGRAPHY.font_xs_px))
                            .text_color(if disabled {
                                disabled_fg
                            } else {
                                palette.text_secondary
                            })
                            .child(shortcut),
                    )
                }),
        );
    if interactive && !disabled {
        let hover = palette.hover;
        item = item
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(emit(cx, move |_: &ClickEvent| on_click_event.clone()));
    } else if interactive {
        item = item.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    }
    item
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_open_doc_dropdown<V: OverlayHost>(
    overlays: &Overlays,
    scene: &OverlayScene<'_>,
    bar_snap: &'static str,
    button_snap: &'static str,
    bar_rect: FlowRect,
    progress: f32,
    interactive: bool,
    same_doc: bool,
    panel_parent: &'static str,
    row_parent: &'static str,
    config: OpenDocMenuConfig,
    palette: &Palette,
    cx: &mut Context<V>,
) -> (FlowRect, AnyElement) {
    let (placed_rect, rows) = prepare_open_doc_menu(
        overlays,
        scene,
        bar_snap,
        button_snap,
        bar_rect,
        same_doc,
        &config,
    );
    let content_h = rows.len() as f32 * TOOLBAR_MENU_ROW_H;
    let inner_h = placed_rect.h - 2.0 * (TOOLBAR_MENU_PADDING + TOOLBAR_CHROME_BORDER);
    let scroll = with_open_doc_state(overlays, |s| {
        s.menu_max_scroll = (content_h - inner_h).max(0.0);
        s.menu_scroll = s.menu_scroll.min(s.menu_max_scroll);
        s.menu_scroll
    });
    let mut panel = toolbar_dropdown_panel(
        config.panel_id,
        placed_rect,
        progress,
        interactive,
        config.panel_snap,
        panel_parent,
        palette,
    );
    if interactive && content_h > inner_h {
        let rect_h = placed_rect.h;
        panel = panel.on_scroll(cx.listener(move |view, event: &ScrollEvent, window, cx| {
            cx.stop_propagation();
            let delta = crate::scroll::wheel_delta(event, rect_h).1;
            view.dispatch_overlay(OverlayEvent::OpenDocMenuScroll { delta }, window, cx);
        }));
    }
    let mut content = div().flex().flex_col().flex_none().mt(px(-scroll));
    for row in rows {
        let label: SharedString = row.label.into();
        let item = open_menu_row_inner(
            format!("{}-{}", config.row_prefix, row.suffix).into(),
            label.clone(),
            row.shortcut,
            row.icon_name,
            row.disabled,
            interactive,
            row.event,
            palette,
            cx,
        )
        .snapshot(row.snap_id, Some(row_parent))
        .snapshot_focused(false)
        .snapshot_text(&label);
        content = content.child(item);
    }
    let panel = panel.child(content);
    let panel = if interactive {
        dismiss_submenu_outside(panel, bar_rect, cx).into_any_element()
    } else {
        panel.into_any_element()
    };
    (placed_rect, panel)
}
