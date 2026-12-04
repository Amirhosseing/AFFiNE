//! Simple Table row and column reorder by dragging a three-dot axis pill, after BlockSuite
//! `rowDrag` / `columnDrag`: a release within 10 px opens the axis menu, a longer drag shows a
//! preview of the axis under the pointer and an indicator on the target gap, and the release
//! moves the axis there in one undo step.

use blocksuite_editor::overlays::{TableAxisDrag, TableAxisMenu};
use blocksuite_playground_doc::read::TableData;
use ui::{
    AnyElement, BoxShadow, ContentMask, Context, ScaledPixels, TransformationMatrix, Window, div,
    hsla, point, prelude::*, px, size,
};

use super::TablePaintFrame;
use crate::{
    PlaygroundView,
    block_flow::{FlowBlock, FlowRect, FlowTextLayout, TableCellHit},
    theme::Palette,
};

/// Screen distance along the axis that turns a pill press into a drag.
const DRAG_THRESHOLD: f32 = 10.0;

/// Edges of the rows or columns of a laid-out table along one axis, in block-local flow units.
struct AxisEdges {
    /// The start edge of every row or column in visible order, then the end edge of the last.
    /// Columns of a right-to-left table run leftward, so their edges are negated `x` values.
    offsets: Vec<f32>,
    /// `-1.0` when the logical order runs against the physical axis.
    sign: f32,
}

impl AxisEdges {
    fn of(cells: &[TableCellHit], table: &TableData, axis: TableAxisMenu) -> Option<Self> {
        let rects: Vec<FlowRect> = match axis {
            TableAxisMenu::Row => {
                let column = &table.columns.first()?.column_id;
                table
                    .rows
                    .iter()
                    .map(|row| axis_cell(cells, &row.row_id, column))
                    .collect::<Option<_>>()?
            }
            TableAxisMenu::Column => {
                let row = &table.rows.first()?.row_id;
                table
                    .columns
                    .iter()
                    .map(|column| axis_cell(cells, row, &column.column_id))
                    .collect::<Option<_>>()?
            }
        };
        let last = *rects.last()?;
        if axis == TableAxisMenu::Row {
            let mut offsets: Vec<f32> = rects.iter().map(|r| r.y).collect();
            offsets.push(last.bottom());
            return Some(Self { offsets, sign: 1.0 });
        }
        let sign = if rects.len() > 1 && rects[1].x < rects[0].x {
            -1.0
        } else {
            1.0
        };
        let start = |r: &FlowRect| if sign > 0.0 { r.x } else { -r.right() };
        let mut offsets: Vec<f32> = rects.iter().map(start).collect();
        offsets.push(if sign > 0.0 { last.right() } else { -last.x });
        Some(Self { offsets, sign })
    }

    /// Gap (`0..=len`) the axis at `source` moves into when its band starts at `band_start`,
    /// like BlockSuite `getTargetIndexByDraggingOffset`: the band must pass the center of a
    /// row or column to take its place. `None` keeps the axis in place.
    fn drop_gap(&self, source: usize, band_start: f32) -> Option<usize> {
        let o = &self.offsets;
        let start = *o.get(source)?;
        let band_end = band_start + (o.get(source + 1)? - start);
        let center = |i: usize| (o[i] + o[i + 1]) * 0.5;
        if band_start > start {
            (source + 1..o.len() - 1)
                .rev()
                .find(|&i| band_end > center(i))
                .map(|i| i + 1)
        } else {
            (0..source).find(|&i| band_start < center(i))
        }
    }
}

fn axis_cell(cells: &[TableCellHit], row: &str, column: &str) -> Option<FlowRect> {
    cells
        .iter()
        .find(|c| c.row_id == row && c.column_id == column)
        .map(|c| c.rect)
}

