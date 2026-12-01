//! Floating 36 px Edgeless `Element Toolbar` anchored `top-start` above the selected rotated AABB
//! (flipping below while clearing south quick-connect arrows, or centered `top` when locked).

use blocksuite_playground_doc::read::PageSnapshot;
use ui::{AnyElement, Context, div, point, prelude::*, px};

use crate::{
    block_flow::FlowRect,
    theme::{Palette, PlaygroundTheme},
};

use super::{
    EDGELESS_VIEWPORT_ID, EdgelessAuthoringState, EdgelessCamera, EdgelessElementAction,
    EdgelessElementToolbarHost, ElementColorSlot, ElementSubMenu, SpatialItemKind,
    bar_items::append_per_type_items,
    color_popover::build_color_picker_pill,
    media_toolbar::media_toolbar_item_widths,
    popovers::{build_sub_menu_pill, place_toolbar_rect},
    summarize_element_toolbar,
    typography::font_trigger_widths,
    widgets::{
        BAR_GAP, BAR_HEIGHT, BAR_PAD_X, BAR_RADIUS, BTN_SIZE, SEP_W, custom_icon_btn,
        icon_action_btn, isolate_floating_chrome, more_vertical_glyph, shape_drag_handle,
        text_action_btn, toolbar_chrome_tokens, toolbar_separator,
    },
};

/// Deterministic flex-wrap cursor mirroring Taffy's row breaks inside `chrome.edgeless_element_toolbar`,
/// so trigger anchor rects (including wrapped `More`) align with laid-out button coordinates on Frame 1.
pub(super) struct ToolbarFlowCursor {
    origin_x: f32,
    bar_top: f32,
    bar_h: f32,
    inner_max: f32,
    wraps: bool,
    row_x: f32,
    row_idx: usize,
}

impl ToolbarFlowCursor {
    pub(super) fn new(
        origin_x: f32,
        bar_top: f32,
        bar_h: f32,
        inner_max: f32,
        wraps: bool,
    ) -> Self {
        Self {
            origin_x,
            bar_top,
            bar_h,
            inner_max,
            wraps,
            row_x: 0.0,
            row_idx: 0,
        }
    }

    pub(super) fn place(&mut self, w: f32) -> FlowRect {
        let needed = if self.row_x == 0.0 { w } else { BAR_GAP + w };
        if self.wraps && self.row_x > 0.0 && self.row_x + needed > self.inner_max + 0.01 {
            self.row_idx += 1;
            self.row_x = 0.0;
        }
        let x = self.origin_x
            + if self.row_x == 0.0 {
                0.0
            } else {
                self.row_x + BAR_GAP
            };
        self.row_x = if self.row_x == 0.0 {
            w
        } else {
            self.row_x + BAR_GAP + w
        };
        FlowRect::new(x, self.bar_top, w, self.bar_h)
    }

    fn place_separator(&mut self, next_width: f32) -> bool {
        if self.wraps
            && (self.row_x == 0.0
                || self.row_x + 2.0 * BAR_GAP + SEP_W + next_width > self.inner_max + 0.01)
        {
            return false;
        }
        self.place(SEP_W);
        true
    }

    fn row_count(&self) -> usize {
        self.row_idx + 1
    }
}

