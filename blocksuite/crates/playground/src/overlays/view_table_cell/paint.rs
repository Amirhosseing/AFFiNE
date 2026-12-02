//! Table cell preedit snapshot patching, focus/caret/selection painting, axis previews, and the
//! Active Note table controls.

use blocksuite_playground_doc::{
    read::{BlockContent, TableCell},
    session::split_delta,
};
use ui::{div, prelude::*, px};
use y_octo::{TextDeltaOp, TextInsert};

use super::TablePaintFrame;
use crate::{
    PlaygroundView,
    block_flow::{FlowLayout, FlowRect, PAGE_SURFACE_ID, PageViewport},
    theme::Palette,
};

struct LazyInputDisplay<'a>(&'a blocksuite_editor::inline_input::Utf16ImeBuffer);

impl std::fmt::Display for LazyInputDisplay<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0.preedit.is_some() {
            true => f.write_str(&self.0.display_text()),
            false => f.write_str(&self.0.text),
        }
    }
}

impl PlaygroundView {
    pub(super) fn table_axis_preview(
        &self,
        block: &crate::block_flow::FlowBlock,
        viewport: PageViewport,
        width: f32,
        palette: &Palette,
    ) -> Option<ui::AnyElement> {
        let height = viewport.height;
        self.table_axis_preview_in(
            block,
            TablePaintFrame::Page(viewport),
            width,
            height,
            palette,
        )
    }

