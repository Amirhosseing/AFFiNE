//! Per-type button group builders for `chrome.edgeless_element_toolbar`.

use blocksuite_playground_doc::read::{ConnectorMode, StrokeStyle};
use ui::{BorderStyle, Bounds, Context, Corners, Edges, Hsla, point, prelude::*, px, size};

use crate::{block_flow::FlowRect, theme::Palette};

use super::{
    EdgelessElementAction, EdgelessElementToolbarHost, ElementColorSlot, ElementSubMenu,
    ElementToolbarSummary, ShapePreset,
    media_toolbar::append_media_toolbar_items,
    widgets::{
        BAR_GAP, BTN_SIZE, align_action_btn, icon_action_btn, stroke_style_btn, swatch_btn,
        text_action_btn, text_color_btn,
    },
};

fn next_stroke_style(current: StrokeStyle) -> StrokeStyle {
    match current {
        StrokeStyle::Solid => StrokeStyle::Dash,
        StrokeStyle::Dash => StrokeStyle::None,
        StrokeStyle::None => StrokeStyle::Solid,
    }
}

fn shape_preset_icon(preset: ShapePreset) -> &'static str {
    match preset {
        ShapePreset::Rect => "SquareIcon",
        ShapePreset::Ellipse => "ShapeIcon",
        ShapePreset::Diamond => "DiamondIcon",
        ShapePreset::Triangle => "TriangleIcon",
        ShapePreset::RoundedRect => "RoundedRectangleIcon",
    }
}