/// Build the floating Edgeless `Element Toolbar` and return `(element, hitboxes)` so the canvas
/// can isolate hover cursor and wheel/pointer events over the toolbar and any open sub-popover.
#[allow(clippy::too_many_arguments)]
pub fn build_edgeless_element_toolbar<V: EdgelessElementToolbarHost>(
    snapshot: &PageSnapshot,
    authoring: &EdgelessAuthoringState,
    camera: EdgelessCamera,
    viewport_width: f32,
    viewport_height: f32,
    open_color_picker: Option<ElementColorSlot>,
    palette: &Palette,
    theme: PlaygroundTheme,
    can_download_blob: impl Fn(&str) -> bool,
    cx: &mut Context<V>,
) -> Option<(AnyElement, Vec<FlowRect>)> {
    if authoring.inline_edit.is_some() || authoring.gesture.is_some() {
        return None;
    }
    let sel_box = authoring.selection_world_aabb()?;
    if !sel_box
        .intersects(camera.visible_world_bounds(ui::size(px(viewport_width), px(viewport_height))))
    {
        return None;
    }
    let summary =
        summarize_element_toolbar(snapshot, authoring, theme, palette, can_download_blob)?;
    let vp_origin = point(px(0.0), px(0.0));
    let tl = camera.world_to_screen(point(px(sel_box.x), px(sel_box.y)), vp_origin);
    let br = camera.world_to_screen(point(px(sel_box.right()), px(sel_box.bottom())), vp_origin);

    let single = authoring.single_selected();
    let has_quick_connect = !summary.is_locked
        && single.is_some_and(|s| s.kind == SpatialItemKind::Shape && !s.in_mindmap);
    let top_pad = if summary.is_locked {
        2.0
    } else if has_quick_connect {
        28.0
    } else if summary.has_frame_actions {
        30.0
    } else if summary.has_group_actions {
        22.0
    } else {
        2.0
    };
    let bottom_pad = if has_quick_connect { 38.0 } else { 0.0 };
    let anchor = FlowRect::new(
        f32::from(tl.x),
        f32::from(tl.y) - top_pad,
        (f32::from(br.x) - f32::from(tl.x)).max(2.0),
        (f32::from(br.y) - f32::from(tl.y)).max(2.0) + top_pad + bottom_pad,
    );

    let (panel_bg, border_col, shadows) = toolbar_chrome_tokens(palette, theme);
    let open_sub = authoring.open_sub_menu;
    let vp_rect = FlowRect::new(0.0, 0.0, viewport_width, viewport_height);

    let show_tooltips = open_sub.is_none() && open_color_picker.is_none();

    if summary.is_locked {
        let bar_w = 132.0_f32;
        let placed = place_toolbar_rect(
            authoring,
            camera,
            vp_origin,
            anchor,
            (bar_w, BAR_HEIGHT),
            vp_rect,
            true,
        );
        let mut bar = isolate_floating_chrome(
            div()
                .absolute()
                .left(px(placed.rect.x))
                .top(px(placed.rect.y))
                .h(px(BAR_HEIGHT))
                .px(px(BAR_PAD_X))
                .rounded(px(BAR_RADIUS))
                .bg(panel_bg)
                .border(px(0.5))
                .border_color(border_col)
                .flex()
                .items_center(),
        )
        .snapshot(
            "chrome.edgeless_element_toolbar",
            Some(EDGELESS_VIEWPORT_ID),
        )
        .child(text_action_btn(
            "el-tb-unlock",
            "chrome.edgeless_element_toolbar.unlock",
            "Click to unlock".to_string(),
            118.0,
            false,
            false,
            show_tooltips,
            palette,
            EdgelessElementAction::ToggleLock,
            cx,
        ));
        if !shadows.is_empty() {
            bar = bar.shadow(shadows.into());
        }
        return Some((
            div().size_full().child(bar).into_any_element(),
            vec![placed.rect],
        ));
    }

    let mut start_widths = Vec::new();
    if summary.has_shape_grip {
        start_widths.push(BTN_SIZE);
    }
    if summary.can_release_from_group {
        start_widths.push(64.0_f32);
    }
    if summary.can_wrap_frame {
        start_widths.push(52.0);
    }
    if summary.can_group {
        start_widths.push(52.0);
    }
    if summary.can_align {
        start_widths.push(58.0);
    }

    let compact = viewport_width < 460.0;
    let mut type_widths = Vec::new();
    if summary.has_frame_actions {
        type_widths.extend_from_slice(&[54.0, 64.0, 58.0]);
    } else if summary.has_group_actions {
        type_widths.extend_from_slice(&[64.0, 54.0, 58.0]);
    }
    if let Some(mm) = &summary.mindmap {
        type_widths.extend_from_slice(&[62.0, 62.0]);
        if mm.has_children {
            type_widths.push(54.0);
        }
    }
    if let Some(sb) = &summary.surface_block {
        type_widths.extend(media_toolbar_item_widths(sb));
    }
    if summary.has_shape_type {
        type_widths.push(BTN_SIZE);
    }
    if summary.has_fill {
        type_widths.push(BTN_SIZE);
    }
    if summary.has_stroke {
        type_widths.push(BTN_SIZE);
    }
    if summary.has_stroke_style {
        type_widths.push(BTN_SIZE);
    }
    if summary.has_stroke_width {
        type_widths.push(44.0);
    }
    if summary.has_rough_style {
        type_widths.push(BTN_SIZE);
    }
    if summary.has_connector_props {
        type_widths.extend_from_slice(&[BTN_SIZE, 48.0]);
    }
    if summary.can_add_text {
        type_widths.push(BTN_SIZE);
    }
    if summary.has_text_color {
        type_widths.push(BTN_SIZE);
    }
    if summary.typography.is_some() {
        type_widths.extend(font_trigger_widths(compact));
        type_widths.push(BTN_SIZE);
    }
    if summary.has_font_size {
        type_widths.push(44.0);
    }
    if summary.has_text_align {
        type_widths.push(BTN_SIZE);
    }
    if summary.has_note_shadow {
        type_widths.extend_from_slice(&[56.0, 54.0]);
    }
    if summary.has_note_display {
        type_widths.push(96.0);
    }

    let mut end_widths = Vec::new();
    if summary.can_draw_connector {
        end_widths.push(BTN_SIZE);
    }
    end_widths.push(BTN_SIZE);

    let mut item_widths: Vec<f32> = Vec::with_capacity(24);
    let mut push_group = |widths: &[f32]| {
        if widths.is_empty() {
            return;
        }
        if !item_widths.is_empty() {
            item_widths.push(SEP_W);
        }
        item_widths.extend_from_slice(widths);
    };
    push_group(&start_widths);
    push_group(&type_widths);
    push_group(&end_widths);
    push_group(&[BTN_SIZE]);

    let content_w = 2.0 * BAR_PAD_X
        + 1.0
        + item_widths.iter().sum::<f32>()
        + BAR_GAP * (item_widths.len().saturating_sub(1) as f32);
    let max_bar_w = (viewport_width - 20.0).max(96.0);
    let wraps = content_w > max_bar_w;
    let bar_w = if wraps {
        max_bar_w.ceil()
    } else {
        content_w.ceil()
    };
    let inner_max = (bar_w - 2.0 * BAR_PAD_X - 1.0).max(BTN_SIZE);
    let rows = if wraps {
        let mut probe = ToolbarFlowCursor::new(0.0, 0.0, BAR_HEIGHT, inner_max, true);
        for (index, &w) in item_widths.iter().enumerate() {
            if w == SEP_W {
                probe.place_separator(item_widths.get(index + 1).copied().unwrap_or(0.0));
            } else {
                probe.place(w);
            }
        }
        probe.row_count() as f32
    } else {
        1.0
    };
    let bar_h = if wraps {
        rows * BTN_SIZE + (rows - 1.0) * BAR_GAP + 12.0 + 1.0
    } else {
        BAR_HEIGHT
    };
    let placed = place_toolbar_rect(
        authoring,
        camera,
        vp_origin,
        anchor,
        (bar_w, bar_h),
        vp_rect,
        false,
    );

    let mut bar = isolate_floating_chrome(
        div()
            .absolute()
            .left(px(placed.rect.x))
            .top(px(placed.rect.y))
            .px(px(BAR_PAD_X))
            .rounded(px(BAR_RADIUS))
            .bg(panel_bg)
            .border(px(0.5))
            .border_color(border_col)
            .flex()
            .items_center()
            .gap(px(BAR_GAP)),
    );
    if wraps {
        bar = bar.w(px(bar_w)).py(px(6.0)).flex_wrap();
    } else {
        bar = bar.h(px(BAR_HEIGHT));
    }
    bar = bar.snapshot(
        "chrome.edgeless_element_toolbar",
        Some(EDGELESS_VIEWPORT_ID),
    );

    let mut cursor = ToolbarFlowCursor::new(
        placed.rect.x + 0.5 + BAR_PAD_X,
        placed.rect.y,
        bar_h,
        inner_max,
        wraps,
    );
    let mut sub_triggers: Vec<(ElementSubMenu, FlowRect)> = Vec::new();
    let mut color_triggers: Vec<(ElementColorSlot, FlowRect)> = Vec::new();
    let mut has_any_prior = false;

    let maybe_sep =
        |b: ui::Div, cur: &mut ToolbarFlowCursor, had: &mut bool, next_width| -> ui::Div {
            if *had {
                b.when(cur.place_separator(next_width), |bar| {
                    bar.child(toolbar_separator(border_col, wraps))
                })
            } else {
                *had = true;
                b
            }
        };

    if !start_widths.is_empty() {
        has_any_prior = true;
        if summary.has_shape_grip {
            cursor.place(BTN_SIZE);
            bar = bar.child(shape_drag_handle(palette, cx));
        }
        if summary.can_release_from_group {
            cursor.place(64.0);
            bar = bar.child(text_action_btn(
                "el-tb-release-group",
                "chrome.edgeless_element_toolbar.release_from_group",
                "Release".to_string(),
                64.0,
                false,
                false,
                show_tooltips,
                palette,
                EdgelessElementAction::ReleaseFromGroup,
                cx,
            ));
        }
        if summary.can_wrap_frame {
            cursor.place(52.0);
            bar = bar.child(text_action_btn(
                "el-tb-wrap-frame",
                "chrome.edgeless_element_toolbar.frame",
                "Frame".to_string(),
                52.0,
                false,
                false,
                show_tooltips,
                palette,
                EdgelessElementAction::WrapInFrame,
                cx,
            ));
        }
        if summary.can_group {
            cursor.place(52.0);
            bar = bar.child(text_action_btn(
                "el-tb-group",
                "chrome.edgeless_element_toolbar.group",
                "Group".to_string(),
                52.0,
                false,
                false,
                show_tooltips,
                palette,
                EdgelessElementAction::Group,
                cx,
            ));
        }
        if summary.can_align {
            sub_triggers.push((ElementSubMenu::Align, cursor.place(58.0)));
            bar = bar.child(text_action_btn(
                "el-tb-align",
                "chrome.edgeless_element_toolbar.align",
                "Align".to_string(),
                58.0,
                open_sub == Some(ElementSubMenu::Align),
                true,
                show_tooltips,
                palette,
                EdgelessElementAction::ToggleSubMenu(ElementSubMenu::Align),
                cx,
            ));
        }
    }

    if !type_widths.is_empty() {
        bar = maybe_sep(bar, &mut cursor, &mut has_any_prior, type_widths[0]);
        bar = append_per_type_items(
            bar,
            &summary,
            open_color_picker,
            open_sub,
            compact,
            palette,
            panel_bg,
            border_col,
            &mut cursor,
            &mut sub_triggers,
            &mut color_triggers,
            cx,
        );
    }

    bar = maybe_sep(bar, &mut cursor, &mut has_any_prior, end_widths[0]);
    if summary.can_draw_connector {
        cursor.place(BTN_SIZE);
        bar = bar.child(icon_action_btn(
            "el-tb-draw-connector",
            "chrome.edgeless_element_toolbar.draw_connector",
            "Draw connector",
            "ConnectorCIcon",
            false,
            show_tooltips,
            palette,
            EdgelessElementAction::DrawConnector,
            cx,
        ));
    }
    cursor.place(BTN_SIZE);
    bar = bar.child(icon_action_btn(
        "el-tb-lock",
        "chrome.edgeless_element_toolbar.lock",
        "Lock",
        "LockIcon",
        false,
        show_tooltips,
        palette,
        EdgelessElementAction::ToggleLock,
        cx,
    ));

    bar = maybe_sep(bar, &mut cursor, &mut has_any_prior, BTN_SIZE);
    sub_triggers.push((ElementSubMenu::More, cursor.place(BTN_SIZE)));
    let more_icon_col = if open_sub == Some(ElementSubMenu::More) {
        palette.brand
    } else {
        palette.icon
    };
    bar = bar.child(custom_icon_btn(
        "el-tb-more",
        "chrome.edgeless_element_toolbar.more",
        "More",
        BTN_SIZE,
        show_tooltips,
        palette,
        EdgelessElementAction::ToggleSubMenu(ElementSubMenu::More),
        more_vertical_glyph(more_icon_col),
        cx,
    ));

    if !shadows.is_empty() {
        bar = bar.shadow(shadows.into());
    }

    let mut hitboxes = vec![placed.rect];
    let mut wrapper = div().size_full().child(bar);
    if let Some(slot) = open_color_picker
        && ((slot == ElementColorSlot::Fill && summary.has_fill)
            || (slot == ElementColorSlot::Stroke && summary.has_stroke)
            || (slot == ElementColorSlot::Text && summary.has_text_color))
    {
        let trigger = color_triggers
            .iter()
            .find(|(s, _)| *s == slot)
            .map(|(_, r)| *r)
            .unwrap_or(placed.rect);
        let (sub_el, sub_rect) = build_color_picker_pill(
            slot,
            &summary,
            authoring,
            trigger,
            viewport_width,
            viewport_height,
            palette,
            theme,
            cx,
        );
        hitboxes.push(sub_rect);
        wrapper = wrapper.child(sub_el);
    } else if let Some(menu) = open_sub {
        let trigger = sub_triggers
            .iter()
            .find(|(m, _)| *m == menu)
            .map(|(_, r)| *r)
            .unwrap_or(placed.rect);
        if let Some((sub_el, sub_rect)) = build_sub_menu_pill(
            menu,
            &summary,
            trigger,
            viewport_width,
            viewport_height,
            palette,
            theme,
            cx,
        ) {
            hitboxes.push(sub_rect);
            wrapper = wrapper.child(sub_el);
        }
    }
    Some((wrapper.into_any_element(), hitboxes))
}
