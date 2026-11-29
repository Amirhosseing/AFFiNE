//! Screen-space overlay painting, hit-testing, and shared `InlineBoxPaint` (blinking caret,
//! selection band, IME preedit underline) for `affine:database` cells and popovers.

use blocksuite_editor::{
    block_flow::{
        FlowLayout, FlowRect, InlineAlign, InlineBaseline, InlineStyle, PAGE_SURFACE_ID,
        PageViewport, layout_inline,
    },
    database::{self, DatabasePopoverOverlay, DatabasePrim, layout_database_popover_overlay},
    inline_input::Utf16ImeBuffer,
    theme::{FONT_SANS, Palette, TYPOGRAPHY},
};
use blocksuite_playground_doc::read::BlockContent;
use ui::{
    AnyElement, BorderStyle, Context, Window, canvas, div, fill, point, prelude::*, px, quad,
};

use crate::{PlaygroundView, TOPBAR_HEIGHT};

/// Paint an inline text input's text (when `paint_text` is true), selection highlight band,
/// IME preedit underline, and 500 ms blinking caret inside `screen_rect` (absolute window coords).
#[allow(clippy::too_many_arguments)]
fn paint_inline_box_elements(
    buf: &Utf16ImeBuffer,
    screen_rect: FlowRect,
    font_size: f32,
    font_weight: f32,
    paint_text: bool,
    palette: &Palette,
    caret_alpha: f32,
    snapshot_caret_id: Option<&'static str>,
    window: &Window,
) -> Vec<AnyElement> {
    let mut out = Vec::new();
    let display = buf.display_text();
    let style = InlineStyle::new(FONT_SANS, font_size, font_weight, palette.text_primary);
    let inner_x = screen_rect.x + 8.0;
    let inner_w = (screen_rect.w - 16.0).max(1.0);
    let single_line = screen_rect.h <= 34.5;
    let lh = if single_line { screen_rect.h } else { 20.0 };
    let wrap_w = if single_line { f32::INFINITY } else { inner_w };
    let text_top_y = if single_line {
        screen_rect.y
    } else {
        screen_rect.y + 6.0
    };
    let laid = std::rc::Rc::new(layout_inline(
        &display,
        &style,
        wrap_w,
        lh,
        InlineBaseline::Of(&style),
        InlineAlign::Left,
        window,
    ));

    if paint_text && !display.is_empty() {
        let laid_paint = laid.clone();
        let clip_rect = FlowRect::new(inner_x, screen_rect.y, inner_w, screen_rect.h);
        out.push(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, cx| {
                    window.with_local_paint_mask(
                        ui::ContentMask {
                            bounds: clip_rect.bounds(bounds.origin),
                        },
                        |window| {
                            laid_paint.paint(
                                point(
                                    bounds.origin.x + px(inner_x),
                                    bounds.origin.y + px(text_top_y),
                                ),
                                window,
                                cx,
                            );
                        },
                    );
                },
            )
            .absolute()
            .left(px(0.0))
            .top(px(0.0))
            .w(px(1.0))
            .h(px(1.0))
            .into_any_element(),
        );
    }

    let (sel, reversed) = buf.shown_selection();
    let marked = buf.marked_range();
    let caret_h = (font_size + 4.0).min((lh - 4.0).max(12.0));
    let caret_y_off = ((lh - caret_h) * 0.5).floor().max(1.0);
    let clamp_span = |a: f32, b: f32| -> Option<(f32, f32)> {
        let left = (inner_x + a).max(inner_x);
        let right = (inner_x + b).min(screen_rect.right() - 4.0);
        (right > left).then_some((left, right - left))
    };

    if let Some(marked) = &marked {
        for (line, a, b) in laid.selection_spans(marked.start, marked.end) {
            if let Some((x, w)) = clamp_span(a, b) {
                let uy = (text_top_y + line as f32 * lh + caret_y_off + caret_h)
                    .min(screen_rect.bottom() - 2.0);
                out.push(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(uy))
                        .w(px(w.max(2.0)))
                        .h(px(1.5))
                        .bg(palette.text_secondary)
                        .into_any_element(),
                );
            }
        }
    }

    if !sel.is_empty() {
        let min_y = screen_rect.y + 1.0;
        let max_y = (screen_rect.bottom() - caret_h - 1.0).max(min_y);
        for (line, a, b) in laid.selection_spans(sel.start, sel.end) {
            if let Some((x, w)) = clamp_span(a, b) {
                let sy = (text_top_y + line as f32 * lh + caret_y_off).clamp(min_y, max_y);
                out.push(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(sy))
                        .w(px(w.max(2.0)))
                        .h(px(caret_h))
                        .bg(palette.brand.opacity(0.22))
                        .into_any_element(),
                );
            }
        }
    } else if caret_alpha > 0.01 {
        let min_y = screen_rect.y + 1.0;
        let max_y = (screen_rect.bottom() - caret_h - 1.0).max(min_y);
        let caret_pos = if reversed { sel.start } else { sel.end };
        let (cx, line) = laid.caret(caret_pos);
        let caret_x = (inner_x + cx).min(screen_rect.right() - 4.0);
        let caret_y = (text_top_y + line as f32 * lh + caret_y_off).clamp(min_y, max_y);
        let mut caret_el = div()
            .absolute()
            .left(px(caret_x))
            .top(px(caret_y))
            .w(px(1.5))
            .h(px(caret_h))
            .bg(palette.brand.opacity(caret_alpha));
        if let Some(snap_id) = snapshot_caret_id {
            caret_el = caret_el.snapshot(snap_id, Some(PAGE_SURFACE_ID));
        }
        out.push(caret_el.into_any_element());
    }

    out
}

