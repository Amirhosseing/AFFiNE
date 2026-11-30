//! Screen-space drag-and-drop overlay painter for `affine:database`:
//! Kanban `-3deg` floating ghost card + `0.5` source dim + `3px` glowing blue slot line + 160 ms
//! ease-out settle; Calendar floating event capsule + multi-day highlight + settle; Table row
//! 6-dot hover grip, row/column drag ghost & insertion lines, and full-height column resize guide.

use blocksuite_editor::{
    block_flow::{FlowRect, InlineAlign, InlineBaseline, InlineStyle, layout_inline},
    database::DatabaseAuthoringHitKind,
    theme::{FONT_SANS, Palette, TYPOGRAPHY},
};
use ui::{
    AnyElement, BorderStyle, Bounds, Context, Hsla, TransformationMatrix, Window, canvas, div,
    fill, point, prelude::*, px, quad, size,
};

use crate::PlaygroundView;

use super::{
    DatabaseDragState,
    dnd::DatabaseSettleKind,
    dnd_table::{TABLE_ROW_HANDLE_WIDTH_PX, collect_table_column_rects, collect_table_row_rects},
};

fn rotation_matrix_around(cx: f32, cy: f32, angle_deg: f32) -> TransformationMatrix {
    if angle_deg.abs() <= 1e-4 {
        return TransformationMatrix::unit();
    }
    let rad = angle_deg.to_radians();
    let (sin_a, cos_a) = rad.sin_cos();
    TransformationMatrix {
        rotation_scale: [[cos_a, -sin_a], [sin_a, cos_a]],
        translation: [cx - cx * cos_a + cy * sin_a, cy - cx * sin_a - cy * cos_a],
    }
}

fn paint_floating_kanban_card(
    rect: FlowRect,
    angle_deg: f32,
    title: String,
    tags: Vec<String>,
    palette: &Palette,
    window: &Window,
) -> AnyElement {
    let bg = palette.background;
    let brand = palette.brand;
    let shadow_outer = Hsla::black().opacity(0.10);
    let shadow_inner = Hsla::black().opacity(0.14);
    let pill_bg = palette.hover;
    let title_style = InlineStyle::new(
        FONT_SANS,
        TYPOGRAPHY.font_sm_px,
        500.0,
        palette.text_primary,
    );
    let title_laid = std::rc::Rc::new(layout_inline(
        &title,
        &title_style,
        (rect.w - 20.0).max(20.0),
        20.0,
        InlineBaseline::Of(&title_style),
        InlineAlign::Left,
        window,
    ));
    let tag_style = InlineStyle::new(
        FONT_SANS,
        TYPOGRAPHY.font_xs_px - 1.0,
        500.0,
        palette.text_secondary,
    );
    let tag_layouts: Vec<(f32, std::rc::Rc<_>)> = tags
        .iter()
        .take(3)
        .map(|t| {
            let laid = std::rc::Rc::new(layout_inline(
                t,
                &tag_style,
                100.0,
                16.0,
                InlineBaseline::Of(&tag_style),
                InlineAlign::Left,
                window,
            ));
            let w = (laid.content_width().ceil() + 10.0).clamp(24.0, 92.0);
            (w, laid)
        })
        .collect();

    canvas(
        |_, _, _| (),
        move |_, _, window, cx| {
            let origin = point(px(0.0), px(0.0));
            let cx_p = rect.x + rect.w * 0.5;
            let cy_p = rect.y + rect.h * 0.5;
            let xform = rotation_matrix_around(cx_p, cy_p, angle_deg);
            window.with_paint_transformation(xform, |window| {
                // Soft 2-layer elevation shadow.
                let s1 = FlowRect::new(rect.x - 2.0, rect.y + 6.0, rect.w + 4.0, rect.h + 2.0);
                window.paint_quad(fill(s1.bounds(origin), shadow_outer).corner_radii(px(10.0)));
                let s2 = FlowRect::new(rect.x, rect.y + 3.0, rect.w, rect.h);
                window.paint_quad(fill(s2.bounds(origin), shadow_inner).corner_radii(px(8.0)));
                // Card body with focus brand border (matches JS `kanbanCard.isFocus$.value = true`).
                window.paint_quad(quad(
                    rect.bounds(origin),
                    px(8.0),
                    bg,
                    px(1.5),
                    brand,
                    BorderStyle::Solid,
                ));
                let clip = FlowRect::new(
                    rect.x + 10.0,
                    rect.y + 8.0,
                    (rect.w - 20.0).max(1.0),
                    (rect.h - 14.0).max(1.0),
                );
                window.with_local_paint_mask(
                    ui::ContentMask {
                        bounds: clip.bounds(origin),
                    },
                    |window| {
                        title_laid.paint(point(px(rect.x + 10.0), px(rect.y + 8.0)), window, cx);
                        let mut tx = rect.x + 10.0;
                        let ty = rect.y + 32.0;
                        for (pw, t_laid) in &tag_layouts {
                            if ty + 16.0 > rect.bottom() - 4.0 || tx + pw > rect.right() - 8.0 {
                                break;
                            }
                            let pr = FlowRect::new(tx, ty, *pw, 16.0);
                            window
                                .paint_quad(fill(pr.bounds(origin), pill_bg).corner_radii(px(4.0)));
                            t_laid.paint(point(px(tx + 5.0), px(ty)), window, cx);
                            tx += pw + 4.0;
                        }
                    },
                );
            });
        },
    )
    .absolute()
    .left(px(0.0))
    .top(px(0.0))
    .w(px(1.0))
    .h(px(1.0))
    .into_any_element()
}

