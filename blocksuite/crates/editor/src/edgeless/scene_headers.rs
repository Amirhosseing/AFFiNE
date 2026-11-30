//! Frame title pill and Page Note `EdgelessNoteHeader` preparation helpers.

use std::rc::Rc;

use blocksuite_playground_doc::read::BlockNode;
use ui::{Hsla, Window};

use crate::{
    block_flow::{InlineAlign, InlineBaseline, InlineLayout, InlineStyle, layout_inline},
    theme::FONT_SANS,
};

use super::{
    EdgelessRenderInput, FRAME_TITLE_GAP, FRAME_TITLE_HEIGHT, PaintFrame, WorldRect,
    collect_frame_children, prop_bool, resolve_edgeless_color,
};

/// Prepare a `PaintFrame` with background-linked title pill color, luminance-contrasted text,
/// and hidden empty-title semantics.
pub(super) fn prepare_paint_frame(
    child: &BlockNode,
    title_plain: &str,
    rect: WorldRect,
    zoom: f32,
    input: &EdgelessRenderInput<'_>,
    window: &Window,
) -> PaintFrame {
    let fill = child
        .props
        .get("prop:background")
        .and_then(|v| resolve_edgeless_color(v, input.theme))
        .filter(|c| !c.is_transparent());
    let title_hidden = title_plain.is_empty();
    let inv_zoom = 1.0 / zoom.max(0.1);
    let default_pill_bg = if input.theme.mode() == ui_tokens::ThemeMode::Dark {
        input.palette.panel
    } else {
        input
            .theme
            .css_var("--affine-v2-edgeless-frame-background-white")
            .unwrap_or(input.palette.panel)
    };
    let title_pill_bg = fill.unwrap_or(default_pill_bg);
    let title_color = if fill.is_some() {
        if title_pill_bg.l > 0.55 {
            ui::hsla(0.0, 0.0, 0.12, 1.0)
        } else {
            Hsla::white()
        }
    } else if input.theme.mode() == ui_tokens::ThemeMode::Dark {
        input.theme.palette().text_primary
    } else {
        input
            .theme
            .css_var("--affine-v2-edgeless-frame-fontColor-font")
            .unwrap_or(input.theme.palette().text_primary)
    };
    let title_style = InlineStyle::new(FONT_SANS, 14.0, 500.0, title_color);
    let max_screen_w = (rect.w * zoom).max(80.0);
    let inner_title_w = (max_screen_w - 8.0).max(20.0);
    let truncated =
        crate::block_flow::truncate_to_width(window, title_plain, &title_style, inner_title_w);
    let title_inline = Rc::new(layout_inline(
        &truncated.text,
        &title_style,
        max_screen_w,
        FRAME_TITLE_HEIGHT,
        InlineBaseline::Of(&title_style),
        InlineAlign::Left,
        window,
    ));
    let pill_screen_w = (title_inline.content_width() + 8.0)
        .min(max_screen_w)
        .max(28.0);
    let pill_screen_h = FRAME_TITLE_HEIGHT;
    let pill_world_w = pill_screen_w * inv_zoom;
    let pill_world_h = pill_screen_h * inv_zoom;
    let pill_world_gap = FRAME_TITLE_GAP * inv_zoom;
    let title_pill_rect = WorldRect::new(
        rect.x,
        rect.y - pill_world_h - pill_world_gap,
        pill_world_w,
        pill_world_h,
    );
    let index = child
        .props
        .get("prop:index")
        .and_then(|v| v.as_str())
        .unwrap_or("a0")
        .to_string();
    let frame_children = collect_frame_children(child);
    let locked = prop_bool(child, "prop:lockedBySelf", false);
    PaintFrame {
        id: child.id.clone(),
        title: title_plain.to_string(),
        title_hidden,
        index,
        frame_children,
        rect,
        title_inline,
        title_pill_rect,
        title_pill_screen_size: (pill_screen_w, pill_screen_h),
        title_pill_bg,
        fill,
        locked,
    }
}

/// Move nested Frame title pills inside their top-left corner so they never collide with
/// the enclosing parent Frame.
pub(super) fn apply_nested_frame_title_offsets(frames: &mut [PaintFrame], zoom: f32) {
    if frames.len() < 2 {
        return;
    }
    let inv_zoom = 1.0 / zoom.max(0.1);
    let snapshot: Vec<(String, WorldRect, Vec<String>)> = frames
        .iter()
        .map(|f| (f.id.clone(), f.rect, f.frame_children.clone()))
        .collect();
    for f in frames.iter_mut() {
        let (cx, cy) = f.rect.center();
        let is_nested = snapshot
            .iter()
            .any(|(other_id, other_rect, other_children)| {
                other_id != &f.id
                    && (other_children.iter().any(|cid| cid == &f.id)
                        || (cx > other_rect.x
                            && cx < other_rect.right()
                            && cy > other_rect.y
                            && cy < other_rect.bottom()
                            && other_rect.w * other_rect.h > f.rect.w * f.rect.h))
            });
        if is_nested {
            f.title_pill_rect.x = f.rect.x + 8.0 * inv_zoom;
            f.title_pill_rect.y = f.rect.y + 6.0 * inv_zoom;
        }
    }
}

/// Prepare the compact 1-based Page reading-order badge inline layout for a selected Page Note.
pub(super) fn prepare_note_order_badge(
    order_num: usize,
    input: &EdgelessRenderInput<'_>,
    window: &Window,
) -> Rc<InlineLayout> {
    let order_label = order_num.to_string();
    let badge_style = InlineStyle::new(FONT_SANS, 11.0, 600.0, input.palette.brand);
    Rc::new(layout_inline(
        &order_label,
        &badge_style,
        18.0,
        18.0,
        InlineBaseline::Of(&badge_style),
        InlineAlign::Center,
        window,
    ))
}
