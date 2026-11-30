//! Page-layer rendering for the drag handle (250 ms hover stretch + press hover-rect),
//! `+` quick-insert button, 3 px drop indicator (100 ms transition), floating drag preview,
//! Page-margin marquee selection (`PageDraggingArea`), and 2-phase ringless to-do burst.

use ui::{
    AnyElement, ClickEvent, Context, MouseButton, MouseDownEvent, SharedString, Window, canvas,
    div, point, prelude::*, px, size,
};

use crate::{
    block_flow::{FlowRect, PAGE_SURFACE_ID, PageViewport},
    theme::Palette,
};

use super::*;

const TODO_BURST_PAD: f32 = 30.0;
const TODO_PHASE1_MS: f32 = 240.0;
const TODO_PHASE2_MS: f32 = 360.0;
const TODO_DOT_RADIUS: f32 = 2.0;

/// Exact 6 radial offsets from Web `components/src/icons/list.ts:19-36` (`-90°` vertical-axis start).
const TODO_PHASE1_OFFSETS: [(f32, f32); 6] = [
    (0.0, -18.0),
    (16.0, -8.0),
    (16.0, 8.0),
    (0.0, 18.0),
    (-16.0, 8.0),
    (-16.0, -8.0),
];
const TODO_PHASE2_OFFSETS: [(f32, f32); 6] = [
    (0.0, -36.0),
    (32.0, -16.0),
    (32.0, 16.0),
    (0.0, 36.0),
    (-32.0, 16.0),
    (-32.0, -16.0),
];

/// Compute a block's gutter handle rect in world space, shifting Callout child blocks outside
/// the Callout card's outer border so `+⋮⋮` never overlaps the Callout's `ⓘ` / emoji icon.
pub(crate) fn effective_drag_handle_rect(
    scene: &OverlayScene<'_>,
    block: &crate::block_flow::FlowBlock,
) -> Option<FlowRect> {
    let mut base = drag_handle_rect(
        block,
        scene.geometry.column_x,
        scene.window.0,
        scene.direction,
    )?;
    if block.x <= 0.5 {
        return Some(base);
    }
    if let Some(root) = scene.snapshot.root.as_ref() {
        let mut cur = block.block_id.as_str();
        let mut outer_callout_id: Option<&str> = None;
        while let Some((parent, _)) = find_parent(root, cur) {
            if matches!(
                parent.content,
                blocksuite_playground_doc::read::BlockContent::Callout { .. }
            ) {
                outer_callout_id = Some(parent.id.as_str());
            }
            cur = parent.id.as_str();
        }
        if let Some(callout_id) = outer_callout_id
            && let Some(callout_block) = scene.layout.block(callout_id)
            && let Some(callout_handle) = drag_handle_rect(
                callout_block,
                scene.geometry.column_x,
                scene.window.0,
                scene.direction,
            )
        {
            base.x = callout_handle.x;
        }
    }
    Some(base)
}