    /// Axis highlight and add/trim preview of `block`, clipped to the `width` × `height` layer.
    pub(super) fn table_axis_preview_in(
        &self,
        block: &crate::block_flow::FlowBlock,
        frame: TablePaintFrame,
        width: f32,
        height: f32,
        palette: &Palette,
    ) -> Option<ui::AnyElement> {
        use blocksuite_editor::overlays::TableAxisMenu;

        let drag = self
            .overlays
            .table_hover
            .add_drag
            .as_ref()
            .filter(|d| d.moved && d.block_id == block.block_id);
        let axis = self
            .table_cell
            .as_ref()
            .filter(|c| c.block_id == block.block_id)
            .and_then(|c| c.axis_menu.map(|axis| (c, axis)));
        if drag.is_none() && axis.is_none() {
            return None;
        }
        let cells = &block.body.table_cells;
        let scroll_x = (!cells.is_empty()).then(|| self.overlays.code_scroll_x(&block.block_id))?;
        let dashed =
            axis.is_none() && drag.is_some_and(|d| d.preview_rows >= 0 && d.preview_cols >= 0);
        let body = frame.map(FlowRect::new(block.x, block.y, block.body.width, 0.0));
        let (left, right) = (
            body.x.max(0.0),
            if dashed {
                width
            } else {
                width.min(body.right())
            },
        );
        if left >= right || height <= 0.0 {
            return None;
        }
        let (origin, bounds) = ((block.x - scroll_x, block.y), (left, right, height));
        let mut rects = Vec::new();
        let mut preview_kind: u8 = 0;
        if let Some((cell, axis)) = axis {
            for hit in cells.iter().filter(|h| match axis {
                TableAxisMenu::Row => h.row_id == cell.row_id,
                TableAxisMenu::Column => h.column_id == cell.column_id,
            }) {
                rects.extend(clip_rect(frame, origin, bounds, hit.rect));
            }
        } else if let Some(drag) = drag {
            let (rows, cols) = (drag.preview_rows, drag.preview_cols);
            if rows < 0 || cols < 0 {
                preview_kind = 1;
                let BlockContent::Table(t) =
                    &self.snapshot.as_ref()?.block(&block.block_id)?.content
                else {
                    return None;
                };
                let tr = &t.rows[t.rows.len().saturating_sub(rows.unsigned_abs())..];
                let tc = &t.columns[t.columns.len().saturating_sub(cols.unsigned_abs())..];
                for c in cells.iter().filter(|c| {
                    tr.iter().any(|r| r.row_id == c.row_id)
                        || tc.iter().any(|k| k.column_id == c.column_id)
                }) {
                    rects.extend(clip_rect(frame, origin, bounds, c.rect));
                }
            } else {
                preview_kind = 2;
                let rtl = self.active_overlay_target()?.1.direction == ui::Direction::Rtl;
                collect_grow_preview_rects(
                    cells, rows, cols, rtl, frame, origin, bounds, &mut rects,
                );
            }
        }
        let first = rects.first()?;
        let (x, y, r, b) = rects.iter().fold(
            (first.x, first.y, first.right(), first.bottom()),
            |(x, y, r, b), c| (x.min(c.x), y.min(c.y), r.max(c.right()), b.max(c.bottom())),
        );
        let (ink, ew, style) = (
            palette.brand,
            if dashed { 1.0 } else { 0.0 },
            if dashed {
                ui::BorderStyle::Dashed
            } else {
                ui::BorderStyle::Solid
            },
        );
        let box_el = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(r - x))
            .h(px(b - y));
        let box_el = match preview_kind {
            0 => box_el.snapshot("overlay.table_toolbar.axis_selection", Some("root.canvas")),
            1 => box_el.snapshot("overlay.table_hover.trim_preview", Some("root.canvas")),
            _ => box_el.snapshot("overlay.table_hover.grow_preview", Some("root.canvas")),
        };
        Some(
            box_el
                .child(
                    ui::canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            for cell in &rects {
                                window.paint_quad(ui::quad(
                                    cell.translated(-x, -y).bounds(bounds.origin),
                                    ui::Corners::all(px(0.0)),
                                    ink.opacity(0.12),
                                    ui::Edges::all(px(ew)),
                                    ink.opacity(0.6),
                                    style,
                                ));
                            }
                        },
                    )
                    .size_full(),
                )
                .into_any_element(),
        )
    }

    /// Mount the axis menu when editing a table cell inside an Edgeless Note.
    pub(crate) fn render_edgeless_table_toolbar(
        &self,
        layout: &FlowLayout,
        transform: Option<blocksuite_editor::overlays::OverlayScreenTransform>,
        palette: &Palette,
        cx: &mut ui::Context<Self>,
    ) -> Vec<ui::AnyElement> {
        let blocked = self.table_is_readonly()
            || self.database_record_sheet.is_some()
            || self.active_note_touch_table_bar(self.window_size.0);
        let (Some(cell), Some(t)) = (
            (!blocked).then_some(self.table_cell.as_ref()).flatten(),
            transform,
        ) else {
            return Vec::new();
        };
        let Some(axis_menu) = cell.axis_menu else {
            return Vec::new();
        };
        let Some(block) = layout.block(&cell.block_id) else {
            return Vec::new();
        };
        let screen = t.rect_to_screen(&FlowRect::new(block.x, block.y, block.body.width, 40.0));
        let (dx, dy) = self.view_window_offset();
        vec![self.build_table_axis_menu(
            axis_menu,
            screen.x - dx,
            (screen.y - dy + 8.0).max(self.topbar_height() + 8.0),
            self.window_size.1,
            self.window_size.0,
            palette,
            cx,
        )]
    }

    /// Whether the edited Note shows the touch table bar of the Page in place of the desktop
    /// table controls and the canvas toolbar: a writable table cell is focused on a touch host
    /// or in a viewport narrower than 600 px.
    pub(crate) fn active_note_touch_table_bar(&self, viewport_width: f32) -> bool {
        (self.is_touch_host() || viewport_width < 600.0)
            && self.table_cell.is_some()
            && !self.table_is_readonly()
            && self.database_record_sheet.is_none()
            && self.active_note_table_target().is_some()
    }

    /// Focus ring, selection, caret, axis preview, add bars with corner, column resize
    /// dividers, and axis pills of the table being edited inside an Edgeless Active Note, all
    /// mapped through `frame` (controls keep their screen size at every zoom).
    pub(crate) fn active_note_table_elements(
        &self,
        layout: &FlowLayout,
        frame: TablePaintFrame,
        palette: &Palette,
        caret_alpha: f32,
        cx: &mut ui::Context<Self>,
    ) -> Vec<ui::AnyElement> {
        use blocksuite_editor::overlays::{
            TableAddDrag, TableAddDragKind, TableAxisMenu, TableColResizeDrag,
        };
        use ui::{CursorStyle, MouseButton, MouseDownEvent, SharedString};

        let mut out = self.table_cell_paint(layout, frame, palette, caret_alpha);
        let Some((width, height)) = frame.extent() else {
            return out;
        };
        let cell = self.table_cell.as_ref();
        let block_id = self
            .overlays
            .table_hover
            .add_drag
            .as_ref()
            .map(|d| d.block_id.as_str())
            .or_else(|| cell.map(|c| c.block_id.as_str()));
        let Some(block) = block_id.and_then(|id| layout.block(id)) else {
            return out;
        };
        let block_id = block.block_id.as_str();
        out.extend(self.table_axis_preview_in(block, frame, width, height, palette));
        if self.table_is_readonly() || block.body.table_cells.is_empty() {
            return out;
        }
        if self.active_note_touch_table_bar(width) {
            let v = PageViewport {
                column_x: 0.0,
                height,
                scroll_y: 0.0,
            };
            out.push(self.build_touch_table_toolbar(v, width, palette, cx));
            return out;
        }
        let scroll_x = self.overlays.code_scroll_x(block_id);
        let cells = &block.body.table_cells;
        let (l, t, r, b) = cells.iter().fold(
            (f32::INFINITY, f32::INFINITY, f32::MIN, f32::MIN),
            |(l, t, r, b), c| {
                (
                    l.min(c.rect.x),
                    t.min(c.rect.y),
                    r.max(c.rect.right()),
                    b.max(c.rect.bottom()),
                )
            },
        );
        let at = |x: f32, y: f32, w: f32, h: f32| {
            div()
                .absolute()
                .left(px(x.round()))
                .top(px(y.round()))
                .w(px(w))
                .h(px(h))
        };
        let table = frame.map(FlowRect::new(
            block.x + l - scroll_x,
            block.y + t,
            r - l,
            b - t,
        ));
        let scale = match frame {
            TablePaintFrame::Note { transform, .. } => transform.scale,
            TablePaintFrame::Page(_) => 1.0,
        };
        let blue = palette
            .theme
            .css_var("--affine-v2-table-indicator-activated")
            .unwrap_or(palette.brand);

        // Column resize dividers on the first row's right borders.
        let first_row = cells[0].row_id.clone();
        for hit in cells.iter().filter(|c| c.row_id == first_row) {
            let drag = cell
                .and_then(|c| c.col_resize_drag.as_ref())
                .filter(|d| d.column_id == hit.column_id);
            let shift = drag.map_or(0.0, |d| (d.preview_width - d.start_width) * scale);
            let edge = frame
                .map(FlowRect::new(
                    block.x + hit.rect.right() - scroll_x,
                    block.y,
                    0.0,
                    0.0,
                ))
                .x
                + shift;
            let (bid, rid, col_id, col_w) = (
                block_id.to_string(),
                first_row.clone(),
                hit.column_id.clone(),
                hit.rect.w,
            );
            out.push(
                at(edge - 2.5, table.y, 5.0, table.h)
                    .id(SharedString::from(format!("an-tbl-col-resize-{col_id}")))
                    .flex()
                    .justify_center()
                    .cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, win, cx| {
                            cx.stop_propagation();
                            if this.table_cell.as_ref().is_none_or(|c| c.block_id != bid) {
                                let (b, r, c) = (bid.clone(), rid.clone(), col_id.clone());
                                this.focus_table_cell(b, r, c, None, win, cx);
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
                            .w(px(2.0))
                            .h(px(table.h))
                            .when(drag.is_some(), |d| d.bg(blue))
                            .snapshot(
                                format_args!("overlay.table_col_resize.{}", hit.column_id),
                                Some("root.canvas"),
                            ),
                    )
                    .into_any_element(),
            );
        }

        // Add bars: right (columns), bottom (rows), and the corner (both).
        let bar_bg = palette
            .theme
            .css_var("--affine-v2-table-indicator-hover")
            .unwrap_or(palette.hover);
        for (kind, rect, dom_id, snap_suffix, cursor) in [
            (
                TableAddDragKind::Column,
                FlowRect::new(table.right() + 2.0, table.y, 16.0, table.h),
                "an-tbl-add-col",
                "add_col",
                CursorStyle::ResizeLeftRight,
            ),
            (
                TableAddDragKind::Row,
                FlowRect::new(table.x, table.bottom() + 2.0, table.w, 16.0),
                "an-tbl-add-row",
                "add_row",
                CursorStyle::ResizeUpDown,
            ),
            (
                TableAddDragKind::Both,
                FlowRect::new(table.right() + 2.0, table.bottom() + 2.0, 16.0, 16.0),
                "an-tbl-add-corner",
                "add_corner",
                CursorStyle::ResizeUpLeftDownRight,
            ),
        ] {
            if rect.right() > width || rect.bottom() > height {
                continue;
            }
            let bid = block_id.to_string();
            let (rows, cols) = match kind {
                TableAddDragKind::Row => (1, 0),
                TableAddDragKind::Column => (0, 1),
                TableAddDragKind::Both => (1, 1),
            };
            out.push(
                at(rect.x, rect.y, rect.w, rect.h)
                    .id(dom_id)
                    .rounded(px(4.0))
                    .bg(bar_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(cursor)
                    .text_size(px(12.0))
                    .text_color(palette.text_secondary)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.overlays.table_hover.add_drag = Some(TableAddDrag {
                                block_id: bid.clone(),
                                kind,
                                start_screen: (f32::from(ev.position.x), f32::from(ev.position.y)),
                                preview_rows: rows,
                                preview_cols: cols,
                                moved: false,
                            });
                            cx.notify();
                        }),
                    )
                    .snapshot(
                        format_args!("overlay.table_hover.{snap_suffix}"),
                        Some("root.canvas"),
                    )
                    .snapshot_text("+")
                    .child("+")
                    .into_any_element(),
            );
        }

        // Three-dot axis pills beside the focused cell's column and row.
        let Some(cell) = cell.filter(|c| c.block_id == block_id) else {
            return out;
        };
        let Some(hit) = cells
            .iter()
            .find(|c| c.row_id == cell.row_id && c.column_id == cell.column_id)
        else {
            return out;
        };
        let focus = frame.map(hit.rect.translated(block.x - scroll_x, block.y));
        for (axis, rect, dom_id, snap_suffix) in [
            (
                TableAxisMenu::Column,
                FlowRect::new(focus.x + focus.w * 0.5 - 14.0, table.y - 18.0, 28.0, 16.0),
                "an-tbl-col-pill",
                "col_pill",
            ),
            (
                TableAxisMenu::Row,
                FlowRect::new(table.x - 18.0, focus.y + focus.h * 0.5 - 14.0, 16.0, 28.0),
                "an-tbl-row-pill",
                "row_pill",
            ),
        ] {
            let (bid, rid, cid) = (
                block_id.to_string(),
                cell.row_id.clone(),
                cell.column_id.clone(),
            );
            let dot = || {
                div()
                    .w(px(3.0))
                    .h(px(3.0))
                    .rounded(px(1.5))
                    .bg(palette.icon)
            };
            out.push(
                at(rect.x, rect.y, rect.w, rect.h)
                    .id(dom_id)
                    .rounded(px(8.0))
                    .bg(palette.panel)
                    .border_1()
                    .border_color(palette.border)
                    .flex()
                    .when(axis == TableAxisMenu::Row, |d| d.flex_col())
                    .items_center()
                    .justify_center()
                    .gap(px(2.5))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, win, cx| {
                        let (b, r, c) = (bid.clone(), rid.clone(), cid.clone());
                        this.open_table_axis_menu_for(b, r, c, axis, win, cx);
                    }))
                    .snapshot(
                        format_args!("overlay.table_hover.{snap_suffix}"),
                        Some("root.canvas"),
                    )
                    .child(dot())
                    .child(dot())
                    .child(dot())
                    .into_any_element(),
            );
        }
        out
    }

    /// Splice any active table cell IME preedit into a cloned snapshot using `split_delta` so
    /// all existing formatting marks (bold, code, link, chips) left and right of the preedit
    /// stay 100% intact.
    pub(crate) fn apply_table_cell_preedit_to_snapshot(
        &self,
        snapshot: &mut blocksuite_playground_doc::read::PageSnapshot,
    ) -> bool {
        let (Some(cell), Some(root)) = (self.table_cell.as_ref(), snapshot.root.as_mut()) else {
            return false;
        };
        let Some(pre) = cell.input.preedit.as_ref() else {
            return false;
        };
        let display = cell.input.display_text();
        let ids = (
            cell.block_id.as_str(),
            cell.row_id.as_str(),
            cell.column_id.as_str(),
        );
        let text_edit = (&pre.replacement, pre.text.as_str(), display.as_str());
        fn patch_node(
            node: &mut blocksuite_playground_doc::read::BlockNode,
            ids: (&str, &str, &str),
            edit: (&std::ops::Range<usize>, &str, &str),
        ) -> bool {
            if node.id != ids.0 {
                return node.children.iter_mut().any(|c| patch_node(c, ids, edit));
            }
            let BlockContent::Table(table) = &mut node.content else {
                return false;
            };
            let entry = table
                .cells
                .entry((ids.1.to_string(), ids.2.to_string()))
                .or_insert_with(|| TableCell {
                    text: blocksuite_playground_doc::read::RichText::default(),
                });
            let (rep, pre_text, display) = edit;
            let op = |s: &str| TextDeltaOp::Insert {
                insert: TextInsert::Text(s.to_string()),
                format: None,
            };
            let delta = if let Ok((mut before, rest)) =
                split_delta(&entry.text.delta, rep.start as u64)
                && let Ok((_, after)) =
                    split_delta(&rest, (rep.end.saturating_sub(rep.start)) as u64)
            {
                if !pre_text.is_empty() {
                    before.push(op(pre_text));
                }
                before.extend(after);
                before
            } else if display.is_empty() {
                Vec::new()
            } else {
                vec![op(display)]
            };
            entry.text = blocksuite_playground_doc::read::RichText {
                plain: display.to_string(),
                delta,
            };
            true
        }
        patch_node(root, ids, text_edit)
    }

    /// In-place visual elements for a focused table cell: 1.5px brand focus border,
    /// selection highlight band, IME preedit underline, and live caret (shifted by any
    /// horizontal table scroll and clipped to the table viewport width).
    pub(crate) fn table_cell_selection_elements(
        &self,
        layout: &FlowLayout,
        v: PageViewport,
        palette: &Palette,
        caret_alpha: f32,
    ) -> Vec<ui::AnyElement> {
        self.table_cell_paint(layout, TablePaintFrame::Page(v), palette, caret_alpha)
    }

    fn table_cell_paint(
        &self,
        layout: &FlowLayout,
        frame: TablePaintFrame,
        palette: &Palette,
        caret_alpha: f32,
    ) -> Vec<ui::AnyElement> {
        let mut out = Vec::new();
        let (Some(cell), Some(block)) = (
            self.table_cell.as_ref(),
            self.table_cell
                .as_ref()
                .and_then(|c| layout.block(&c.block_id)),
        ) else {
            return out;
        };
        let Some((bx, by, hit)) =
            Self::find_table_cell_hit(layout, &cell.block_id, &cell.row_id, &cell.column_id)
        else {
            return out;
        };
        let scroll_x = self.overlays.code_scroll_x(&cell.block_id);
        let vis_left = bx;
        let vis_right = bx + block.body.width;
        let clip_x = |r: FlowRect| -> Option<FlowRect> {
            let left = r.x.max(vis_left);
            let right = r.right().min(vis_right);
            (right > left).then(|| FlowRect::new(left, r.y, right - left, r.h))
        };
        let mk = |m: FlowRect| {
            div()
                .absolute()
                .left(px(m.x))
                .top(px(m.y))
                .w(px(m.w))
                .h(px(m.h))
        };
        let place = |r: FlowRect| mk(frame.map(r));
        let line = |r: FlowRect, h: f32| {
            let mut m = frame.map(r);
            m.y = m.bottom() - h;
            m.h = h;
            mk(m)
        };

        let cell_world = hit.rect.translated(bx - scroll_x, by);
        if !frame.intersects(&cell_world) {
            return out;
        }
        if let Some(clipped) = clip_x(cell_world) {
            let mut ring = place(clipped).border(px(1.5)).border_color(palette.brand);
            if frame.fully_visible(&clipped) {
                ring = ring
                    .snapshot("page.table_cell_focus", Some(PAGE_SURFACE_ID))
                    .snapshot_focused(true)
                    .snapshot_text(format_args!("{}", LazyInputDisplay(&cell.input)));
            }
            out.push(ring.into_any_element());
        }

        let lh = hit.text.line_height();
        let ox = bx + hit.text_origin.0 - scroll_x;
        let oy = by + hit.text_origin.1;
        let (sel, reversed) = cell.input.shown_selection();
        let marked = cell.input.marked_range();

        if let Some(marked) = &marked {
            for (line_idx, a, b) in hit.text.selection_spans(marked.start, marked.end) {
                if let Some(clipped) = clip_x(FlowRect::new(
                    ox + a,
                    oy + line_idx as f32 * lh,
                    (b - a).max(1.0),
                    lh,
                )) {
                    out.push(
                        line(clipped, 1.0)
                            .bg(palette.text_secondary)
                            .into_any_element(),
                    );
                }
            }
        }
        if !sel.is_empty() {
            let mut first = marked.is_none();
            for (line_idx, a, b) in hit.text.selection_spans(sel.start, sel.end) {
                let Some(c) = clip_x(FlowRect::new(
                    ox + a,
                    oy + line_idx as f32 * lh,
                    (b - a).max(1.0),
                    lh,
                )) else {
                    continue;
                };
                if marked.is_some() {
                    out.push(place(c).bg(palette.brand.opacity(0.18)).into_any_element());
                    out.push(line(c, 2.0).bg(palette.brand).into_any_element());
                } else {
                    let mut d = place(c).bg(palette.brand.opacity(0.22));
                    if frame.fully_visible(&c) && std::mem::take(&mut first) {
                        d = d.snapshot("page.selection", Some(PAGE_SURFACE_ID));
                    }
                    out.push(d.into_any_element());
                }
            }
        }

        let caret_u16 = if reversed { sel.start } else { sel.end };
        let (cx_local, line_idx) = hit.text.caret(caret_u16);
        let caret_rect = FlowRect::new(ox + cx_local, oy + line_idx as f32 * lh, 1.5, lh);
        if frame.intersects(&caret_rect)
            && caret_rect.right() > vis_left
            && caret_rect.x < vis_right
        {
            let mut caret_el = place(caret_rect)
                .w(px(1.5))
                .bg(palette.brand.opacity(caret_alpha));
            if frame.fully_visible(&caret_rect) {
                caret_el = caret_el.snapshot("page.table_cell_caret", Some(PAGE_SURFACE_ID));
            }
            out.push(caret_el.into_any_element());
        }
        out
    }
}

