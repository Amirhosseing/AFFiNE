use std::rc::Rc;

use ui::{
    App, ElementId, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use super::section_title;
use crate::{DesktopPalette, doc_store::OutlineHeading, workbench::DesktopShellView};

const EMPTY_OUTLINE_MESSAGE: &str = "Use headings to create a table of contents.";

#[derive(Default)]
struct OutlineCache {
    workspace: String,
    doc: String,
    rev: Option<u64>,
    headings: Rc<[OutlineHeading]>,
}

pub(super) struct OutlinePanel {
    pub(super) shell: Entity<DesktopShellView>,
    pub(super) doc: String,
    pub(super) workspace: String,
    pub(super) palette: DesktopPalette,
}

impl RenderOnce for OutlinePanel {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let palette = self.palette;
        let cache = window.use_keyed_state(
            ElementId::NamedInteger(
                SharedString::new_static("inspector-outline-cache"),
                ui::hash(&(&self.workspace, &self.doc)),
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
        let body = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w_full()
            .child(section_title("Table of Contents", palette));
        if headings.is_empty() {
            return body.child(
                div()
                    .id("desktop.inspector.outline.empty")
                    .snapshot(
                        ui::snap_id!("desktop.inspector.outline.empty"),
                        Some("desktop.inspector"),
                    )
                    .snapshot_text(EMPTY_OUTLINE_MESSAGE)
                    .text_color(palette.text_muted)
                    .child(EMPTY_OUTLINE_MESSAGE),
            );
        }
        let mut rows = Vec::with_capacity(headings.len());
        for h in headings.iter() {
            let shell = self.shell.clone();
            let doc_id = self.doc.clone();
            let workspace_id = self.workspace.clone();
            let block_id = h.block_id.clone();
            let indent = (h.level.saturating_sub(1) as f32) * 12.0;
            rows.push(
                div()
                    .id(ElementId::NamedInteger(
                        SharedString::new_static("inspector-heading"),
                        ui::hash(&block_id),
                    ))
                    .snapshot(
                        ui::snap_id!("desktop.inspector.heading.{block_id}"),
                        Some("desktop.inspector"),
                    )
                    .h(px(28.0))
                    .flex_shrink(0.0)
                    .flex()
                    .items_center()
                    .pl(px(indent))
                    .truncate()
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(palette.bg_hover))
                    .text_size(px(12.5))
                    .font_weight(if h.level == 1 {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(palette.text_primary)
                    .on_click(move |_, _, app| {
                        shell.update(app, |this, cx| {
                            let pane = this.state.split.active();
                            if pane.active_route().doc_id() != Some(doc_id.as_str())
                                || this.state.store.active_workspace().id != workspace_id
                            {
                                return;
                            }
                            let origin = this
                                .editor_host()
                                .workspace_origins
                                .get(&workspace_id)
                                .cloned()
                                .unwrap_or_else(playground::default_block_link_origin);
                            this.open_block_link(
                                playground::BlockLink {
                                    origin,
                                    workspace_id: workspace_id.clone(),
                                    doc_id: doc_id.clone(),
                                    block_id: block_id.clone(),
                                },
                                cx,
                            );
                        });
                    })
                    .child(h.text.clone())
                    .into_any_element(),
            );
        }
        body.children(rows)
    }
}
