//! Active Edgeless pointer gesture variants and live transform overrides.

use blocksuite_playground_doc::read::ConnectorMode;
use ui::{Pixels, Point};

use super::{HandleKind, QuickConnectDirection, ShapePreset, SpatialItemKind, WorldRect};

#[derive(Clone, Debug)]
pub struct DragItemInitial {
    pub id: String,
    pub kind: SpatialItemKind,
    pub surface_id: Option<String>,
    pub rect: WorldRect,
    pub rotate_deg: f32,
    pub points: Option<Vec<Vec<f64>>>,
    pub connector_source: Option<(Option<String>, Option<[f64; 2]>)>,
    pub connector_target: Option<(Option<String>, Option<[f64; 2]>)>,
    pub connector_label_xywh: Option<[f64; 4]>,
}

/// Active pointer gesture on the Edgeless canvas.
#[derive(Clone, Debug)]
pub enum EdgelessGesture {
    Pan {
        start_screen: Point<Pixels>,
        last_screen: Point<Pixels>,
        moved: bool,
    },
    Marquee {
        start_world: (f32, f32),
        current_world: (f32, f32),
    },
    DragSelection {
        start_world: (f32, f32),
        current_world: (f32, f32),
        initial: Vec<DragItemInitial>,
        shift: bool,
        alt_clone: bool,
        pending_dblclick: Option<(String, (f32, f32))>,
    },
    ResizeSelection {
        handle: HandleKind,
        start_world: (f32, f32),
        current_world: (f32, f32),
        initial_box: WorldRect,
        initial: Vec<DragItemInitial>,
        shift: bool,
        rotate_deg: f32,
    },
    RotateSelection {
        id: String,
        surface_id: Option<String>,
        is_block: bool,
        center_world: (f32, f32),
        start_angle: f64,
        initial_rotate: f64,
        current_rotate: f64,
    },
    CreateShape {
        shape_type: ShapePreset,
        start_world: (f32, f32),
        current_world: (f32, f32),
        shift: bool,
    },
    CreateFrame {
        start_world: (f32, f32),
        current_world: (f32, f32),
    },
    CreateNote {
        start_world: (f32, f32),
        current_world: (f32, f32),
    },
    CreateConnector {
        mode: ConnectorMode,
        source_id: Option<String>,
        source_port: Option<[f64; 2]>,
        source_world: (f32, f32),
        current_world: (f32, f32),
        target_id: Option<String>,
        target_port: Option<[f64; 2]>,
        target_world: Option<(f32, f32)>,
    },
    DragConnectorEndpoint {
        id: String,
        surface_id: String,
        is_start: bool,
        mode: ConnectorMode,
        fixed_id: Option<String>,
        fixed_port: Option<[f64; 2]>,
        fixed_world: (f32, f32),
        current_world: (f32, f32),
        snap_id: Option<String>,
        snap_port: Option<[f64; 2]>,
        snap_world: Option<(f32, f32)>,
    },
    DrawStroke {
        highlighter: bool,
        points_world: Vec<(f64, f64)>,
    },
    QuickConnect {
        source_id: String,
        source_surface_id: String,
        direction: QuickConnectDirection,
        source_world: (f32, f32),
        start_screen: Point<Pixels>,
        current_world: (f32, f32),
        target_id: Option<String>,
        target_port: Option<[f64; 2]>,
        target_world: Option<(f32, f32)>,
        dragged: bool,
    },
    SelectLabelText {
        anchor_utf16: usize,
    },
}

/// Live geometry override applied during an active drag/resize/rotate gesture before commit.
#[derive(Clone, Copy, Debug)]
pub struct LiveGeomOverride {
    pub rect: WorldRect,
    pub rotate_deg: Option<f32>,
    pub delta: (f32, f32),
}
