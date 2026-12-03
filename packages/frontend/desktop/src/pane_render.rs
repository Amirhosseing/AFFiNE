//! Per-pane content renderer: mounts real interactive `Entity<PlaygroundView>` for
//! live Page / Edgeless editing, and scrollable list/Trash views for secondary routes.

use ui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, div, px};
use ui_tokens::ThemeMode;

use crate::{
    DesktopFlexExt, DesktopPalette,
    doc_store::DesktopDocStore,
    editor_host::{DesktopEditorHost, open_inline_reference},
    split_view::{DesktopRoute, DocViewMode, PaneState},
    views_extra::{
        TRASH_FOOTER_HEIGHT, render_doc_list_view, render_journals, render_outline_rail,
        render_trash_footer, render_trash_view,
    },
    workbench::DesktopShellView,
};

/// Render the body of one workbench pane (live interactive `Entity<PlaygroundView>` or scrollable list).
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_pane_content(
    pane: &mut PaneState,
    pane_idx: usize,
    store: &mut DesktopDocStore,
    editor_host: &mut DesktopEditorHost,
    theme: ThemeMode,
    palette: DesktopPalette,
    origin_x: f32,
    origin_y: f32,
    pane_width: f32,
    pane_height: f32,
    show_outline_rail: bool,
    cx: &mut Context<DesktopShellView>,
) -> AnyElement {
    let scroll_y = pane.scroll_y;
    match pane.active_route().clone() {
        DesktopRoute::Doc(doc_id) => {
            let trashed = store
                .get_doc(&doc_id)
                .is_some_and(|entry| entry.meta.trashed);
            let editor_height = if trashed {
                (pane_height - TRASH_FOOTER_HEIGHT).max(0.0)
            } else {
                pane_height
            };
            let Some(entity) = editor_host.ensure_pane_editor(
                pane.id,
                &doc_id,
                pane.active_mode(),
                theme,
                origin_x,
                origin_y,
                pane_width,
                editor_height,
                store,
                cx,
            ) else {
                let is_loading = store.get_doc(&doc_id).is_some_and(|e| e.is_loading());
                let msg = if is_loading {
                    "Loading document…"
                } else {
                    "Document not found"
                };
                return div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .h_full()
                    .text_size(px(14.0))
                    .text_color(palette.text_muted)
                    .child(msg)
                    .into_any_element();
            };

            let effective_full_width = store.effective_page_full_width(&doc_id);
            if entity.read(cx).is_current_page_full_width() != effective_full_width {
                entity.update(cx, |editor, cx| {
                    editor.set_page_full_width(doc_id.as_str(), effective_full_width);
                    cx.notify();
                });
            }

            let outline_rail = (show_outline_rail && pane.active_mode() == DocViewMode::Page)
                .then(|| {
                    render_outline_rail(
                        pane.id,
                        &doc_id,
                        store,
                        pane_width,
                        editor_height,
                        palette,
                        cx,
                    )
                })
                .flatten();
            div()
                .relative()
                .flex()
                .flex_col()
                .w(px(pane_width))
                .h(px(pane_height))
                .overflow_hidden()
                .bg(palette.bg_canvas)
                .child(
                    div()
                        .w_full()
                        .h(px(editor_height))
                        .flex_shrink(0.0)
                        .capture_any_mouse_down(open_inline_reference(
                            entity.clone(),
                            Some(pane.id),
                            cx.weak_entity(),
                        ))
                        .child(entity),
                )
                .children(outline_rail)
                .children(trashed.then(|| render_trash_footer(pane_idx, &doc_id, palette, cx)))
                .into_any_element()
        }
        DesktopRoute::AllDocs => render_doc_list_view(
            pane_idx,
            "All Docs",
            "All active collaborative documents in this workspace.",
            store.visible_docs(),
            scroll_y,
            palette,
            cx,
        )
        .into_any_element(),
        DesktopRoute::Favorites => render_doc_list_view(
            pane_idx,
            "Favorites",
            "Starred documents pinned for instant access.",
            store.favorite_docs(),
            scroll_y,
            palette,
            cx,
        )
        .into_any_element(),
        DesktopRoute::Journals => render_journals(pane_idx, palette, cx).into_any_element(),
        DesktopRoute::Folder(folder_id) => {
            let name = store
                .folder_rows
                .iter()
                .find(|r| r.id == folder_id)
                .map(|r| r.data.as_str());
            let docs = if name.is_some() {
                store.docs_in_folder(&folder_id)
            } else {
                store.visible_docs()
            };
            render_doc_list_view(
                pane_idx,
                name.unwrap_or("All Docs"),
                "Documents organized inside this folder.",
                docs,
                scroll_y,
                palette,
                cx,
            )
            .into_any_element()
        }
        DesktopRoute::Collection(col_id) => {
            let name = store
                .collections
                .iter()
                .find(|c| c.id == col_id)
                .map(|c| c.name.as_str())
                .unwrap_or("Collection");
            render_doc_list_view(
                pane_idx,
                name,
                "Smart collection filtered dynamically by rules.",
                store.docs_for_collection(&col_id),
                scroll_y,
                palette,
                cx,
            )
            .into_any_element()
        }
        DesktopRoute::Tag(tag) => render_doc_list_view(
            pane_idx,
            &store.tag_label(&tag),
            "Documents carrying this workspace tag.",
            store.docs_for_tag(&tag),
            scroll_y,
            palette,
            cx,
        )
        .into_any_element(),
        DesktopRoute::Trash => {
            render_trash_view(pane_idx, store, scroll_y, palette, cx).into_any_element()
        }
    }
}
