//! Table cell preedit snapshot patching, hit-testing, IME bounds, and focus/caret/selection painting.

use std::ops::Range;

use blocksuite_playground_doc::{
    read::{BlockContent, TableCell},
    session::split_delta,
};
use ui::{Bounds, Pixels, Point, Window, div, prelude::*, px};
use y_octo::{TextDeltaOp, TextInsert};

use crate::{
    PlaygroundView,
    block_flow::{FlowLayout, FlowRect, PAGE_SURFACE_ID, PageViewport},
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
    pub(super) fn table_axis_swatches(
        &self,
        is_row: bool,
        palette: &Palette,
        cx: &ui::Context<Self>,
    ) -> ui::Div {
        use ui::{MouseButton, SharedString};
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
        swatches
    }

    pub(super) fn table_axis_preview(
        &self,
        block: &crate::block_flow::FlowBlock,
        viewport: PageViewport,
        width: f32,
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
        let first = cells.first()?;
        let ox = viewport.column_x + block.x - self.overlays.code_scroll_x(&block.block_id);
        let oy = block.y - viewport.scroll_y;
        let mut rects = Vec::new();
        let mut dashed = false;
        let mut id = "overlay.table_toolbar.axis_selection";
        if let Some((cell, axis)) = axis {
            rects.extend(
                cells
                    .iter()
                    .filter(|hit| match axis {
                        TableAxisMenu::Row => hit.row_id == cell.row_id,
                        TableAxisMenu::Column => hit.column_id == cell.column_id,
                    })
                    .map(|c| c.rect),
            );
        } else if let Some(drag) = drag {
            let rows = drag.preview_rows;
            let cols = drag.preview_cols;
            let last = cells.last()?;
            if rows < 0 || cols < 0 {
                id = "overlay.table_hover.trim_preview";
                let table = self.snapshot.as_ref()?.block(&block.block_id)?;
                let BlockContent::Table(table) = &table.content else {
                    return None;
                };
                let row_ids: std::collections::HashSet<_> = table
                    .rows
                    .iter()
                    .rev()
                    .take(rows.unsigned_abs())
                    .map(|r| &r.row_id)
                    .collect();
                let col_ids: std::collections::HashSet<_> = table
                    .columns
                    .iter()
                    .rev()
                    .take(cols.unsigned_abs())
                    .map(|c| &c.column_id)
                    .collect();
                rects.extend(
                    cells
                        .iter()
                        .filter(|c| row_ids.contains(&c.row_id) || col_ids.contains(&c.column_id))
                        .map(|c| c.rect),
                );
            } else {
                id = "overlay.table_hover.grow_preview";
                dashed = true;
                let rtl = self.flow_layout()?.direction == ui::Direction::Rtl;
                let added_width = cols as f32 * 120.0;
                let offset = if rtl { added_width } else { 0.0 };
                let start = if rtl { first.rect.x } else { last.rect.right() };
                let mut columns: Vec<_> = cells
                    .iter()
                    .take_while(|c| c.row_id == first.row_id)
                    .map(|c| (c.rect.x + offset, c.rect.w))
                    .collect();
                for col in 0..cols {
                    let x = start + col as f32 * 120.0;
                    columns.push((x, 120.0));
                    rects.extend(
                        cells
                            .iter()
                            .filter(|c| c.column_id == first.column_id)
                            .map(|c| FlowRect::new(x, c.rect.y, 120.0, c.rect.h)),
                    );
                }
                for row in 0..rows {
                    let y = last.rect.bottom() + row as f32 * 36.0;
                    rects.extend(columns.iter().map(|&(x, w)| FlowRect::new(x, y, w, 36.0)));
                }
            }
        }
        let left = (viewport.column_x + block.x).max(0.0);
        let right = if dashed {
            width
        } else {
            width.min(viewport.column_x + block.x + block.body.width)
        };
        rects.retain_mut(|r| {
            let x = (ox + r.x).max(left);
            let y = (oy + r.y).max(0.0);
            *r = FlowRect::new(
                x,
                y,
                (ox + r.right()).min(right) - x,
                (oy + r.bottom()).min(viewport.height) - y,
            );
            r.w > 0.0 && r.h > 0.0
        });
        let first = rects.first()?;
        let (x, y, r, b) = rects.iter().fold(
            (first.x, first.y, first.right(), first.bottom()),
            |(x, y, r, b), c| (x.min(c.x), y.min(c.y), r.max(c.right()), b.max(c.bottom())),
        );
        let ink = palette.brand;
        Some(
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(r - x))
                .h(px(b - y))
                .snapshot(id, Some("root.canvas"))
                .child(
                    ui::canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            for cell in &rects {
                                window.paint_quad(ui::quad(
                                    cell.translated(-x, -y).bounds(bounds.origin),
                                    ui::Corners::all(px(0.0)),
                                    ink.opacity(0.12),
                                    ui::Edges::all(px(if dashed { 1.0 } else { 0.0 })),
                                    ink.opacity(0.6),
                                    if dashed {
                                        ui::BorderStyle::Dashed
                                    } else {
                                        ui::BorderStyle::Solid
                                    },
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

    /// Splice any active table cell IME preedit into a cloned snapshot using `split_delta` so
    /// all existing formatting marks (bold, code, link, chips) left and right of the preedit
    /// stay 100% intact.
    pub(crate) fn apply_table_cell_preedit_to_snapshot(
        &self,
        snapshot: &mut blocksuite_playground_doc::read::PageSnapshot,
    ) -> bool {
        let Some(cell) = self.table_cell.as_ref() else {
            return false;
        };
        let Some(pre) = cell.input.preedit.as_ref() else {
            return false;
        };
        let Some(root) = snapshot.root.as_mut() else {
            return false;
        };
        let display = cell.input.display_text();
        let rep = pre.replacement.clone();
        let pre_text = pre.text.as_str();
        fn patch_node(
            node: &mut blocksuite_playground_doc::read::BlockNode,
            block_id: &str,
            row_id: &str,
            column_id: &str,
            rep: &Range<usize>,
            pre_text: &str,
            display: &str,
        ) -> bool {
            if node.id == block_id {
                if let BlockContent::Table(table) = &mut node.content {
                    let entry = table
                        .cells
                        .entry((row_id.to_string(), column_id.to_string()))
                        .or_insert_with(|| TableCell {
                            text: blocksuite_playground_doc::read::RichText::default(),
                        });
                    let delta = if let Ok((mut before, rest)) =
                        split_delta(&entry.text.delta, rep.start as u64)
                        && let Ok((_, after)) =
                            split_delta(&rest, (rep.end.saturating_sub(rep.start)) as u64)
                    {
                        if !pre_text.is_empty() {
                            before.push(TextDeltaOp::Insert {
                                insert: TextInsert::Text(pre_text.to_string()),
                                format: None,
                            });
                        }
                        before.extend(after);
                        before
                    } else if display.is_empty() {
                        Vec::new()
                    } else {
                        vec![TextDeltaOp::Insert {
                            insert: TextInsert::Text(display.to_string()),
                            format: None,
                        }]
                    };
                    entry.text = blocksuite_playground_doc::read::RichText {
                        plain: display.to_string(),
                        delta,
                    };
                    return true;
                }
                return false;
            }
            for child in &mut node.children {
                if patch_node(child, block_id, row_id, column_id, rep, pre_text, display) {
                    return true;
                }
            }
            false
        }
        patch_node(
            root,
            &cell.block_id,
            &cell.row_id,
            &cell.column_id,
            &rep,
            pre_text,
            &display,
        )
    }

    /// Map a screen-space pointer location to a UTF-16 offset inside the focused table cell,
    /// accounting for any horizontal scroll offset of a wide table.
    pub(crate) fn table_cell_character_index_for_point(
        &self,
        p: Point<Pixels>,
        w: &Window,
    ) -> Option<usize> {
        let cell = self.table_cell.as_ref()?;
        let layout = self.flow_layout()?;
        let (bx, by, hit) =
            Self::find_table_cell_hit(&layout, &cell.block_id, &cell.row_id, &cell.column_id)?;
        let scroll_x = self.overlays.code_scroll_x(&cell.block_id);
        let (origin, canvas_size) = self.canvas_rect(w);
        let geom = self.current_page_geometry(f32::from(canvas_size.width));
        let local_x = f32::from(p.x) - f32::from(origin.x) - geom.column_x - bx + scroll_x;
        let local_y = f32::from(p.y) - f32::from(origin.y) + self.scroll_y - by;
        hit.rect.contains(local_x, local_y).then(|| {
            hit.hit_text(local_x, local_y, &cell.input.display_text())
                .utf16_offset as usize
        })
    }

    /// Screen-space IME candidate bounds for the focused table cell, accounting for horizontal
    /// table scroll.
    pub(crate) fn table_cell_selection_bounds(
        &self,
        r: Range<usize>,
        layout: &FlowLayout,
        w: &Window,
    ) -> Vec<Bounds<Pixels>> {
        let Some((scroll_x, bx, by, hit)) = self.table_cell.as_ref().and_then(|cell| {
            let scroll_x = self.overlays.code_scroll_x(&cell.block_id);
            let (bx, by, hit) =
                Self::find_table_cell_hit(layout, &cell.block_id, &cell.row_id, &cell.column_id)?;
            Some((scroll_x, bx, by, hit))
        }) else {
            return Vec::new();
        };
        let (lh, ox, oy) = (
            hit.text.line_height(),
            bx + hit.text_origin.0 - scroll_x,
            by + hit.text_origin.1,
        );
        let mut rects: Vec<FlowRect> = hit
            .text
            .selection_spans(r.start, r.end)
            .into_iter()
            .map(|(line, a, b)| FlowRect::new(ox + a, oy + line as f32 * lh, (b - a).max(1.0), lh))
            .collect();
        if rects.is_empty() {
            let (cx, line) = hit.text.caret(r.start);
            rects.push(FlowRect::new(ox + cx, oy + line as f32 * lh, 1.5, lh));
        }
        rects.into_iter().map(|r| self.screen_rect(r, w)).collect()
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
        let mut out = Vec::new();
        let Some(cell) = self.table_cell.as_ref() else {
            return out;
        };
        let Some(block) = layout.block(&cell.block_id) else {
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

        let cell_world = hit.rect.translated(bx - scroll_x, by);
        if cell_world.bottom() < v.scroll_y || cell_world.y > v.scroll_y + v.height {
            return out;
        }
        if let Some(clipped) = clip_x(cell_world) {
            let mut ring = div()
                .absolute()
                .left(px(v.column_x + clipped.x))
                .top(px(clipped.y - v.scroll_y))
                .w(px(clipped.w))
                .h(px(clipped.h))
                .border(px(1.5))
                .border_color(palette.brand);
            if v.fully_visible(&clipped) {
                ring = ring
                    .snapshot("page.table_cell_focus", Some(PAGE_SURFACE_ID))
                    .snapshot_focused(true)
                    .snapshot_text(cell.input.display_text());
            }
            out.push(ring.into_any_element());
        }

        let lh = hit.text.line_height();
        let ox = bx + hit.text_origin.0 - scroll_x;
        let oy = by + hit.text_origin.1;
        let (sel, reversed) = cell.input.shown_selection();
        let marked = cell.input.marked_range();

        if let Some(marked) = &marked {
            for (line, a, b) in hit.text.selection_spans(marked.start, marked.end) {
                let y = oy + line as f32 * lh + lh - 1.0;
                if let Some(clipped) = clip_x(FlowRect::new(ox + a, y, (b - a).max(1.0), 1.0)) {
                    out.push(
                        div()
                            .absolute()
                            .left(px(v.column_x + clipped.x))
                            .top(px(clipped.y - v.scroll_y))
                            .w(px(clipped.w))
                            .h(px(1.0))
                            .bg(palette.text_secondary)
                            .into_any_element(),
                    );
                }
            }
            if !sel.is_empty() {
                for (line, a, b) in hit.text.selection_spans(sel.start, sel.end) {
                    let span = FlowRect::new(ox + a, oy + line as f32 * lh, (b - a).max(1.0), lh);
                    if let Some(c) = clip_x(span) {
                        out.push(
                            div()
                                .absolute()
                                .left(px(v.column_x + c.x))
                                .top(px(c.y - v.scroll_y))
                                .w(px(c.w))
                                .h(px(c.h))
                                .bg(palette.brand.opacity(0.18))
                                .into_any_element(),
                        );
                        out.push(
                            div()
                                .absolute()
                                .left(px(v.column_x + c.x))
                                .top(px(c.y + c.h - 2.0 - v.scroll_y))
                                .w(px(c.w))
                                .h(px(2.0))
                                .bg(palette.brand)
                                .into_any_element(),
                        );
                    }
                }
            }
        } else if !sel.is_empty() {
            let mut first = true;
            for (line, a, b) in hit.text.selection_spans(sel.start, sel.end) {
                let Some(r) = clip_x(FlowRect::new(
                    ox + a,
                    oy + line as f32 * lh,
                    (b - a).max(1.0),
                    lh,
                )) else {
                    continue;
                };
                let mut d = div()
                    .absolute()
                    .left(px(v.column_x + r.x))
                    .top(px(r.y - v.scroll_y))
                    .w(px(r.w))
                    .h(px(r.h))
                    .bg(palette.brand.opacity(0.22));
                if v.fully_visible(&r) && std::mem::take(&mut first) {
                    d = d.snapshot("page.selection", Some(PAGE_SURFACE_ID));
                }
                out.push(d.into_any_element());
            }
        }

        let caret_u16 = if reversed { sel.start } else { sel.end };
        let (cx_local, line) = hit.text.caret(caret_u16);
        let caret_rect = FlowRect::new(ox + cx_local, oy + line as f32 * lh, 1.5, lh);
        if caret_rect.bottom() >= v.scroll_y
            && caret_rect.y <= v.scroll_y + v.height
            && caret_rect.right() > vis_left
            && caret_rect.x < vis_right
        {
            let mut caret_el = div()
                .absolute()
                .left(px(v.column_x + caret_rect.x))
                .top(px(caret_rect.y - v.scroll_y))
                .w(px(1.5))
                .h(px(caret_rect.h))
                .bg(palette.brand.opacity(caret_alpha));
            if v.fully_visible(&caret_rect) {
                caret_el = caret_el.snapshot("page.table_cell_caret", Some(PAGE_SURFACE_ID));
            }
            out.push(caret_el.into_any_element());
        }
        out
    }
}
