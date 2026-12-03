//! Lightweight block action menu opened by clicking a block's gutter drag handle
//! without dragging.

use ui::{
    AnyElement, ClickEvent, Context, MouseButton, MouseDownEvent, ScrollEvent, SharedString, div,
    prelude::*, px,
};

use crate::{
    block_flow::FlowRect,
    theme::{Palette, TYPOGRAPHY},
};

use super::{
    CONTEXT_MENU_PADDING, CONTEXT_MENU_RADIUS, CONTEXT_MENU_ROW_HEIGHT, FORMAT_TURN_INTO_IDS,
    OverlayEvent, OverlayHost, OverlayScene, POPOVER_BORDER, POPOVER_EDGE_MARGIN, Presence,
    SlashCommand, SlashItem, emit, icon, icon_rotated, place, place_context_menu, slash_item_const,
};

/// Width of the drag-handle block action menu in logical pixels.
pub const BLOCK_MENU_WIDTH: f32 = 176.0;
const TURN_INTO_SUBMENU_WIDTH: f32 = 188.0;
const BLOCK_MENU_SEPARATOR_HEIGHT: f32 = 9.0;

/// Command executed when clicking a drag-handle block menu item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockMenuAction {
    MoveUp,
    MoveDown,
    Duplicate,
    Copy,
    CopyMarkdown,
    CopyLink,
    Delete,
    TurnInto(SlashCommand),
}

/// Convertible block items from the shared authoritative `SLASH_ITEMS` registry.
pub(super) fn turn_into_items(allow_callout: bool) -> impl Iterator<Item = SlashItem> {
    FORMAT_TURN_INTO_IDS
        .into_iter()
        .filter(move |id| allow_callout || *id != "callout")
        .map(slash_item_const)
}

const TURN_INTO_ROW: usize = 0;

/// Open drag-handle block action menu state.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockMenuState {
    pub block_id: String,
    /// Window-space anchor point (top-left of the drag handle).
    pub anchor: (f32, f32),
    pub can_move_up: bool,
    pub can_move_down: bool,
    pub(super) can_copy_link: bool,
    pub(super) allow_callout: bool,
    pub turn_into_open: bool,
    selected_conversion: Option<usize>,
    submenu_scroll: f32,
    main_scroll: f32,
    selected: Option<usize>,
    pub presence: Presence,
    pub rect: Option<FlowRect>,
    pub submenu_rect: Option<FlowRect>,
    pub handle_screen_rect: Option<FlowRect>,
}

impl BlockMenuState {
    fn entries(&self) -> [(bool, Option<BlockMenuAction>); 8] {
        use BlockMenuAction::*;
        [
            (true, None),
            (self.can_move_up, Some(MoveUp)),
            (self.can_move_down, Some(MoveDown)),
            (true, Some(Duplicate)),
            (true, Some(Copy)),
            (true, Some(CopyMarkdown)),
            (self.can_copy_link, Some(CopyLink)),
            (true, Some(Delete)),
        ]
    }

    /// Rows of `entries` that the menu renders: `Copy link to block` is omitted when disabled.
    fn rendered(&self) -> impl Iterator<Item = (usize, Option<BlockMenuAction>)> {
        self.entries()
            .into_iter()
            .enumerate()
            .filter(|(_, (enabled, action))| *enabled || *action != Some(BlockMenuAction::CopyLink))
            .map(|(row, (_, action))| (row, action))
    }

    /// Height of the main rows with the separator above `Delete`.
    fn main_content_height(&self) -> f32 {
        self.rendered().count() as f32 * CONTEXT_MENU_ROW_HEIGHT + BLOCK_MENU_SEPARATOR_HEIGHT
    }

    /// Top of main row `row` inside the scrolled content.
    fn main_row_top(&self, row: usize) -> f32 {
        let above = self
            .rendered()
            .take_while(|(index, _)| *index < row)
            .count() as f32;
        let separator = if self.entries()[row].1 == Some(BlockMenuAction::Delete) {
            BLOCK_MENU_SEPARATOR_HEIGHT
        } else {
            0.0
        };
        above * CONTEXT_MENU_ROW_HEIGHT + separator
    }