impl PlaygroundView {
    /// Start a press on the axis pill of `axis` through the cell at `row_id` × `column_id`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn begin_table_axis_drag(
        &mut self,
        block_id: String,
        row_id: String,
        column_id: String,
        axis: TableAxisMenu,
        position: (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same_cell = self.table_cell.as_ref().is_some_and(|c| {
            c.block_id == block_id && c.row_id == row_id && c.column_id == column_id
        });
        if !same_cell {
            self.focus_table_cell(block_id, row_id, column_id, None, window, cx);
        }
        let Some(source) = self.table_cell.as_ref().and_then(|cell| {
            let table = self.focused_table(cell)?;
            match axis {
                TableAxisMenu::Row => table.rows.iter().position(|r| r.row_id == cell.row_id),
                TableAxisMenu::Column => table
                    .columns
                    .iter()
                    .position(|c| c.column_id == cell.column_id),
            }
        }) else {
            return;
        };
        if let Some(cell) = self.table_cell.as_mut() {
            cell.axis_drag = Some(TableAxisDrag {
                axis,
                source,
                start_screen: position,
                pointer_screen: position,
                active: false,
                drop_gap: None,
            });
        }
        cx.notify();
    }

    /// Follow the pointer of a pill press: past the threshold, close the axis menu and track the
    /// gap the dragged axis would move into. Writes nothing.
    pub(super) fn table_axis_drag_move(&mut self, position: (f32, f32), cx: &mut Context<Self>) {
        let note = self.active_note_table_target();
        let scale = note.as_ref().map_or(1.0, |(_, t)| t.scale.max(0.05));
        let layout = match note {
            Some((layout, _)) => Some(layout),
            None => self.flow_layout(),
        };
        let Some(cell) = self.table_cell.as_ref() else {
            return;
        };
        let edges = layout
            .as_ref()
            .zip(self.focused_table(cell))
            .and_then(|(l, table)| {
                let drag = cell.axis_drag.as_ref()?;
                AxisEdges::of(&l.block(&cell.block_id)?.body.table_cells, table, drag.axis)
            });
        let Some(cell) = self.table_cell.as_mut() else {
            return;
        };
        let Some(drag) = cell.axis_drag.as_mut() else {
            return;
        };
        drag.pointer_screen = position;
        let along = match drag.axis {
            TableAxisMenu::Row => position.1 - drag.start_screen.1,
            TableAxisMenu::Column => position.0 - drag.start_screen.0,
        };
        if !drag.active && along.abs() <= DRAG_THRESHOLD {
            return;
        }
        if !drag.active {
            drag.active = true;
            cell.axis_menu = None;
            cell.area = None;
        }
        drag.drop_gap = edges.and_then(|e| {
            let start = *e.offsets.get(drag.source)?;
            e.drop_gap(drag.source, start + e.sign * along / scale)
        });
        cx.notify();
    }

    /// Toggle the axis menu on a click of the pill of `axis`, like the BlockSuite pill `click`:
    /// only a press and release on the same pill that never passed the drag threshold opens it.
    /// The pill's click runs before the window's release ends the press.
    pub(super) fn click_table_axis_pill(
        &mut self,
        axis: TableAxisMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((block_id, row_id, column_id)) = self.table_cell.as_ref().and_then(|c| {
            c.axis_drag
                .as_ref()
                .filter(|d| d.axis == axis && !d.active)
                .map(|_| (c.block_id.clone(), c.row_id.clone(), c.column_id.clone()))
        }) else {
            return;
        };
        self.overlays.table_axis_scroll.set(0.0);
        self.open_table_axis_menu_for(block_id, row_id, column_id, axis, window, cx);
    }

