//! Four-way `auto-complete` quick-connect arrows for a single selected Edgeless `Shape`,
//! plus left/right `+` quick-create arrows for a single selected `Note` (aligned with
//! BlockSuite `edgeless-auto-complete.ts`: offset 22 px, gap 100, hover white disc + primary
//! solid arrow, and `300ms` ghost preview).

use ui::{
    AnyElement, BorderStyle, Bounds, Corners, Edges, Hsla, PathBuilder, Pixels, Point, canvas, div,
    point, prelude::*, px, size,
};

use super::{
    EDGELESS_VIEWPORT_ID, EdgelessCamera, QuickConnectHoverState, SpatialItemInfo, SpatialItemKind,
    WorldRect, build_quick_connect_ghost_preview,
};

/// Cardinal direction of a quick-connect arrow around a selected `Shape` or `Note`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickConnectDirection {
    North,
    East,
    South,
    West,
}

impl QuickConnectDirection {
    pub const ALL: [Self; 4] = [Self::North, Self::East, Self::South, Self::West];
    pub const NOTE_DIRS: [Self; 2] = [Self::West, Self::East];

    /// Normalized `[0..1, 0..1]` port on the source shape facing this direction.
    pub fn source_port(self) -> [f64; 2] {
        match self {
            Self::North => [0.5, 0.0],
            Self::East => [1.0, 0.5],
            Self::South => [0.5, 1.0],
            Self::West => [0.0, 0.5],
        }
    }

    /// Normalized `[0..1, 0..1]` port on the cloned target shape facing back toward the source.
    pub fn target_port(self) -> [f64; 2] {
        match self {
            Self::North => [0.5, 1.0],
            Self::East => [0.0, 0.5],
            Self::South => [0.5, 0.0],
            Self::West => [1.0, 0.5],
        }
    }

    /// World-space anchor point on the source shape's edge for this direction.
    pub fn source_world_anchor(self, rect: WorldRect) -> (f32, f32) {
        let (cx, cy) = rect.center();
        match self {
            Self::North => (cx, rect.y),
            Self::East => (rect.right(), cy),
            Self::South => (cx, rect.bottom()),
            Self::West => (rect.x, cy),
        }
    }

    /// Unit direction vector in screen/world coordinates.
    pub fn unit_vec(self) -> (f32, f32) {
        match self {
            Self::North => (0.0, -1.0),
            Self::East => (1.0, 0.0),
            Self::South => (0.0, 1.0),
            Self::West => (-1.0, 0.0),
        }
    }

    pub fn snapshot_id(self) -> &'static str {
        match self {
            Self::North => "edgeless.auto_complete.n",
            Self::East => "edgeless.auto_complete.e",
            Self::South => "edgeless.auto_complete.s",
            Self::West => "edgeless.auto_complete.w",
        }
    }
}

/// Screen-space offset from the selection box edge to the center of an auto-complete arrow pill.
pub const AUTO_COMPLETE_OFFSET_PX: f32 = 22.0;
/// Diameter of each auto-complete arrow pill in screen pixels.
pub const AUTO_COMPLETE_SIZE_PX: f32 = 24.0;
/// Default world-space gap between a source element and a quick-connect clone (`MAIN_GAP = 100`).
pub const QUICK_CONNECT_GAP_WORLD: f32 = 100.0;

/// Compute the world-space rectangle for an element cloned in `dir` from `source_rect`.
pub fn cloned_shape_world_rect(source_rect: WorldRect, dir: QuickConnectDirection) -> WorldRect {
    match dir {
        QuickConnectDirection::North => WorldRect::new(
            source_rect.x,
            source_rect.y - source_rect.h - QUICK_CONNECT_GAP_WORLD,
            source_rect.w,
            source_rect.h,
        ),
        QuickConnectDirection::East => WorldRect::new(
            source_rect.right() + QUICK_CONNECT_GAP_WORLD,
            source_rect.y,
            source_rect.w,
            source_rect.h,
        ),
        QuickConnectDirection::South => WorldRect::new(
            source_rect.x,
            source_rect.bottom() + QUICK_CONNECT_GAP_WORLD,
            source_rect.w,
            source_rect.h,
        ),
        QuickConnectDirection::West => WorldRect::new(
            source_rect.x - source_rect.w - QUICK_CONNECT_GAP_WORLD,
            source_rect.y,
            source_rect.w,
            source_rect.h,
        ),
    }
}

