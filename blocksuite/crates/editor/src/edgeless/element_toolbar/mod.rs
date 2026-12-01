//! Floating property toolbar (`Element Toolbar`) above selected Edgeless elements
//! (`Shape`, `Note`, `Connector`, `Brush`/`Highlighter`, `Text`, `Frame`, `Group`, `Mindmap`,
//! canvas media/embed blocks, and multi-select).

mod align_and_pickers;
mod bar_items;
mod color_popover;
mod media_toolbar;
mod more_menu;
mod note_style_panel;
mod palettes;
mod popovers;
mod render;
mod summary;
mod typography;
mod widgets;

pub use palettes::{
    BRUSH_LINE_WIDTHS, DEFAULT_HIGHLIGHTER_LINE_WIDTH, DEFAULT_PALETTES, FONT_SIZE_LIST,
    HIGHLIGHTER_LINE_WIDTHS, NOTE_BACKGROUND_PALETTES, PaletteSwatch, SHAPE_TEXT_PALETTES,
    adjust_color_alpha, color_value_matches_swatch, is_neutral_shape_text_color,
    is_transparent_color, json_to_color_value, measure_surface_text_xywh, palette_for_slot,
    parse_custom_hex_color, shape_text_color_for_fill,
};
pub use render::build_edgeless_element_toolbar;
pub use summary::{summarize_element_toolbar, sync_selection_from_snapshot};

use blocksuite_playground_doc::read::{
    ColorValue, ConnectorMode, EndpointStyle, MindmapLayoutType, MindmapStyle, StrokeStyle,
    TextAlign,
};
use ui::{Context, Hsla, Window};

use super::{
    EDGELESS_VIEWPORT_ID, EdgelessAuthoringState, EdgelessCamera, ShapePreset, SpatialItemInfo,
    SpatialItemKind, WorldRect, note_border_radius, note_border_style, note_collapse, note_scale,
    note_shadow_type, parse_xywh, prop_bool, prop_f32, resolve_edgeless_color,
};

/// Note shadow style presets matching BlockSuite `blocks/note/src/configs/toolbar.ts`
/// and `edgeless-note-shadow-menu.ts` (6 presets including `Float`).
pub const NOTE_SHADOW_PRESETS: [(&str, &str, &str); 6] = [
    ("none", "No shadow", ""),
    ("box", "Default", "--affine-note-shadow-box"),
    ("film", "Film", "--affine-note-shadow-film"),
    ("sticker", "Sticker", "--affine-note-shadow-sticker"),
    ("paper", "Paper", "--affine-note-shadow-paper"),
    ("float", "Float", "--affine-note-shadow-float"),
];

/// Note border width presets matching BlockSuite `NOTE_BORDER_SIZE_OPTIONS`.
pub const NOTE_BORDER_SIZES: [f64; 6] = [2.0, 4.0, 6.0, 8.0, 10.0, 12.0];

/// Note corner radius presets matching BlockSuite `NOTE_CORNER_RADIUS_OPTIONS`.
pub const NOTE_CORNER_RADII: [(&str, f64); 5] = [
    ("None", 0.0),
    ("S", 8.0),
    ("M", 16.0),
    ("L", 24.0),
    ("XL", 32.0),
];

/// Note and canvas media scale presets matching BlockSuite `edgeless-note-scale-menu`.
pub const NOTE_SCALE_PRESETS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

/// Which color swatch picker sub-pill is currently open on the element toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementColorSlot {
    Fill,
    Stroke,
    Text,
}

/// Which secondary dropdown/sub-pill is currently open on the element toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementSubMenu {
    Align,
    ShapeType,
    ConnectorMode,
    ConnectorCaps,
    TextAlign,
    LineWidth,
    FontSize,
    FontFamily,
    FontWeight,
    NoteStyle,
    NoteShadow,
    NoteScale,
    MediaStyle,
    MediaScale,
    MindmapStyle,
    MindmapLayout,
    More,
}

/// Multi-select alignment, distribution, and auto-arrange operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignOp {
    Left,
    CenterH,
    Right,
    Top,
    CenterV,
    Bottom,
    DistributeH,
    DistributeV,
    AutoArrange,
}

/// Classification of a spatial media/embed block selected on the Edgeless canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceBlockKind {
    Image,
    Attachment,
    Bookmark,
    EmbedLinkedDoc,
    EmbedSyncedDoc,
    ExternalEmbed,
}

/// Summary of a single selected canvas media or embed block (`SpatialItemKind::SurfaceBlock`).
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceBlockToolbarSummary {
    pub block_id: String,
    pub kind: SurfaceBlockKind,
    pub url: Option<String>,
    pub title: String,
    pub caption: String,
    pub card_style: String,
    pub is_embed_view: bool,
    pub can_toggle_view: bool,
    pub can_download: bool,
    pub scale: f32,
    pub rotate_deg: f32,
}

