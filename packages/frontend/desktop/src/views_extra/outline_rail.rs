//! Heading shortcuts on the right edge of a Page pane.

use std::rc::Rc;

use blocksuite_editor::scroll::{ScrollAxis, wheel_delta};
use ui::{
    App, BoxShadow, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, ViewElement, Window, div, hsla,
    px,
};
use ui_kit::VirtualList;

use crate::{
    DesktopFlexExt, DesktopPalette,
    doc_store::{DesktopDocStore, OutlineHeading},
    split_view::{DocViewMode, PaneId},
    workbench::DesktopShellView,
};

const ROW_HEIGHT: f32 = 24.0;
const TICK_HEIGHT: f32 = 16.0;
const PANEL_PADDING: f32 = 8.0;
const PANEL_WIDTH: f32 = 200.0;
/// Rows mounted above and below the visible part of the heading list.
const OVERSCAN_ROWS: f32 = 2.0;
/// Width of the tick column, equal to the widest tick.
const RAIL_WIDTH: f32 = 24.0;
/// Distance from the pane edge to the tick column (`right: 22px` in Web).
const RAIL_INSET: f32 = 22.0;
/// Distance from the top of the pane body to the rail (`top: 256px - 52px` in Web).
const RAIL_TOP: f32 = 204.0;
/// Space that the rail keeps free below it (`max-height: calc(100% - 204px - 76px)` in Web).
const RAIL_BOTTOM: f32 = 76.0;
/// Distance that the open panel moves away from the ticks (`translateX(-10px)` in Web).
const PANEL_SHIFT: f32 = 10.0;
/// Panes at or below this width show no outline rail (`width <= 640px` in Web).
pub(super) const HIDDEN_MAX_PANE_WIDTH: f32 = 640.0;

pub(crate) fn render_outline_rail(
    pane: PaneId,
    doc: &str,
    store: &DesktopDocStore,
    width: f32,
    height: f32,
    palette: DesktopPalette,
    cx: &Context<DesktopShellView>,
) -> Option<impl IntoElement + use<>> {
    if width <= HIDDEN_MAX_PANE_WIDTH
        || height - RAIL_TOP - RAIL_BOTTOM < ROW_HEIGHT + 2.0 * PANEL_PADDING + 2.0
        || store.get_doc(doc).is_none()
    {
        return None;
    }
    Some(ViewElement::new(OutlineRail {
        shell: cx.entity(),
        workspace: store.active_workspace().id.clone(),
        pane,
        doc: doc.to_owned(),
        height: height - RAIL_TOP - RAIL_BOTTOM,
        palette,
    }))
}

#[derive(Default)]
struct OutlineCache {
    workspace: String,
    doc: String,
    rev: Option<u64>,
    headings: Rc<[OutlineHeading]>,
}

struct OutlineRail {
    shell: Entity<DesktopShellView>,
    workspace: String,
    pane: PaneId,
    doc: String,
    /// Maximum height of the rail and of its open panel.
    height: f32,
    palette: DesktopPalette,
}

impl RenderOnce for OutlineRail {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let cache = window.use_keyed_state(
            ElementId::NamedInteger(
                SharedString::new_static("outline-rail-cache"),
                ui::hash(&(&self.workspace, self.pane, &self.doc)),
            ),
            app,
            |_, _| OutlineCache::default(),
        );
        let doc_rev = self
            .shell
            .read(app)
            .state
            .store
            .get_doc(&self.doc)
            .map(|entry| entry.revision);
        let headings = {
            let cached = cache.read(app);
            if doc_rev.is_some()
                && cached.workspace == self.workspace
                && cached.doc == self.doc
                && cached.rev == doc_rev
            {
                Rc::clone(&cached.headings)
            } else {
                let shell = &self.shell;
                let doc = &self.doc;
                cache.update(app, |cache, cx| {
                    let store = &shell.read(cx).state.store;
                    store.sync_outline_headings(
                        doc,
                        &mut cache.workspace,
                        &mut cache.doc,
                        &mut cache.rev,
                        &mut cache.headings,
                    );
                    Rc::clone(&cache.headings)
                })
            }
        };
        if headings.is_empty() {
            return ui::Empty.into_any_element();
        }
        let key = format!(
            "desktop.outline.rail.{}/{}/{}",
            self.workspace, self.pane, self.doc
        );
        let hovered = window.use_keyed_state(key.clone(), app, |_, _| false);
        let expanded = *hovered.read(app);
        let palette = self.palette;
        let mut rail = div()
            .id(key)
            .occlude()
            .snapshot(format_args!("desktop.outline.rail.{}", self.pane), None)
            .flex()
            .items_start();
        rail.interactivity().on_hover(move |inside, _, app| {
            hovered.update(app, |hovered, cx| {
                *hovered = *inside;
                cx.notify();
            });
        });
        rail.interactivity()
            .hover_listener_mode(ui::HoverListenerMode::InputModalityIndependent);