    /// End a pill press. A drag moves its axis into the tracked gap in one undo step; a press
    /// that never passed the threshold only ends.
    pub(crate) fn finish_table_axis_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((block_id, row_id, column_id, drag)) = self.table_cell.as_mut().and_then(|c| {
            let drag = c.axis_drag.take()?;
            Some((
                c.block_id.clone(),
                c.row_id.clone(),
                c.column_id.clone(),
                drag,
            ))
        }) else {
            return;
        };
        if !drag.active {
            return;
        }
        cx.notify();
        let Some(gap) = drag.drop_gap.filter(|_| !self.table_is_readonly()) else {
            return;
        };
        let is_row = drag.axis == TableAxisMenu::Row;
        let axis_id = if is_row { row_id } else { column_id };
        let now_ms = self.now_ms(cx) as u64;
        let res = self.page_mut().and_then(|page| {
            page.stop_capturing()?;
            let commit = page.move_table_axis_to(&block_id, is_row, &axis_id, gap, now_ms)?;
            page.stop_capturing()?;
            Ok(commit)
        });
        match res {
            Ok(Some(commit)) => {
                self.did_table_cell_commit(&block_id, commit);
                window.notify_text_input_changed(&self.editor_focus);
            }
            Ok(None) => {}
            Err(err) => eprintln!("table move axis: {err}"),
        }
    }

    /// Drop a pill press without writing anything. Returns whether one was active.
    pub(super) fn cancel_table_axis_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let cancelled = self
            .table_cell
            .as_mut()
            .is_some_and(|c| c.axis_drag.take().is_some());
        if cancelled {
            cx.notify();
        }
        cancelled
    }

    /// Whether a pill drag of `block_id` is past the threshold (the pills and add bars hide).
    pub(super) fn table_axis_dragging(&self, block_id: &str) -> bool {
        self.table_cell.as_ref().is_some_and(|c| {
            c.block_id == block_id && c.axis_drag.as_ref().is_some_and(|d| d.active)
        })
    }

    /// Source highlight, pointer-following preview, and target gap indicator of an active pill
    /// drag on `block`, mapped through `frame`.
    pub(super) fn table_axis_drag_elements(
        &self,
        block: &FlowBlock,
        frame: TablePaintFrame,
        palette: &Palette,
    ) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let Some((cell, drag)) = self.table_cell.as_ref().and_then(|c| {
            let drag = c.axis_drag.as_ref().filter(|d| d.active)?;
            (c.block_id == block.block_id).then_some((c, drag))
        }) else {
            return out;
        };
        let cells = &block.body.table_cells;
        let Some(table) = self.focused_table(cell) else {
            return out;
        };
        let Some(edges) = AxisEdges::of(cells, table, drag.axis) else {
            return out;
        };
        let scale = match frame {
            TablePaintFrame::Page(_) => 1.0,
            TablePaintFrame::Note { transform, .. } => transform.scale.max(0.05),
        };
        let row = drag.axis == TableAxisMenu::Row;
        let source: Vec<&TableCellHit> = cells
            .iter()
            .filter(|c| match row {
                true => c.row_id == cell.row_id,
                false => c.column_id == cell.column_id,
            })
            .collect();
        let Some(first) = cells.first().map(|c| c.rect) else {
            return out;
        };
        let table_box = cells.iter().fold(
            (first.x, first.y, first.right(), first.bottom()),
            |(l, t, r, b), c| {
                (
                    l.min(c.rect.x),
                    t.min(c.rect.y),
                    r.max(c.rect.right()),
                    b.max(c.rect.bottom()),
                )
            },
        );
        let scroll_x = self.overlays.code_scroll_x(&block.block_id);
        let (dx, dy) = (block.x - scroll_x, block.y);
        let (vis_left, vis_right) = (block.x, block.x + block.body.width);
        let clip = |r: FlowRect| {
            let r = r.translated(dx, dy);
            let (l, rt) = (r.x.max(vis_left), r.right().min(vis_right));
            (rt > l).then(|| frame.map(FlowRect::new(l, r.y, rt - l, r.h)))
        };
        let at = |m: FlowRect| {
            div()
                .absolute()
                .left(px(m.x))
                .top(px(m.y))
                .w(px(m.w))
                .h(px(m.h))
        };

        let tint = palette.brand.opacity(0.12);
        for hit in &source {
            if let Some(m) = clip(hit.rect) {
                out.push(at(m).bg(tint).into_any_element());
            }
        }

        // The indicator goes over the preview so the target gap stays visible under it.
        let indicator = drag.drop_gap.and_then(|gap| {
            let b = edges.sign * edges.offsets.get(gap)?;
            let (l, t, r, bottom) = table_box;
            let line = match row {
                true => FlowRect::new(l - 1.0, b - 2.0, r - l + 2.0, 5.0),
                false => FlowRect::new(b - 2.0, t - 1.0, 5.0, bottom - t + 2.0),
            };
            let color = palette
                .theme
                .css_var("--affine-v2-table-indicator-activated")
                .unwrap_or(palette.brand);
            Some(
                at(clip(line)?)
                    .bg(color)
                    .snapshot("overlay.table_hover.drag_indicator", Some("root.canvas"))
                    .into_any_element(),
            )
        });

        let along = match row {
            true => drag.pointer_screen.1 - drag.start_screen.1,
            false => drag.pointer_screen.0 - drag.start_screen.0,
        } / scale;
        let Some(band) = source.iter().map(|c| c.rect).reduce(|a, c| {
            let (l, t) = (a.x.min(c.x), a.y.min(c.y));
            FlowRect::new(
                l,
                t,
                a.right().max(c.right()) - l,
                a.bottom().max(c.bottom()) - t,
            )
        }) else {
            return out;
        };
        let separator = palette
            .theme
            .css_var("--affine-v2-layer-insideBorder-border")
            .unwrap_or(palette.border);
        let pieces: Vec<(FlowRect, (f32, f32), FlowTextLayout)> = source
            .iter()
            .map(|hit| {
                let local = hit.rect.translated(-band.x, -band.y);
                let text = (
                    hit.text_origin.0 - hit.rect.x,
                    hit.text_origin.1 - hit.rect.y,
                );
                (local, text, hit.text.clone())
            })
            .collect();
        let moved = match row {
            true => band.translated(0.0, along),
            false => band.translated(along, 0.0),
        };
        let screen = frame.map(moved.translated(dx, dy));
        out.push(
            at(screen)
                .opacity(0.8)
                .bg(palette
                    .theme
                    .css_var("--affine-v2-layer-background-primary")
                    .unwrap_or(palette.panel))
                .shadow(
                    vec![BoxShadow {
                        color: hsla(0.0, 0.0, 0.0, 0.1),
                        offset: point(px(0.0), px(0.0)),
                        blur_radius: px(10.0),
                        spread_radius: px(0.0),
                        inset: false,
                    }]
                    .into(),
                )
                .snapshot("overlay.table_hover.drag_preview", Some("root.canvas"))
                .child(
                    ui::canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            let paint = |window: &mut Window, cx: &mut ui::App| {
                                for (index, (rect, text, layout)) in pieces.iter().enumerate() {
                                    let cell_bounds = rect.bounds(point(px(0.0), px(0.0)));
                                    if index > 0 {
                                        let edge = match row {
                                            true => FlowRect::new(rect.x, rect.y, 1.0, rect.h),
                                            false => FlowRect::new(rect.x, rect.y, rect.w, 1.0),
                                        };
                                        window.paint_quad(ui::fill(
                                            edge.bounds(point(px(0.0), px(0.0))),
                                            separator,
                                        ));
                                    }
                                    let origin = point(px(rect.x + text.0), px(rect.y + text.1));
                                    window.with_local_paint_mask(
                                        ContentMask {
                                            bounds: cell_bounds,
                                        },
                                        |window| match layout {
                                            FlowTextLayout::Rich(rich) => {
                                                rich.paint_at(origin, &[], &[], None, window, cx)
                                            }
                                            FlowTextLayout::Plain(plain) => {
                                                plain.paint(origin, window, cx)
                                            }
                                        },
                                    );
                                }
                            };
                            let sf = window.scale_factor();
                            let transform = TransformationMatrix::unit()
                                .translate(point(
                                    ScaledPixels(f32::from(bounds.origin.x) * sf),
                                    ScaledPixels(f32::from(bounds.origin.y) * sf),
                                ))
                                .scale(size(scale, scale));
                            window.with_paint_transformation(transform, |w| paint(w, cx));
                        },
                    )
                    .size_full(),
                )
                .into_any_element(),
        );
        out.extend(indicator);
        out
    }
}