fn paint_floating_capsule(
    rect: FlowRect,
    label: String,
    bg: Hsla,
    border: Hsla,
    ink: Hsla,
    opacity: f32,
    window: &Window,
) -> AnyElement {
    let style = InlineStyle::new(
        FONT_SANS,
        TYPOGRAPHY.font_xs_px,
        500.0,
        ink.opacity(opacity),
    );
    let laid = std::rc::Rc::new(layout_inline(
        &label,
        &style,
        (rect.w - 16.0).max(16.0),
        rect.h.max(18.0),
        InlineBaseline::Of(&style),
        InlineAlign::Left,
        window,
    ));
    let shadow = Hsla::black().opacity(0.14 * opacity);
    canvas(
        |_, _, _| (),
        move |_, _, window, cx| {
            let origin = point(px(0.0), px(0.0));
            let sr = FlowRect::new(rect.x, rect.y + 3.0, rect.w, rect.h);
            window.paint_quad(fill(sr.bounds(origin), shadow).corner_radii(px(6.0)));
            window.paint_quad(quad(
                rect.bounds(origin),
                px(5.0),
                bg.opacity(opacity),
                px(1.0),
                border.opacity(opacity),
                BorderStyle::Solid,
            ));
            let clip = FlowRect::new(rect.x + 8.0, rect.y, (rect.w - 16.0).max(1.0), rect.h);
            window.with_local_paint_mask(
                ui::ContentMask {
                    bounds: clip.bounds(origin),
                },
                |window| {
                    laid.paint(point(px(rect.x + 8.0), px(rect.y)), window, cx);
                },
            );
        },
    )
    .absolute()
    .left(px(0.0))
    .top(px(0.0))
    .w(px(1.0))
    .h(px(1.0))
    .into_any_element()
}

fn paint_glowing_drop_line(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    brand: Hsla,
    snapshot_id: Option<&'static str>,
) -> AnyElement {
    let glow: Hsla = ui::rgba(0x1e96eb59).into(); // rgba(30, 150, 235, 0.35)
    let mut el = div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(w))
        .h(px(h))
        .rounded(px((h.min(w) * 0.5).max(1.0)))
        .bg(brand)
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let halo = Bounds::new(
                        point(bounds.origin.x - px(2.0), bounds.origin.y - px(2.5)),
                        size(bounds.size.width + px(4.0), bounds.size.height + px(5.0)),
                    );
                    window.paint_quad(fill(halo, glow).corner_radii(px(4.0)));
                    window.paint_quad(fill(bounds, brand).corner_radii(px(2.0)));
                },
            )
            .size_full(),
        );
    if let Some(id) = snapshot_id {
        el = el.snapshot(id, None);
    }
    el.into_any_element()
}

