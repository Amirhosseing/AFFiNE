use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

use blocksuite_editor::scroll::{ScrollAxis, wheel_delta};
use ui::{
    AnyElement, App, AvailableSpace, ElementId, InteractiveElement, IntoElement, ParentElement,
    Pixels, RenderOnce, Styled, TextStyle, Window, canvas, div, px,
};

use ui_kit::{ScrollAnchor, VirtualList, VirtualListMetrics, VirtualWindow};

use crate::doc_store::{DesktopDocMeta, DocViews};

pub(super) fn vertical_scroll(
    id: impl Into<ElementId>,
    content: impl IntoElement,
) -> impl IntoElement {
    ui::ViewElement::new(ScrollView {
        id: id.into(),
        content: content.into_any_element(),
    })
}

struct ScrollView {
    id: ElementId,
    content: AnyElement,
}

impl RenderOnce for ScrollView {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let scroll = window.use_keyed_state(self.id.clone(), app, |_, _| 0.0_f32);
        let offset = *scroll.read(app);
        let measured = Rc::new(Cell::new(0.0_f32));
        let wheel_scroll = scroll.clone();
        let wheel_limit = Rc::clone(&measured);
        let measure = canvas(
            move |bounds, window, app| {
                let visible_height: f32 = window.content_mask().bounds.size.height.into();
                let content_height: f32 = bounds.size.height.into();
                let limit = (content_height - visible_height).max(0.0);
                measured.set(limit);
                if offset > limit {
                    window.defer(app, move |_, app| {
                        scroll.update(app, |offset, cx| {
                            if *offset > limit {
                                *offset = limit;
                                cx.notify();
                            }
                        });
                    });
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();

        div()
            .id(self.id)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .overflow_hidden()
            .on_scroll(move |event, _, app| {
                wheel_scroll.update(app, |offset, cx| {
                    let (_, dy) = wheel_delta(event, 0.0);
                    let mut axis = ScrollAxis::new(*offset, wheel_limit.get());
                    if axis.apply(dy) {
                        *offset = axis.offset;
                        cx.stop_propagation();
                        cx.notify();
                    }
                });
            })
            .child(
                div()
                    .relative()
                    .top(px(-offset))
                    .flex_shrink(0.0)
                    .w_full()
                    .child(self.content)
                    .child(measure),
            )
    }
}

pub(super) fn doc_identity(id: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    id.hash(&mut hasher);
    hasher.finish()
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct DocRowKey {
    pub(super) id: String,
    content: u64,
}

impl DocRowKey {
    pub(super) fn explorer(doc: &DesktopDocMeta, views: &DocViews) -> Self {
        let mut tags = DefaultHasher::new();
        for tag in &doc.tags {
            (tag.as_str(), views.tag_label(tag)).hash(&mut tags);
        }
        Self::new(
            doc,
            (
                tags.finish(),
                &doc.summary,
                doc.default_mode == affine_store::directory::DocMode::Page,
            ),
        )
    }

    pub(super) fn trash(doc: &DesktopDocMeta) -> Self {
        Self::new(doc, ())
    }

    fn new(doc: &DesktopDocMeta, content: impl Hash) -> Self {
        let mut hasher = DefaultHasher::new();
        (&doc.title, doc.updated_at_ms, content).hash(&mut hasher);
        Self {
            id: doc.id.clone(),
            content: hasher.finish(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RowStyle {
    List { selecting: bool },
    Grid { selecting: bool },
    Trash,
}

impl RowStyle {
    fn columns(self) -> usize {
        if matches!(self, Self::Grid { .. }) {
            2
        } else {
            1
        }
    }

    fn min_height(self) -> f32 {
        if matches!(self, Self::Grid { .. }) {
            160.0
        } else {
            38.0
        }
    }

    fn bottom_padding(self) -> f32 {
        if self == Self::Trash { 0.0 } else { 20.0 }
    }
}

#[derive(PartialEq)]
pub(super) struct RowGeometry {
    pub(super) width: Pixels,
    pub(super) rem: Pixels,
    pub(super) scale: f32,
    pub(super) text: TextStyle,
    pub(super) style: RowStyle,
}

pub(super) struct RowLayout {
    documents: Rc<Vec<DocRowKey>>,
    geometry: Option<RowGeometry>,
    list: VirtualList,
    measured: Vec<bool>,
    first_unmeasured: usize,
    scroll: f32,
    wheel: Vec<f32>,
    pending_anchor: Option<ScrollAnchor>,
}

impl Default for RowLayout {
    fn default() -> Self {
        Self {
            documents: Rc::new(Vec::new()),
            geometry: None,
            list: VirtualList::fixed(0, 0.0),
            measured: Vec::new(),
            first_unmeasured: 0,
            scroll: 0.0,
            wheel: Vec::new(),
            pending_anchor: None,
        }
    }
}

impl RowLayout {
    pub(super) fn configure(
        &mut self,
        documents: impl Into<Rc<Vec<DocRowKey>>>,
        geometry: RowGeometry,
    ) {
        let documents = documents.into();
        let same_geometry = self.geometry.as_ref() == Some(&geometry);
        if same_geometry {
            if Rc::ptr_eq(&self.documents, &documents) {
                return;
            }
            if *self.documents == *documents {
                self.documents = documents;
                return;
            }
        }

        let columns = geometry.style.columns();
        let old_columns = self.geometry.as_ref().map_or(1, |old| old.style.columns());
        let anchor = self.list.capture_anchor(self.scroll).and_then(|anchor| {
            let positions: HashMap<_, _> = documents
                .iter()
                .enumerate()
                .map(|(index, key)| (&key.id, index / columns))
                .collect();
            let start = anchor.index * old_columns;
            let (before, from_start) = self.documents.split_at(start);
            let (row, after) = from_start.split_at(from_start.len().min(old_columns));
            let locate = |key: &DocRowKey| positions.get(&key.id).copied();
            row.iter()
                .find_map(locate)
                .map(|index| ScrollAnchor { index, ..anchor })
                .or_else(|| {
                    after
                        .iter()
                        .chain(before.iter().rev())
                        .find_map(locate)
                        .map(|index| ScrollAnchor {
                            index,
                            offset_in_item: 0.0,
                        })
                })
        });
        let estimate = geometry.style.min_height();
        let row_count = documents.len().div_ceil(columns);
        let mut measured = vec![false; row_count];
        self.list = if same_geometry {
            let heights: HashMap<_, _> = self
                .documents
                .chunks(old_columns)
                .enumerate()
                .filter(|(index, _)| self.measured[*index])
                .filter_map(|(index, row)| Some((row, self.list.item_height(index)?)))
                .collect();
            VirtualList::variable(
                documents
                    .chunks(columns)
                    .zip(&mut measured)
                    .map(|(row, measured)| {
                        let height = heights.get(row);
                        *measured = height.is_some();
                        height.copied().unwrap_or(estimate)
                    })
                    .collect(),
            )
        } else {
            VirtualList::fixed(row_count, estimate)
        };
        self.first_unmeasured = measured
            .iter()
            .position(|measured| !measured)
            .unwrap_or(row_count);
        self.measured = measured;
        self.geometry = Some(geometry);
        self.documents = documents;
        self.pending_anchor = anchor;
        if anchor.is_none() {
            self.scroll = 0.0;
        }
    }

    fn padding(&self) -> f32 {
        self.geometry
            .as_ref()
            .map_or(0.0, |g| g.style.bottom_padding())
    }

    fn limit(&self, viewport: f32) -> f32 {
        (self.list.total_height() + self.padding() - viewport).max(0.0)
    }

    pub(super) fn queue_wheel(&mut self, delta: f32, viewport: f32) -> bool {
        if delta == 0.0 || !delta.is_finite() {
            return false;
        }
        if self.wheel.is_empty() {
            let at_top = delta > 0.0 && self.scroll == 0.0;
            let at_bottom = delta < 0.0
                && self.first_unmeasured == self.list.len()
                && self.scroll >= self.limit(viewport);
            if at_top || at_bottom {
                return false;
            }
        }
        self.wheel.push(delta);
        true
    }

    pub(super) fn window(&self, height: f32, overscan: f32) -> VirtualWindow {
        // Give the list only the viewport space that excludes the bottom padding.
        let scroll = self.scroll;
        let height = height.min((self.list.total_height() - scroll).max(0.0));
        self.list.window(height, scroll, overscan)
    }

    pub(super) fn prepare_window(
        &mut self,
        viewport: f32,
        overscan: f32,
        mut measure: impl FnMut(usize, f32, &[DocRowKey]) -> f32,
    ) -> VirtualWindow {
        if let Some(anchor) = self.pending_anchor.take() {
            self.measure_through(anchor.index + 1, 0.0, &mut measure);
            self.scroll = self.resolve(anchor);
        }

        if !self.wheel.is_empty() {
            self.measure_through(0, self.scroll + viewport, &mut measure);
            self.scroll = self.scroll.min(self.limit(viewport));
        }
        let mut wheel = std::mem::take(&mut self.wheel).into_iter().peekable();
        while let Some(delta) = wheel.next() {
            let target = (self.scroll - delta).max(0.0);
            if wheel.peek().is_none() {
                self.scroll = target;
            } else {
                self.measure_through(0, target + viewport, &mut measure);
                self.scroll = target.min(self.limit(viewport));
            }
        }
        self.measure_through(0, self.scroll + viewport + overscan, &mut measure);
        self.scroll = self.scroll.min(self.limit(viewport));
        self.window(viewport, overscan)
    }

    fn measure_through(
        &mut self,
        row_count: usize,
        bottom: f32,
        measure: &mut impl FnMut(usize, f32, &[DocRowKey]) -> f32,
    ) {
        let mut index = self.first_unmeasured;
        let Some(mut top) = self.list.item_offset(index) else {
            return;
        };
        if index >= row_count && top >= bottom {
            return;
        }

        // Complete the prefix in row order so wheel offsets use measured heights.
        let columns = self.geometry.as_ref().map_or(1, |g| g.style.columns());
        let mut updated = None;
        while index < self.measured.len() && (index < row_count || top < bottom) {
            let previous = self.list.item_height(index).unwrap_or_default();
            let height = if self.measured[index] {
                previous
            } else {
                self.measured[index] = true;
                let height = measure(index, top, self.row(index, columns));
                if height != previous {
                    let heights = updated.get_or_insert_with(|| match self.list.metrics() {
                        VirtualListMetrics::Fixed { count, item_height } => {
                            vec![*item_height; *count]
                        }
                        VirtualListMetrics::Variable { heights, .. } => heights.clone(),
                    });
                    heights[index] = height;
                }
                height
            };
            top += height;
            index += 1;
        }
        self.first_unmeasured = self.measured[index..]
            .iter()
            .position(|measured| !measured)
            .map_or(self.measured.len(), |next| index + next);
        if let Some(heights) = updated {
            self.list = VirtualList::variable(heights);
        }
    }

    fn row(&self, index: usize, columns: usize) -> &[DocRowKey] {
        let start = index * columns;
        &self.documents[start..(start + columns).min(self.documents.len())]
    }

    fn resolve(&self, anchor: ScrollAnchor) -> f32 {
        let start = self.list.item_offset(anchor.index).unwrap_or_default();
        let height = self.list.item_height(anchor.index).unwrap_or_default();
        (start + anchor.offset_in_item).min((start + height).next_down().max(start))
    }
}

pub(super) fn virtual_scroll(
    id: impl Into<ElementId>,
    state_key: impl Into<ElementId>,
    documents: Vec<DocRowKey>,
    style: RowStyle,
    render: impl Fn(&[DocRowKey], &App) -> AnyElement + 'static,
) -> impl IntoElement {
    virtual_scroll_shared(id, state_key, Rc::new(documents), style, render)
}

pub(super) fn virtual_scroll_shared(
    id: impl Into<ElementId>,
    state_key: impl Into<ElementId>,
    documents: Rc<Vec<DocRowKey>>,
    style: RowStyle,
    render: impl Fn(&[DocRowKey], &App) -> AnyElement + 'static,
) -> impl IntoElement {
    ui::ViewElement::new(VirtualScroll {
        id: id.into(),
        state_key: state_key.into(),
        documents,
        style,
        render,
    })
}

struct VirtualScroll<F> {
    id: ElementId,
    state_key: ElementId,
    documents: Rc<Vec<DocRowKey>>,
    style: RowStyle,
    render: F,
}

impl<F: Fn(&[DocRowKey], &App) -> AnyElement + 'static> RenderOnce for VirtualScroll<F> {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.state_key, app, |_, _| {
            Rc::new(RefCell::new(RowLayout::default()))
        });
        let rows = Rc::clone(state.read(app));
        let viewport = Rc::new(Cell::new(0.0_f32));
        let wheel_viewport = Rc::clone(&viewport);
        let style = self.style;
        let draw = canvas(
            move |bounds, window, app| {
                let height: f32 = bounds.size.height.into();
                viewport.set(height);
                let mut rows = rows.borrow_mut();
                rows.configure(
                    self.documents,
                    RowGeometry {
                        width: bounds.size.width,
                        rem: window.rem_size(),
                        scale: window.scale_factor(),
                        text: window.text_style(),
                        style,
                    },
                );
                let overscan = 120.0;
                let available = ui::size(bounds.size.width.into(), AvailableSpace::MaxContent);
                let layout_row = |keys: &[DocRowKey], window: &mut Window, app: &mut App| {
                    let content = (self.render)(keys, app);
                    let mut element = div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .child(content)
                        .into_any_element();
                    let height = element.layout_as_root(available, window, app).height.into();
                    (element, height)
                };
                let mut measured = VecDeque::new();
                let mounted = rows.prepare_window(height, overscan, |index, top, keys| {
                    let (element, row_height) = layout_row(keys, window, app);
                    // Keep enough elements for the viewport if the wheel reaches the end.
                    let before = top - height - 2.0 * overscan;
                    while measured.front().is_some_and(|&(_, end, _)| end <= before) {
                        measured.pop_front();
                    }
                    measured.push_back((index, top + row_height, element));
                    row_height
                });
                let columns = style.columns();
                let mut elements = Vec::with_capacity(mounted.visible_range.len());
                for index in mounted.visible_range {
                    while measured.front().is_some_and(|&(row, _, _)| row < index) {
                        measured.pop_front();
                    }
                    let element = if measured.front().is_some_and(|&(row, _, _)| row == index) {
                        measured.pop_front().map(|(_, _, element)| element)
                    } else {
                        None
                    }
                    .unwrap_or_else(|| layout_row(rows.row(index, columns), window, app).0);
                    let top = rows.list.item_offset(index).unwrap_or_default() - rows.scroll;
                    elements.push((element, bounds.origin + ui::point(px(0.0), px(top))));
                }
                drop(rows);
                for (element, origin) in &mut elements {
                    element.prepaint_at(*origin, window, app);
                }
                elements
            },
            |_, mut elements, window, app| {
                for (element, _) in &mut elements {
                    element.paint(window, app);
                }
            },
        )
        .size_full();

        div()
            .id(self.id)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .on_scroll(move |event, _, app| {
                state.update(app, |rows, cx| {
                    let mut rows = rows.borrow_mut();
                    let (_, dy) = wheel_delta(event, 0.0);
                    if rows.queue_wheel(dy, wheel_viewport.get()) {
                        cx.stop_propagation();
                        cx.notify();
                    }
                });
            })
            .child(draw)
    }
}

#[cfg(test)]
impl RowLayout {
    pub(super) fn shares_documents(&self, documents: &Rc<Vec<DocRowKey>>) -> bool {
        Rc::ptr_eq(&self.documents, documents)
    }
}