#[cfg(test)]
mod tests {
    use blocksuite_playground_doc::{read::TableData, schema::BlockSpec};

    use super::AxisEdges;
    use crate::{
        HOME_PAGE_ID, PlaygroundMode, PlaygroundOptions, PlaygroundTheme,
        overlays::tests::{Session, element, open_with_options},
        room_client::DocState,
    };

    const MENU: &str = "overlay.table_toolbar.axis_menu";
    const PREVIEW: &str = "overlay.table_hover.drag_preview";
    const INDICATOR: &str = "overlay.table_hover.drag_indicator";
    const CASES: [(PlaygroundMode, PlaygroundTheme); 3] = [
        (PlaygroundMode::Page, PlaygroundTheme::Light),
        (PlaygroundMode::Page, PlaygroundTheme::Dark),
        (PlaygroundMode::Edgeless, PlaygroundTheme::Light),
    ];

    #[test]
    fn drop_gap_follows_block_suite_band_centers() {
        // Four 40-unit rows; the dragged band must pass a neighbour's center to take its place.
        let edges = AxisEdges {
            offsets: vec![0.0, 40.0, 80.0, 120.0, 160.0],
            sign: 1.0,
        };
        for (source, band_start, gap) in [
            (0, 0.0, None),
            (0, 19.0, None),
            (0, 21.0, Some(2)),
            (0, 61.0, Some(3)),
            (0, 200.0, Some(4)),
            (3, 120.0, None),
            (3, 101.0, None),
            (3, 99.0, Some(2)),
            (3, -50.0, Some(0)),
            (1, 30.0, None),
            (1, 10.0, Some(0)),
        ] {
            assert_eq!(
                edges.drop_gap(source, band_start),
                gap,
                "{source} at {band_start}"
            );
        }
    }

