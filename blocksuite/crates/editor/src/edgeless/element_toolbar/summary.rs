use blocksuite_playground_doc::read::{
    BlockContent, NoteDisplayMode, PageSnapshot, ShapeStyle, ShapeType, StrokeStyle,
    SurfaceElementKind,
};

use crate::theme::{Palette, PlaygroundTheme};

use super::{
    EdgelessAuthoringState, ElementToolbarSummary, ShapePreset, SpatialItemKind,
    resolve_edgeless_color,
};

fn shape_preset_from_read(shape_type: ShapeType, radius: f64) -> ShapePreset {
    match shape_type {
        ShapeType::Ellipse => ShapePreset::Ellipse,
        ShapeType::Diamond => ShapePreset::Diamond,
        ShapeType::Triangle => ShapePreset::Triangle,
        ShapeType::Rect if radius > 0.01 => ShapePreset::RoundedRect,
        ShapeType::Rect => ShapePreset::Rect,
    }
}

/// Inspect the current Edgeless selection and summarize which toolbar controls apply.
pub fn summarize_element_toolbar(
    snapshot: &PageSnapshot,
    authoring: &EdgelessAuthoringState,
    theme: PlaygroundTheme,
    palette: &Palette,
) -> Option<ElementToolbarSummary> {
    if authoring.selection.is_empty() {
        return None;
    }
    let mut has_fill = false;
    let mut has_stroke = false;
    let mut has_stroke_style = false;
    let mut has_stroke_width = false;
    let mut has_rough_style = false;
    let mut has_font_size = false;
    let mut has_shape_type = false;
    let mut has_note_display = false;
    let mut has_any = false;
    let mut fill_color = theme
        .css_color("--affine-palette-shape-yellow")
        .unwrap_or(palette.brand);
    let mut stroke_color = theme
        .css_color("--affine-palette-line-black")
        .unwrap_or(palette.text_primary);
    let mut stroke_style = StrokeStyle::Solid;
    let mut stroke_width = 2.0;
    let mut scribbled = false;
    let mut font_size = 20.0;
    let mut shape_preset = ShapePreset::Rect;
    let mut note_in_page = true;

    let mut got_fill = false;
    let mut got_stroke = false;
    let mut got_style = false;
    let mut got_rough = false;
    let mut got_font = false;
    let mut got_shape = false;
    let mut got_note_mode = false;

    for item in authoring
        .painted_items
        .iter()
        .filter(|i| authoring.selection.contains(&i.id))
    {
        match item.kind {
            SpatialItemKind::Shape => {
                has_fill = true;
                has_stroke = true;
                has_stroke_style = true;
                has_stroke_width = true;
                has_rough_style = true;
                has_font_size = true;
                has_shape_type = true;
                has_any = true;
            }
            SpatialItemKind::Connector => {
                has_stroke = true;
                has_stroke_style = true;
                has_stroke_width = true;
                has_rough_style = true;
                has_font_size = true;
                has_any = true;
            }
            SpatialItemKind::Brush | SpatialItemKind::Highlighter => {
                has_stroke = true;
                has_stroke_width = true;
                has_any = true;
            }
            SpatialItemKind::SurfaceText | SpatialItemKind::EdgelessText => {
                has_stroke = true;
                has_font_size = true;
                has_any = true;
            }
            SpatialItemKind::Note => {
                has_fill = true;
                has_note_display = true;
                has_any = true;
            }
            SpatialItemKind::Frame => {
                has_fill = true;
                has_any = true;
            }
            SpatialItemKind::Group | SpatialItemKind::SurfaceBlock => {
                has_any = true;
            }
        }
        let Some(root) = snapshot.root.as_ref() else {
            continue;
        };
        if item.kind.is_block() {
            if let Some(node) = snapshot.block(&item.id) {
                if matches!(item.kind, SpatialItemKind::Note | SpatialItemKind::Frame)
                    && !got_fill
                    && let Some(bg) = node.props.get("prop:background")
                    && let Some(c) = resolve_edgeless_color(bg, theme)
                {
                    fill_color = c;
                    got_fill = true;
                }
                if item.kind == SpatialItemKind::Note
                    && !got_note_mode
                    && let BlockContent::Note { display_mode, .. } = &node.content
                {
                    note_in_page = *display_mode != NoteDisplayMode::EdgelessOnly;
                    got_note_mode = true;
                }
                if item.kind == SpatialItemKind::EdgelessText {
                    if !got_stroke
                        && let Some(col) = node.props.get("prop:color")
                        && let Some(c) = resolve_edgeless_color(col, theme)
                    {
                        stroke_color = c;
                        got_stroke = true;
                    }
                    if !got_font
                        && let Some(fs) = node.props.get("prop:fontSize").and_then(|v| v.as_f64())
                    {
                        font_size = fs;
                        got_font = true;
                    }
                }
            }
            continue;
        }
        for node in root.walk() {
            let BlockContent::Surface { elements, .. } = &node.content else {
                continue;
            };
            let Some(el) = elements.iter().find(|e| e.id == item.id) else {
                continue;
            };
            match &el.kind {
                SurfaceElementKind::Shape(s) => {
                    if !got_fill {
                        if let Some(c) = theme.resolve_color_value(&s.fill_color) {
                            fill_color = c;
                        }
                        got_fill = true;
                    }
                    if !got_stroke {
                        if let Some(c) = theme.resolve_color_value(&s.stroke_color) {
                            stroke_color = c;
                        }
                        got_stroke = true;
                    }
                    if !got_style {
                        stroke_style = s.stroke_style;
                        stroke_width = s.stroke_width;
                        got_style = true;
                    }
                    if !got_rough {
                        scribbled = s.shape_style == ShapeStyle::Scribbled;
                        got_rough = true;
                    }
                    if !got_font {
                        font_size = s.font_size;
                        got_font = true;
                    }
                    if !got_shape {
                        shape_preset = shape_preset_from_read(s.shape_type, s.radius);
                        got_shape = true;
                    }
                }
                SurfaceElementKind::Connector(c) => {
                    if !got_stroke {
                        if let Some(col) = theme.resolve_color_value(&c.stroke) {
                            stroke_color = col;
                        }
                        got_stroke = true;
                    }
                    if !got_style {
                        stroke_style = c.stroke_style;
                        stroke_width = c.stroke_width;
                        got_style = true;
                    }
                    if !got_rough {
                        scribbled = c.rough;
                        got_rough = true;
                    }
                    if !got_font {
                        font_size = c.label_style.font_size;
                        got_font = true;
                    }
                }
                SurfaceElementKind::Brush(s) | SurfaceElementKind::Highlighter(s) => {
                    if !got_stroke {
                        if let Some(col) = theme.resolve_color_value(&s.color) {
                            stroke_color = col;
                        }
                        got_stroke = true;
                    }
                    if !got_style {
                        stroke_width = s.line_width;
                        got_style = true;
                    }
                }
                SurfaceElementKind::Text(t) => {
                    if !got_stroke {
                        if let Some(col) = theme.resolve_color_value(&t.color) {
                            stroke_color = col;
                        }
                        got_stroke = true;
                    }
                    if !got_font {
                        font_size = t.font_size;
                        got_font = true;
                    }
                }
                _ => {}
            }
        }
    }

    if !has_any {
        return None;
    }
    Some(ElementToolbarSummary {
        has_fill,
        has_stroke,
        has_stroke_style,
        has_stroke_width,
        has_rough_style,
        has_font_size,
        has_shape_type,
        has_note_display,
        fill_color,
        stroke_color,
        stroke_style,
        stroke_width,
        scribbled,
        font_size,
        shape_preset,
        note_in_page,
    })
}
