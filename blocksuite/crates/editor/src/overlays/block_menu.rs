//! Lightweight block action menu opened by clicking a block's gutter drag handle
//! without dragging (`Turn into ▸`, `Move Up`, `Move Down`, `Duplicate`, `Copy`, `Delete`).

use ui::{
    AnyElement, ClickEvent, Context, MouseButton, MouseDownEvent, SharedString, div, prelude::*, px,
};

use crate::{
    block_flow::FlowRect,
    theme::{Palette, TYPOGRAPHY},
};

use super::{
    CONTEXT_MENU_PADDING, CONTEXT_MENU_RADIUS, CONTEXT_MENU_ROW_HEIGHT, OverlayEvent, OverlayHost,
    OverlayScene, POPOVER_BORDER, POPOVER_EDGE_MARGIN, Presence, SLASH_ITEMS, SlashCommand,
    SlashItem, emit, icon, icon_rotated, place, place_context_menu,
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
    Delete,
    TurnInto(SlashCommand),
}

/// Convertible block items from the shared authoritative `SLASH_ITEMS` registry.
pub fn turn_into_items() -> impl Iterator<Item = &'static SlashItem> {
    SLASH_ITEMS.iter().filter(|item| {
        matches!(
            item.command,
            SlashCommand::Paragraph(_) | SlashCommand::List(_) | SlashCommand::Code
        )
    })
}

/// Open drag-handle block action menu state.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockMenuState {
    pub block_id: String,
    /// Window-space anchor point (top-left of the drag handle).
    pub anchor: (f32, f32),
    pub can_move_up: bool,
    pub can_move_down: bool,
    pub turn_into_open: bool,
    pub selected: Option<usize>,
    pub presence: Presence,
    pub rect: Option<FlowRect>,
    pub submenu_rect: Option<FlowRect>,
    pub handle_screen_rect: Option<FlowRect>,
}

impl BlockMenuState {
    pub fn entries(&self) -> [(bool, BlockMenuAction); 5] {
        [
            (self.can_move_up, BlockMenuAction::MoveUp),
            (self.can_move_down, BlockMenuAction::MoveDown),
            (true, BlockMenuAction::Duplicate),
            (true, BlockMenuAction::Copy),
            (true, BlockMenuAction::Delete),
        ]
    }

    pub fn step_selection(&mut self, forward: bool) -> bool {
        let entries = self.entries();
        let enabled: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter_map(|(i, (ok, _))| ok.then_some(i))
            .collect();
        if enabled.is_empty() {
            self.selected = None;
            return false;
        }
        let next = match self
            .selected
            .and_then(|s| enabled.iter().position(|&i| i == s))
        {
            Some(pos) => {
                if forward {
                    enabled[(pos + 1) % enabled.len()]
                } else {
                    enabled[(pos + enabled.len() - 1) % enabled.len()]
                }
            }
            None => {
                if forward {
                    enabled[0]
                } else {
                    *enabled.last().unwrap()
                }
            }
        };
        self.selected = Some(next);
        true
    }

    pub fn selected_action(&self) -> Option<BlockMenuAction> {
        let idx = self.selected?;
        let entries = self.entries();
        let (enabled, action) = entries.get(idx)?;
        enabled.then_some(*action)
    }

    pub fn handle_key(&mut self, key: &str) -> Option<(bool, Option<(String, BlockMenuAction)>)> {
        if self.presence.closing {
            return None;
        }
        match key {
            "escape" => Some((true, None)),
            "down" | "up" => {
                self.step_selection(key == "down");
                Some((false, None))
            }
            "enter" => Some((
                true,
                self.selected_action()
                    .map(|action| (self.block_id.clone(), action)),
            )),
            _ => None,
        }
    }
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
    // 6 rows (Turn into, Move Up, Move Down, Duplicate, Copy, Delete) + 1 separator.
    let height = (2.0 * (CONTEXT_MENU_PADDING + POPOVER_BORDER)
        + 6.0 * CONTEXT_MENU_ROW_HEIGHT
        + BLOCK_MENU_SEPARATOR_HEIGHT)
        .round();
    let anchor = menu
        .handle_screen_rect
        .map_or(menu.anchor, |hb| (hb.right() + 4.0, hb.y));
    let rect = place_context_menu(anchor, (width, height), viewport, POPOVER_EDGE_MARGIN);
    menu.rect = Some(rect);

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
        .when(menu.turn_into_open, |el| el.bg(hover_bg))
        .snapshot("overlay.block_menu.turn_into", Some("overlay.block_menu"))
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
            .on_click(emit(cx, |_: &ClickEvent| {
                OverlayEvent::BlockMenuToggleTurnInto
            }));
    }

    let shadows = palette.theme.shadows("--affine-overlay-panel-shadow");
    let sub_layout: Option<(Vec<&'static SlashItem>, FlowRect)> =
        (menu.turn_into_open && interactive).then(|| {
            let items: Vec<&'static SlashItem> = turn_into_items().collect();
            let sub_w = TURN_INTO_SUBMENU_WIDTH
                .min((viewport.w - 2.0 * POPOVER_EDGE_MARGIN).max(140.0))
                .floor();
            let sub_h = (2.0 * (CONTEXT_MENU_PADDING + POPOVER_BORDER)
                + items.len() as f32 * CONTEXT_MENU_ROW_HEIGHT)
                .min((viewport.h - 2.0 * POPOVER_EDGE_MARGIN).max(120.0))
                .round();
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
    }

    root = root
        .child(turn_into_row)
        .child(make_row(
            0,
            "blk-move-up",
            ui::snap_id!("overlay.block_menu.move_up"),
            "Move Up",
            "ToggleDownIcon",
            std::f32::consts::PI,
            menu.can_move_up,
            false,
            BlockMenuAction::MoveUp,
            cx,
        ))
        .child(make_row(
            1,
            "blk-move-down",
            ui::snap_id!("overlay.block_menu.move_down"),
            "Move Down",
            "ToggleDownIcon",
            0.0,
            menu.can_move_down,
            false,
            BlockMenuAction::MoveDown,
            cx,
        ))
        .child(make_row(
            2,
            "blk-duplicate",
            ui::snap_id!("overlay.block_menu.duplicate"),
            "Duplicate",
            "DuplicateIcon",
            0.0,
            true,
            false,
            BlockMenuAction::Duplicate,
            cx,
        ))
        .child(make_row(
            3,
            "blk-copy",
            ui::snap_id!("overlay.block_menu.copy"),
            "Copy",
            "CopyIcon",
            0.0,
            true,
            false,
            BlockMenuAction::Copy,
            cx,
        ))
        .child(div().w_full().h(px(1.0)).my(px(4.0)).bg(palette.border))
        .child(make_row(
            4,
            "blk-delete",
            ui::snap_id!("overlay.block_menu.delete"),
            "Delete",
            "DeleteIcon",
            0.0,
            true,
            true,
            BlockMenuAction::Delete,
            cx,
        ));

    let mut out = vec![root.into_any_element()];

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

        for item in items {
            let bid = block_id.clone();
            let cmd = item.command;
            let row = div()
                .id(SharedString::from(format!("blk-ti-{}", item.id)))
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
                .snapshot_text(item.title)
                .child(icon(item.icon, 16.0, palette.icon))
                .child(item.title);
            sub = sub.child(row);
        }
        out.push(sub.into_any_element());
    }

    out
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
            turn_into_open: false,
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