        let content = if expanded {
            let panel = div()
                .id("desktop.outline.rail.panel")
                .snapshot(
                    format_args!("desktop.outline.rail.panel.{}", self.pane),
                    None,
                )
                .w(px(PANEL_WIDTH))
                .p(px(PANEL_PADDING))
                .pr(px(PANEL_PADDING / 2.0))
                .flex()
                .flex_col()
                .rounded(px(8.0))
                .border_1()
                .border_color(palette.border)
                .bg(palette.bg_elevated)
                .shadow(
                    [BoxShadow::new(px(0.0), px(6.0), hsla(0.0, 0.0, 0.0, 0.14))
                        .blur_radius(px(16.0))]
                    .into_iter()
                    .collect(),
                );

            let list = VirtualList::fixed(headings.len(), ROW_HEIGHT);
            let list_height = list
                .total_height()
                .min(self.height - 2.0 * PANEL_PADDING - 2.0);
            let max_scroll = list.total_height() - list_height;
            let scroll = window.use_keyed_state(
                ElementId::NamedInteger(
                    SharedString::new_static("desktop.outline.rail.scroll"),
                    ui::hash(&(&self.workspace, self.pane, &self.doc)),
                ),
                app,
                |_, _| 0.0_f32,
            );
            let stored_offset = *scroll.read(app);
            let offset = ScrollAxis::new(stored_offset, max_scroll).offset;
            if offset != stored_offset {
                scroll.update(app, |stored_offset, _| *stored_offset = offset);
            }
            let slice = list.window(list_height, offset, OVERSCAN_ROWS * ROW_HEIGHT);
            let mut rows = div()
                .relative()
                .top(px(slice.leading_spacer - offset))
                .flex()
                .flex_col()
                .w_full();
            for heading in &headings[slice.visible_range] {
                let shell = self.shell.clone();
                let workspace = self.workspace.clone();
                let doc = self.doc.clone();
                let pane = self.pane;
                let block = heading.block_id.clone();
                let mut row = super::button(
                    ElementId::NamedInteger(
                        SharedString::new_static("outline-rail-heading"),
                        ui::hash(&(pane, block.as_str())),
                    ),
                    "",
                    palette,
                    true,
                )
                .snapshot(
                    ui::snap_id!("desktop.outline.rail.heading.{pane}.{block}"),
                    None,
                )
                .h(px(ROW_HEIGHT))
                .min_h(px(ROW_HEIGHT))
                .w_full()
                .pl(px(6.0 + 10.0 * f32::from(heading.level.saturating_sub(1))))
                .child(div().min_w_0().truncate().child(heading.text.clone()))
                .on_click(move |_, _, app| {
                    shell.update(app, |shell, cx| {
                        if shell.state.store.active_workspace().id != workspace {
                            return;
                        }
                        let Some(index) = shell.state.split.panes.iter().position(|p| {
                            p.id == pane
                                && p.active_mode() == DocViewMode::Page
                                && p.active_route().doc_id() == Some(doc.as_str())
                        }) else {
                            return;
                        };
                        if let Some(editor) = shell.editor_host().pane_entity(pane) {
                            shell.state.split.focus_pane(index);
                            editor.update(cx, |view, cx| {
                                view.reveal_linked_block(block.clone(), cx);
                            });
                            cx.notify();
                        }
                    });
                });
                row.style().justify_content = Some(ui::JustifyContent::FlexStart);
                rows = rows.child(row);
            }
            let panel = panel.child(
                div()
                    .id("desktop.outline.rail.list")
                    .h(px(list_height))
                    .w_full()
                    .overflow_hidden()
                    .on_scroll(move |event, _, app| {
                        scroll.update(app, |offset, cx| {
                            let (_, dy) = wheel_delta(event, 0.0);
                            let mut axis = ScrollAxis::new(*offset, max_scroll);
                            if axis.apply(dy) {
                                *offset = axis.offset;
                                cx.stop_propagation();
                                cx.notify();
                            }
                        });
                    })
                    .child(rows),
            );
            div()
                .flex()
                .items_start()
                .child(panel)
                .child(div().w(px(PANEL_SHIFT)))
        } else {
            let mut ticks = div().w(px(RAIL_WIDTH)).flex().flex_col();
            ticks.style().align_items = Some(ui::AlignItems::FlexEnd);
            let tick_limit = (self.height / TICK_HEIGHT).floor().clamp(1.0, 16.0) as usize;
            ticks.children(headings.iter().take(tick_limit).map(|heading| {
                let width = 24.0 - 4.0 * f32::from(heading.level.clamp(1, 3) - 1);
                div().h(px(TICK_HEIGHT)).flex().items_center().child(
                    div()
                        .w(px(width))
                        .h(px(2.0))
                        .rounded(px(1.0))
                        .bg(palette.text_muted)
                        .opacity(0.35),
                )
            }))
        };

        div()
            .absolute()
            .top(px(RAIL_TOP))
            .right(px(RAIL_INSET))
            .child(rail.child(content))
            .into_any_element()
    }
}