impl PlaygroundView {
    /// Screen-space overlay elements for active database drags (Kanban / Calendar / Table),
    /// hover grips & resize guide lines, and 160 ms ease-out post-drop settle transitions.
    pub(crate) fn database_dnd_overlay_elements(
        &mut self,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let palette = self.theme.palette();
        let now_ms = self.now_ms(cx);

        // 1. Table row hover 6-dot drag grip & column resize hover guide line. The grip sits in
        //    the fixed left gutter of the grid, so it ignores the horizontal table scroll.
        if self.database_drag.is_none()
            && !self.is_database_write_readonly()
            && let Some(hover) = self.database_hover_table.clone()
        {
            let hits = self.flow.database_authoring_hits(&hover.block_id);
            if let Some(ref rid) = hover.row_id
                && let Some((_, row_rect)) = collect_table_row_rects(&hits)
                    .into_iter()
                    .find(|(id, _)| id == rid)
                && let Some(sr) =
                    self.database_local_rect_to_screen(&hover.block_id, row_rect, false, window)
            {
                let dots_color = palette.icon.opacity(0.8);
                let pill_bg = palette.hover;
                let hx = sr.x - TABLE_ROW_HANDLE_WIDTH_PX - 2.0;
                let hy = sr.y + ((sr.h - 20.0) * 0.5).max(2.0);
                out.push(
                    div()
                        .absolute()
                        .left(px(hx))
                        .top(px(hy))
                        .w(px(TABLE_ROW_HANDLE_WIDTH_PX - 2.0))
                        .h(px(20.0))
                        .rounded(px(3.0))
                        .bg(pill_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .snapshot("overlay.table_row_drag_handle", None)
                        .child(
                            canvas(
                                |_, _, _| (),
                                move |bounds, _, window, _| {
                                    for r in 0..3 {
                                        for c in 0..2 {
                                            let dot = Bounds::new(
                                                point(
                                                    bounds.origin.x + px(c as f32 * 4.0),
                                                    bounds.origin.y + px(r as f32 * 4.0),
                                                ),
                                                size(px(2.5), px(2.5)),
                                            );
                                            window.paint_quad(
                                                fill(dot, dots_color).corner_radii(px(1.25)),
                                            );
                                        }
                                    }
                                },
                            )
                            .w(px(6.5))
                            .h(px(10.5)),
                        )
                        .into_any_element(),
                );
            }
            if let Some(ref cid) = hover.resize_column_id {
                self.push_table_resize_guide(&hover.block_id, cid, &palette, window, &mut out);
            }
        }

        // 2. Active drag visuals.
        if let Some(drag) = self.database_drag.clone() {
            match drag {
                DatabaseDragState::ColumnResize {
                    block_id,
                    column_id,
                    ..
                } => {
                    self.push_table_resize_guide(&block_id, &column_id, &palette, window, &mut out);
                }
                DatabaseDragState::KanbanMoveCard {
                    block_id,
                    drop_line_local,
                    source_card_rect,
                    grab_offset_x,
                    grab_offset_y,
                    pointer_screen,
                    card_title,
                    card_tags,
                    promoted,
                    ..
                } if promoted => {
                    // Source card in-place 0.5 opacity placeholder wash.
                    if let Some(src_screen) = self.database_local_rect_to_screen(
                        &block_id,
                        source_card_rect,
                        true,
                        window,
                    ) {
                        out.push(
                            div()
                                .absolute()
                                .left(px(src_screen.x))
                                .top(px(src_screen.y))
                                .w(px(src_screen.w))
                                .h(px(src_screen.h))
                                .rounded(px(6.0))
                                .bg(palette.background_secondary.opacity(0.52))
                                .snapshot("overlay.kanban_drag_placeholder", None)
                                .into_any_element(),
                        );
                    }
                    // 3px glowing brand blue horizontal insertion indicator.
                    if let Some((lx, ly, lw)) = drop_line_local
                        && let Some(line_screen) = self.database_local_rect_to_screen(
                            &block_id,
                            FlowRect::new(lx, ly, lw, 3.0),
                            true,
                            window,
                        )
                    {
                        out.push(paint_glowing_drop_line(
                            line_screen.x,
                            line_screen.y,
                            line_screen.w,
                            3.0,
                            palette.brand,
                            Some("overlay.kanban_drop_indicator"),
                        ));
                    }
                    // Floating -3deg rotated ghost card tracking the pointer.
                    let ghost_rect = FlowRect::new(
                        (pointer_screen.0 - grab_offset_x).round(),
                        (pointer_screen.1 - grab_offset_y).round(),
                        source_card_rect.w,
                        source_card_rect.h,
                    );
                    out.push(
                        div()
                            .absolute()
                            .left(px(ghost_rect.x))
                            .top(px(ghost_rect.y))
                            .w(px(ghost_rect.w))
                            .h(px(ghost_rect.h))
                            .snapshot("overlay.kanban_drag_ghost", None)
                            .into_any_element(),
                    );
                    out.push(paint_floating_kanban_card(
                        ghost_rect, -3.0, card_title, card_tags, &palette, window,
                    ));
                }
                DatabaseDragState::CalendarReschedule {
                    block_id,
                    target_day,
                    span_days,
                    source_chip_rect,
                    grab_offset_x,
                    grab_offset_y,
                    pointer_screen,
                    event_title,
                    promoted,
                    ..
                } if promoted => {
                    // Source chip 0.5 opacity dim placeholder.
                    if let Some(src_screen) = self.database_local_rect_to_screen(
                        &block_id,
                        source_chip_rect,
                        false,
                        window,
                    ) {
                        out.push(
                            div()
                                .absolute()
                                .left(px(src_screen.x))
                                .top(px(src_screen.y))
                                .w(px(src_screen.w))
                                .h(px(src_screen.h))
                                .rounded(px(4.0))
                                .bg(palette.background.opacity(0.52))
                                .into_any_element(),
                        );
                    }
                    // Multi-day target range highlight across target_day .. target_day + span_days.
                    if span_days > 1 {
                        let hits = self.flow.database_authoring_hits(&block_id);
                        for h in hits {
                            if let DatabaseAuthoringHitKind::CalendarDayDropTarget { day_index } =
                                h.kind
                                && day_index > target_day
                                && day_index < target_day + span_days
                                && let Some(dr) = self
                                    .database_local_rect_to_screen(&block_id, h.rect, false, window)
                            {
                                out.push(
                                    div()
                                        .absolute()
                                        .left(px(dr.x))
                                        .top(px(dr.y))
                                        .w(px(dr.w))
                                        .h(px(dr.h))
                                        .bg(palette.brand.opacity(0.14))
                                        .border_1()
                                        .border_color(palette.brand)
                                        .snapshot("overlay.calendar_multiday_drop_highlight", None)
                                        .into_any_element(),
                                );
                            }
                        }
                    }
                    // Floating event capsule tracking pointer.
                    let ghost_rect = FlowRect::new(
                        (pointer_screen.0 - grab_offset_x).round(),
                        (pointer_screen.1 - grab_offset_y).round(),
                        source_chip_rect.w.max(88.0),
                        source_chip_rect.h.max(20.0),
                    );
                    out.push(
                        div()
                            .absolute()
                            .left(px(ghost_rect.x))
                            .top(px(ghost_rect.y))
                            .w(px(ghost_rect.w))
                            .h(px(ghost_rect.h))
                            .snapshot("overlay.calendar_drag_ghost", None)
                            .into_any_element(),
                    );
                    out.push(paint_floating_capsule(
                        ghost_rect,
                        event_title,
                        palette.background,
                        palette.brand,
                        palette.text_primary,
                        0.95,
                        window,
                    ));
                }
                DatabaseDragState::TableRowReorder {
                    block_id,
                    drop_line_local,
                    source_row_rect,
                    grab_offset_x,
                    grab_offset_y,
                    pointer_screen,
                    row_title,
                    promoted,
                    ..
                } if promoted => {
                    if let Some(src_screen) = self.database_clipped_local_rect_to_screen(
                        &block_id,
                        source_row_rect,
                        true,
                        window,
                    ) {
                        out.push(
                            div()
                                .absolute()
                                .left(px(src_screen.x))
                                .top(px(src_screen.y))
                                .w(px(src_screen.w))
                                .h(px(src_screen.h))
                                .bg(palette.background.opacity(0.52))
                                .into_any_element(),
                        );
                    }
                    if let Some((lx, ly, lw)) = drop_line_local
                        && let Some(line_screen) = self.database_clipped_local_rect_to_screen(
                            &block_id,
                            FlowRect::new(lx, ly, lw, 2.0),
                            true,
                            window,
                        )
                    {
                        out.push(paint_glowing_drop_line(
                            line_screen.x,
                            line_screen.y,
                            line_screen.w,
                            2.0,
                            palette.brand,
                            Some("overlay.table_row_drop_indicator"),
                        ));
                    }
                    let ghost_rect = FlowRect::new(
                        (pointer_screen.0 - grab_offset_x).round(),
                        (pointer_screen.1 - grab_offset_y).round(),
                        source_row_rect.w.min(420.0),
                        source_row_rect.h.max(28.0),
                    );
                    out.push(
                        div()
                            .absolute()
                            .left(px(ghost_rect.x))
                            .top(px(ghost_rect.y))
                            .w(px(ghost_rect.w))
                            .h(px(ghost_rect.h))
                            .snapshot("overlay.table_row_drag_ghost", None)
                            .into_any_element(),
                    );
                    out.push(paint_floating_capsule(
                        ghost_rect,
                        row_title,
                        palette.background,
                        palette.brand,
                        palette.text_primary,
                        0.97,
                        window,
                    ));
                }
                DatabaseDragState::TableColumnReorder {
                    block_id,
                    drop_line_local,
                    source_header_rect,
                    grab_offset_x,
                    grab_offset_y,
                    pointer_screen,
                    col_name,
                    promoted,
                    ..
                } if promoted => {
                    if let Some(src_screen) = self.database_clipped_local_rect_to_screen(
                        &block_id,
                        source_header_rect,
                        true,
                        window,
                    ) {
                        out.push(
                            div()
                                .absolute()
                                .left(px(src_screen.x))
                                .top(px(src_screen.y))
                                .w(px(src_screen.w))
                                .h(px(src_screen.h))
                                .bg(palette.background_secondary.opacity(0.55))
                                .into_any_element(),
                        );
                    }
                    if let Some((lx, ly, lh)) = drop_line_local
                        && let Some(line_screen) = self.database_clipped_local_rect_to_screen(
                            &block_id,
                            FlowRect::new(lx, ly, 2.0, lh),
                            true,
                            window,
                        )
                    {
                        out.push(paint_glowing_drop_line(
                            line_screen.x,
                            line_screen.y,
                            2.0,
                            line_screen.h,
                            palette.brand,
                            Some("overlay.table_column_drop_indicator"),
                        ));
                    }
                    let ghost_rect = FlowRect::new(
                        (pointer_screen.0 - grab_offset_x).round(),
                        (pointer_screen.1 - grab_offset_y).round(),
                        source_header_rect.w.max(80.0),
                        source_header_rect.h.max(30.0),
                    );
                    out.push(
                        div()
                            .absolute()
                            .left(px(ghost_rect.x))
                            .top(px(ghost_rect.y))
                            .w(px(ghost_rect.w))
                            .h(px(ghost_rect.h))
                            .snapshot("overlay.table_column_drag_ghost", None)
                            .into_any_element(),
                    );
                    out.push(paint_floating_capsule(
                        ghost_rect,
                        col_name,
                        palette.background_secondary,
                        palette.brand,
                        palette.text_primary,
                        0.97,
                        window,
                    ));
                }
                _ => {}
            }
        }

        // 3. Post-drop 160 ms ease-out settle animation.
        if let Some(settle) = self.database_settle.clone() {
            if settle.is_finished(now_ms) {
                self.database_settle = None;
            } else {
                window.request_animation_frame();
                match &settle.kind {
                    DatabaseSettleKind::KanbanCard {
                        block_id,
                        row_id,
                        title,
                        tags,
                        to_rect,
                        ..
                    } => {
                        let landed_to = self
                            .flow
                            .database_authoring_hits(block_id)
                            .iter()
                            .find_map(|h| match &h.kind {
                                DatabaseAuthoringHitKind::KanbanCardDragRegion {
                                    row_id: rid,
                                    ..
                                } if rid == row_id => self
                                    .database_local_rect_to_screen(block_id, h.rect, true, window),
                                _ => None,
                            })
                            .unwrap_or(*to_rect);
                        out.push(
                            div()
                                .absolute()
                                .left(px(landed_to.x - 2.0))
                                .top(px(landed_to.y - 2.0))
                                .w(px(landed_to.w + 4.0))
                                .h(px(landed_to.h + 6.0))
                                .bg(palette.background)
                                .into_any_element(),
                        );
                        let (rect, angle_deg) =
                            settle.current_rect_and_angle_to(now_ms, Some(landed_to));
                        out.push(
                            div()
                                .absolute()
                                .left(px(rect.x))
                                .top(px(rect.y))
                                .w(px(rect.w))
                                .h(px(rect.h))
                                .snapshot("overlay.kanban_drop_settle", None)
                                .into_any_element(),
                        );
                        out.push(paint_floating_kanban_card(
                            rect,
                            angle_deg,
                            title.clone(),
                            tags.clone(),
                            &palette,
                            window,
                        ));
                    }
                    DatabaseSettleKind::CalendarEvent { title, .. } => {
                        let (rect, _) = settle.current_rect_and_angle_to(now_ms, None);
                        out.push(
                            div()
                                .absolute()
                                .left(px(rect.x))
                                .top(px(rect.y))
                                .w(px(rect.w))
                                .h(px(rect.h))
                                .snapshot("overlay.calendar_drop_settle", None)
                                .into_any_element(),
                        );
                        out.push(paint_floating_capsule(
                            rect,
                            title.clone(),
                            palette.background,
                            palette.brand,
                            palette.text_primary,
                            0.95,
                            window,
                        ));
                    }
                }
            }
        }

        out
    }

    fn push_table_resize_guide(
        &self,
        block_id: &str,
        column_id: &str,
        palette: &Palette,
        window: &Window,
        out: &mut Vec<AnyElement>,
    ) {
        let hits = self.flow.database_authoring_hits(block_id);
        let Some(handle) = hits.iter().find(|h| {
            matches!(
                &h.kind,
                DatabaseAuthoringHitKind::ResizeColumnHandle { column_id: cid, .. } if cid == column_id
            )
        }) else {
            return;
        };
        let cols = collect_table_column_rects(&hits);
        let rows = collect_table_row_rects(&hits);
        let top = cols.first().map_or(handle.rect.y, |(_, r)| r.y);
        let bottom = rows
            .last()
            .map_or(handle.rect.bottom(), |(_, r)| r.bottom());
        let guide_x = handle.rect.x + handle.rect.w * 0.5 - 1.0;
        let guide_h = (bottom - top).max(handle.rect.h);
        if let Some(sr) = self.database_local_rect_to_screen(
            block_id,
            FlowRect::new(guide_x, top, 2.0, guide_h),
            true,
            window,
        ) {
            out.push(
                div()
                    .absolute()
                    .left(px(sr.x))
                    .top(px(sr.y))
                    .w(px(2.0))
                    .h(px(sr.h))
                    .bg(palette.brand)
                    .snapshot("overlay.table_resize_guide", None)
                    .into_any_element(),
            );
        }
    }
}
