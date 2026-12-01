//! Simple Table (`affine:table`) desktop hover affordances (16 px add-column/add-row bars and
//! corner drag-to-add, 28 × 16 / 16 × 28 three-dot axis pills, 5 px `ew-resize` column dividers,
//! and axis action menus) plus mobile touch table toolbar.

use ui::{
    AnyElement, CursorStyle, FontWeight, MouseButton, MouseDownEvent, SharedString, Window, div,
    prelude::*, px,
};

use crate::{
    PlaygroundView,
    block_flow::{FlowLayout, FlowRect, PageViewport},
    overlays::{
        OverlayScreenTransform, TOOLBAR_CHROME_BORDER, TOOLBAR_CHROME_RADIUS, TOOLBAR_MENU_MIN_W,
        TOOLBAR_MENU_PADDING, TOOLBAR_MENU_ROW_H, TableAddDrag, TableAddDragKind, TableAxisMenu,
        TableColResizeDrag, chrome_border_color, chrome_error_bg, chrome_error_fg, chrome_panel_bg,
        menu_horizontal_separator,
    },
    theme::{Palette, TYPOGRAPHY},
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
    /// Hover-revealed add bars, 28 × 16 / 16 × 28 three-dot axis pills, 5 px `ew-resize`
    /// column dividers, and axis action menu for `affine:table` in Page mode.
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
        let touch = self.is_touch_host() || viewport_width < 600.0;
        if touch {
            let cell = self.table_cell.as_ref()?;
            let (_, by, hit) =
                Self::find_table_cell_hit(layout, &cell.block_id, &cell.row_id, &cell.column_id)?;
            let cell_top = by + hit.rect.y;
            let cell_bottom = cell_top + hit.rect.h;
            if cell_bottom < v.scroll_y || cell_top > v.scroll_y + v.height {
                return None;
            }
            return Some(self.build_touch_table_toolbar(v, viewport_width, palette, cx));
        }

        let focused_cell = self.table_cell.as_ref();
        let active_block_id = focused_cell.map(|c| c.block_id.as_str()).or(self
            .overlays
            .table_hover
            .block_id
            .as_deref())?;
        let block = layout.block(active_block_id)?;
        if block.body.table_cells.is_empty() {
            return None;
        }

        let scroll_x = self.overlays.code_scroll_x(active_block_id);
        let (min_x, min_y, max_r, max_b) = block.body.table_cells.iter().fold(
            (f32::INFINITY, f32::INFINITY, 0.0_f32, 0.0_f32),
            |(lx, ty, mr, mb), c| {
                (
                    lx.min(c.rect.x),
                    ty.min(c.rect.y),
                    mr.max(c.rect.right()),
                    mb.max(c.rect.bottom()),
                )
            },
        );
        if !min_x.is_finite() || !min_y.is_finite() {
            return None;
        }
        let table_screen_left = (v.column_x + block.x + min_x - scroll_x).round();
        let table_screen_right = (v.column_x + block.x + max_r - scroll_x)
            .min(v.column_x + block.x + block.body.width)
            .round();
        let table_screen_top = (block.y + min_y - v.scroll_y).round();
        let table_screen_bottom = (block.y + max_b - v.scroll_y).round();
        if table_screen_bottom < 0.0 || table_screen_top > v.height {
            return None;
        }
        let vis_top = table_screen_top.max(0.0).ceil();
        let vis_bottom = table_screen_bottom.min(v.height).floor();
        let table_vis_h = (vis_bottom - vis_top).max(0.0);
        let table_vis_w = (table_screen_right - table_screen_left).max(0.0);

        let now_ms = self.now_ms(cx);
        let fade = if focused_cell.is_some() {
            1.0_f32
        } else {
            ((now_ms - self.overlays.table_hover.hover_since_ms) / 200.0).clamp(0.15, 1.0) as f32
        };

        let mut layer = div().absolute().inset_0();

        // 1. 5 px `ew-resize` column-width resize handles centered on each column's right border.
        if let Some(first_row_id) = block.body.table_cells.first().map(|c| c.row_id.as_str())
            && table_vis_h > 0.0
        {
            let active_blue = palette
                .theme
                .css_var("--affine-v2-table-indicator-activated")
                .unwrap_or(palette.brand);
            for c_hit in block
                .body
                .table_cells
                .iter()
                .filter(|c| c.row_id == first_row_id)
            {
                let base_edge_x = v.column_x + block.x + c_hit.rect.right() - scroll_x;
                let active_drag = focused_cell
                    .and_then(|c| c.col_resize_drag.as_ref())
                    .filter(|d| d.column_id == c_hit.column_id);
                let edge_x = match active_drag {
                    Some(d) => base_edge_x + (d.preview_width - d.start_width),
                    None => base_edge_x,
                };
                if edge_x < v.column_x + block.x || edge_x > v.column_x + block.x + block.body.width
                {
                    continue;
                }
                let bid = active_block_id.to_string();
                let rid = first_row_id.to_string();
                let col_id = c_hit.column_id.clone();
                let col_w = c_hit.rect.w;
                let is_dragging = active_drag.is_some();
                let snap_id = SharedString::from(format!("overlay.table_col_resize.{col_id}"));
                let guide_color = if is_dragging {
                    active_blue
                } else {
                    ui::transparent_black()
                };
                layer = layer.child(
                    div()
                        .id(SharedString::from(format!("tbl-col-resize-{col_id}")))
                        .absolute()
                        .left(px((edge_x - 2.5).round()))
                        .top(px(vis_top))
                        .w(px(5.0))
                        .h(px(table_vis_h))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::ResizeLeftRight)
                        .hover(move |s| s.bg(active_blue.opacity(0.35)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &MouseDownEvent, win, cx| {
                                cx.stop_propagation();
                                if this.table_cell.as_ref().is_none_or(|c| c.block_id != bid) {
                                    this.focus_table_cell(
                                        bid.clone(),
                                        rid.clone(),
                                        col_id.clone(),
                                        None,
                                        win,
                                        cx,
                                    );
                                }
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
                                .w(px(5.0))
                                .h(px(table_vis_h))
                                .flex()
                                .items_center()
                                .justify_center()
                                .snapshot(snap_id, Some("root.canvas"))
                                .child(div().w(px(2.0)).h(px(table_vis_h)).bg(guide_color)),
                        ),
                );
            }
        }

        // 2. Hover-revealed 16 px add-column bar (right), add-row bar (bottom), and 16 × 16 corner.
        let bar_idle = palette
            .theme
            .css_var("--affine-v2-table-indicator-hover")
            .unwrap_or(palette.hover);
        let bar_hover = palette
            .theme
            .css_var("--affine-v2-table-indicator-drag")
            .unwrap_or(palette.border);
        let plus_ink = palette.text_secondary;
        let bid_owned = active_block_id.to_string();

        let make_add_bar = |id: &'static str,
                            snap: &'static str,
                            rect: FlowRect,
                            cursor: CursorStyle,
                            kind: TableAddDragKind,
                            cx: &mut ui::Context<Self>| {
            let bid = bid_owned.clone();
            let (init_r, init_c) = match kind {
                TableAddDragKind::Row => (1, 0),
                TableAddDragKind::Column => (0, 1),
                TableAddDragKind::Both => (1, 1),
            };
            div()
                .id(id)
                .absolute()
                .left(px(rect.x))
                .top(px(rect.y))
                .w(px(rect.w))
                .h(px(rect.h))
                .rounded(px(4.0))
                .bg(bar_idle)
                .opacity(fade)
                .flex()
                .items_center()
                .justify_center()
                .cursor(cursor)
                .hover(move |s| s.bg(bar_hover))
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(plus_ink)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.overlays.table_hover.add_drag = Some(TableAddDrag {
                            block_id: bid.clone(),
                            kind,
                            start_screen: (f32::from(ev.position.x), f32::from(ev.position.y)),
                            preview_rows: init_r,
                            preview_cols: init_c,
                            moved: false,
                        });
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .w(px(rect.w))
                        .h(px(rect.h))
                        .flex()
                        .items_center()
                        .justify_center()
                        .snapshot(snap, Some("root.canvas"))
                        .snapshot_text("+")
                        .child("+"),
                )
        };

        if table_vis_h > 0.0 && table_screen_right + 18.0 <= viewport_width {
            layer = layer.child(make_add_bar(
                "tbl-hover-add-col",
                "overlay.table_hover.add_col",
                FlowRect::new(table_screen_right + 2.0, vis_top, 16.0, table_vis_h),
                CursorStyle::ResizeLeftRight,
                TableAddDragKind::Column,
                cx,
            ));
        }
        if table_vis_w > 0.0 && table_screen_bottom + 18.0 <= v.height {
            layer = layer.child(make_add_bar(
                "tbl-hover-add-row",
                "overlay.table_hover.add_row",
                FlowRect::new(
                    table_screen_left,
                    table_screen_bottom + 2.0,
                    table_vis_w,
                    16.0,
                ),
                CursorStyle::ResizeUpDown,
                TableAddDragKind::Row,
                cx,
            ));
        }
        if table_screen_right + 18.0 <= viewport_width && table_screen_bottom + 18.0 <= v.height {
            layer = layer.child(make_add_bar(
                "tbl-hover-add-corner",
                "overlay.table_hover.add_corner",
                FlowRect::new(
                    table_screen_right + 2.0,
                    table_screen_bottom + 2.0,
                    16.0,
                    16.0,
                ),
                CursorStyle::ResizeUpLeftDownRight,
                TableAddDragKind::Both,
                cx,
            ));
        }

        // Live drag-to-add N×M count badge.
        if let Some(drag) = self.overlays.table_hover.add_drag.as_ref()
            && drag.block_id == active_block_id
            && drag.moved
            && drag.preview_rows + drag.preview_cols > 0
        {
            let tip = match drag.kind {
                TableAddDragKind::Row => format!("+{} row", drag.preview_rows),
                TableAddDragKind::Column => format!("+{} col", drag.preview_cols),
                TableAddDragKind::Both => format!("{}×{}", drag.preview_rows, drag.preview_cols),
            };
            let tip_bg = palette
                .theme
                .css_var("--affine-tooltip")
                .unwrap_or(palette.text_primary);
            let tip_fg = palette
                .theme
                .css_var("--affine-pure-white")
                .unwrap_or(palette.panel);
            layer = layer.child(
                div()
                    .id("tbl-add-drag-tip")
                    .absolute()
                    .left(px((table_screen_right + 22.0).min(viewport_width - 72.0)))
                    .top(px((table_screen_bottom + 2.0).min(v.height - 28.0)))
                    .h(px(22.0))
                    .px(px(6.0))
                    .rounded(px(4.0))
                    .bg(tip_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(TYPOGRAPHY.font_xs_px))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tip_fg)
                    .snapshot("overlay.table_hover.drag_tip", Some("root.canvas"))
                    .snapshot_text(tip.clone())
                    .child(tip),
            );
        }

        // 3. Top 28 × 16 column pill & Left 16 × 28 row pill with three 3 px dots.
        let target_row_id = focused_cell
            .map(|c| c.row_id.as_str())
            .or(self.overlays.table_hover.row_id.as_deref())
            .or_else(|| block.body.table_cells.first().map(|c| c.row_id.as_str()));
        let target_col_id = focused_cell
            .map(|c| c.column_id.as_str())
            .or(self.overlays.table_hover.column_id.as_deref())
            .or_else(|| block.body.table_cells.first().map(|c| c.column_id.as_str()));

        let dot_color = palette
            .theme
            .css_var("--affine-v2-table-indicator-pointerDefault")
            .unwrap_or(palette.icon);
        let pill_bg = chrome_panel_bg(palette);
        let pill_border = chrome_border_color(palette);
        let pill_shadow = palette.theme.shadows("--affine-button-shadow");
        let mut col_pill_anchor = FlowRect::new(table_screen_left, table_screen_top, 28.0, 16.0);
        let mut row_pill_anchor = FlowRect::new(table_screen_left, table_screen_top, 16.0, 28.0);

        if let (Some(rid), Some(cid)) = (target_row_id, target_col_id)
            && let Some(cell_hit) = block
                .body
                .table_cells
                .iter()
                .find(|c| c.row_id == rid && c.column_id == cid)
        {
            let col_cx = v.column_x + block.x + cell_hit.rect.x + cell_hit.rect.w * 0.5 - scroll_x;
            let col_x = (col_cx - 14.0)
                .clamp(4.0, (viewport_width - 32.0).max(4.0))
                .round();
            let col_y = (table_screen_top - 18.0).max(4.0).round();
            col_pill_anchor = FlowRect::new(col_x, col_y, 28.0, 16.0);

            let (bid_c, rid_c, cid_c) = (bid_owned.clone(), rid.to_string(), cid.to_string());
            layer = layer.child(
                div()
                    .id("tbl-col-pill")
                    .absolute()
                    .left(px(col_x))
                    .top(px(col_y))
                    .w(px(28.0))
                    .h(px(16.0))
                    .rounded(px(8.0))
                    .bg(pill_bg)
                    .border(px(TOOLBAR_CHROME_BORDER))
                    .border_color(pill_border)
                    .shadow(pill_shadow.clone().into())
                    .opacity(fade)
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(2.5))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, win, cx| {
                        this.open_table_axis_menu_for(
                            bid_c.clone(),
                            rid_c.clone(),
                            cid_c.clone(),
                            TableAxisMenu::Column,
                            win,
                            cx,
                        );
                    }))
                    .child(
                        div()
                            .w(px(28.0))
                            .h(px(16.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(2.5))
                            .snapshot("overlay.table_hover.col_pill", Some("root.canvas"))
                            .child(div().w(px(3.0)).h(px(3.0)).rounded(px(1.5)).bg(dot_color))
                            .child(div().w(px(3.0)).h(px(3.0)).rounded(px(1.5)).bg(dot_color))
                            .child(div().w(px(3.0)).h(px(3.0)).rounded(px(1.5)).bg(dot_color)),
                    ),
            );

            let row_cy = block.y + cell_hit.rect.y + cell_hit.rect.h * 0.5 - v.scroll_y;
            let row_x = (table_screen_left - 18.0).max(4.0).round();
            let row_y = (row_cy - 14.0)
                .clamp(4.0, (v.height - 32.0).max(4.0))
                .round();
            row_pill_anchor = FlowRect::new(row_x, row_y, 16.0, 28.0);

            let (bid_r, rid_r, cid_r) = (bid_owned, rid.to_string(), cid.to_string());
            layer = layer.child(
                div()
                    .id("tbl-row-pill")
                    .absolute()
                    .left(px(row_x))
                    .top(px(row_y))
                    .w(px(16.0))
                    .h(px(28.0))
                    .rounded(px(8.0))
                    .bg(pill_bg)
                    .border(px(TOOLBAR_CHROME_BORDER))
                    .border_color(pill_border)
                    .shadow(pill_shadow.clone().into())
                    .opacity(fade)
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, win, cx| {
                        this.open_table_axis_menu_for(
                            bid_r.clone(),
                            rid_r.clone(),
                            cid_r.clone(),
                            TableAxisMenu::Row,
                            win,
                            cx,
                        );
                    }))
                    .child(
                        div()
                            .w(px(16.0))
                            .h(px(28.0))
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(2.5))
                            .snapshot("overlay.table_hover.row_pill", Some("root.canvas"))
                            .child(div().w(px(3.0)).h(px(3.0)).rounded(px(1.5)).bg(dot_color))
                            .child(div().w(px(3.0)).h(px(3.0)).rounded(px(1.5)).bg(dot_color))
                            .child(div().w(px(3.0)).h(px(3.0)).rounded(px(1.5)).bg(dot_color)),
                    ),
            );
        }

        if let Some(axis_menu) = focused_cell.and_then(|c| c.axis_menu) {
            let (ax, ay) = match axis_menu {
                TableAxisMenu::Column => (col_pill_anchor.x, col_pill_anchor.bottom() + 4.0),
                TableAxisMenu::Row => (row_pill_anchor.right() + 4.0, row_pill_anchor.y),
            };
            layer = layer.child(self.build_table_axis_menu(
                axis_menu,
                ax,
                ay,
                v.height,
                viewport_width,
                palette,
                cx,
            ));
        }
        Some(layer.into_any_element())
    }

    fn open_table_axis_menu_for(
        &mut self,
        block_id: String,
        row_id: String,
        column_id: String,
        kind: TableAxisMenu,
        window: &mut Window,
        cx: &mut ui::Context<Self>,
    ) {
        let same_cell = self.table_cell.as_ref().is_some_and(|c| {
            c.block_id == block_id && c.row_id == row_id && c.column_id == column_id
        });
        if !same_cell {
            self.focus_table_cell(block_id, row_id, column_id, None, window, cx);
        }
        if let Some(cell) = self.table_cell.as_mut() {
            cell.axis_menu = if same_cell && cell.axis_menu == Some(kind) {
                None
            } else {
                Some(kind)
            };
        }
        cx.notify();
    }

    /// Mount the axis menu when editing a table cell inside an Edgeless Note.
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
        let Some(axis_menu) = cell.axis_menu else {
            return out;
        };
        let Some(block) = layout.block(&cell.block_id) else {
            return out;
        };
        let Some(t) = transform else {
            return out;
        };
        let screen = t.rect_to_screen(&FlowRect::new(block.x, block.y, block.body.width, 40.0));
        out.push(self.build_table_axis_menu(
            axis_menu,
            screen.x,
            (screen.y + 8.0).max(self.topbar_height() + 8.0),
            self.window_size.1,
            self.window_size.0,
            palette,
            cx,
        ));
        out
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_table_axis_menu(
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
        let menu_w = TOOLBAR_MENU_MIN_W.max(196.0);
        let menu_h = 264.0;
        let left = x.clamp(8.0, (viewport_w - menu_w - 8.0).max(8.0)).round();
        let top = y.clamp(8.0, (viewport_h - menu_h - 8.0).max(8.0)).round();
        let hover = palette.hover;
        let err_bg = chrome_error_bg(palette);
        let err_fg = chrome_error_fg(palette);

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
                    .flex_none()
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
             destructive: bool,
             f: Box<dyn Fn(&mut Self, &mut Window, &mut ui::Context<Self>)>| {
                let h_bg = if destructive { err_bg } else { hover };
                let h_fg = if destructive {
                    err_fg
                } else {
                    palette.text_primary
                };
                div()
                    .id(id)
                    .w_full()
                    .h(px(TOOLBAR_MENU_ROW_H))
                    .px(px(8.0))
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .text_size(px(TYPOGRAPHY.font_sm_px))
                    .text_color(palette.text_primary)
                    .hover(move |s| s.bg(h_bg).text_color(h_fg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, win, cx| f(this, win, cx)))
                    .snapshot(
                        SharedString::from(format!("overlay.table_toolbar.axis_menu.{snap}")),
                        Some("overlay.table_toolbar.axis_menu"),
                    )
                    .snapshot_text(label)
                    .child(label)
            };

        div()
            .id("table-axis-menu")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(menu_w))
            .p(px(TOOLBAR_MENU_PADDING))
            .rounded(px(TOOLBAR_CHROME_RADIUS))
            .bg(chrome_panel_bg(palette))
            .border(px(TOOLBAR_CHROME_BORDER))
            .border_color(chrome_border_color(palette))
            .shadow(palette.theme.shadows("--affine-overlay-shadow").into())
            .flex()
            .flex_col()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if let Some(cell) = this.table_cell.as_mut()
                    && cell.axis_menu.take().is_some()
                {
                    cx.notify();
                }
            }))
            .snapshot("overlay.table_toolbar.axis_menu", Some("root.canvas"))
            .child(
                div()
                    .px(px(8.0))
                    .py(px(2.0))
                    .text_size(px(TYPOGRAPHY.font_xs_px))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(palette.text_secondary)
                    .child("Background color"),
            )
            .child(swatches)
            .child(menu_horizontal_separator(palette))
            .child(action_row(
                "tbl-axis-insert-before",
                "insert_before",
                if is_row {
                    "Insert Above"
                } else {
                    "Insert Left"
                },
                false,
                Box::new(move |this, win, cx| {
                    if is_row {
                        let _ = this.table_insert_row_before(win, cx);
                    } else {
                        let _ = this.table_insert_column_before(win, cx);
                    }
                }),
            ))
            .child(action_row(
                "tbl-axis-insert-after",
                "insert_after",
                if is_row {
                    "Insert Below"
                } else {
                    "Insert Right"
                },
                false,
                Box::new(move |this, win, cx| {
                    if is_row {
                        let _ = this.table_insert_row_after(win, cx);
                    } else {
                        let _ = this.table_insert_column_after(win, cx);
                    }
                }),
            ))
            .child(action_row(
                "tbl-axis-earlier",
                "move_earlier",
                if is_row { "Move Up" } else { "Move Left" },
                false,
                Box::new(move |this, win, cx| {
                    let _ = this.table_move_axis(is_row, true, win, cx);
                }),
            ))
            .child(action_row(
                "tbl-axis-later",
                "move_later",
                if is_row { "Move Down" } else { "Move Right" },
                false,
                Box::new(move |this, win, cx| {
                    let _ = this.table_move_axis(is_row, false, win, cx);
                }),
            ))
            .child(menu_horizontal_separator(palette))
            .child(action_row(
                "tbl-axis-clear",
                "clear",
                if is_row {
                    "Clear row contents"
                } else {
                    "Clear column contents"
                },
                false,
                Box::new(move |this, win, cx| {
                    let _ = this.table_clear_axis(is_row, win, cx);
                }),
            ))
            .child(action_row(
                "tbl-axis-delete",
                "delete",
                if is_row {
                    "Delete Row"
                } else {
                    "Delete Column"
                },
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
}
