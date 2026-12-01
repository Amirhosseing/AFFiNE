//! In-place live `Y.Text` editing state for a focused `affine:table` cell.

use std::ops::{Deref, DerefMut};

use crate::inline_input::AnchoredInlineInput;

/// Granularity of an active pointer drag inside a focused table cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableCellDragMode {
    #[default]
    Character,
    Word(usize, usize),
    All,
}

/// Which axis `⋯` action menu is currently open on the focused table toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableAxisMenu {
    Row,
    Column,
}

/// Active horizontal drag resizing a table column's width.
#[derive(Clone, Debug, PartialEq)]
pub struct TableColResizeDrag {
    pub column_id: String,
    pub start_screen_x: f32,
    pub start_width: f32,
    pub preview_width: f32,
}

/// Kind of Simple Table hover add-bar drag (right bar = columns, bottom bar = rows, corner = both).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableAddDragKind {
    Row,
    Column,
    Both,
}

/// Active drag on a Simple Table hover add bar or bottom-right corner button.
#[derive(Clone, Debug, PartialEq)]
pub struct TableAddDrag {
    pub block_id: String,
    pub kind: TableAddDragKind,
    pub start_screen: (f32, f32),
    pub preview_rows: isize,
    pub preview_cols: isize,
    pub moved: bool,
}

/// Paint-only hover state for Simple Table (`affine:table`) desktop affordances.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableHoverState {
    pub block_id: Option<String>,
    pub row_id: Option<String>,
    pub column_id: Option<String>,
    pub pointer: Option<(f32, f32)>,
    pub hover_since_ms: f64,
    pub add_drag: Option<TableAddDrag>,
}

/// Focused `affine:table` cell edited directly in place against its live `Y.Text`.
#[derive(Clone, Debug)]
pub struct InlineTableCell {
    pub block_id: String,
    pub row_id: String,
    pub column_id: String,
    pub anchored: AnchoredInlineInput,
    pub goal_x: Option<f32>,
    pub dragging: bool,
    pub drag_mode: TableCellDragMode,
    pub axis_menu: Option<TableAxisMenu>,
    pub col_resize_drag: Option<TableColResizeDrag>,
}

impl Deref for InlineTableCell {
    type Target = AnchoredInlineInput;

    fn deref(&self) -> &Self::Target {
        &self.anchored
    }
}

impl DerefMut for InlineTableCell {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.anchored
    }
}

impl InlineTableCell {
    pub fn new(block_id: String, row_id: String, column_id: String, initial: String) -> Self {
        Self {
            block_id,
            row_id,
            column_id,
            anchored: AnchoredInlineInput::new(initial, true),
            goal_x: None,
            dragging: false,
            drag_mode: TableCellDragMode::Character,
            axis_menu: None,
            col_resize_drag: None,
        }
    }
}
