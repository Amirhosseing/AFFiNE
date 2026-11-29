//! Floating property toolbar (`Element Toolbar`) above selected Edgeless elements
//! (`Shape`, `Note`, `Connector`, `Text`, `Frame`).

mod render;
mod summary;

pub use render::build_edgeless_element_toolbar;
pub use summary::summarize_element_toolbar;

use blocksuite_playground_doc::read::StrokeStyle;
use ui::{Context, Hsla, Window};

use super::{
    EDGELESS_VIEWPORT_ID, EdgelessAuthoringState, EdgelessCamera, ShapePreset, SpatialItemKind,
    resolve_edgeless_color,
};

/// BlockSuite standard shape/note/frame fill palette tokens.
pub const FILL_PALETTE: [(&str, &str); 6] = [
    ("yellow", "--affine-palette-shape-yellow"),
    ("blue", "--affine-palette-shape-blue"),
    ("green", "--affine-palette-shape-green"),
    ("red", "--affine-palette-shape-red"),
    ("purple", "--affine-palette-shape-purple"),
    ("white", "--affine-palette-shape-white"),
];

/// BlockSuite standard line/stroke/text palette tokens.
pub const STROKE_PALETTE: [(&str, &str); 6] = [
    ("black", "--affine-palette-line-black"),
    ("blue", "--affine-palette-line-blue"),
    ("green", "--affine-palette-line-green"),
    ("red", "--affine-palette-line-red"),
    ("purple", "--affine-palette-line-purple"),
    ("orange", "--affine-palette-line-orange"),
];

/// Supported stroke width tiers in world pixels.
pub const STROKE_WIDTH_TIERS: [f64; 4] = [2.0, 4.0, 6.0, 8.0];
/// Supported font size tiers in world pixels.
pub const FONT_SIZE_TIERS: [f64; 4] = [16.0, 20.0, 24.0, 32.0];

/// Which color swatch picker sub-pill is currently open on the element toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementColorSlot {
    Fill,
    Stroke,
}

/// Property mutation, sub-picker toggle, or common element action dispatched from
/// `chrome.edgeless_element_toolbar`.
#[derive(Clone, Debug, PartialEq)]
pub enum EdgelessElementAction {
    ToggleColorPicker(ElementColorSlot),
    SetFillColor(String),
    SetStrokeColor(String),
    SetStrokeStyle(StrokeStyle),
    SetStrokeWidth(f64),
    ToggleRoughStyle,
    SetFontSize(f64),
    SetShapeType(ShapePreset),
    ToggleNoteDisplayMode,
    BringForward,
    SendBackward,
    Duplicate,
    Delete,
}

/// Host callback for executing Edgeless element toolbar actions.
pub trait EdgelessElementToolbarHost: 'static + Sized {
    fn edgeless_element_action(
        &mut self,
        action: EdgelessElementAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
}

/// Summarized capabilities and representative active values of the current Edgeless selection.
#[derive(Clone, Debug)]
pub struct ElementToolbarSummary {
    pub has_fill: bool,
    pub has_stroke: bool,
    pub has_stroke_style: bool,
    pub has_stroke_width: bool,
    pub has_rough_style: bool,
    pub has_font_size: bool,
    pub has_shape_type: bool,
    pub has_note_display: bool,
    pub fill_color: Hsla,
    pub stroke_color: Hsla,
    pub stroke_style: StrokeStyle,
    pub stroke_width: f64,
    pub scribbled: bool,
    pub font_size: f64,
    pub shape_preset: ShapePreset,
    pub note_in_page: bool,
}