    /// A 4 × 3 table `t` (cell text `r<row>c<col>`) in the note `n`; in Edgeless the note is
    /// edited at zoom 0.75.
    fn open_table(mode: PlaygroundMode, theme: PlaygroundTheme) -> Session {
        let session = open_with_options(
            1280,
            800,
            PlaygroundOptions {
                mode,
                theme,
                ..Default::default()
            },
        );
        let mut state = DocState::new("table-axis-drag", 61).unwrap();
        state
            .workspace
            .create_page(HOME_PAGE_ID, "Axis drag", 1)
            .unwrap();
        let page = state.workspace.page_mut(HOME_PAGE_ID).unwrap();
        let rows = (0..4)
            .map(|r| (0..3).map(|c| format!("r{r}c{c}")).collect())
            .collect();
        for (id, spec, parent) in [
            (
                "root",
                BlockSpec::Page {
                    title: "Axis drag".into(),
                },
                None,
            ),
            (
                "n",
                BlockSpec::Note {
                    xywh: Some("[0,0,800,600]".into()),
                },
                Some("root"),
            ),
            ("t", BlockSpec::Table { rows }, Some("n")),
        ] {
            page.add_block(id, spec, parent, None, 2).unwrap();
        }
        page.set_table_column_width("t", "col-0", 200.0, 3).unwrap();
        session.view(|v, cx| v.set_document(state, cx));
        session.settle();
        if mode == PlaygroundMode::Edgeless {
            session.app.update(|cx| {
                assert!(
                    session
                        .window
                        .update(cx, |v, w, cx| v.edgeless_begin_inline_edit("n", w, cx))
                        .unwrap()
                );
            });
            session.view(|v, cx| v.set_edgeless_zoom(0.75, cx));
            session.settle();
        }
        session
    }

    /// Screen center of the cell at `row` × `col` and the screen size of one flow unit.
    fn cell_center(session: &Session, row: usize, col: usize) -> ((f32, f32), f32) {
        session.view(|v, _| {
            let index = row * 3 + col;
            if let Some((layout, t)) = v.active_note_table_target() {
                let block = layout.block("t").unwrap();
                let cell = &block.body.table_cells[index];
                let r = t.rect_to_screen(&cell.rect.translated(block.x, block.y));
                return ((r.x + r.w * 0.5, r.y + r.h * 0.5), t.scale);
            }
            let layout = v.flow_layout().unwrap();
            let block = layout.block("t").unwrap();
            let rect = block.body.table_cells[index].rect;
            let geometry = v.current_page_geometry(v.window_size.0);
            let x = geometry.column_x + block.x + rect.x + rect.w * 0.5;
            let y = v.topbar_height() + block.y + rect.y + rect.h * 0.5 - v.scroll_y;
            ((x, y), 1.0)
        })
    }

