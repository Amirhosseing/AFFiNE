//! Table row/column action bar (`overlay.table_toolbar`), row/column `⋯` axis menu
//! (`overlay.table_toolbar.axis_menu`), column-width resize drag handles, and Edgeless Note
//! table toolbar mounting.

use ui::{
    AnyElement, FontWeight, MouseButton, MouseDownEvent, SharedString, Window, div, prelude::*, px,
};

use crate::{
    PlaygroundView, TOPBAR_HEIGHT,
    block_flow::{FlowLayout, FlowRect, PageViewport},
    overlays::{OverlayScreenTransform, TableAxisMenu, TableColResizeDrag},
    theme::Palette,
};

const TABLE_BG_SWATCHES: [(&str, Option<&str>, u32); 6] = [
    ("Default", None, 0xffffff),
    (
        "Gray",
        Some("var(--affine-background-secondary-color)"),
        0xefeff0,
    ),
    ("Blue", Some("var(--affine-tag-blue)"), 0xdbeafe),
    ("Green", Some("var(--affine-tag-green)"), 0xdcfce7),
    ("Yellow", Some("var(--affine-tag-yellow)"), 0xfef9c3),
    ("Red", Some("var(--affine-tag-red)"), 0xfee2e2),
];

impl PlaygroundView {
    /// Row/column action bar + column resize handles + axis `⋯` menu for a focused `affine:table`
    /// block in Page mode.
    pub(crate) fn render_table_toolbar(
        &self,
        layout: &FlowLayout,
        v: PageViewport,
        viewport_width: f32,
        palette: &Palette,
        cx: &mut ui::Context<Self>,
    ) -> Option<AnyElement> {
        if self.table_is_readonly() || self.database_record_sheet.is_some() {
            return None;
        }
        let cell = self.table_cell.as_ref()?;
        let block = layout.block(&cell.block_id)?;
        let (_, by, hit) =
            Self::find_table_cell_hit(layout, &cell.block_id, &cell.row_id, &cell.column_id)?;
        let cell_top = by + hit.rect.y;
        let cell_bottom = cell_top + hit.rect.h;
        if cell_bottom < v.scroll_y || cell_top > v.scroll_y + v.height {
            return None;
        }
        let touch = self.is_touch_host() || viewport_width < 600.0;
        if touch {
            return Some(self.build_touch_table_toolbar(v, viewport_width, palette, cx));
        }

        let scroll_x = self.overlays.code_scroll_x(&cell.block_id);
        let (table_right, table_bottom) = block
            .body
            .table_cells
            .iter()
            .fold((0.0_f32, 0.0_f32), |(max_r, max_b), c| {
                (max_r.max(c.rect.right()), max_b.max(c.rect.bottom()))
            });
        let bar_h = 32.0;
        let bar_w = 436.0;
        let below_y = if table_bottom > 0.0 {
            block.y + table_bottom + 8.0
        } else {
            block.y + block.body.height - bar_h - 6.0
        };
        let bar_x = (v.column_x + block.x + 10.0)
            .clamp(8.0, (viewport_width - bar_w - 8.0).max(8.0))
            .round();
        let viewport_bottom_slot = v.scroll_y + v.height - bar_h - 8.0;
        let raw_y = if below_y <= viewport_bottom_slot {
            below_y
        } else {
            let min_in_table = block.y.max(v.scroll_y + 8.0);
            let mut docked = viewport_bottom_slot.max(min_in_table);
            if cell_bottom > docked - 4.0 && cell_top - bar_h - 6.0 >= min_in_table {
                docked = cell_top - bar_h - 6.0;
            }
            docked
        };
        let screen_y = (raw_y - v.scroll_y)
            .clamp(8.0, (v.height - bar_h - 8.0).max(8.0))
            .round();

        let mut layer = div().absolute().inset_0();
        // Narrow 8 px column-width resize drag handles centered on each column's right border.
        // The blue resize guide appears ONLY when hovered or actively dragging.
        if let Some(first_row_id) = block.body.table_cells.first().map(|c| c.row_id.as_str()) {
            let table_top_local = block
                .body
                .table_cells
                .iter()
                .map(|c| c.rect.y)
                .fold(f32::INFINITY, f32::min);
            let table_top_local = if table_top_local.is_finite() {
                table_top_local
            } else {
                10.0
            };
            let table_screen_top = block.y + table_top_local - v.scroll_y;
            let table_screen_bottom = block.y + table_bottom - v.scroll_y;
            let vis_top = table_screen_top.max(0.0).ceil();
            let vis_bottom = table_screen_bottom.min(v.height).floor();
            let grip_h = (vis_bottom - vis_top).max(0.0);
            if grip_h > 0.0 {
                for c_hit in block
                    .body
                    .table_cells
                    .iter()
                    .filter(|c| c.row_id == first_row_id)
                {
                    let base_edge_x = v.column_x + block.x + c_hit.rect.right() - scroll_x;
                    let active_drag = cell
                        .col_resize_drag
                        .as_ref()
                        .filter(|d| d.column_id == c_hit.column_id);
                    let edge_x = match active_drag {
                        Some(d) => base_edge_x + (d.preview_width - d.start_width),
                        None => base_edge_x,
                    };
                    if edge_x < v.column_x + block.x
                        || edge_x > v.column_x + block.x + block.body.width
                    {
                        continue;
                    }
                    let col_id = c_hit.column_id.clone();
                    let col_w = c_hit.rect.w;
                    let is_dragging = active_drag.is_some();
                    let snap_id = SharedString::from(format!("overlay.table_col_resize.{col_id}"));
                    let brand = palette.brand;
                    let guide_color = if is_dragging {
                        brand
                    } else {
                        ui::transparent_black()
                    };
                    layer = layer.child(
                        div()
                            .id(SharedString::from(format!("tbl-col-resize-{col_id}")))
                            .absolute()
                            .left(px((edge_x - 4.0).round()))
                            .top(px(vis_top))
                            .w(px(8.0))
                            .h(px(grip_h))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(ui::CursorStyle::ResizeLeftRight)
                            .hover(move |s| s.bg(brand.opacity(0.22)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    if let Some(cell) = this.table_cell.as_mut() {
                                        cell.col_resize_drag = Some(TableColResizeDrag {
                                            column_id: col_id.clone(),
                                            start_screen_x: f32::from(ev.position.x),
                                            start_width: col_w,
                                            preview_width: col_w,
                                        });
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .w(px(8.0))
                                    .h(px(grip_h))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .snapshot(snap_id, Some("root.canvas"))
                                    .child(div().w(px(2.0)).h(px(grip_h)).bg(guide_color)),
                            ),
                    );
                }
            }
        }

        layer = layer.child(self.build_desktop_table_toolbar(bar_x, screen_y, palette, cx));
        if let Some(axis_menu) = cell.axis_menu {
            layer = layer.child(self.build_table_axis_menu(
                axis_menu,
                bar_x + bar_w - 180.0,
                screen_y + bar_h + 6.0,
                v.height,
                viewport_width,
                palette,
                cx,
            ));
        }
        let _ = table_right;
        Some(layer.into_any_element())
    }

    /// Mount the floating desktop table toolbar when editing a table cell inside an Edgeless Note.
    pub(crate) fn render_edgeless_table_toolbar(
        &self,
        layout: &FlowLayout,
        transform: Option<OverlayScreenTransform>,
        palette: &Palette,
        cx: &mut ui::Context<Self>,
    ) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if self.table_is_readonly() || self.database_record_sheet.is_some() {
            return out;
        }
        let Some(cell) = self.table_cell.as_ref() else {
            return out;
        };
        let Some(block) = layout.block(&cell.block_id) else {
            return out;
        };
        let Some(t) = transform else {
            return out;
        };
        let (_, table_bottom) = block
            .body
            .table_cells
            .iter()
            .fold((0.0_f32, 0.0_f32), |(max_r, max_b), c| {
                (max_r.max(c.rect.right()), max_b.max(c.rect.bottom()))
            });
        let world = FlowRect::new(block.x, block.y, block.body.width, table_bottom.max(40.0));
        let screen = t.rect_to_screen(&world);
        let bar_w = 436.0;
        let bar_h = 32.0;
        let x = screen
            .x
            .clamp(8.0, (self.window_size.0 - bar_w - 8.0).max(8.0))
            .round();
        let y = (screen.bottom() + 8.0)
            .clamp(
                TOPBAR_HEIGHT + 8.0,
                (self.window_size.1 - bar_h - 8.0).max(TOPBAR_HEIGHT + 8.0),
            )
            .round();
        out.push(self.build_desktop_table_toolbar(x, y, palette, cx));
        if let Some(axis_menu) = cell.axis_menu {
            out.push(self.build_table_axis_menu(
                axis_menu,
                x + bar_w - 180.0,
                y + bar_h + 6.0,
                self.window_size.1,
                self.window_size.0,
                palette,
                cx,
            ));
        }
        out
    }

    fn build_desktop_table_toolbar(
        &self,
        bar_x: f32,
        screen_y: f32,
        palette: &Palette,
        cx: &mut ui::Context<Self>,
    ) -> AnyElement {
        let hover = palette.hover;
        let btn =
            |id: &'static str,
             snap_suffix: &'static str,
             label: &'static str,
             on_click: fn(&mut Self, &mut Window, &mut ui::Context<Self>) -> bool| {
                div()
                    .id(id)
                    .h(px(24.0))
                    .px(px(6.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(palette.text_primary)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, win, cx| {
                        let _ = on_click(this, win, cx);
                    }))
                    .snapshot(
                        SharedString::from(format!("overlay.table_toolbar.{snap_suffix}")),
                        Some("overlay.table_toolbar"),
                    )
                    .snapshot_text(label)
                    .child(label)
            };
        let menu_btn = |id: &'static str,
                        snap_suffix: &'static str,
                        label: &'static str,
                        kind: TableAxisMenu| {
            let active = self
                .table_cell
                .as_ref()
                .is_some_and(|c| c.axis_menu == Some(kind));
            let ink = palette.text_secondary;
            div()
                .id(id)
                .h(px(24.0))
                .px(px(6.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(3.0))
                .cursor_pointer()
                .when(active, |el| el.bg(hover))
                .hover(move |s| s.bg(hover))
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.text_primary)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(cell) = this.table_cell.as_mut() {
                        cell.axis_menu = if cell.axis_menu == Some(kind) {
                            None
                        } else {
                            Some(kind)
                        };
                    }
                    cx.notify();
                }))
                .snapshot(
                    SharedString::from(format!("overlay.table_toolbar.{snap_suffix}")),
                    Some("overlay.table_toolbar"),
                )
                .snapshot_text(label)
                .child(label)
                .child(
                    ui::canvas(
                        |_, _, _| (),
                        move |bounds, (), window, cx| {
                            crate::theme::IconPaint::named("MoreHorizontalIcon")
                                .paint(bounds, ink, window, cx);
                        },
                    )
                    .w(px(12.0))
                    .h(px(12.0)),
                )
        };

        div()
            .id("table-toolbar")
            .absolute()
            .left(px(bar_x))
            .top(px(screen_y))
            .h(px(32.0))
            .px(px(4.0))
            .rounded(px(8.0))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .shadow(
                palette
                    .theme
                    .shadows("--affine-overlay-panel-shadow")
                    .into(),
            )
            .flex()
            .items_center()
            .gap(px(2.0))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .snapshot("overlay.table_toolbar", Some("root.canvas"))
            .child(btn(
                "tbl-add-row-before",
                "add_row_before",
                "+↑ Row",
                Self::table_insert_row_before,
            ))
            .child(btn(
                "tbl-add-row",
                "add_row",
                "+ Row",
                Self::table_insert_row_after,
            ))
            .child(btn(
                "tbl-del-row",
                "del_row",
                "- Row",
                Self::table_delete_focused_row,
            ))
            .child(btn(
                "tbl-add-col-before",
                "add_col_before",
                "+← Col",
                Self::table_insert_column_before,
            ))
            .child(btn(
                "tbl-add-col",
                "add_col",
                "+ Col",
                Self::table_insert_column_after,
            ))
            .child(btn(
                "tbl-del-col",
                "del_col",
                "- Col",
                Self::table_delete_focused_column,
            ))
            .child(menu_btn(
                "tbl-row-menu",
                "row_menu",
                "Row",
                TableAxisMenu::Row,
            ))
            .child(menu_btn(
                "tbl-col-menu",
                "col_menu",
                "Col",
                TableAxisMenu::Column,
            ))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn build_table_axis_menu(
        &self,
        axis: TableAxisMenu,
        x: f32,
        y: f32,
        viewport_h: f32,
        viewport_w: f32,
        palette: &Palette,
        cx: &mut ui::Context<Self>,
    ) -> AnyElement {
        let is_row = axis == TableAxisMenu::Row;
        let menu_w = 188.0;
        let menu_h = 172.0;
        let left = x.clamp(8.0, (viewport_w - menu_w - 8.0).max(8.0)).round();
        let top = y.clamp(8.0, (viewport_h - menu_h - 8.0).max(8.0)).round();
        let hover = palette.hover;
        let mut swatches = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(6.0))
            .py(px(4.0));
        for (name, css_var, hex) in TABLE_BG_SWATCHES {
            swatches = swatches.child(
                div()
                    .id(SharedString::from(format!("tbl-bg-{name}")))
                    .w(px(24.0))
                    .h(px(24.0))
                    .rounded(px(4.0))
                    .bg(ui::rgb(hex))
                    .border_1()
                    .border_color(palette.border)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, win, cx| {
                        let _ = this.table_set_axis_background(is_row, css_var, win, cx);
                    }))
                    .snapshot(
                        SharedString::from(format!(
                            "overlay.table_toolbar.axis_menu.bg_{}",
                            name.to_lowercase()
                        )),
                        Some("overlay.table_toolbar.axis_menu"),
                    )
                    .snapshot_text(name),
            );
        }
        let action_row =
            |id: &'static str,
             snap: &'static str,
             label: &'static str,
             danger: bool,
             f: Box<dyn Fn(&mut Self, &mut Window, &mut ui::Context<Self>)>| {
                div()
                    .id(id)
                    .w_full()
                    .h(px(26.0))
                    .px(px(8.0))
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .text_size(px(12.0))
                    .text_color(if danger {
                        ui::rgb(0xeb4335).into()
                    } else {
                        palette.text_primary
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, win, cx| f(this, win, cx)))
                    .snapshot(
                        SharedString::from(format!("overlay.table_toolbar.axis_menu.{snap}")),
                        Some("overlay.table_toolbar.axis_menu"),
                    )
                    .snapshot_text(label)
                    .child(label)
            };
        let move_earlier_label = if is_row { "Move Up" } else { "Move Left" };
        let move_later_label = if is_row { "Move Down" } else { "Move Right" };
        let clear_label = if is_row { "Clear Row" } else { "Clear Column" };
        let delete_label = if is_row {
            "Delete Row"
        } else {
            "Delete Column"
        };

        div()
            .id("table-axis-menu")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(menu_w))
            .p(px(4.0))
            .rounded(px(8.0))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .shadow(
                palette
                    .theme
                    .shadows("--affine-overlay-panel-shadow")
                    .into(),
            )
            .flex()
            .flex_col()
            .gap(px(2.0))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if let Some(cell) = this.table_cell.as_mut()
                    && cell.axis_menu.take().is_some()
                {
                    cx.notify();
                }
            }))
            .snapshot(
                "overlay.table_toolbar.axis_menu",
                Some("overlay.table_toolbar"),
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(2.0))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(palette.text_secondary)
                    .child(if is_row {
                        "Row background"
                    } else {
                        "Column background"
                    }),
            )
            .child(swatches)
            .child(action_row(
                "tbl-axis-earlier",
                "move_earlier",
                move_earlier_label,
                false,
                Box::new(move |this, win, cx| {
                    let _ = this.table_move_axis(is_row, true, win, cx);
                }),
            ))
            .child(action_row(
                "tbl-axis-later",
                "move_later",
                move_later_label,
                false,
                Box::new(move |this, win, cx| {
                    let _ = this.table_move_axis(is_row, false, win, cx);
                }),
            ))
            .child(action_row(
                "tbl-axis-clear",
                "clear",
                clear_label,
                false,
                Box::new(move |this, win, cx| {
                    let _ = this.table_clear_axis(is_row, win, cx);
                }),
            ))
            .child(action_row(
                "tbl-axis-delete",
                "delete",
                delete_label,
                true,
                Box::new(move |this, win, cx| {
                    if is_row {
                        let _ = this.table_delete_focused_row(win, cx);
                    } else {
                        let _ = this.table_delete_focused_column(win, cx);
                    }
                }),
            ))
            .into_any_element()
    }

    fn build_touch_table_toolbar(
        &self,
        v: PageViewport,
        viewport_width: f32,
        palette: &Palette,
        cx: &mut ui::Context<Self>,
    ) -> AnyElement {
        let hover = palette.hover;
        let slot_h = super::KEYBOARD_TOOLBAR_HEIGHT;
        let bar_w = viewport_width.max(240.0).floor();
        let screen_y = (v.height - self.ime_insets.last_bottom - slot_h)
            .max(8.0)
            .floor();
        let btn =
            |id: &'static str,
             snap_suffix: &'static str,
             label: &'static str,
             on_click: fn(&mut Self, &mut Window, &mut ui::Context<Self>) -> bool| {
                div()
                    .id(id)
                    .min_w(px(44.0))
                    .h(px(44.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(palette.text_primary)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, win, cx| {
                        let _ = on_click(this, win, cx);
                    }))
                    .snapshot(
                        SharedString::from(format!("overlay.table_toolbar.{snap_suffix}")),
                        Some("overlay.table_toolbar"),
                    )
                    .snapshot_text(label)
                    .child(label)
            };
        let more_btn = div()
            .id("tbl-more")
            .min_w(px(44.0))
            .h(px(44.0))
            .px(px(8.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, win, cx| {
                this.finish_inline_targets(
                    super::InlineTargetEnd::CommitPreedit,
                    Some(win),
                    Some(cx),
                );
                cx.notify();
            }))
            .snapshot("overlay.table_toolbar.more", Some("overlay.table_toolbar"))
            .snapshot_text("More")
            .child({
                let ink = palette.text_secondary;
                ui::canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        crate::theme::IconPaint::named("MoreHorizontalIcon")
                            .paint(bounds, ink, window, cx);
                    },
                )
                .w(px(16.0))
                .h(px(16.0))
            });
        div()
            .id("table-toolbar")
            .absolute()
            .left(px(0.0))
            .top(px(screen_y))
            .w(px(bar_w))
            .h(px(slot_h))
            .px(px(8.0))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .snapshot("overlay.table_toolbar", Some("root.canvas"))
            .child(btn(
                "tbl-add-row",
                "add_row",
                "+ Row",
                Self::table_insert_row_after,
            ))
            .child(btn(
                "tbl-del-row",
                "del_row",
                "- Row",
                Self::table_delete_focused_row,
            ))
            .child(btn(
                "tbl-add-col",
                "add_col",
                "+ Col",
                Self::table_insert_column_after,
            ))
            .child(btn(
                "tbl-del-col",
                "del_col",
                "- Col",
                Self::table_delete_focused_column,
            ))
            .child(more_btn)
            .into_any_element()
    }
}