/// Compute the world-space rectangle for an element cloned in `dir` from `source_rect`,
/// stepping along the perpendicular axis if the default slot overlaps an existing canvas item
/// (shapes, notes, blocks, and brush or highlighter strokes; frames, groups, and connectors are
/// not obstacles).
pub fn cloned_shape_world_rect_avoiding(
    source_rect: WorldRect,
    dir: QuickConnectDirection,
    source_id: &str,
    items: &[SpatialItemInfo],
) -> WorldRect {
    let base = cloned_shape_world_rect(source_rect, dir);
    let collides = |cand: WorldRect| {
        items.iter().any(|item| {
            item.id != source_id
                && !matches!(
                    item.kind,
                    SpatialItemKind::Frame | SpatialItemKind::Group | SpatialItemKind::Connector
                )
                && item.rect.intersects(cand)
        })
    };
    if !collides(base) {
        return base;
    }
    const STEP_GAP: f32 = 24.0;
    for step in 1..=8 {
        let s = step as f32;
        let offsets = match dir {
            QuickConnectDirection::East | QuickConnectDirection::West => [
                (0.0, s * (base.h + STEP_GAP)),
                (0.0, -s * (base.h + STEP_GAP)),
            ],
            QuickConnectDirection::North | QuickConnectDirection::South => [
                (s * (base.w + STEP_GAP), 0.0),
                (-s * (base.w + STEP_GAP), 0.0),
            ],
        };
        for (dx, dy) in offsets {
            let cand = WorldRect::new(base.x + dx, base.y + dy, base.w, base.h);
            if !collides(cand) {
                return cand;
            }
        }
    }
    base
}

/// Screen-space center `(x, y)` of the auto-complete arrow pill for `dir` around `sel_box`.
pub fn auto_complete_arrow_center(
    sel_box: WorldRect,
    dir: QuickConnectDirection,
    camera: EdgelessCamera,
    vp_origin: Point<Pixels>,
) -> (f32, f32) {
    let tl = camera.world_to_screen(point(px(sel_box.x), px(sel_box.y)), vp_origin);
    let br = camera.world_to_screen(point(px(sel_box.right()), px(sel_box.bottom())), vp_origin);
    let x0 = f32::from(tl.x);
    let y0 = f32::from(tl.y);
    let x1 = f32::from(br.x);
    let y1 = f32::from(br.y);
    let mx = (x0 + x1) * 0.5;
    let my = (y0 + y1) * 0.5;
    match dir {
        QuickConnectDirection::North => (mx, y0 - AUTO_COMPLETE_OFFSET_PX),
        QuickConnectDirection::East => (x1 + AUTO_COMPLETE_OFFSET_PX, my),
        QuickConnectDirection::South => (mx, y1 + AUTO_COMPLETE_OFFSET_PX),
        QuickConnectDirection::West => (x0 - AUTO_COMPLETE_OFFSET_PX, my),
    }
}

fn active_directions_for(
    single: &SpatialItemInfo,
    camera: EdgelessCamera,
) -> &'static [QuickConnectDirection] {
    if single.locked || single.in_mindmap {
        return &[];
    }
    match single.kind {
        SpatialItemKind::Shape => &QuickConnectDirection::ALL,
        SpatialItemKind::Note => {
            if camera.zoom >= 1.5 {
                &[QuickConnectDirection::East]
            } else {
                &QuickConnectDirection::NOTE_DIRS
            }
        }
        _ => &[],
    }
}

/// Hit-test quick-connect arrows around a single selected unlocked Shape (4 sides) or Note (L/R).
pub fn hit_test_auto_complete_arrow(
    single: &SpatialItemInfo,
    screen_pt: Point<Pixels>,
    vp_origin: Point<Pixels>,
    camera: EdgelessCamera,
) -> Option<QuickConnectDirection> {
    let dirs = active_directions_for(single, camera);
    if dirs.is_empty() {
        return None;
    }
    let sx = f32::from(screen_pt.x);
    let sy = f32::from(screen_pt.y);
    let hit_r = AUTO_COMPLETE_SIZE_PX * 0.75;
    for &dir in dirs {
        let (cx, cy) = auto_complete_arrow_center(single.rect, dir, camera, vp_origin);
        if (sx - cx).hypot(sy - cy) <= hit_r {
            return Some(dir);
        }
    }
    None
}

