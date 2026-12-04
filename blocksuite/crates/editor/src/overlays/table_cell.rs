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

/// Press on a Simple Table three-dot axis pill. A release within 10 px opens the axis menu;
/// further movement drags the row or column to the gap under the pointer (BlockSuite
/// `rowDrag` / `columnDrag`).
#[derive(Clone, Debug, PartialEq)]
pub struct TableAxisDrag {
    pub axis: TableAxisMenu,
    /// Visible index of the dragged row or column.
    pub source: usize,
    pub start_screen: (f32, f32),
    pub pointer_screen: (f32, f32),
    /// Whether the pointer has moved more than 10 px along the axis.
    pub active: bool,
    /// Gap (`0..=len`) the release moves the axis into; `None` keeps it in place.
    pub drop_gap: Option<usize>,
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

/// A directional rectangle in the table's visible row and column order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableAreaSelection {
    pub anchor: (usize, usize),
    pub focus: (usize, usize),
}

impl TableAreaSelection {
    pub fn bounds(
        self,
        rows: usize,
        columns: usize,
    ) -> Option<(
        std::ops::RangeInclusive<usize>,
        std::ops::RangeInclusive<usize>,
    )> {
        let (ar, ac) = self.anchor;
        let (fr, fc) = self.focus;
        let first_row = ar.min(fr);
        let first_column = ac.min(fc);
        (first_row < rows && first_column < columns).then(|| {
            (
                first_row..=ar.max(fr).min(rows - 1),
                first_column..=ac.max(fc).min(columns - 1),
            )
        })
    }
}

/// Focused `affine:table` cell edited directly in place against its live `Y.Text`.
#[derive(Clone, Debug)]
pub struct InlineTableCell {
    pub block_id: String,
    pub row_id: String,
    pub column_id: String,
    pub anchored: AnchoredInlineInput,
    pub area: Option<TableAreaSelection>,
    pub goal_x: Option<f32>,
    pub dragging: bool,
    pub drag_mode: TableCellDragMode,
    pub axis_menu: Option<TableAxisMenu>,
    pub col_resize_drag: Option<TableColResizeDrag>,
    pub axis_drag: Option<TableAxisDrag>,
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
    pub fn select_area(&mut self, anchor: (usize, usize), focus: (usize, usize)) {
        self.area = Some(TableAreaSelection { anchor, focus });
        self.axis_menu = None;
        self.goal_x = None;
    }

    pub fn new(block_id: String, row_id: String, column_id: String, initial: String) -> Self {
        Self {
            block_id,
            row_id,
            column_id,
            anchored: AnchoredInlineInput::new(initial, true),
            area: None,
            goal_x: None,
            dragging: false,
            drag_mode: TableCellDragMode::Character,
            axis_menu: None,
            col_resize_drag: None,
            axis_drag: None,
        }
    }
}