    fn step_selection(&mut self, forward: bool) {
        let entries = self.entries();
        let len = entries.len();
        let selected = self.selected.unwrap_or(if forward { len - 1 } else { 0 });
        self.selected = (1..=len)
            .map(|step| {
                if forward {
                    (selected + step) % len
                } else {
                    (selected + len - step) % len
                }
            })
            .find(|&row| entries[row].0);
        if let (Some(row), Some(rect)) = (self.selected, self.rect) {
            self.main_scroll =
                scroll_to_row(self.main_scroll, self.main_row_top(row), inner_height(rect));
        }
    }

    fn enter_turn_into(&mut self) {
        self.selected = Some(TURN_INTO_ROW);
        self.turn_into_open = true;
        self.selected_conversion = None;
        self.submenu_scroll = 0.0;
    }

    pub(super) fn toggle_turn_into(&mut self) {
        if self.turn_into_open {
            self.turn_into_open = false;
        } else {
            self.enter_turn_into();
        }
    }

    pub(super) fn hover_row(&mut self, row: usize) -> bool {
        let Some((enabled, _)) = self.entries().get(row).copied() else {
            return false;
        };
        let selected = enabled.then_some(row);
        let open = row == TURN_INTO_ROW;
        if self.selected == selected && self.turn_into_open == open {
            return false;
        }
        self.selected = selected;
        self.turn_into_open = open;
        self.selected_conversion = None;
        self.submenu_scroll = 0.0;
        true
    }

    pub(super) fn hover_conversion(&mut self, row: usize) -> bool {
        if !self.turn_into_open || self.selected_conversion == Some(row) {
            return false;
        }
        self.selected_conversion = Some(row);
        true
    }

    /// Scroll the main menu or the `Turn into` submenu by a wheel `delta`.
    pub(super) fn scroll(&mut self, submenu: bool, delta: f32) -> bool {
        let (rect, content, scroll) = if submenu {
            let Some(rect) = self.submenu_rect.filter(|_| self.turn_into_open) else {
                return false;
            };
            let rows = turn_into_items(self.allow_callout).count() as f32;
            (
                rect,
                rows * CONTEXT_MENU_ROW_HEIGHT,
                &mut self.submenu_scroll,
            )
        } else {
            let Some(rect) = self.rect else {
                return false;
            };
            (rect, self.main_content_height(), &mut self.main_scroll)
        };
        let max_scroll = (content - inner_height(rect)).max(0.0);
        let previous = *scroll;
        *scroll = (previous - delta).clamp(0.0, max_scroll);
        previous != *scroll
    }

    pub fn handle_key(&mut self, key: &str) -> Option<(bool, Option<(String, BlockMenuAction)>)> {
        if self.presence.closing {
            return None;
        }
        let mut action = None;
        match key {
            "escape" => return Some((true, None)),
            "left" => self.turn_into_open = false,
            "right" if self.selected == Some(TURN_INTO_ROW) && !self.turn_into_open => {
                self.enter_turn_into();
                self.selected_conversion = Some(0);
            }
            "right" => {}
            "down" | "up" if self.turn_into_open => {
                let len = turn_into_items(self.allow_callout).count();
                let forward = key == "down";
                let row = match self.selected_conversion {
                    Some(row) => (row + if forward { 1 } else { len - 1 }) % len,
                    None if forward => 0,
                    None => len - 1,
                };
                self.selected_conversion = Some(row);
                if let Some(rect) = self.submenu_rect {
                    self.submenu_scroll = scroll_to_row(
                        self.submenu_scroll,
                        row as f32 * CONTEXT_MENU_ROW_HEIGHT,
                        inner_height(rect),
                    );
                }
            }
            "down" | "up" => self.step_selection(key == "down"),
            "enter" if self.turn_into_open => {
                action = turn_into_items(self.allow_callout)
                    .nth(self.selected_conversion.unwrap_or(0))
                    .map(|item| BlockMenuAction::TurnInto(item.command));
            }
            "enter" if self.selected == Some(TURN_INTO_ROW) => {
                self.enter_turn_into();
                self.selected_conversion = Some(0);
            }
            "enter" => {
                action = self
                    .selected
                    .and_then(|row| self.entries().get(row).copied())
                    .and_then(|(_, action)| action);
            }
            _ => return None,
        }
        Some((
            action.is_some(),
            action.map(|action| (self.block_id.clone(), action)),
        ))
    }
}

