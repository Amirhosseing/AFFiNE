//! Heading shortcuts on the right edge of a Page pane.

use std::rc::Rc;

use ui::{
    App, BoxShadow, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, ViewElement, Window, div, hsla,
    px,
};

use crate::{
    DesktopFlexExt, DesktopPalette,
    doc_store::{DesktopDocStore, OutlineHeading},
    split_view::{DocViewMode, PaneId},
    workbench::DesktopShellView,
};

const ROW_HEIGHT: f32 = 24.0;
const TICK_HEIGHT: f32 = 16.0;
const PANEL_PADDING: f32 = 8.0;
const RAIL_WIDTH: f32 = 36.0;

pub(crate) fn render_outline_rail(
    pane: PaneId,
    doc: &str,
    store: &DesktopDocStore,
    height: f32,
    palette: DesktopPalette,
    cx: &Context<DesktopShellView>,
) -> Option<impl IntoElement + use<>> {
    if height < ROW_HEIGHT + 2.0 * PANEL_PADDING + 2.0 || store.get_doc(doc).is_none() {
        return None;
    }
    Some(ViewElement::new(OutlineRail {
        shell: cx.entity(),
        workspace: store.active_workspace().id.clone(),
        pane,
        doc: doc.to_owned(),
        height,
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
            .items_center();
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
                .w(px(200.0))
                .p(px(PANEL_PADDING))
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

            let content_height = headings.len() as f32 * ROW_HEIGHT;
            let max_list_height = (self.height - 2.0 * PANEL_PADDING - 2.0).min(384.0);
            let mut rows = div().flex().flex_col().w_full();
            for heading in headings.iter() {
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
            let panel = if content_height > max_list_height {
                panel.child(div().h(px(max_list_height)).flex().flex_col().child(
                    super::vertical_scroll(
                        format!(
                            "desktop.outline.rail.scroll.{}/{}/{}",
                            self.workspace, self.pane, self.doc
                        ),
                        rows,
                    ),
                ))
            } else {
                panel.child(rows)
            };
            div()
                .flex()
                .items_center()
                .child(panel)
                .child(div().w(px(RAIL_WIDTH)))
        } else {
            let mut ticks = div().w(px(RAIL_WIDTH)).pr(px(4.0)).flex().flex_col();
            ticks.style().align_items = Some(ui::AlignItems::FlexEnd);
            let tick_limit = ((self.height - 2.0 * PANEL_PADDING) / TICK_HEIGHT)
                .floor()
                .clamp(1.0, 16.0) as usize;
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
            .top_0()
            .bottom(px(0.0))
            .right(px(8.0))
            .flex()
            .flex_col()
            .justify_center()
            .child(rail.child(content))
            .into_any_element()
    }
}