    fn table(session: &Session) -> TableData {
        session.view(|v, _| v.page().unwrap().read_table_block("t").unwrap().unwrap())
    }

    /// Cell text in visible order, one string per row.
    fn grid(table: &TableData) -> Vec<String> {
        table
            .rows
            .iter()
            .map(|r| {
                table
                    .columns
                    .iter()
                    .map(|c| {
                        table.cells[&(r.row_id.clone(), c.column_id.clone())]
                            .text
                            .plain
                            .as_str()
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    }

    /// Focus the cell at `row` × `col` and return the screen center of the pill `pill`.
    fn pill(session: &Session, row: usize, col: usize, pill: &str) -> (f32, f32) {
        let ((x, y), _) = cell_center(session, row, col);
        session.press(x, y, 1);
        session.release(x, y);
        session.pointer(x, y, false);
        let b = element(&session.settle(), &format!("overlay.table_hover.{pill}")).bounds;
        (b.x + b.width * 0.5, b.y + b.height * 0.5)
    }

    fn save_evidence(session: &Session, filename: &str) {
        let Some(dir) = std::env::var_os("TABLE_EVIDENCE_DIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        session.app.update(|cx| {
            session
                .window
                .update(cx, |_, window, _| {
                    let image = window.render_to_image().unwrap();
                    image.save(dir.join(filename)).unwrap();
                })
                .unwrap();
        });
    }

    #[test]
    fn row_pill_click_opens_the_menu_and_drag_reorders_rows_in_one_undo_step() {
        for (mode, theme) in CASES {
            let session = open_table(mode, theme);
            let shot = |name: &str| {
                let file = format!("{name}-{mode:?}-{theme:?}.png").to_lowercase();
                save_evidence(&session, &file);
            };
            let before = table(&session);
            let (px, py) = pill(&session, 0, 1, "row_pill");
            shot("row-before");
            let written = session.written();
            session.press(px, py, 1);
            session.pointer(px, py + 6.0, true);
            session.release(px, py + 6.0);
            let frame = session.settle();
            assert!(
                frame.elements.contains_key(MENU),
                "{mode:?}: a click opens the menu"
            );
            assert_eq!(
                session.written(),
                written,
                "{mode:?}: a click writes nothing"
            );

            // Two rows down: the band passes the centers of rows 1 and 2.
            let ((_, top), unit) = cell_center(&session, 0, 1);
            let ((_, third), _) = cell_center(&session, 2, 1);
            let target = py + (third - top) + 4.0 * unit;
            session.press(px, py, 1);
            session.pointer(px, py + 12.0, true);
            session.pointer(px, target, true);
            let frame = session.frame();
            shot("row-dragging");
            for id in [PREVIEW, INDICATOR] {
                assert!(frame.elements.contains_key(id), "{mode:?}: {id}");
            }
            assert!(
                !frame.elements.contains_key(MENU),
                "{mode:?}: the drag closes the menu"
            );
            assert!(!frame.elements.contains_key("overlay.table_hover.row_pill"));
            let ((_, gap_y), _) = cell_center(&session, 3, 1);
            let line = element(&frame, INDICATOR).bounds;
            let row_h = gap_y - third;
            let boundary = gap_y - row_h * 0.5;
            assert!(
                (line.y + line.height * 0.5 - boundary).abs() <= 3.0 * unit,
                "{mode:?}: the indicator sits on the gap below row 2"
            );
            assert_eq!(
                session.written(),
                written,
                "{mode:?}: 0 writes before release"
            );
            session.release(px, target);
            session.settle();
            shot("row-after");
            let after = table(&session);
            assert_eq!(
                grid(&after),
                [
                    "r1c0 r1c1 r1c2",
                    "r2c0 r2c1 r2c2",
                    "r0c0 r0c1 r0c2",
                    "r3c0 r3c1 r3c2"
                ],
                "{mode:?}"
            );
            assert_eq!(
                after.cells, before.cells,
                "{mode:?}: cells follow their rows"
            );
            session.undo();
            assert_eq!(table(&session), before, "{mode:?}: one undo step");
        }
    }

    #[test]
    fn column_pill_drag_moves_width_and_cells_and_cancels_without_writes() {
        for (mode, theme) in CASES {
            let session = open_table(mode, theme);
            let shot = |name: &str| {
                let file = format!("{name}-{mode:?}-{theme:?}.png").to_lowercase();
                save_evidence(&session, &file);
            };
            let before = table(&session);
            let (px, py) = pill(&session, 1, 0, "col_pill");
            shot("column-before");
            let written = session.written();

            // Out past the threshold and back: the release keeps the column in place.
            session.press(px, py, 1);
            session.pointer(px + 30.0, py, true);
            session.pointer(px, py, true);
            assert!(!session.frame().elements.contains_key(INDICATOR));
            session.release(px, py);
            session.settle();
            assert_eq!(
                session.written(),
                written,
                "{mode:?}: in place writes nothing"
            );
            assert!(!session.frame().elements.contains_key(MENU));

            // Escape in the middle of a drag drops it.
            session.press(px, py, 1);
            session.pointer(px + 200.0, py, true);
            assert!(session.frame().elements.contains_key(INDICATOR));
            session.key("escape");
            assert!(
                session.view(|v, _| v.active_table_cell().is_some_and(|c| c.axis_drag.is_none()))
            );
            assert!(!session.frame().elements.contains_key(PREVIEW));
            session.release(px + 200.0, py);
            session.settle();
            assert_eq!(
                session.written(),
                written,
                "{mode:?}: Escape writes nothing"
            );

            // Past the center of the next column: column 0 moves after column 1. The pill
            // follows the hovered cell, so hover the first column again.
            let (px, py) = pill(&session, 1, 0, "col_pill");
            let ((x0, _), _) = cell_center(&session, 1, 0);
            let ((x1, _), _) = cell_center(&session, 1, 1);
            let target = px + (x1 - x0);
            session.press(px, py, 1);
            session.pointer(target, py, true);
            session.frame();
            shot("column-dragging");
            session.release(target, py);
            session.settle();
            shot("column-after");
            let after = table(&session);
            let ids: Vec<&str> = after.columns.iter().map(|c| c.column_id.as_str()).collect();
            assert_eq!(ids, ["col-1", "col-0", "col-2"], "{mode:?}");
            assert_eq!(
                after.columns[1].width,
                Some(200.0),
                "{mode:?}: the width follows"
            );
            assert_eq!(grid(&after)[0], "r0c1 r0c0 r0c2", "{mode:?}");
            session.undo();
            assert_eq!(table(&session), before, "{mode:?}: one undo step");
        }
    }

    #[test]
    fn pill_menu_opens_only_on_a_release_over_the_pressed_pill() {
        for mode in [PlaygroundMode::Page, PlaygroundMode::Edgeless] {
            for (id, dx, dy, opens) in [
                ("row_pill", 0.0, 0.0, true),
                ("col_pill", 0.0, 0.0, true),
                ("row_pill", 100.0, 0.0, false),
                ("col_pill", 0.0, 100.0, false),
            ] {
                let session = open_table(mode, PlaygroundTheme::Light);
                let (px, py) = pill(&session, 1, 1, id);
                let written = session.written();
                session.press(px, py, 1);
                session.pointer(px + dx, py + dy, true);
                session.release(px + dx, py + dy);
                let frame = session.settle();
                let case = format!("{mode:?} {id} moved by ({dx}, {dy})");
                assert_eq!(frame.elements.contains_key(MENU), opens, "{case}");
                assert_eq!(session.written(), written, "{case}: zero writes");
                assert!(
                    session
                        .view(|v, _| v.active_table_cell().is_some_and(|c| c.axis_drag.is_none())),
                    "{case}: the release ends the press"
                );
            }
        }
    }
}