/// Build the quick-connect arrows (and optional `300ms` ghost preview) around a selected Shape or Note.
#[allow(clippy::too_many_arguments)]
pub fn build_auto_complete_arrows(
    single: &SpatialItemInfo,
    painted_items: &[SpatialItemInfo],
    hover: Option<&QuickConnectHoverState>,
    now_ms: f64,
    camera: EdgelessCamera,
    viewport_width: f32,
    viewport_height: f32,
    brand: Hsla,
    icon_muted: Hsla,
    border_col: Hsla,
    panel_bg: Hsla,
) -> Vec<AnyElement> {
    let dirs = active_directions_for(single, camera);
    if dirs.is_empty() {
        return Vec::new();
    }
    let is_note = single.kind == SpatialItemKind::Note;
    let hovered_dir = hover
        .filter(|h| h.source_id == single.id)
        .map(|h| h.direction);
    let vp_origin = point(px(0.0), px(0.0));
    let half = AUTO_COMPLETE_SIZE_PX * 0.5;
    let mut out = Vec::with_capacity(dirs.len() + 1);

    if let Some(h) = hover
        && h.source_id == single.id
        && h.ghost_visible(now_ms)
        && let Some(ghost) = build_quick_connect_ghost_preview(
            single,
            painted_items,
            h.direction,
            camera,
            viewport_width,
            viewport_height,
            brand,
            panel_bg,
        )
    {
        out.push(ghost);
    }

    for &dir in dirs {
        let (cx, cy) = auto_complete_arrow_center(single.rect, dir, camera, vp_origin);
        let lx = (cx - half).round();
        let ty = (cy - half).round();
        if lx < 0.0
            || ty < 0.0
            || lx + AUTO_COMPLETE_SIZE_PX > viewport_width
            || ty + AUTO_COMPLETE_SIZE_PX > viewport_height
        {
            continue;
        }
        let is_hovered = hovered_dir == Some(dir);
        let disc_bg = if is_hovered {
            Hsla::white()
        } else {
            panel_bg.opacity(0.82)
        };
        let disc_border = if is_hovered {
            brand.opacity(0.45)
        } else {
            border_col.opacity(0.7)
        };
        let glyph_col = if is_hovered { brand } else { icon_muted };
        let mut el = div()
            .absolute()
            .left(px(lx))
            .top(px(ty))
            .w(px(AUTO_COMPLETE_SIZE_PX))
            .h(px(AUTO_COMPLETE_SIZE_PX))
            .rounded(px(half))
            .bg(disc_bg)
            .border_1()
            .border_color(disc_border)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        if is_note {
                            paint_plus_glyph(bounds, glyph_col, window);
                        } else if is_hovered {
                            paint_solid_arrow(bounds, dir, glyph_col, window);
                        } else {
                            paint_direction_chevron(bounds, dir, glyph_col, window);
                        }
                    },
                )
                .w(px(14.0))
                .h(px(14.0)),
            );
        el = el.snapshot(dir.snapshot_id(), Some(EDGELESS_VIEWPORT_ID));
        out.push(el.into_any_element());
    }
    out
}

fn paint_plus_glyph(bounds: Bounds<Pixels>, color: Hsla, window: &mut ui::Window) {
    let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
    let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
    let mut pb = PathBuilder::stroke(px(1.6));
    pb.move_to(point(px(cx - 4.0), px(cy)));
    pb.line_to(point(px(cx + 4.0), px(cy)));
    pb.move_to(point(px(cx), px(cy - 4.0)));
    pb.line_to(point(px(cx), px(cy + 4.0)));
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}

fn paint_solid_arrow(
    bounds: Bounds<Pixels>,
    dir: QuickConnectDirection,
    color: Hsla,
    window: &mut ui::Window,
) {
    let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
    let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
    let (dx, dy) = dir.unit_vec();
    let (px_v, py_v) = (-dy, dx);
    let tip = point(px(cx + dx * 4.5), px(cy + dy * 4.5));
    let wing_a = point(
        px(cx - dx * 2.5 + px_v * 4.2),
        px(cy - dy * 2.5 + py_v * 4.2),
    );
    let wing_b = point(
        px(cx - dx * 2.5 - px_v * 4.2),
        px(cy - dy * 2.5 - py_v * 4.2),
    );
    let mut pb = PathBuilder::fill();
    pb.move_to(tip);
    pb.line_to(wing_a);
    pb.line_to(wing_b);
    pb.close();
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}