fn connector_mode_icon(mode: ConnectorMode) -> &'static str {
    match mode {
        ConnectorMode::Straight => "ConnectorLIcon",
        ConnectorMode::Orthogonal => "ConnectorEIcon",
        ConnectorMode::Curve => "ConnectorCIcon",
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn append_per_type_items<V: EdgelessElementToolbarHost>(
    mut bar: ui::Div,
    summary: &ElementToolbarSummary,
    open_color_picker: Option<ElementColorSlot>,
    open_sub: Option<ElementSubMenu>,
    palette: &Palette,
    panel_bg: Hsla,
    border_col: Hsla,
    cursor_x: &mut f32,
    bar_top: f32,
    bar_h: f32,
    sub_triggers: &mut Vec<(ElementSubMenu, FlowRect)>,
    color_triggers: &mut Vec<(ElementColorSlot, FlowRect)>,
    cx: &mut Context<V>,
) -> ui::Div {
    if summary.has_frame_actions {
        bar = bar
            .child(text_action_btn(
                "el-tb-rename",
                "chrome.edgeless_element_toolbar.rename",
                "Rename".to_string(),
                54.0,
                false,
                false,
                palette,
                EdgelessElementAction::Rename,
                cx,
            ))
            .child(text_action_btn(
                "el-tb-insert-page",
                "chrome.edgeless_element_toolbar.insert_page",
                "To Page".to_string(),
                64.0,
                false,
                false,
                palette,
                EdgelessElementAction::InsertFrameIntoPage,
                cx,
            ))
            .child(text_action_btn(
                "el-tb-ungroup",
                "chrome.edgeless_element_toolbar.ungroup",
                "Ungroup".to_string(),
                58.0,
                false,
                false,
                palette,
                EdgelessElementAction::Ungroup,
                cx,
            ));
        *cursor_x += 54.0 + 64.0 + 58.0 + 3.0 * BAR_GAP;
    } else if summary.has_group_actions {
        bar = bar
            .child(text_action_btn(
                "el-tb-insert-group-page",
                "chrome.edgeless_element_toolbar.insert_page",
                "To Page".to_string(),
                64.0,
                false,
                false,
                palette,
                EdgelessElementAction::InsertGroupIntoPage,
                cx,
            ))
            .child(text_action_btn(
                "el-tb-rename",
                "chrome.edgeless_element_toolbar.rename",
                "Rename".to_string(),
                54.0,
                false,
                false,
                palette,
                EdgelessElementAction::Rename,
                cx,
            ))
            .child(text_action_btn(
                "el-tb-ungroup",
                "chrome.edgeless_element_toolbar.ungroup",
                "Ungroup".to_string(),
                58.0,
                false,
                false,
                palette,
                EdgelessElementAction::Ungroup,
                cx,
            ));
        *cursor_x += 64.0 + 54.0 + 58.0 + 3.0 * BAR_GAP;
    }

    if let Some(mm) = &summary.mindmap {
        sub_triggers.push((
            ElementSubMenu::MindmapStyle,
            FlowRect::new(*cursor_x, bar_top, 62.0, bar_h),
        ));
        bar = bar.child(text_action_btn(
            "el-tb-mm-style",
            "chrome.edgeless_element_toolbar.mindmap_style",
            format!("Style {}", mm.style as u8),
            62.0,
            open_sub == Some(ElementSubMenu::MindmapStyle),
            true,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::MindmapStyle),
            cx,
        ));
        *cursor_x += 62.0 + BAR_GAP;
        sub_triggers.push((
            ElementSubMenu::MindmapLayout,
            FlowRect::new(*cursor_x, bar_top, 62.0, bar_h),
        ));
        bar = bar.child(text_action_btn(
            "el-tb-mm-layout",
            "chrome.edgeless_element_toolbar.mindmap_layout",
            "Layout".to_string(),
            62.0,
            open_sub == Some(ElementSubMenu::MindmapLayout),
            true,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::MindmapLayout),
            cx,
        ));
        *cursor_x += 62.0 + BAR_GAP;
        if mm.has_children {
            bar = bar.child(text_action_btn(
                "el-tb-mm-fold",
                "chrome.edgeless_element_toolbar.mindmap_collapse",
                if mm.collapsed { "Expand" } else { "Fold" }.to_string(),
                54.0,
                mm.collapsed,
                false,
                palette,
                EdgelessElementAction::ToggleMindmapCollapse,
                cx,
            ));
            *cursor_x += 54.0 + BAR_GAP;
        }
    }

    if let Some(sb) = &summary.surface_block {
        bar = append_media_toolbar_items(
            bar,
            sb,
            open_sub,
            palette,
            cursor_x,
            bar_top,
            bar_h,
            BAR_GAP,
            sub_triggers,
            cx,
        );
    }

    if summary.has_shape_type {
        sub_triggers.push((
            ElementSubMenu::ShapeType,
            FlowRect::new(*cursor_x, bar_top, BTN_SIZE, bar_h),
        ));
        bar = bar.child(icon_action_btn(
            "el-tb-shape-type",
            "chrome.edgeless_element_toolbar.shape_type",
            "Switch shape",
            shape_preset_icon(summary.shape_preset),
            open_sub == Some(ElementSubMenu::ShapeType),
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::ShapeType),
            cx,
        ));
        *cursor_x += BTN_SIZE + BAR_GAP;
    }

    if summary.has_fill {
        color_triggers.push((
            ElementColorSlot::Fill,
            FlowRect::new(*cursor_x, bar_top, BTN_SIZE, bar_h),
        ));
        let active = open_color_picker == Some(ElementColorSlot::Fill);
        let fill = summary.fill_color;
        bar = bar.child(swatch_btn(
            "el-tb-fill",
            "chrome.edgeless_element_toolbar.fill",
            "Fill color",
            active,
            palette,
            ElementColorSlot::Fill,
            move |bounds, window| {
                let inset = 3.0;
                let side = (f32::from(bounds.size.width) - 2.0 * inset).max(10.0);
                window.paint_quad(ui::quad(
                    Bounds::new(
                        point(bounds.origin.x + px(inset), bounds.origin.y + px(inset)),
                        size(px(side), px(side)),
                    ),
                    Corners::all(px(side * 0.5)),
                    fill,
                    Edges::all(px(0.5)),
                    border_col,
                    BorderStyle::Solid,
                ));
            },
            cx,
        ));
        *cursor_x += BTN_SIZE + BAR_GAP;
    }

    if summary.has_stroke {
        color_triggers.push((
            ElementColorSlot::Stroke,
            FlowRect::new(*cursor_x, bar_top, BTN_SIZE, bar_h),
        ));
        let active = open_color_picker == Some(ElementColorSlot::Stroke);
        let stroke = summary.stroke_color;
        bar = bar.child(swatch_btn(
            "el-tb-stroke",
            "chrome.edgeless_element_toolbar.stroke",
            "Border color",
            active,
            palette,
            ElementColorSlot::Stroke,
            move |bounds, window| {
                let inset = 3.0;
                let side = (f32::from(bounds.size.width) - 2.0 * inset).max(10.0);
                window.paint_quad(ui::quad(
                    Bounds::new(
                        point(bounds.origin.x + px(inset), bounds.origin.y + px(inset)),
                        size(px(side), px(side)),
                    ),
                    Corners::all(px(side * 0.5)),
                    panel_bg,
                    Edges::all(px(2.5)),
                    stroke,
                    BorderStyle::Solid,
                ));
            },
            cx,
        ));
        *cursor_x += BTN_SIZE + BAR_GAP;
    }

    if summary.has_stroke_style {
        bar = bar.child(stroke_style_btn(
            summary.stroke_style,
            next_stroke_style(summary.stroke_style),
            palette,
            cx,
        ));
        *cursor_x += BTN_SIZE + BAR_GAP;
    }

    if summary.has_stroke_width {
        sub_triggers.push((
            ElementSubMenu::LineWidth,
            FlowRect::new(*cursor_x, bar_top, 44.0, bar_h),
        ));
        bar = bar.child(text_action_btn(
            "el-tb-stroke-width",
            "chrome.edgeless_element_toolbar.stroke_width",
            format!("{}px", summary.stroke_width.round() as i32),
            44.0,
            open_sub == Some(ElementSubMenu::LineWidth),
            true,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::LineWidth),
            cx,
        ));
        *cursor_x += 44.0 + BAR_GAP;
    }

    if summary.has_rough_style {
        bar = bar.child(icon_action_btn(
            "el-tb-rough",
            "chrome.edgeless_element_toolbar.rough_style",
            if summary.scribbled {
                "Scribbled"
            } else {
                "General"
            },
            if summary.scribbled {
                "PenIcon"
            } else {
                "SquareIcon"
            },
            summary.scribbled,
            palette,
            EdgelessElementAction::ToggleRoughStyle,
            cx,
        ));
        *cursor_x += BTN_SIZE + BAR_GAP;
    }

    if summary.has_connector_props {
        sub_triggers.push((
            ElementSubMenu::ConnectorMode,
            FlowRect::new(*cursor_x, bar_top, BTN_SIZE, bar_h),
        ));
        bar = bar.child(icon_action_btn(
            "el-tb-conn-mode",
            "chrome.edgeless_element_toolbar.connector_mode",
            "Connector shape",
            connector_mode_icon(summary.connector_mode),
            open_sub == Some(ElementSubMenu::ConnectorMode),
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::ConnectorMode),
            cx,
        ));
        *cursor_x += BTN_SIZE + BAR_GAP;

        sub_triggers.push((
            ElementSubMenu::ConnectorCaps,
            FlowRect::new(*cursor_x, bar_top, 48.0, bar_h),
        ));
        bar = bar.child(text_action_btn(
            "el-tb-conn-caps",
            "chrome.edgeless_element_toolbar.connector_caps",
            "Caps".to_string(),
            48.0,
            open_sub == Some(ElementSubMenu::ConnectorCaps),
            true,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::ConnectorCaps),
            cx,
        ));
        *cursor_x += 48.0 + BAR_GAP;
    }

    if summary.can_add_text {
        bar = bar.child(icon_action_btn(
            "el-tb-add-text",
            "chrome.edgeless_element_toolbar.add_text",
            "Add text",
            "AddTextIcon",
            false,
            palette,
            EdgelessElementAction::AddText,
            cx,
        ));
        *cursor_x += BTN_SIZE + BAR_GAP;
    }

    if summary.has_text_color {
        color_triggers.push((
            ElementColorSlot::Text,
            FlowRect::new(*cursor_x, bar_top, BTN_SIZE, bar_h),
        ));
        bar = bar.child(text_color_btn(
            open_color_picker == Some(ElementColorSlot::Text),
            summary.text_color,
            palette,
            cx,
        ));
        *cursor_x += BTN_SIZE + BAR_GAP;
    }

    if summary.has_font_size {
        sub_triggers.push((
            ElementSubMenu::FontSize,
            FlowRect::new(*cursor_x, bar_top, 44.0, bar_h),
        ));
        bar = bar.child(text_action_btn(
            "el-tb-font-size",
            "chrome.edgeless_element_toolbar.font_size",
            format!("{}px", summary.font_size.round() as i32),
            44.0,
            open_sub == Some(ElementSubMenu::FontSize),
            true,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::FontSize),
            cx,
        ));
        *cursor_x += 44.0 + BAR_GAP;
    }

    if summary.has_text_align {
        sub_triggers.push((
            ElementSubMenu::TextAlign,
            FlowRect::new(*cursor_x, bar_top, BTN_SIZE, bar_h),
        ));
        bar = bar.child(align_action_btn(
            summary.text_align,
            open_sub == Some(ElementSubMenu::TextAlign),
            palette,
            cx,
        ));
        *cursor_x += BTN_SIZE + BAR_GAP;
    }

    if summary.has_note_shadow {
        let style_open = matches!(
            open_sub,
            Some(ElementSubMenu::NoteStyle | ElementSubMenu::NoteShadow)
        );
        sub_triggers.push((
            ElementSubMenu::NoteStyle,
            FlowRect::new(*cursor_x, bar_top, 56.0, bar_h),
        ));
        sub_triggers.push((
            ElementSubMenu::NoteShadow,
            FlowRect::new(*cursor_x, bar_top, 56.0, bar_h),
        ));
        bar = bar.child(text_action_btn(
            "el-tb-note-style",
            "chrome.edgeless_element_toolbar.note_style",
            "Style".to_string(),
            56.0,
            style_open,
            true,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::NoteStyle),
            cx,
        ));
        *cursor_x += 56.0 + BAR_GAP;

        sub_triggers.push((
            ElementSubMenu::NoteScale,
            FlowRect::new(*cursor_x, bar_top, 54.0, bar_h),
        ));
        bar = bar.child(text_action_btn(
            "el-tb-note-scale",
            "chrome.edgeless_element_toolbar.note_scale",
            format!("{}%", (summary.note_scale * 100.0).round() as i32),
            54.0,
            open_sub == Some(ElementSubMenu::NoteScale),
            true,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::NoteScale),
            cx,
        ));
        *cursor_x += 54.0 + BAR_GAP;
    }

    if summary.has_note_display {
        let label = if summary.note_in_page {
            "Displayed in Page"
        } else {
            "Display in Page"
        };
        bar = bar.child(text_action_btn(
            "el-tb-note-display",
            "chrome.edgeless_element_toolbar.note_display",
            label.to_string(),
            96.0,
            summary.note_in_page,
            false,
            palette,
            EdgelessElementAction::ToggleNoteDisplayMode,
            cx,
        ));
        *cursor_x += 96.0 + BAR_GAP;
    }

    bar
}