impl PlaygroundView {
    /// Compute the active screen-space [`DatabasePopoverOverlay`] (`ColumnMenu`, `SelectPicker`,
    /// or `ToolbarPanel`) if any writable database block currently has one open.
    pub(crate) fn database_popover_overlay(
        &self,
        layout: &FlowLayout,
        window: &Window,
    ) -> Option<(String, DatabasePopoverOverlay)> {
        let block_id = self.active_database_authoring_block()?;
        let ui_state = self.flow.database_state.state_for(&block_id);
        let block = layout.block(&block_id)?;
        let data =
            self.snapshot
                .as_ref()
                .and_then(|snap| match &snap.block(&block_id)?.content {
                    BlockContent::Database(db) => Some(db),
                    _ => None,
                })?;
        let geom = self.current_page_geometry(f32::from(window.viewport_size().width));
        let block_screen_origin = (
            geom.column_x + block.x,
            TOPBAR_HEIGHT + block.y - self.scroll_y,
        );
        let scroll_x = block
            .body
            .code_scroll
            .map_or(0.0, |cs| self.overlays.code_scroll_x_for(&block_id, cs));
        let anchor = self.flow.database_popover_anchor(&block_id);
        let overflow_tabs = self.flow.database_overflow_tabs(&block_id);
        let offset_at = self.utc_offset_resolver();
        let overlay = layout_database_popover_overlay(
            data,
            &ui_state,
            block_screen_origin,
            block.body.width,
            scroll_x,
            anchor,
            overflow_tabs,
            self.window_size,
            TOPBAR_HEIGHT,
            self.theme,
            window.layout_direction(),
            self.form_factor,
            self.is_database_write_readonly(),
            self.flow.database_state.clock_ms,
            &offset_at,
            &self.page_titles,
            window,
        )?;
        Some((block_id, overlay))
    }