fn paint_direction_chevron(
    bounds: Bounds<Pixels>,
    dir: QuickConnectDirection,
    color: Hsla,
    window: &mut ui::Window,
) {
    let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
    let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
    let (dx, dy) = dir.unit_vec();
    let (px_v, py_v) = (-dy, dx);
    let tip = point(px(cx + dx * 3.5), px(cy + dy * 3.5));
    let wing_a = point(
        px(cx - dx * 2.0 + px_v * 3.5),
        px(cy - dy * 2.0 + py_v * 3.5),
    );
    let wing_b = point(
        px(cx - dx * 2.0 - px_v * 3.5),
        px(cy - dy * 2.0 - py_v * 3.5),
    );
    let mut pb = PathBuilder::stroke(px(1.5));
    pb.move_to(wing_a);
    pb.line_to(tip);
    pb.line_to(wing_b);
    if let Ok(path) = pb.build() {
        window.paint_path(path, color);
    }
}

/// Paint a live connector preview polyline with optional snapped-endpoint rings.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_connector_preview(
    mode: blocksuite_playground_doc::read::ConnectorMode,
    source_id: Option<&str>,
    source_port: Option<[f64; 2]>,
    source_world: (f32, f32),
    target_id: Option<&str>,
    target_port: Option<[f64; 2]>,
    target_world: (f32, f32),
    highlight_start: bool,
    highlight_end: bool,
    items: &[super::SpatialItemInfo],
    camera: EdgelessCamera,
    vp_origin: Point<Pixels>,
    brand: Hsla,
    white: Hsla,
) -> AnyElement {
    let pts_screen: Vec<Point<Pixels>> = crate::surface::preview_connector_polyline(
        mode,
        source_id,
        source_port,
        source_world,
        target_id,
        target_port,
        target_world,
        items,
    )
    .into_iter()
    .map(|(wx, wy)| camera.world_to_screen(point(px(wx), px(wy)), vp_origin))
    .collect();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            if pts_screen.len() < 2 {
                return;
            }
            let (Some(&first_raw), Some(&last_raw)) = (pts_screen.first(), pts_screen.last())
            else {
                return;
            };
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);
            let mut pb = PathBuilder::stroke(px(2.0));
            let first = point(
                px(ox + f32::from(first_raw.x)),
                px(oy + f32::from(first_raw.y)),
            );
            pb.move_to(first);
            for p in &pts_screen[1..] {
                pb.line_to(point(px(ox + f32::from(p.x)), px(oy + f32::from(p.y))));
            }
            if let Ok(path) = pb.build() {
                window.paint_path(path, brand);
            }
            let last = point(
                px(ox + f32::from(last_raw.x)),
                px(oy + f32::from(last_raw.y)),
            );
            for (pt, highlight) in [(first, highlight_start), (last, highlight_end)] {
                if highlight {
                    let ring = Bounds::new(
                        point(pt.x - px(5.0), pt.y - px(5.0)),
                        size(px(10.0), px(10.0)),
                    );
                    window.paint_quad(ui::quad(
                        ring,
                        Corners::all(px(5.0)),
                        white,
                        Edges::all(px(2.0)),
                        brand,
                        BorderStyle::Solid,
                    ));
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloned_shape_world_rect_places_all_four_directions_with_gap() {
        let src = WorldRect::new(100.0, 200.0, 120.0, 80.0);
        let cases = [
            (QuickConnectDirection::North, (100.0, 20.0)),
            (QuickConnectDirection::East, (320.0, 200.0)),
            (QuickConnectDirection::South, (100.0, 380.0)),
            (QuickConnectDirection::West, (-120.0, 200.0)),
        ];
        for (dir, (ex, ey)) in cases {
            let r = cloned_shape_world_rect(src, dir);
            assert_eq!((r.x, r.y, r.w, r.h), (ex, ey, 120.0, 80.0));
        }
    }
}