fn inner_height(rect: FlowRect) -> f32 {
    rect.h - 2.0 * (CONTEXT_MENU_PADDING + POPOVER_BORDER)
}

/// The nearest scroll offset that shows the whole row starting at `top`.
fn scroll_to_row(scroll: f32, top: f32, inner_height: f32) -> f32 {
    scroll.clamp((top + CONTEXT_MENU_ROW_HEIGHT - inner_height).max(0.0), top)
}

/// Popover height that fits `content` rows inside the viewport, scrolling the rest.
fn fit_height(content: f32, viewport: FlowRect) -> f32 {
    (2.0 * (CONTEXT_MENU_PADDING + POPOVER_BORDER) + content)
        .min((viewport.h - 2.0 * POPOVER_EDGE_MARGIN).max(120.0))
        .round()
}

/// Render the drag-handle block action menu (and its optional `Turn into` submenu) when open or fading out.
pub(super) fn render_block_menu<V: OverlayHost>(
    menu: &mut BlockMenuState,
    viewport: FlowRect,
    palette: &Palette,
    now_ms: f64,
    cx: &mut Context<V>,
) -> Vec<AnyElement> {
    menu.rect = None;
    menu.submenu_rect = None;
    let progress = menu.presence.progress(now_ms);
    if menu.presence.closing && progress <= 0.0 {
        return Vec::new();
    }
    let interactive = !menu.presence.closing;
    let progress = if interactive {
        progress.max(0.01)
    } else {
        progress
    };

    let width = BLOCK_MENU_WIDTH
        .min((viewport.w - 2.0 * POPOVER_EDGE_MARGIN).max(120.0))
        .floor();
    let content_height = menu.main_content_height();
    let height = fit_height(content_height, viewport);
    let anchor = menu
        .handle_screen_rect
        .map_or(menu.anchor, |hb| (hb.right() + 4.0, hb.y));
    let rect = place_context_menu(anchor, (width, height), viewport, POPOVER_EDGE_MARGIN);
    menu.rect = Some(rect);
    let max_main_scroll = (content_height - inner_height(rect)).max(0.0);
    menu.main_scroll = menu.main_scroll.min(max_main_scroll);

    let row_radius = CONTEXT_MENU_RADIUS - CONTEXT_MENU_PADDING;
    let hover_bg = palette.hover;
    let selected_idx = menu.selected;
    let block_id = menu.block_id.clone();
    let danger_fg = palette
        .theme
        .css_color("--affine-error-color")
        .unwrap_or(palette.text_primary);

    let make_row = |idx: usize,
                    id: &'static str,
                    snap_id: ui::SnapshotId,
                    label: &'static str,
                    icon_name: &'static str,
                    icon_turn: f32,
                    enabled: bool,
                    danger: bool,
                    action: BlockMenuAction,
                    cx: &mut Context<V>| {
        let is_selected = interactive && enabled && selected_idx == Some(idx);
        let fg = if !enabled {
            palette.placeholder
        } else if danger {
            danger_fg
        } else {
            palette.text_primary
        };
        let icon_fg = if !enabled {
            palette.placeholder
        } else if danger {
            danger_fg
        } else {
            palette.icon
        };
        let mut row = div()
            .id(id)
            .w_full()
            .h(px(CONTEXT_MENU_ROW_HEIGHT))
            .px(px(8.0))
            .rounded(px(row_radius))
            .flex()
            .items_center()
            .gap(px(8.0))
            .text_size(px(TYPOGRAPHY.font_sm_px))
            .text_color(fg)
            .when(is_selected, |el| el.bg(hover_bg))
            .snapshot(snap_id, Some("overlay.block_menu"))
            .snapshot_focused(is_selected)
            .snapshot_text(label);
        if interactive {
            row.interactivity()
                .on_hover(cx.listener(move |view, hovered: &bool, window, cx| {
                    if *hovered {
                        view.dispatch_overlay(OverlayEvent::BlockMenuHoverRow(idx), window, cx);
                    }
                }));
        }
        if interactive && enabled {
            let bid = block_id.clone();
            row = row
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(emit(cx, move |_: &ClickEvent| {
                    OverlayEvent::BlockMenuAction {
                        block_id: bid.clone(),
                        action,
                    }
                }));
        }
        row.child(icon_rotated(icon_name, 16.0, icon_turn, icon_fg))
            .child(label)
    };

    let turn_into_selected = interactive && menu.selected == Some(TURN_INTO_ROW);
    let mut turn_into_row = div()
        .id("blk-turn-into")
        .w_full()
        .h(px(CONTEXT_MENU_ROW_HEIGHT))
        .px(px(8.0))
        .rounded(px(row_radius))
        .flex()
        .items_center()
        .text_size(px(TYPOGRAPHY.font_sm_px))
        .text_color(palette.text_primary)
        .when(turn_into_selected, |el| el.bg(hover_bg))
        .snapshot("overlay.block_menu.turn_into", Some("overlay.block_menu"))
        .snapshot_focused(turn_into_selected)
        .snapshot_text("Turn into")
        .child(
            div()
                .flex_1()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(icon("TextIcon", 16.0, palette.icon))
                .child("Turn into"),
        )
        .child(icon("ToggleRightIcon", 14.0, palette.icon));
    if interactive {
        turn_into_row = turn_into_row
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(emit(cx, |event: &ClickEvent| match event {
                ClickEvent::Touch(_) => OverlayEvent::BlockMenuToggleTurnInto,
                _ => OverlayEvent::BlockMenuHoverRow(TURN_INTO_ROW),
            }));
        turn_into_row
            .interactivity()
            .on_hover(cx.listener(|view, hovered: &bool, window, cx| {
                if *hovered {
                    view.dispatch_overlay(
                        OverlayEvent::BlockMenuHoverRow(TURN_INTO_ROW),
                        window,
                        cx,
                    );
                }
            }));
    }

    let shadows = palette.theme.shadows("--affine-overlay-panel-shadow");
    let sub_layout = (menu.turn_into_open && interactive).then(|| {
        let items: Vec<_> = turn_into_items(menu.allow_callout).collect();
        let sub_w = TURN_INTO_SUBMENU_WIDTH
            .min((viewport.w - 2.0 * POPOVER_EDGE_MARGIN).max(140.0))
            .floor();
        let sub_h = fit_height(items.len() as f32 * CONTEXT_MENU_ROW_HEIGHT, viewport);
        let right_x = rect.right() + 4.0;
        let sub_x = if right_x + sub_w + POPOVER_EDGE_MARGIN <= viewport.right() {
            right_x
        } else {
            (rect.x - sub_w - 4.0).max(viewport.x + POPOVER_EDGE_MARGIN)
        };
        let sub_y = rect
            .y
            .clamp(
                viewport.y + POPOVER_EDGE_MARGIN,
                (viewport.bottom() - sub_h - POPOVER_EDGE_MARGIN)
                    .max(viewport.y + POPOVER_EDGE_MARGIN),
            )
            .round();
        let sub_rect = FlowRect::new(sub_x.round(), sub_y, sub_w, sub_h);
        (items, sub_rect)
    });
    let sub_bounds = sub_layout.as_ref().map(|(_, r)| *r);
    let handle_bounds = menu.handle_screen_rect;
    menu.submenu_rect = sub_bounds;

    let mut root = place(rect)
        .id("block-handle-menu")
        .flex()
        .flex_col()
        .overflow_hidden()
        .p(px(CONTEXT_MENU_PADDING))
        .rounded(px(CONTEXT_MENU_RADIUS))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border)
        .shadow(shadows.clone().into())
        .opacity(progress)
        .snapshot("overlay.block_menu", Some("root.canvas"))
        .snapshot_focused(interactive);
    if interactive {
        root = root
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let px_x = f32::from(ev.position.x);
                    let px_y = f32::from(ev.position.y);
                    let pane_origin = view.overlay_pane_origin();
                    if handle_bounds.is_some_and(|r| {
                        OverlayScene::rect_to_window(r, pane_origin).contains(px_x, px_y)
                    }) {
                        view.dispatch_overlay(OverlayEvent::CloseBlockMenu, window, cx);
                    }
                }),
            )
            .on_mouse_down_out(cx.listener(move |view, ev: &MouseDownEvent, window, cx| {
                let px_x = f32::from(ev.position.x);
                let px_y = f32::from(ev.position.y);
                let pane_origin = view.overlay_pane_origin();
                if [sub_bounds, handle_bounds]
                    .into_iter()
                    .flatten()
                    .any(|rect| {
                        OverlayScene::rect_to_window(rect, pane_origin).contains(px_x, px_y)
                    })
                {
                    return;
                }
                view.dispatch_overlay(OverlayEvent::CloseBlockMenu, window, cx);
            }));
        if max_main_scroll > 0.0 {
            root = root.on_scroll(scroll_listener(false, rect, cx));
        }
    }

    let mut rows = div()
        .flex_none()
        .flex()
        .flex_col()
        .mt(px(-menu.main_scroll))
        .child(turn_into_row);
    for (index, (enabled, action)) in menu.entries().into_iter().enumerate().skip(1) {
        use BlockMenuAction::*;
        let Some(action) = action else {
            continue;
        };
        let (id, _snapshot_suffix, label, icon_name) = match action {
            MoveUp => ("blk-move-up", "move_up", "Move Up", "ToggleDownIcon"),
            MoveDown => ("blk-move-down", "move_down", "Move Down", "ToggleDownIcon"),
            Duplicate => ("blk-duplicate", "duplicate", "Duplicate", "DuplicateIcon"),
            Copy => ("blk-copy", "copy", "Copy", "CopyIcon"),
            CopyMarkdown => (
                "blk-copy-markdown",
                "copy_markdown",
                "Copy as Markdown",
                "CopyIcon",
            ),
            CopyLink if enabled => (
                "blk-copy-link",
                "copy_link",
                "Copy link to block",
                "LinkIcon",
            ),
            Delete => ("blk-delete", "delete", "Delete", "DeleteIcon"),
            CopyLink | TurnInto(_) => continue,
        };
        if action == Delete {
            rows = rows.child(div().w_full().h(px(1.0)).my(px(4.0)).bg(palette.border));
        }
        rows = rows.child(make_row(
            index,
            id,
            ui::snap_id!("overlay.block_menu.{}", _snapshot_suffix),
            label,
            icon_name,
            if action == MoveUp {
                std::f32::consts::PI
            } else {
                0.0
            },
            enabled,
            action == Delete,
            action,
            cx,
        ));
    }

    let viewport_rows = div()
        .w_full()
        .flex_1()
        .min_h(px(0.0))
        .overflow_hidden()
        .child(rows);
    let mut out = vec![root.child(viewport_rows).into_any_element()];

    if let Some((items, sub_rect)) = sub_layout {
        let mut sub = place(sub_rect)
            .id("block-handle-turn-into")
            .flex()
            .flex_col()
            .overflow_hidden()
            .p(px(CONTEXT_MENU_PADDING))
            .rounded(px(CONTEXT_MENU_RADIUS))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .shadow(shadows.into())
            .opacity(progress)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .snapshot("overlay.block_menu.turn_into_menu", Some("root.canvas"));

        let max_scroll =
            (items.len() as f32 * CONTEXT_MENU_ROW_HEIGHT - inner_height(sub_rect)).max(0.0);
        menu.submenu_scroll = menu.submenu_scroll.min(max_scroll);
        if max_scroll > 0.0 {
            sub = sub.on_scroll(scroll_listener(true, sub_rect, cx));
        }
        let mut content = div()
            .flex_none()
            .flex()
            .flex_col()
            .mt(px(-menu.submenu_scroll));
        for (index, item) in items.into_iter().enumerate() {
            let selected = menu.selected_conversion == Some(index);
            let bid = block_id.clone();
            let cmd = item.command;
            let mut row = div()
                .id(SharedString::from(format!("blk-ti-{}", item.id)))
                .flex_none()
                .w_full()
                .h(px(CONTEXT_MENU_ROW_HEIGHT))
                .px(px(8.0))
                .rounded(px(row_radius))
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(TYPOGRAPHY.font_sm_px))
                .text_color(palette.text_primary)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .when(selected, |el| el.bg(hover_bg))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(emit(cx, move |_: &ClickEvent| {
                    OverlayEvent::BlockMenuAction {
                        block_id: bid.clone(),
                        action: BlockMenuAction::TurnInto(cmd),
                    }
                }))
                .snapshot(
                    ui::snap_id!("overlay.block_menu.turn_into.{}", item.id),
                    Some("overlay.block_menu.turn_into_menu"),
                )
                .snapshot_focused(selected)
                .snapshot_text(item.title)
                .child(icon(item.icon, 16.0, palette.icon))
                .child(item.title);
            row.interactivity()
                .on_hover(cx.listener(move |view, hovered: &bool, window, cx| {
                    if *hovered {
                        view.dispatch_overlay(
                            OverlayEvent::BlockMenuHoverConversion(index),
                            window,
                            cx,
                        );
                    }
                }));
            content = content.child(row);
        }
        let viewport_sub = div()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .overflow_hidden()
            .child(content);
        out.push(sub.child(viewport_sub).into_any_element());
    }

    out
}

