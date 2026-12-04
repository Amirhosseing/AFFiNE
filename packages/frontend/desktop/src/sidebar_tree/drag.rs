//! Pointer capture and drop indicators for drags of sidebar rows onto the Organize tree and
//! onto tags.

use std::{cell::RefCell, rc::Rc};

use affine_client::organize::{DropSource, FolderDrop};
use ui::{
    AnyElement, Bounds, Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, Point, Styled, canvas, div, px,
};

use super::{SidebarRow, SidebarRowIndex};
use crate::{
    DesktopPalette,
    doc_store::{DesktopDocStore, DocViews},
    sidebar::SidebarSection,
    workbench::DesktopShellView,
};

#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) enum DropRow {
    Folder(String),
    Doc(String),
    Root,
    Tag(String),
}

/// The row that a sidebar drag holds.
#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) enum SidebarDragSource {
    /// A folder or a document link of the Organize tree, by its row ID.
    Row(String),
    /// A document row outside the Organize tree.
    Doc(String),
}

impl<'a> From<&'a SidebarDragSource> for DropSource<'a> {
    fn from(source: &'a SidebarDragSource) -> Self {
        match source {
            SidebarDragSource::Row(id) => Self::Row(id),
            SidebarDragSource::Doc(id) => Self::Doc(id),
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum Edge {
    Before,
    Inside,
    After,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct DropTarget {
    row: DropRow,
    edge: Edge,
}

impl DropTarget {
    pub(crate) fn placement(&self) -> FolderDrop<'_> {
        match (&self.row, self.edge) {
            (DropRow::Root, _) => FolderDrop::Root,
            (DropRow::Tag(id), _) => FolderDrop::Tag(id),
            (DropRow::Folder(id) | DropRow::Doc(id), Edge::Before) => FolderDrop::Before(id),
            (DropRow::Folder(id) | DropRow::Doc(id), Edge::After) => FolderDrop::After(id),
            (DropRow::Folder(id) | DropRow::Doc(id), Edge::Inside) => FolderDrop::Inside(id),
        }
    }
}

#[derive(Debug)]
pub(crate) struct SidebarDrag {
    pub(crate) source: SidebarDragSource,
    workspace: String,
    origin: Point<Pixels>,
    pub(crate) active: bool,
    pub(crate) canceled: bool,
    pub(crate) target: Option<DropTarget>,
}

impl SidebarDrag {
    pub(crate) fn belongs_to(&self, store: &DesktopDocStore) -> bool {
        self.workspace == store.active_workspace().id && !store.is_readonly_sqlite()
    }

    pub(crate) fn cross_threshold(&mut self, position: Point<Pixels>) -> bool {
        let dx: f32 = (position.x - self.origin.x).into();
        let dy: f32 = (position.y - self.origin.y).into();
        self.active |= dx * dx + dy * dy > 16.0;
        self.active
    }
}

#[derive(Debug)]
struct Hit {
    bounds: Bounds<Pixels>,
    clipped: Bounds<Pixels>,
    row: DropRow,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct DragRows(Rc<RefCell<Vec<Hit>>>);

impl DragRows {
    pub(crate) fn target_at(&self, point: Point<Pixels>) -> Option<DropTarget> {
        let rows = self.0.borrow();
        let hit = rows.iter().find(|hit| hit.clipped.contains(&point))?;
        let fraction = f32::from(point.y - hit.bounds.top()) / f32::from(hit.bounds.size.height);
        let edge = match hit.row {
            DropRow::Folder(_) if fraction < 0.25 => Edge::Before,
            DropRow::Folder(_) if fraction > 0.75 => Edge::After,
            DropRow::Folder(_) | DropRow::Root | DropRow::Tag(_) => Edge::Inside,
            DropRow::Doc(_) if fraction < 0.5 => Edge::Before,
            DropRow::Doc(_) => Edge::After,
        };
        Some(DropTarget {
            row: hit.row.clone(),
            edge,
        })
    }
}

pub(super) fn drop_row(
    row: &SidebarRow,
    element: AnyElement,
    index: &SidebarRowIndex,
    store: &DesktopDocStore,
    views: &DocViews,
    palette: DesktopPalette,
    cx: &Context<DesktopShellView>,
) -> AnyElement {
    if store.is_readonly_sqlite() {
        return element;
    }
    let (row, source) = match row {
        SidebarRow::Folder { id, .. } => (
            Some(DropRow::Folder(id.clone())),
            Some(SidebarDragSource::Row(id.clone())),
        ),
        SidebarRow::FolderDoc { link_id, .. } => (
            Some(DropRow::Doc(link_id.clone())),
            Some(SidebarDragSource::Row(link_id.clone())),
        ),
        SidebarRow::Section(SidebarSection::Folders) => (Some(DropRow::Root), None),
        SidebarRow::Tag(index) => (
            views
                .tags
                .get(*index)
                .map(|tag| DropRow::Tag(tag.definition.id.clone())),
            None,
        ),
        SidebarRow::Favorite(doc_id) | SidebarRow::GroupDoc { doc_id, .. } => {
            (None, Some(SidebarDragSource::Doc(doc_id.clone())))
        }
        SidebarRow::LinkedDoc { path, .. } => {
            (None, Some(SidebarDragSource::Doc(path.doc_id().to_owned())))
        }
        _ => return element,
    };
    let edge = index
        .drag
        .as_ref()
        .and_then(|drag| drag.target.as_ref())
        .filter(|target| Some(&target.row) == row.as_ref())
        .map(|target| target.edge);
    let top = if row == Some(DropRow::Root) { 4.0 } else { 0.0 };
    let mut wrapper = div().w_full().flex_shrink(0.0).child(element);
    if let Some(row) = row {
        let hits = index.drag_rows.clone();
        wrapper = wrapper.child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let clipped = bounds.intersect(&window.content_mask().bounds);
                    if clipped.size.width > px(0.0) && clipped.size.height > px(0.0) {
                        hits.0.borrow_mut().push(Hit {
                            bounds,
                            clipped,
                            row,
                        });
                    }
                },
            )
            .absolute()
            .top(px(top))
            .bottom(px(0.0))
            .left(px(0.0))
            .right(px(0.0)),
        );
    }
    if let Some(source) = source {
        wrapper = wrapper.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, event: &ui::MouseDownEvent, window, _| {
                if !window.last_input_was_touch() && !shell.state.store.is_readonly_sqlite() {
                    shell.sidebar_rows.drag = Some(SidebarDrag {
                        source: source.clone(),
                        workspace: shell.state.store.active_workspace().id.clone(),
                        origin: event.position,
                        active: false,
                        canceled: false,
                        target: None,
                    });
                }
            }),
        );
    }
    if let Some(edge) = edge {
        let indicator = div()
            .absolute()
            .left(px(4.0))
            .right(px(4.0))
            .rounded(px(3.0));
        wrapper = wrapper.child(match edge {
            Edge::Before => indicator.top(px(top)).h(px(2.0)).bg(palette.accent),
            Edge::After => indicator.bottom(px(0.0)).h(px(2.0)).bg(palette.accent),
            Edge::Inside => indicator
                .top(px(top))
                .bottom(px(0.0))
                .border(px(1.0))
                .border_color(palette.accent),
        });
    }
    wrapper.into_any_element()
}
