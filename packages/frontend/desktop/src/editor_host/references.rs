//! Document references in desktop editors.

use std::{cell::Cell, rc::Rc};

use blocksuite_editor::{
    block_flow::{FlowTextLayout, page_geometry_with_full_width},
    rich_text::{DecorationKind, InlineReference},
};
use playground::{PlaygroundMode, PlaygroundView};
use ui::{
    App, Bounds, Context, Entity, MouseButton, MouseDownEvent, WeakEntity, Window, point, px,
};

use crate::{
    split_view::{DocViewMode, PaneId},
    state::DesktopAppState,
    workbench::DesktopShellView,
};

use super::DesktopEditorHost;

pub(crate) fn reference_modifiers<E>(
    shift: Rc<Cell<bool>>,
) -> impl Fn(&E, &mut ui::Window, &mut ui::App) {
    move |_, window, app| {
        if window.modifiers().shift {
            shift.set(true);
            let shift = shift.clone();
            app.defer(move |_| shift.set(false));
        }
    }
}

pub(crate) fn open_inline_reference(
    editor: Entity<PlaygroundView>,
    pane_id: Option<PaneId>,
    shell: WeakEntity<DesktopShellView>,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) {
    move |event, window, app| {
        if event.button != MouseButton::Left || event.click_count != 1 || event.modifiers.alt {
            return;
        }
        if let Some((doc_id, mode)) = inline_reference_at(editor.read(app), event, window) {
            let _ = shell.update(app, |shell, cx| {
                shell.open_editor_reference(pane_id, &doc_id, mode, event.modifiers.shift, cx);
            });
            window.prevent_default();
            app.stop_propagation();
        }
    }
}

fn inline_reference_mode(reference: &InlineReference) -> Option<DocViewMode> {
    let mode = reference.params.as_ref()?.mode.as_deref()?;
    match mode {
        mode if mode.eq_ignore_ascii_case("page") => Some(DocViewMode::Page),
        mode if mode.eq_ignore_ascii_case("edgeless") => Some(DocViewMode::Edgeless),
        _ => None,
    }
}

fn inline_reference_at(
    editor: &PlaygroundView,
    event: &MouseDownEvent,
    window: &Window,
) -> Option<(String, Option<DocViewMode>)> {
    if editor.mode() != PlaygroundMode::Page {
        return None;
    }
    let (origin, size) = editor.canvas_rect(window);
    if !Bounds::new(origin, size).contains(&event.position) {
        return None;
    }
    let layout = editor.flow_layout()?;
    let geom =
        page_geometry_with_full_width(size.width.into(), editor.is_current_page_full_width());
    let x = f32::from(event.position.x - origin.x) - geom.column_x;
    let y = f32::from(event.position.y - origin.y) + editor.scroll_offset();
    for block in &layout.blocks {
        if !block.rect().contains(x, y) {
            continue;
        }
        let Some(text) = &block.body.text else {
            continue;
        };
        let FlowTextLayout::Rich(rich) = &text.layout else {
            continue;
        };
        let position = point(px(x - block.x - text.x), px(y - block.y - text.y));
        for decoration in rich.inline_decorations() {
            if let DecorationKind::ReferenceChip(reference) = &decoration.kind
                && !reference.page_id.is_empty()
                && decoration.bounds.contains(&position)
            {
                return Some((reference.page_id.clone(), inline_reference_mode(reference)));
            }
        }
    }
    None
}

impl DesktopShellView {
    pub(super) fn open_editor_reference(
        &mut self,
        pane_id: Option<PaneId>,
        doc_id: &str,
        mode: Option<DocViewMode>,
        peek: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.state.is_openable_doc(doc_id)
            || self.state.store.ensure_doc_hydrated(doc_id) != Ok(true)
        {
            return;
        }
        if let Some(id) = pane_id {
            let Some(index) = self.state.split.panes.iter().position(|pane| pane.id == id) else {
                return;
            };
            self.state.split.focus_pane(index);
        }
        if peek {
            self.state.open_peek_view_with_mode(doc_id, mode);
        } else {
            self.state.peek_view.close();
            self.state.open_doc_in_active_pane_with_mode(doc_id, mode);
        }
        cx.notify();
    }
}

impl DesktopEditorHost {
    pub(crate) fn rendered_pane_entity(&self, id: PaneId) -> Option<Entity<PlaygroundView>> {
        if !self.rendered_panes_this_frame.contains(&id) {
            return None;
        }
        self.pane_entity(id)
    }

    /// Drops the pane editors of deleted documents and the peek editor of a trashed or deleted
    /// document. A pane keeps showing a trashed document as a read-only preview.
    pub(crate) fn retain_openable_editors(&mut self, state: &DesktopAppState, cx: &App) {
        let workspace = &state.store.active_workspace().id;
        self.pane_editors.retain(|_, mounted| {
            let keep = &mounted.workspace_id != workspace
                || state.store.get_doc(&mounted.doc_id).is_some();
            if !keep {
                mounted.entity.read(cx).clear_wasm_html_embeds();
            }
            keep
        });
        if self.peek_editor.as_ref().is_some_and(|mounted| {
            &mounted.workspace_id != workspace || !state.is_openable_doc(&mounted.doc_id)
        }) && let Some(mounted) = self.peek_editor.take()
        {
            mounted.entity.read(cx).clear_wasm_html_embeds();
        }
    }
}