    /// In-place visual elements for a focused database cell (`LiveRichCell` or `ScalarCell`):
    /// focus ring, live scalar draft text, selection highlight, IME underline, and 500 ms
    /// blinking caret.
    pub(crate) fn database_inline_selection_elements(
        &self,
        layout: &FlowLayout,
        v: PageViewport,
        palette: &Palette,
        caret_alpha: f32,
        window: &Window,
    ) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let Some(session) = self.database_input.as_ref() else {
            return out;
        };
        if session.target.is_popover_field() {
            return out;
        }
        let block_id = session.target.block_id();
        let Some(block) = layout.block(block_id) else {
            return out;
        };
        let Some((cell_rect, scrolls_x)) = self.flow.database_active_cell_rect(block_id) else {
            return out;
        };
        let scroll_x = if scrolls_x {
            block
                .body
                .code_scroll
                .map_or(0.0, |cs| self.overlays.code_scroll_x_for(block_id, cs))
        } else {
            0.0
        };
        let cell_world = cell_rect.translated(block.x - scroll_x, block.y);
        if cell_world.bottom() < v.scroll_y || cell_world.y > v.scroll_y + v.height {
            return out;
        }
        let vis_left = block.x;
        let vis_right = block.x + block.body.width;
        let left = cell_world.x.max(vis_left);
        let right = cell_world.right().min(vis_right);
        if right <= left {
            return out;
        }
        let clipped = FlowRect::new(left, cell_world.y, right - left, cell_world.h);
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
                .snapshot("page.database_cell_focus", Some(PAGE_SURFACE_ID))
                .snapshot_focused(true)
                .snapshot_text(session.anchored.input.display_text());
        }
        out.push(ring.into_any_element());

        let has_error = self
            .flow
            .database_state
            .state_for(block_id)
            .authoring
            .active_cell
            .as_ref()
            .is_some_and(|e| e.error.is_some());
        if !has_error {
            if let Some(hit) = self.flow.database_active_cell_rich(block_id) {
                let lh = hit.text.line_height();
                let ox = block.x + hit.text_origin.0 - scroll_x;
                let oy = block.y + hit.text_origin.1;
                let (sel, reversed) = session.anchored.input.shown_selection();
                let marked = session.anchored.input.marked_range();
                let clip_x = |r: FlowRect| -> Option<FlowRect> {
                    let l = r.x.max(vis_left);
                    let rr = r.right().min(vis_right);
                    (rr > l).then(|| FlowRect::new(l, r.y, rr - l, r.h))
                };
                if let Some(marked) = &marked {
                    for (line, a, b) in hit.text.selection_spans(marked.start, marked.end) {
                        let y = (oy + line as f32 * lh + lh - 1.5).min(cell_world.bottom() - 2.0);
                        if let Some(c) = clip_x(FlowRect::new(ox + a, y, (b - a).max(2.0), 1.5)) {
                            out.push(
                                div()
                                    .absolute()
                                    .left(px(v.column_x + c.x))
                                    .top(px(c.y - v.scroll_y))
                                    .w(px(c.w))
                                    .h(px(1.5))
                                    .bg(palette.text_secondary)
                                    .into_any_element(),
                            );
                        }
                    }
                }
                if !sel.is_empty() {
                    for (line, a, b) in hit.text.selection_spans(sel.start, sel.end) {
                        let span =
                            FlowRect::new(ox + a, oy + line as f32 * lh, (b - a).max(2.0), lh);
                        if let Some(c) = clip_x(span) {
                            out.push(
                                div()
                                    .absolute()
                                    .left(px(v.column_x + c.x))
                                    .top(px(c.y - v.scroll_y))
                                    .w(px(c.w))
                                    .h(px(c.h))
                                    .bg(palette.brand.opacity(0.22))
                                    .into_any_element(),
                            );
                        }
                    }
                } else if caret_alpha > 0.01 {
                    let caret_pos = if reversed { sel.start } else { sel.end };
                    let (cx_off, line) = hit.text.caret(caret_pos);
                    let caret_x = (ox + cx_off).clamp(vis_left, (vis_right - 1.5).max(vis_left));
                    let caret_y = (oy + line as f32 * lh).clamp(
                        cell_world.y + 1.0,
                        (cell_world.bottom() - lh).max(cell_world.y + 1.0),
                    );
                    out.push(
                        div()
                            .absolute()
                            .left(px(v.column_x + caret_x))
                            .top(px(caret_y - v.scroll_y))
                            .w(px(1.5))
                            .h(px(lh.min((cell_world.h - 2.0).max(12.0))))
                            .bg(palette.brand.opacity(caret_alpha))
                            .snapshot("page.database_cell_caret", Some(PAGE_SURFACE_ID))
                            .into_any_element(),
                    );
                }
            } else {
                let page_local_rect = FlowRect::new(
                    v.column_x + cell_world.x,
                    cell_world.y - v.scroll_y,
                    cell_world.w,
                    cell_world.h,
                );
                let (font_px, weight) = if cell_world.h <= 26.0 {
                    (TYPOGRAPHY.font_xs_px, 500.0)
                } else if matches!(
                    session.target,
                    super::inline::DatabaseInlineTarget::LiveRichCell { is_title: true, .. }
                ) {
                    (TYPOGRAPHY.font_sm_px, 500.0)
                } else {
                    (TYPOGRAPHY.font_sm_px, 400.0)
                };
                out.extend(paint_inline_box_elements(
                    &session.anchored.input,
                    page_local_rect,
                    font_px,
                    weight,
                    true,
                    palette,
                    caret_alpha,
                    Some("page.database_cell_caret"),
                    window,
                ));
            }
        }
        out
    }

    /// Screen-space overlay elements for any open database popover (`ColumnMenu`, `SelectPicker`,
    /// `ToolbarPanel`) plus live `InlineBoxPaint` inside its text input field.
    pub(crate) fn database_popover_elements(
        &self,
        layout: &FlowLayout,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let Some((_, overlay)) = self.database_popover_overlay(layout, window) else {
            return Vec::new();
        };
        let bounds = overlay.bounds;
        let prims = overlay.prims;
        let palette = self.theme.palette();
        let mut out = Vec::new();

        // Snapshot anchor + screen-space canvas painting all popover primitives.
        out.push(
            div()
                .absolute()
                .left(px(bounds.x))
                .top(px(bounds.y))
                .w(px(bounds.w))
                .h(px(bounds.h))
                .snapshot("overlay.database_popover", None)
                .into_any_element(),
        );
        out.push(
            canvas(
                move |_, _, _| {},
                move |_, _, window, cx| {
                    let origin = point(px(0.0), px(0.0));
                    for prim in &prims {
                        match prim {
                            DatabasePrim::Quad {
                                rect,
                                fill: bg,
                                border,
                                radius,
                                dashed,
                            } => {
                                let b = rect.bounds(origin);
                                if let Some(border_color) = border {
                                    window.paint_quad(quad(
                                        b,
                                        px(*radius),
                                        bg.unwrap_or(ui::transparent_black()),
                                        px(1.0),
                                        *border_color,
                                        if *dashed {
                                            BorderStyle::Dashed
                                        } else {
                                            BorderStyle::Solid
                                        },
                                    ));
                                } else if let Some(bg) = bg {
                                    window.paint_quad(fill(b, *bg).corner_radii(px(*radius)));
                                }
                            }
                            DatabasePrim::Text { x, y, layout, clip } => {
                                let text_origin = point(px(*x), px(*y));
                                match clip {
                                    Some(clip) => window.with_local_paint_mask(
                                        ui::ContentMask {
                                            bounds: clip.bounds(origin),
                                        },
                                        |window| layout.paint(text_origin, window, cx),
                                    ),
                                    None => layout.paint(text_origin, window, cx),
                                }
                            }
                            DatabasePrim::Rich { x, y, layout, clip } => {
                                let text_origin = point(px(*x), px(*y));
                                match clip {
                                    Some(clip) => window.with_local_paint_mask(
                                        ui::ContentMask {
                                            bounds: clip.bounds(origin),
                                        },
                                        |window| {
                                            layout.paint_at(text_origin, &[], &[], None, window, cx)
                                        },
                                    ),
                                    None => {
                                        layout.paint_at(text_origin, &[], &[], None, window, cx)
                                    }
                                }
                            }
                            DatabasePrim::Icon { rect, icon, color } => {
                                icon.paint(rect.bounds(origin), *color, window, cx);
                            }
                            DatabasePrim::Chevron {
                                rect,
                                collapsed,
                                color,
                            } => {
                                let icon_name = if *collapsed {
                                    "ToggleRightIcon"
                                } else {
                                    "ToggleDownIcon"
                                };
                                let icon = blocksuite_editor::theme::IconPaint::named(icon_name);
                                icon.paint(rect.bounds(origin), *color, window, cx);
                            }
                        }
                    }
                },
            )
            .absolute()
            .left(px(0.0))
            .top(px(0.0))
            .w(px(1.0))
            .h(px(1.0))
            .into_any_element(),
        );

        // Live InlineBoxPaint for the popover's text field (ColumnRename / SelectFilter / FilterValue).
        if let Some(input_rect) = overlay.text_input_rect
            && let Some(session) = self.database_input.as_ref()
            && session.target.is_popover_field()
        {
            let caret_alpha = self.caret_blink_alpha(self.now_ms(cx));
            out.extend(paint_inline_box_elements(
                &session.anchored.input,
                input_rect,
                TYPOGRAPHY.font_xs_px + 1.0,
                400.0,
                true,
                &palette,
                caret_alpha,
                None,
                window,
            ));
        }

        out
    }

    /// Hit-test any open screen-space database popover at `(screen_x, screen_y)`.
    /// Returns `true` when the popover consumed the pointer event.
    pub(crate) fn try_click_database_popover(
        &mut self,
        screen_x: f32,
        screen_y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(layout) = self.flow_layout() else {
            return false;
        };
        let Some((block_id, overlay)) = self.database_popover_overlay(&layout, window) else {
            return false;
        };
        let hit = overlay
            .hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(screen_x, screen_y))
            .cloned();
        let inside_popover = hit.is_some() || overlay.bounds.contains(screen_x, screen_y);
        if !inside_popover {
            return false;
        }

        // Clicking inside the popover's text field repositions the caret cleanly.
        if let Some(input_rect) = overlay.text_input_rect
            && input_rect.contains(screen_x, screen_y)
            && let Some(off) = self.database_inline_character_index_for_point(
                point(px(screen_x), px(screen_y)),
                window,
            )
        {
            let _ = self.database_authoring_input_edit(window, cx, |a| {
                a.input.select(off..off);
                None
            });
            self.editor_focus.focus(window, cx);
            return true;
        }

        let Some(hit) = hit else {
            // Click landed on non-button background inside the popover: keep popover open.
            self.editor_focus.focus(window, cx);
            return true;
        };

        if let database::DatabaseAuthoringHitKind::SwitchView { view_id } = &hit.kind {
            self.set_database_active_view(&block_id, view_id, cx);
            self.editor_focus.focus(window, cx);
            return true;
        }

        let Some(db_data) = self.database_snapshot_data(&block_id) else {
            return true;
        };
        let now_ms = self.now_ms(cx) as u64;
        let offset_at = self.utc_offset_resolver();
        let before_sv = self.page().and_then(|p| p.encode_state_vector_v1().ok());
        let outcome = {
            let Some(page) = self
                .page_id
                .as_deref()
                .and_then(|id| self.state.workspace.page_mut(id))
            else {
                return true;
            };
            let _ = page.stop_capturing();
            let res = database::handle_authoring_hit(
                page,
                &mut self.flow.database_state,
                &block_id,
                &db_data,
                &hit,
                screen_x,
                &offset_at,
                now_ms,
            );
            let _ = page.stop_capturing();
            res
        };
        if let Ok(res) = outcome
            && res.handled
        {
            self.editor_focus.focus(window, cx);
            if res.doc_mutated {
                self.sync_after_database_mutation(before_sv, cx);
            } else {
                self.env_rev += 1;
                cx.notify();
            }
            self.sync_database_authoring_input(Some(window), cx);
        }
        true
    }
}