fn clip_rect(
    frame: TablePaintFrame,
    origin: (f32, f32),
    bounds: (f32, f32, f32),
    rect: FlowRect,
) -> Option<FlowRect> {
    let m = frame.map(rect.translated(origin.0, origin.1));
    let (x, y) = (m.x.max(bounds.0), m.y.max(0.0));
    let (w, h) = (m.right().min(bounds.1) - x, m.bottom().min(bounds.2) - y);
    (w > 0.0 && h > 0.0).then(|| FlowRect::new(x, y, w, h))
}

#[allow(clippy::too_many_arguments)]
fn collect_grow_preview_rects(
    cells: &[crate::block_flow::TableCellHit],
    rows: isize,
    cols: isize,
    rtl: bool,
    frame: TablePaintFrame,
    origin: (f32, f32),
    bounds: (f32, f32, f32),
    rects: &mut Vec<FlowRect>,
) {
    let (Some(first), Some(last)) = (cells.first(), cells.last()) else {
        return;
    };
    let vis = |r: FlowRect| {
        let m = frame.map(r.translated(origin.0, origin.1));
        m.right() > bounds.0 && m.x < bounds.1 && m.bottom() > 0.0 && m.y < bounds.2
    };
    let added_w = cols as f32 * 120.0;
    let (offset, start) = (
        if rtl { added_w } else { 0.0 },
        if rtl { first.rect.x } else { last.rect.right() },
    );
    let existing_h = (last.rect.bottom() - first.rect.y).max(0.0);
    let vis_cols: Vec<f32> = (0..cols)
        .filter(|_| existing_h > 0.0)
        .map(|c| start + c as f32 * 120.0)
        .filter(|&x| vis(FlowRect::new(x, first.rect.y, 120.0, existing_h)))
        .collect();
    let first_cols = cells
        .iter()
        .take_while(|c| c.row_id == first.row_id)
        .count();
    let push = |out: &mut Vec<FlowRect>, r| out.extend(clip_rect(frame, origin, bounds, r));
    if !vis_cols.is_empty() {
        let uniform = first_cols > 0 && cells.len().is_multiple_of(first_cols);
        let vis_rows: Vec<(f32, f32)> = cells
            .iter()
            .step_by(if uniform { first_cols } else { 1 })
            .filter(|c| {
                (uniform || c.column_id == first.column_id)
                    && vis(FlowRect::new(start, c.rect.y, added_w, c.rect.h))
            })
            .map(|c| (c.rect.y, c.rect.h))
            .collect();
        rects.reserve(vis_cols.len() * vis_rows.len());
        for &x in &vis_cols {
            for &(y, h) in &vis_rows {
                push(rects, FlowRect::new(x, y, 120.0, h));
            }
        }
    }
    if rows <= 0 {
        return;
    }
    let (added_top, added_h) = (last.rect.bottom(), rows as f32 * 36.0);
    let cols_xy: Vec<(f32, f32)> = cells[..first_cols]
        .iter()
        .map(|c| (c.rect.x + offset, c.rect.w))
        .chain((0..cols).map(|c| (start + c as f32 * 120.0, 120.0)))
        .filter(|&(x, w)| vis(FlowRect::new(x, added_top, w, added_h)))
        .collect();
    if cols_xy.is_empty() {
        return;
    }
    let (min_x, max_r) = cols_xy
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(mn, mx), &(x, w)| {
            (mn.min(x), mx.max(x + w))
        });
    rects.reserve(cols_xy.len() * rows as usize);
    for row in 0..rows {
        let y = added_top + row as f32 * 36.0;
        if vis(FlowRect::new(min_x, y, (max_r - min_x).max(0.0), 36.0)) {
            for &(x, w) in &cols_xy {
                push(rects, FlowRect::new(x, y, w, 36.0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block_flow::TableCellHit;
    use blocksuite_editor::{
        block_flow::{FlowTextLayout, InlineAlign, InlineBaseline, InlineStyle, layout_inline},
        overlays::OverlayScreenTransform,
        theme::FONT_SANS,
    };
    use std::rc::Rc;
    use ui::{AppContext, Application, HeadlessPlatform, WindowOptions};

    fn make_cells(rows: usize, cols: usize) -> Vec<TableCellHit> {
        let platform = HeadlessPlatform::new(1280, 800, 1.0);
        let app = Application::with_platform(platform).run_embedded(|_| {});
        let win = app
            .update(|cx| {
                cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| ui::EmptyView))
            })
            .expect("open window");
        let empty_text = app.update(|cx| {
            win.update(cx, |_, window, _| {
                let style = InlineStyle::new(FONT_SANS, 14.0, 400.0, ui::black());
                FlowTextLayout::Plain(Rc::new(layout_inline(
                    "",
                    &style,
                    100.0,
                    20.0,
                    InlineBaseline::At(15.0),
                    InlineAlign::Left,
                    window,
                )))
            })
            .expect("window")
        });
        let mut out = Vec::with_capacity(rows * cols);
        for r in 0..rows {
            for c in 0..cols {
                out.push(TableCellHit {
                    row_id: format!("r{r}"),
                    column_id: format!("c{c}"),
                    rect: FlowRect::new(c as f32 * 100.0, r as f32 * 36.0, 100.0, 36.0),
                    text_origin: (0.0, 0.0),
                    text: empty_text.clone(),
                });
            }
        }
        out
    }

    fn reference_grow_preview(
        cells: &[TableCellHit],
        first: &TableCellHit,
        last: &TableCellHit,
        rows: isize,
        cols: isize,
        rtl: bool,
        frame: TablePaintFrame,
        origin: (f32, f32),
        left: f32,
        right: f32,
        height: f32,
    ) -> Vec<FlowRect> {
        let mut out = Vec::new();
        let offset = if rtl { cols as f32 * 120.0 } else { 0.0 };
        let start = if rtl { first.rect.x } else { last.rect.right() };
        for col in 0..cols {
            let x = start + col as f32 * 120.0;
            for c in cells.iter().filter(|c| c.column_id == first.column_id) {
                out.push(FlowRect::new(x, c.rect.y, 120.0, c.rect.h));
            }
        }
        if rows > 0 {
            let mut columns: Vec<(f32, f32)> = cells
                .iter()
                .take_while(|c| c.row_id == first.row_id)
                .map(|c| (c.rect.x + offset, c.rect.w))
                .collect();
            for col in 0..cols {
                columns.push((start + col as f32 * 120.0, 120.0));
            }
            for row in 0..rows {
                let y = last.rect.bottom() + row as f32 * 36.0;
                for &(x, w) in &columns {
                    out.push(FlowRect::new(x, y, w, 36.0));
                }
            }
        }
        out.into_iter()
            .filter_map(|r| clip_rect(frame, origin, (left, right, height), r))
            .collect()
    }

    #[test]
    fn grow_preview_clipped_matches_reference_across_frames() {
        struct Case {
            name: &'static str,
            rows: isize,
            cols: isize,
            rtl: bool,
            origin: (f32, f32),
            left: f32,
            right: f32,
            height: f32,
            frame: TablePaintFrame,
        }
        let cells = make_cells(40, 4);
        let first = cells.first().expect("first");
        let last = cells.last().expect("last");
        let cases = [
            Case {
                name: "ltr_page_scrolled",
                rows: 3,
                cols: 5,
                rtl: false,
                origin: (-80.0, 20.0),
                left: 50.0,
                right: 760.0,
                height: 620.0,
                frame: TablePaintFrame::Page(PageViewport {
                    column_x: 40.0,
                    scroll_y: 420.0,
                    height: 620.0,
                }),
            },
            Case {
                name: "rtl_page_scrolled",
                rows: 2,
                cols: 4,
                rtl: true,
                origin: (-40.0, 10.0),
                left: 0.0,
                right: 900.0,
                height: 500.0,
                frame: TablePaintFrame::Page(PageViewport {
                    column_x: 20.0,
                    scroll_y: 300.0,
                    height: 500.0,
                }),
            },
            Case {
                name: "rotated_active_note",
                rows: 4,
                cols: 3,
                rtl: false,
                origin: (10.0, 15.0),
                left: 20.0,
                right: 880.0,
                height: 700.0,
                frame: TablePaintFrame::Note {
                    transform: OverlayScreenTransform {
                        origin: (60.0, 80.0),
                        pivot: (300.0, 400.0),
                        scale: 1.25,
                        rotate_deg: 17.5,
                    },
                    vp_origin: (10.0, 15.0),
                    width: 880.0,
                    height: 700.0,
                },
            },
        ];
        for c in cases {
            let mut got = Vec::new();
            collect_grow_preview_rects(
                &cells,
                c.rows,
                c.cols,
                c.rtl,
                c.frame,
                c.origin,
                (c.left, c.right, c.height),
                &mut got,
            );
            let want = reference_grow_preview(
                &cells, first, last, c.rows, c.cols, c.rtl, c.frame, c.origin, c.left, c.right,
                c.height,
            );
            assert_eq!(got, want, "case {} mismatch", c.name);
        }
    }
}