/// Property mutation, sub-picker toggle, or common element action dispatched from
/// `chrome.edgeless_element_toolbar`.
#[derive(Clone, Debug, PartialEq)]
pub enum EdgelessElementAction {
    ToggleColorPicker(ElementColorSlot),
    ToggleSubMenu(ElementSubMenu),
    SetColor {
        slot: ElementColorSlot,
        color: ColorValue,
    },
    BeginCustomColorInput,
    ApplyCustomColor(ElementColorSlot),
    SetFillColor(String),
    SetStrokeColor(String),
    SetTextColor(String),
    SetTextAlign(TextAlign),
    SetStrokeStyle(StrokeStyle),
    SetStrokeWidth(f64),
    ToggleRoughStyle,
    SetFontSize(f64),
    SetFontFamily(&'static str),
    SetFontWeight(&'static str),
    SetItalic(bool),
    SetShapeType(ShapePreset),
    SetConnectorMode(ConnectorMode),
    SetConnectorFrontEndpoint(EndpointStyle),
    SetConnectorRearEndpoint(EndpointStyle),
    FlipConnectorDirection,
    AddConnectorLabel,
    AddText,
    DrawConnector,
    SetNoteShadow(String),
    SetNoteBorderStyle(StrokeStyle),
    SetNoteBorderSize(f64),
    SetNoteBorderRadius(f64),
    ToggleNoteAutoHeight,
    SetNoteScale(f64),
    ToggleNoteDisplayMode,
    SliceNoteAt(usize),
    InsertFrameIntoPage,
    InsertGroupIntoPage,
    WrapInFrame,
    ReleaseFromGroup,
    Rename,
    Group,
    Ungroup,
    Align(AlignOp),
    ToggleLock,
    SetMindmapLayout(MindmapLayoutType),
    SetMindmapStyle(MindmapStyle),
    ToggleMindmapCollapse,
    AddMindmapChild,
    AddMindmapSibling,
    BringToFront,
    BringForward,
    SendBackward,
    SendToBack,
    Copy,
    CopyElementLink,
    CopyAsMarkdown,
    GroupSection,
    Duplicate,
    Delete,
    MediaCaption,
    MediaToggleView,
    MediaSetCardStyle(String),
    MediaOpenLink,
    MediaCopyLink,
    MediaDownload,
    MediaRotateCw,
    MediaSetScale(f64),
    MediaReload,
    MediaInfo,
}

/// Host callback for executing Edgeless element toolbar actions.
pub trait EdgelessElementToolbarHost: 'static + Sized {
    fn edgeless_element_action(
        &mut self,
        action: EdgelessElementAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    );

    fn begin_element_toolbar_drag(
        &mut self,
        event: &ui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
}

/// Summary of a selected Mindmap node (or root) for Mindmap toolbar controls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MindmapToolbarSummary {
    pub mindmap_id: String,
    pub node_id: String,
    pub layout_type: MindmapLayoutType,
    pub style: MindmapStyle,
    pub is_root: bool,
    pub has_children: bool,
    pub collapsed: bool,
}

/// Summarized capabilities and representative active values of the current Edgeless selection.
#[derive(Clone, Debug)]
pub struct ElementToolbarSummary {
    pub is_locked: bool,
    pub can_release_from_group: bool,
    pub can_wrap_frame: bool,
    pub can_group: bool,
    pub can_frame_section: bool,
    pub can_group_section: bool,
    pub can_copy_markdown: bool,
    pub has_shape_grip: bool,
    pub can_align: bool,
    pub can_distribute: bool,
    pub can_draw_connector: bool,
    pub has_fill: bool,
    pub has_stroke: bool,
    pub has_text_color: bool,
    pub has_text_align: bool,
    pub has_stroke_style: bool,
    pub has_stroke_width: bool,
    pub has_rough_style: bool,
    pub has_font_size: bool,
    pub has_shape_type: bool,
    pub has_connector_props: bool,
    pub shape_has_text: bool,
    pub connector_has_label: bool,
    pub can_add_text: bool,
    pub has_note_display: bool,
    pub has_note_shadow: bool,
    pub note_is_page_root: bool,
    pub has_frame_actions: bool,
    pub has_group_actions: bool,
    pub is_highlighter_width: bool,
    pub is_note_fill: bool,
    pub is_shape_text: bool,
    pub mindmap: Option<MindmapToolbarSummary>,
    pub surface_block: Option<SurfaceBlockToolbarSummary>,
    pub fill_color: Hsla,
    pub stroke_color: Hsla,
    pub text_color: Hsla,
    pub fill_color_value: ColorValue,
    pub stroke_color_value: ColorValue,
    pub text_color_value: ColorValue,
    pub text_align: TextAlign,
    pub stroke_style: StrokeStyle,
    pub stroke_width: f64,
    pub scribbled: bool,
    pub font_size: f64,
    typography: Option<typography::ElementTypography>,
    pub shape_preset: ShapePreset,
    pub connector_mode: ConnectorMode,
    pub front_endpoint: EndpointStyle,
    pub rear_endpoint: EndpointStyle,
    pub note_in_page: bool,
    pub note_shadow: String,
    pub note_border_style: StrokeStyle,
    pub note_border_size: f64,
    pub note_border_radius: f64,
    pub note_auto_height: bool,
    pub note_scale: f32,
}
