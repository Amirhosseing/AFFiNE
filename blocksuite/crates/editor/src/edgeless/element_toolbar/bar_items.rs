//! Per-type button group builders for `chrome.edgeless_element_toolbar`.

use blocksuite_playground_doc::read::{ConnectorMode, StrokeStyle};
use ui::{BorderStyle, Bounds, Context, Corners, Edges, Hsla, point, prelude::*, px, size};

use crate::{block_flow::FlowRect, theme::Palette};

use super::{
    EdgelessElementAction, EdgelessElementToolbarHost, ElementColorSlot, ElementSubMenu,
    ElementToolbarSummary, ShapePreset,
    media_toolbar::append_media_toolbar_items,
    render::ToolbarFlowCursor,
    typography::font_trigger_widths,
    widgets::{
        BTN_SIZE, align_action_btn, icon_action_btn, stroke_style_btn, swatch_btn, text_action_btn,
        text_color_btn,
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
    compact: bool,
    palette: &Palette,
    panel_bg: Hsla,
    border_col: Hsla,
    cursor: &mut ToolbarFlowCursor,
    sub_triggers: &mut Vec<(ElementSubMenu, FlowRect)>,
    color_triggers: &mut Vec<(ElementColorSlot, FlowRect)>,
    cx: &mut Context<V>,
) -> ui::Div {
    let show_tooltips = open_sub.is_none() && open_color_picker.is_none();
    if summary.has_frame_actions {
        cursor.place(54.0);
        cursor.place(64.0);
        cursor.place(58.0);
        bar = bar
            .child(text_action_btn(
                "el-tb-rename",
                "chrome.edgeless_element_toolbar.rename",
                "Rename",
                54.0,
                false,
                false,
                show_tooltips,
                palette,
                EdgelessElementAction::Rename,
                cx,
            ))
            .child(text_action_btn(
                "el-tb-insert-page",
                "chrome.edgeless_element_toolbar.insert_page",
                "To Page",
                64.0,
                false,
                false,
                show_tooltips,
                palette,
                EdgelessElementAction::InsertFrameIntoPage,
                cx,
            ))
            .child(text_action_btn(
                "el-tb-ungroup",
                "chrome.edgeless_element_toolbar.ungroup",
                "Ungroup",
                58.0,
                false,
                false,
                show_tooltips,
                palette,
                EdgelessElementAction::Ungroup,
                cx,
            ));
    } else if summary.has_group_actions {
        cursor.place(64.0);
        cursor.place(54.0);
        cursor.place(58.0);
        bar = bar
            .child(text_action_btn(
                "el-tb-insert-group-page",
                "chrome.edgeless_element_toolbar.insert_page",
                "To Page",
                64.0,
                false,
                false,
                show_tooltips,
                palette,
                EdgelessElementAction::InsertGroupIntoPage,
                cx,
            ))
            .child(text_action_btn(
                "el-tb-rename",
                "chrome.edgeless_element_toolbar.rename",
                "Rename",
                54.0,
                false,
                false,
                show_tooltips,
                palette,
                EdgelessElementAction::Rename,
                cx,
            ))
            .child(text_action_btn(
                "el-tb-ungroup",
                "chrome.edgeless_element_toolbar.ungroup",
                "Ungroup",
                58.0,
                false,
                false,
                show_tooltips,
                palette,
                EdgelessElementAction::Ungroup,
                cx,
            ));
    }

    if let Some(mm) = &summary.mindmap {
        sub_triggers.push((ElementSubMenu::MindmapStyle, cursor.place(62.0)));
        bar = bar.child(text_action_btn(
            "el-tb-mm-style",
            "chrome.edgeless_element_toolbar.mindmap_style",
            format!("Style {}", mm.style as u8),
            62.0,
            open_sub == Some(ElementSubMenu::MindmapStyle),
            true,
            show_tooltips,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::MindmapStyle),
            cx,
        ));
        sub_triggers.push((ElementSubMenu::MindmapLayout, cursor.place(62.0)));
        bar = bar.child(text_action_btn(
            "el-tb-mm-layout",
            "chrome.edgeless_element_toolbar.mindmap_layout",
            "Layout",
            62.0,
            open_sub == Some(ElementSubMenu::MindmapLayout),
            true,
            show_tooltips,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::MindmapLayout),
            cx,
        ));
        if mm.has_children {
            cursor.place(54.0);
            bar = bar.child(text_action_btn(
                "el-tb-mm-fold",
                "chrome.edgeless_element_toolbar.mindmap_collapse",
                if mm.collapsed { "Expand" } else { "Fold" },
                54.0,
                mm.collapsed,
                false,
                show_tooltips,
                palette,
                EdgelessElementAction::ToggleMindmapCollapse,
                cx,
            ));
        }
    }

    if let Some(sb) = &summary.surface_block {
        bar = append_media_toolbar_items(
            bar,
            sb,
            open_sub,
            show_tooltips,
            palette,
            cursor,
            sub_triggers,
            cx,
        );
    }

    if summary.has_shape_type {
        sub_triggers.push((ElementSubMenu::ShapeType, cursor.place(BTN_SIZE)));
        bar = bar.child(icon_action_btn(
            "el-tb-shape-type",
            "chrome.edgeless_element_toolbar.shape_type",
            "Switch shape",
            shape_preset_icon(summary.shape_preset),
            open_sub == Some(ElementSubMenu::ShapeType),
            show_tooltips,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::ShapeType),
            cx,
        ));
    }

    if summary.has_fill {
        color_triggers.push((ElementColorSlot::Fill, cursor.place(BTN_SIZE)));
        let active = open_color_picker == Some(ElementColorSlot::Fill);
        let fill = summary.fill_color;
        bar = bar.child(swatch_btn(
            "el-tb-fill",
            "chrome.edgeless_element_toolbar.fill",
            "Fill color",
            active,
            show_tooltips,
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
    }

    if summary.has_stroke {
        color_triggers.push((ElementColorSlot::Stroke, cursor.place(BTN_SIZE)));
        let active = open_color_picker == Some(ElementColorSlot::Stroke);
        let stroke = summary.stroke_color;
        bar = bar.child(swatch_btn(
            "el-tb-stroke",
            "chrome.edgeless_element_toolbar.stroke",
            "Border color",
            active,
            show_tooltips,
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
    }

    if summary.has_stroke_style {
        cursor.place(BTN_SIZE);
        bar = bar.child(stroke_style_btn(
            summary.stroke_style,
            next_stroke_style(summary.stroke_style),
            show_tooltips,
            palette,
            cx,
        ));
    }

    if summary.has_stroke_width {
        sub_triggers.push((ElementSubMenu::LineWidth, cursor.place(44.0)));
        bar = bar.child(text_action_btn(
            "el-tb-stroke-width",
            "chrome.edgeless_element_toolbar.stroke_width",
            format!("{}px", summary.stroke_width.round() as i32),
            44.0,
            open_sub == Some(ElementSubMenu::LineWidth),
            true,
            show_tooltips,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::LineWidth),
            cx,
        ));
    }

    if summary.has_rough_style {
        cursor.place(BTN_SIZE);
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
            show_tooltips,
            palette,
            EdgelessElementAction::ToggleRoughStyle,
            cx,
        ));
    }

    if summary.has_connector_props {
        sub_triggers.push((ElementSubMenu::ConnectorMode, cursor.place(BTN_SIZE)));
        bar = bar.child(icon_action_btn(
            "el-tb-conn-mode",
            "chrome.edgeless_element_toolbar.connector_mode",
            "Connector shape",
            connector_mode_icon(summary.connector_mode),
            open_sub == Some(ElementSubMenu::ConnectorMode),
            show_tooltips,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::ConnectorMode),
            cx,
        ));

        sub_triggers.push((ElementSubMenu::ConnectorCaps, cursor.place(48.0)));
        bar = bar.child(text_action_btn(
            "el-tb-conn-caps",
            "chrome.edgeless_element_toolbar.connector_caps",
            "Caps",
            48.0,
            open_sub == Some(ElementSubMenu::ConnectorCaps),
            true,
            show_tooltips,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::ConnectorCaps),
            cx,
        ));
    }

    if summary.can_add_text {
        cursor.place(BTN_SIZE);
        bar = bar.child(icon_action_btn(
            "el-tb-add-text",
            "chrome.edgeless_element_toolbar.add_text",
            "Add text",
            "AddTextIcon",
            false,
            show_tooltips,
            palette,
            EdgelessElementAction::AddText,
            cx,
        ));
    }

    if summary.has_text_color {
        color_triggers.push((ElementColorSlot::Text, cursor.place(BTN_SIZE)));
        bar = bar.child(text_color_btn(
            open_color_picker == Some(ElementColorSlot::Text),
            summary.text_color,
            show_tooltips,
            palette,
            cx,
        ));
    }

    if let Some(style) = &summary.typography {
        let [family_width, weight_width] = font_trigger_widths(compact);
        for (menu, id, label, tooltip, icon, width) in [
            (
                ElementSubMenu::FontFamily,
                "el-tb-font-family",
                style.family,
                "Font family",
                "TextIcon",
                family_width,
            ),
            (
                ElementSubMenu::FontWeight,
                "el-tb-font-weight",
                style.weight,
                "Font weight",
                "BoldIcon",
                weight_width,
            ),
        ] {
            let action = EdgelessElementAction::ToggleSubMenu(menu);
            let active = open_sub == Some(menu);
            sub_triggers.push((menu, cursor.place(width)));
            bar = bar.child(match (compact, menu) {
                (true, ElementSubMenu::FontFamily) => icon_action_btn(
                    id,
                    "chrome.edgeless_element_toolbar.font_family",
                    tooltip,
                    icon,
                    active,
                    show_tooltips,
                    palette,
                    action,
                    cx,
                ),
                (true, _) => icon_action_btn(
                    id,
                    "chrome.edgeless_element_toolbar.font_weight",
                    tooltip,
                    icon,
                    active,
                    show_tooltips,
                    palette,
                    action,
                    cx,
                ),
                (false, ElementSubMenu::FontFamily) => text_action_btn(
                    id,
                    "chrome.edgeless_element_toolbar.font_family",
                    label,
                    width,
                    active,
                    true,
                    show_tooltips,
                    palette,
                    action,
                    cx,
                ),
                (false, _) => text_action_btn(
                    id,
                    "chrome.edgeless_element_toolbar.font_weight",
                    label,
                    width,
                    active,
                    true,
                    show_tooltips,
                    palette,
                    action,
                    cx,
                ),
            });
        }
        cursor.place(BTN_SIZE);
        bar = bar.child(icon_action_btn(
            "el-tb-italic",
            "chrome.edgeless_element_toolbar.italic",
            "Italic",
            "ItalicIcon",
            style.italic,
            show_tooltips,
            palette,
            EdgelessElementAction::SetItalic(!style.italic),
            cx,
        ));
    }

    if summary.has_font_size {
        sub_triggers.push((ElementSubMenu::FontSize, cursor.place(44.0)));
        bar = bar.child(text_action_btn(
            "el-tb-font-size",
            "chrome.edgeless_element_toolbar.font_size",
            format!("{}px", summary.font_size.round() as i32),
            44.0,
            open_sub == Some(ElementSubMenu::FontSize),
            true,
            show_tooltips,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::FontSize),
            cx,
        ));
    }

    if summary.has_text_align {
        sub_triggers.push((ElementSubMenu::TextAlign, cursor.place(BTN_SIZE)));
        bar = bar.child(align_action_btn(
            summary.text_align,
            open_sub == Some(ElementSubMenu::TextAlign),
            show_tooltips,
            palette,
            cx,
        ));
    }

    if summary.has_note_shadow {
        let style_open = matches!(
            open_sub,
            Some(ElementSubMenu::NoteStyle | ElementSubMenu::NoteShadow)
        );
        let note_style_rect = cursor.place(56.0);
        sub_triggers.push((ElementSubMenu::NoteStyle, note_style_rect));
        sub_triggers.push((ElementSubMenu::NoteShadow, note_style_rect));
        bar = bar.child(text_action_btn(
            "el-tb-note-style",
            "chrome.edgeless_element_toolbar.note_style",
            "Style",
            56.0,
            style_open,
            true,
            show_tooltips,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::NoteStyle),
            cx,
        ));

        sub_triggers.push((ElementSubMenu::NoteScale, cursor.place(54.0)));
        bar = bar.child(text_action_btn(
            "el-tb-note-scale",
            "chrome.edgeless_element_toolbar.note_scale",
            format!("{}%", (summary.note_scale * 100.0).round() as i32),
            54.0,
            open_sub == Some(ElementSubMenu::NoteScale),
            true,
            show_tooltips,
            palette,
            EdgelessElementAction::ToggleSubMenu(ElementSubMenu::NoteScale),
            cx,
        ));
    }

    if summary.has_note_display {
        cursor.place(96.0);
        let label = if summary.note_in_page {
            "Displayed in Page"
        } else {
            "Display in Page"
        };
        bar = bar.child(text_action_btn(
            "el-tb-note-display",
            "chrome.edgeless_element_toolbar.note_display",
            label,
            96.0,
            summary.note_in_page,
            false,
            show_tooltips,
            palette,
            EdgelessElementAction::ToggleNoteDisplayMode,
            cx,
        ));
    }

    bar
}
