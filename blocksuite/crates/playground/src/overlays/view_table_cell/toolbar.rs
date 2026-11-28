//! Table row/column action bar (`overlay.table_toolbar`):
//! desktop floating bar beside/below the table, and mobile single-slot bottom bar
//! (`+ Row`, `- Row`, `+ Col`, `- Col`, `[⋯]` More).

use ui::{Window, div, prelude::*, px};

use crate::{
    PlaygroundView,
    block_flow::{FlowLayout, PageViewport},
    theme::Palette,
};

impl PlaygroundView {
    /// Row/column action bar for a focused `affine:table` block.
    /// On desktop, floats beside or below the table. On mobile/touch, docks cleanly into the
    /// single exclusive viewport bottom context slot (`52pt` height, 4 keys + `[⋯]` More) so
    /// focusing a table cell never jumps document layout height or stacks with `KeyboardToolbar`.
    pub(crate) fn render_table_toolbar(
        &self,
        layout: &FlowLayout,
        v: PageViewport,
        viewport_width: f32,
        palette: &Palette,
        cx: &mut ui::Context<Self>,
    ) -> Option<ui::AnyElement> {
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
        let hover = palette.hover;
        let btn =
            |id: &'static str,
             snap_suffix: &'static str,
             label: &'static str,
             btn_min_w: f32,
             btn_h: f32,
             on_click: fn(&mut Self, &mut Window, &mut ui::Context<Self>) -> bool| {
                div()
                    .id(id)
                    .min_w(px(btn_min_w))
                    .h(px(btn_h))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .text_size(px(if touch { 12.0 } else { 11.0 }))
                    .font_weight(ui::FontWeight::MEDIUM)
                    .text_color(palette.text_primary)
                    .on_mouse_down(ui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, win, cx| {
                        let _ = on_click(this, win, cx);
                    }))
                    .snapshot(
                        ui::SharedString::from(format!("overlay.table_toolbar.{snap_suffix}")),
                        Some("overlay.table_toolbar"),
                    )
                    .snapshot_text(label)
                    .child(label)
            };

        if touch {
            let slot_h = super::KEYBOARD_TOOLBAR_HEIGHT;
            let bar_w = viewport_width.max(240.0).floor();
            let screen_y = (v.height - self.ime_insets.last_bottom - slot_h)
                .max(8.0)
                .floor();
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
                .text_size(px(14.0))
                .font_weight(ui::FontWeight::SEMIBOLD)
                .text_color(palette.text_secondary)
                .on_mouse_down(ui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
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
            return Some(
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
                    .on_mouse_down(ui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .snapshot("overlay.table_toolbar", Some("root.canvas"))
                    .child(btn(
                        "tbl-add-row",
                        "add_row",
                        "+ Row",
                        44.0,
                        44.0,
                        Self::table_insert_row_after,
                    ))
                    .child(btn(
                        "tbl-del-row",
                        "del_row",
                        "- Row",
                        44.0,
                        44.0,
                        Self::table_delete_focused_row,
                    ))
                    .child(btn(
                        "tbl-add-col",
                        "add_col",
                        "+ Col",
                        44.0,
                        44.0,
                        Self::table_insert_column_after,
                    ))
                    .child(btn(
                        "tbl-del-col",
                        "del_col",
                        "- Col",
                        44.0,
                        44.0,
                        Self::table_delete_focused_column,
                    ))
                    .child(more_btn)
                    .into_any_element(),
            );
        }

        let btn_h = 24.0;
        let btn_min_w = 0.0;
        let bar_h = 32.0;
        let bar_w = 216.0;
        let (table_right, table_bottom) = block
            .body
            .table_cells
            .iter()
            .fold((0.0_f32, 0.0_f32), |(max_r, max_b), c| {
                (max_r.max(c.rect.right()), max_b.max(c.rect.bottom()))
            });
        let side_x = v.column_x + block.x + table_right + 10.0;
        let (raw_bar_x, raw_y) =
            if table_right > 0.0 && side_x + bar_w <= v.column_x + block.body.width + 24.0 {
                (side_x, block.y)
            } else {
                let below_y = if table_bottom > 0.0 {
                    block.y + table_bottom + 8.0
                } else {
                    block.y + block.body.height - bar_h - 6.0
                };
                let bar_x = (v.column_x + block.x + block.body.width - bar_w)
                    .max(v.column_x + block.x + 10.0);
                let viewport_bottom_slot = v.scroll_y + v.height - bar_h - 8.0;
                if below_y <= viewport_bottom_slot {
                    (bar_x, below_y)
                } else {
                    let min_in_table = block.y.max(v.scroll_y + 8.0);
                    let mut docked = viewport_bottom_slot.max(min_in_table);
                    if cell_bottom > docked - 4.0 && cell_top - bar_h - 6.0 >= min_in_table {
                        docked = cell_top - bar_h - 6.0;
                    }
                    (bar_x, docked)
                }
            };
        let max_x = (viewport_width - bar_w - 8.0).max(8.0);
        let bar_x = raw_bar_x.clamp(8.0, max_x);
        let max_y = (v.height - bar_h - 8.0).max(8.0);
        let screen_y = (raw_y - v.scroll_y).clamp(8.0, max_y).round();
        Some(
            div()
                .id("table-toolbar")
                .absolute()
                .left(px(bar_x.round()))
                .top(px(screen_y))
                .h(px(bar_h))
                .px(px(4.0))
                .rounded(px(8.0))
                .bg(palette.panel)
                .border_1()
                .border_color(palette.border)
                .flex()
                .items_center()
                .gap(px(4.0))
                .on_mouse_down(ui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .snapshot("overlay.table_toolbar", Some("root.canvas"))
                .child(btn(
                    "tbl-add-row",
                    "add_row",
                    "+ Row",
                    btn_min_w,
                    btn_h,
                    Self::table_insert_row_after,
                ))
                .child(btn(
                    "tbl-del-row",
                    "del_row",
                    "- Row",
                    btn_min_w,
                    btn_h,
                    Self::table_delete_focused_row,
                ))
                .child(btn(
                    "tbl-add-col",
                    "add_col",
                    "+ Col",
                    btn_min_w,
                    btn_h,
                    Self::table_insert_column_after,
                ))
                .child(btn(
                    "tbl-del-col",
                    "del_col",
                    "- Col",
                    btn_min_w,
                    btn_h,
                    Self::table_delete_focused_column,
                ))
                .into_any_element(),
        )
    }
}