fn scroll_listener<V: OverlayHost>(
    submenu: bool,
    rect: FlowRect,
    cx: &mut Context<V>,
) -> impl Fn(&ScrollEvent, &mut ui::Window, &mut ui::App) + 'static {
    cx.listener(move |view, event: &ScrollEvent, window, cx| {
        cx.stop_propagation();
        let delta = crate::scroll::wheel_delta(event, rect.h).1;
        view.dispatch_overlay(OverlayEvent::BlockMenuScroll { submenu, delta }, window, cx);
    })
}

impl super::Overlays {
    /// Open or reopen the drag-handle block action menu for `block_id` at window-space `anchor`.
    pub fn open_block_menu(
        &mut self,
        block_id: String,
        anchor: (f32, f32),
        can_move_up: bool,
        can_move_down: bool,
        now_ms: f64,
    ) {
        self.close_slash(now_ms);
        self.close_linked_doc(now_ms);
        self.close_context_menu(now_ms);
        if let Some(toolbar) = self.open_toolbar_mut() {
            toolbar.presence.close(now_ms);
        }
        let presence = match self.block_menu.take() {
            Some(menu) => menu.presence.reopened(now_ms),
            None => Presence::opening(now_ms),
        };
        self.block_menu = Some(BlockMenuState {
            block_id,
            anchor,
            can_move_up,
            can_move_down,
            can_copy_link: true,
            allow_callout: true,
            turn_into_open: false,
            selected_conversion: None,
            submenu_scroll: 0.0,
            main_scroll: 0.0,
            selected: None,
            presence,
            rect: None,
            submenu_rect: None,
            handle_screen_rect: None,
        });
    }

    /// Dismiss the drag-handle block action menu with a fade-out transition.
    pub fn close_block_menu(&mut self, now_ms: f64) -> bool {
        match self
            .block_menu
            .as_mut()
            .filter(|menu| !menu.presence.closing)
        {
            Some(menu) => {
                menu.turn_into_open = false;
                menu.presence.close(now_ms);
                true
            }
            None => false,
        }
    }

    /// Active (non-closing) drag-handle block action menu.
    pub fn block_menu(&self) -> Option<&BlockMenuState> {
        self.block_menu
            .as_ref()
            .filter(|menu| !menu.presence.closing)
    }

    /// Mutable reference to the active (non-closing) drag-handle block action menu.
    pub fn block_menu_mut(&mut self) -> Option<&mut BlockMenuState> {
        self.block_menu
            .as_mut()
            .filter(|menu| !menu.presence.closing)
    }
}