impl Overlays {
    /// Two-phase ringless 6-dot radial burst (`240ms` full-alpha shoot to `18px` + `360ms`
    /// fade-out to `36px`, `-90°` start angle) matching Web `components/src/icons/list.ts`.
    pub(super) fn push_todo_burst(
        &self,
        block_id: &str,
        target: FlowRect,
        viewport: PageViewport,
        palette: &Palette,
        now_ms: f64,
        elements: &mut Vec<AnyElement>,
    ) {
        let Some(pulse) = self.todo_pulses.get(block_id) else {
            return;
        };
        let linear = pulse.value_at(now_ms) as f32;
        if linear >= 1.0 {
            return;
        }
        let elapsed_ms = linear * TODO_PULSE_MS as f32;
        let burst_rect = FlowRect::new(
            target.x - TODO_BURST_PAD,
            target.y - TODO_BURST_PAD,
            target.w + 2.0 * TODO_BURST_PAD,
            target.h + 2.0 * TODO_BURST_PAD,
        );
        let brand = palette.brand;
        elements.push(
            place(viewport.to_local(&burst_rect))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let cx =
                                f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                            let cy =
                                f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
                            let (dot_r, alpha, phase2, t) = if elapsed_ms <= TODO_PHASE1_MS {
                                let t1 =
                                    ease_out_cubic((elapsed_ms / TODO_PHASE1_MS) as f64) as f32;
                                (TODO_DOT_RADIUS, 1.0_f32, false, t1)
                            } else {
                                let t2 = ease_out_cubic(
                                    ((elapsed_ms - TODO_PHASE1_MS) / TODO_PHASE2_MS) as f64,
                                ) as f32;
                                (
                                    TODO_DOT_RADIUS * (1.0 - t2),
                                    (1.0 - t2).clamp(0.0, 1.0),
                                    true,
                                    t2,
                                )
                            };
                            if dot_r <= 0.05 || alpha <= 0.01 {
                                return;
                            }
                            for idx in 0..6 {
                                let (p1x, p1y) = TODO_PHASE1_OFFSETS[idx];
                                let (ox, oy) = if !phase2 {
                                    (p1x * t, p1y * t)
                                } else {
                                    let (p2x, p2y) = TODO_PHASE2_OFFSETS[idx];
                                    (p1x + (p2x - p1x) * t, p1y + (p2y - p1y) * t)
                                };
                                let dx = cx + ox;
                                let dy = cy + oy;
                                window.paint_quad(ui::quad(
                                    ui::Bounds::new(
                                        point(px(dx - dot_r), px(dy - dot_r)),
                                        size(px(dot_r * 2.0), px(dot_r * 2.0)),
                                    ),
                                    ui::Corners::all(px(dot_r)),
                                    brand.opacity(alpha),
                                    ui::Edges::all(px(0.0)),
                                    ui::transparent_black(),
                                    ui::BorderStyle::Solid,
                                ));
                            }
                        },
                    )
                    .size_full(),
                )
                .into_any_element(),
        );
    }

    /// Dim source blocks to 0.7 opacity during drag, or paint the 250 ms expanding hover-rect
    /// when hovering/pressing the drag handle.
    pub(super) fn push_drag_source_feedback(
        &self,
        scene: &OverlayScene<'_>,
        viewport: PageViewport,
        palette: &Palette,
        now_ms: f64,
        elements: &mut Vec<AnyElement>,
    ) {
        let layout = scene.layout;
        if let Some(drag) = self.drag.as_ref() {
            if drag.moved {
                // Source blocks sit at 0.7 opacity while dragged (matching Web `opacity: 0.7`).
                for dragged_id in &drag.dragged_ids {
                    if let Some(block) = layout.block(dragged_id) {
                        let rect = block.rect();
                        if viewport.intersects(&rect) {
                            elements.push(
                                place(viewport.to_local(&rect))
                                    .rounded(px(4.0))
                                    .bg(palette.background.opacity(0.30))
                                    .into_any_element(),
                            );
                        }
                    }
                }
            } else if let Some(block) = layout.block(&drag.block_id) {
                // 250 ms expanding hover-rect on handle press (`.affine-drag-hover-rect`).
                let p = drag.press_rect_anim.value_at(now_ms) as f32;
                let full = block.rect();
                let w = full.w * p;
                let h = full.h * p;
                let rect = FlowRect::new(
                    full.x + (full.w - w) * 0.5,
                    full.y + (full.h - h) * 0.5,
                    w,
                    h,
                );
                if viewport.intersects(&full) && w > 0.5 && h > 0.5 {
                    elements.push(
                        place(viewport.to_local(&rect))
                            .rounded(px(6.0))
                            .bg(palette.hover)
                            .into_any_element(),
                    );
                }
            }
            return;
        }
        // Subtle hover preview frame when pointer rests on the drag handle itself.
        let stretch = self.handle_stretch_progress(now_ms);
        if stretch > 0.01
            && let Some(block_id) = self.hovered.as_deref()
            && let Some(block) = layout.block(block_id)
        {
            let rect = block.rect();
            if viewport.intersects(&rect) {
                elements.push(
                    place(viewport.to_local(&rect))
                        .rounded(px(6.0))
                        .bg(palette.hover.opacity(stretch * 0.75))
                        .into_any_element(),
                );
            }
        }
    }

    /// Paint the gutter drag handle (with 250 ms hover stretch), the `+` quick-insert button,
    /// the 3 px drop indicator (100 ms transition, suppressed on no-op), the floating drag ghost,
    /// and the Page-margin marquee selection box.
    pub(super) fn push_handle_and_drag_layers<V: OverlayHost>(
        &self,
        scene: &OverlayScene<'_>,
        viewport: PageViewport,
        palette: &Palette,
        now_ms: f64,
        _window: &mut Window,
        cx: &mut Context<V>,
        elements: &mut Vec<AnyElement>,
    ) {
        let direction = scene.direction;
        let layout = scene.layout;
        let dragging = self.drag.is_some();
        let handle_block = self
            .drag
            .as_ref()
            .map(|drag| drag.block_id.as_str())
            .or(self.hovered.as_deref())
            .and_then(|block_id| layout.block(block_id));

        if !scene.page_readonly
            && let Some(block) = handle_block
            && let Some(target) = effective_drag_handle_rect(scene, block)
            && viewport.intersects(&target)
        {
            // `+` quick-insert button immediately outside the drag handle (hidden while dragging).
            if !dragging
                && let Some(plus_rect) = add_block_button_rect(
                    target,
                    scene.geometry.column_x,
                    scene.window.0,
                    direction,
                )
                && viewport.intersects(&plus_rect)
            {
                let add_id = block.block_id.clone();
                let hover_bg = palette.hover;
                let mut plus = place(viewport.to_local(&plus_rect))
                    .id(SharedString::from(format!("add-block-{}", block.block_id)))
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| {
                        OverlayEvent::AddBlockBelow(add_id.clone())
                    }))
                    .child(icon("PlusIcon", 14.0, palette.icon));
                if viewport.fully_visible(&plus_rect) {
                    plus = plus
                        .snapshot("overlay.add_block_button", Some(PAGE_SURFACE_ID))
                        .snapshot_text(block.block_id.clone());
                }
                elements.push(plus.into_any_element());
            }

            let block_id = block.block_id.clone();
            let stretch = self.handle_stretch_progress(now_ms);
            let grabber_w =
                DRAG_GRABBER_WIDTH + (DRAG_GRABBER_HOT_WIDTH - DRAG_GRABBER_WIDTH) * stretch;
            let vertical_inset = if matches!(
                block.body.kind,
                FlowKind::Paragraph(blocksuite_playground_doc::schema::ParagraphType::Quote)
            ) {
                36.0
            } else {
                16.0
            };
            let stretched_h = (block.rect().h - vertical_inset).max(DRAG_GRABBER_HEIGHT);
            let grabber_h = DRAG_GRABBER_HEIGHT + (stretched_h - DRAG_GRABBER_HEIGHT) * stretch;
            let grabber_r = 1.0 + 3.0 * stretch;
            let theme = palette.theme;
            let hot_color = theme
                .css_var("--affine-v2-icon-secondary")
                .unwrap_or(palette.icon);
            let grip_color = if dragging || self.handle_hot {
                hot_color
            } else {
                palette.placeholder
            };

            let mut element = place(viewport.to_local(&target))
                .id("drag-handle")
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |view, ev: &MouseDownEvent, window, cx| {
                        view.dispatch_overlay(
                            OverlayEvent::DragHandlePress {
                                block_id: block_id.clone(),
                                anchor: (f32::from(ev.position.x), f32::from(ev.position.y)),
                            },
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                );
            element = if dragging {
                element.cursor_grabbing()
            } else {
                element.cursor_grab()
            };
            if viewport.fully_visible(&target) {
                element = element
                    .snapshot("overlay.drag_handle", Some(PAGE_SURFACE_ID))
                    .snapshot_focused(dragging)
                    .snapshot_text(block.block_id.clone());
            }
            let grip = div()
                .flex_none()
                .w(px(grabber_w))
                .h(px(grabber_h))
                .rounded(px(grabber_r))
                .bg(grip_color);
            elements.push(element.child(grip).into_any_element());
        }

        // 3 px square-cornered drop indicator with 100 ms smooth transition; never painted on no-op.
        if let Some(slot) = self.tree_drop_target()
            && self.drag.as_ref().is_some_and(|d| {
                d.moved
                    && !scene
                        .snapshot
                        .root
                        .as_ref()
                        .is_some_and(|root| slot.is_noop_for(root, &d.dragged_ids))
            })
        {
            let (ix, iy, iw) = self.drop_indicator_motion.map_or(
                (
                    slot.indicator_world_x,
                    slot.indicator_world_y,
                    slot.indicator_world_width,
                ),
                |m| m.value_at(now_ms),
            );
            let line = FlowRect::new(
                ix,
                iy - DROP_INDICATOR_THICKNESS / 2.0,
                iw.max(0.0),
                DROP_INDICATOR_THICKNESS,
            );
            if viewport.intersects(&line) {
                let mut element = place(viewport.to_local(&line)).bg(palette.brand);
                if viewport.fully_visible(&line) {
                    element = element.snapshot("overlay.drop_indicator", Some(PAGE_SURFACE_ID));
                }
                elements.push(element.into_any_element());
            }
        }

        // Semi-transparent floating block summary preview tracking the pointer during block drag.
        if let Some(drag) = self.drag.as_ref().filter(|d| d.moved)
            && let Some((sx, sy)) = drag.pointer_screen
        {
            let raw_text = scene
                .snapshot
                .block(&drag.block_id)
                .and_then(block_text)
                .map_or("", |rt| rt.plain.as_str());
            let trimmed = raw_text.trim();
            let first_line = trimmed.lines().next().unwrap_or("").trim();
            let summary = if first_line.is_empty() {
                "Block".to_string()
            } else {
                first_line.to_string()
            };
            let count = drag.dragged_ids.len();
            let ghost_w = 248.0_f32;
            let ghost_h = 36.0_f32;
            let gx = (sx + 14.0).clamp(4.0, (scene.window.0 - ghost_w - 4.0).max(4.0));
            let top_offset = (scene.window.1 - viewport.height - scene.bottom_inset).max(0.0);
            let gy =
                (sy - top_offset - 14.0).clamp(4.0, (viewport.height - ghost_h - 4.0).max(4.0));
            let mut ghost = div()
                .absolute()
                .left(px(gx.round()))
                .top(px(gy.round()))
                .w(px(ghost_w))
                .h(px(ghost_h))
                .px(px(10.0))
                .rounded(px(8.0))
                .bg(palette.background.opacity(0.92))
                .border_1()
                .border_color(palette.brand.opacity(0.65))
                .flex()
                .items_center()
                .gap(px(6.0))
                .snapshot("overlay.block_drag_ghost", None)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(12.0))
                        .text_color(palette.text_primary.opacity(0.9))
                        .truncate()
                        .child(summary),
                );
            if count > 1 {
                ghost = ghost.child(
                    div()
                        .flex_none()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(10.0))
                        .bg(palette.brand)
                        .text_size(px(10.0))
                        .text_color(palette.on_accent)
                        .child(format!("{count} blocks")),
                );
            }
            elements.push(ghost.into_any_element());
        }

        // Page-margin marquee selection rectangle (`PageDraggingArea`).
        if let Some(marquee) = self.marquee.as_ref().filter(|m| m.active) {
            let rect = marquee.world_rect();
            if rect.w > 1.0 && rect.h > 1.0 && viewport.intersects(&rect) {
                let mut box_el = place(viewport.to_local(&rect))
                    .rounded(px(2.0))
                    .bg(palette.hover)
                    .border_1()
                    .border_color(palette.brand.opacity(0.45));
                if viewport.fully_visible(&rect) {
                    box_el = box_el.snapshot("overlay.page_marquee", Some(PAGE_SURFACE_ID));
                }
                elements.push(box_el.into_any_element());
            }
        }
    }
}
