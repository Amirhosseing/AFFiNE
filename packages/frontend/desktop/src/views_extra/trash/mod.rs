use std::collections::{BTreeSet, HashMap};

use ui::{
    AnyElement, App, Context, Div, Entity, EntityId, FocusHandle, Focusable, FontWeight, Global,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, WeakEntity, WeakFocusHandle, Window, div, px, svg,
};
use ui_tokens::FONT_SANS;

mod footer;

pub(crate) use footer::{TRASH_FOOTER_HEIGHT, render_trash_footer};

use super::{
    PaneLocation, button, button_with_fill, display_time, max_width,
    scroll::{DocRowKey, RowStyle, doc_identity, virtual_scroll},
    selection_icon, vertical_scroll,
};
use crate::{
    DesktopPalette, TRASH_ICON_SVG,
    doc_store::{DesktopDocMeta, DesktopDocStore},
    state::DesktopAppState,
    workbench::DesktopShellView,
};

pub(crate) fn render_trash_view(
    pane_idx: usize,
    _store: &DesktopDocStore,
    _scroll_y: f32,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement {
    ui::ViewElement::new(TrashView {
        pane_idx,
        palette,
        shell: cx.entity(),
    })
}

#[derive(Default)]
struct TrashSelection {
    selected: BTreeSet<String>,
    pending: Option<DeleteRequest>,
    confirmation_focus: Option<ConfirmationFocus>,
    failed: bool,
}

#[derive(Default)]
struct TrashConfirmations(HashMap<EntityId, (PaneLocation, WeakEntity<TrashSelection>)>);

impl Global for TrashConfirmations {}

impl TrashConfirmations {
    fn owns(&self, shell: EntityId, selection: &Entity<TrashSelection>) -> bool {
        self.0
            .get(&shell)
            .is_some_and(|(_, owner)| owner == selection)
    }
}

pub(crate) fn capture_trash_confirm_key(
    shell: &mut DesktopShellView,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<DesktopShellView>,
) -> bool {
    if !cx.has_global::<TrashConfirmations>() {
        return false;
    }
    let shell_id = cx.entity_id();
    cx.global_mut::<TrashConfirmations>()
        .0
        .retain(|_, (_, selection)| selection.upgrade().is_some());
    let Some((location, owner)) = cx.global::<TrashConfirmations>().0.get(&shell_id) else {
        return false;
    };
    let active = (location.pane_index(shell) == Some(shell.state.split.active_pane))
        .then(|| owner.upgrade())
        .flatten()
        .filter(|selection| selection.read(cx).pending.is_some());
    let Some(selection) = active else {
        cx.global_mut::<TrashConfirmations>().0.remove(&shell_id);
        return false;
    };
    window.prevent_default();
    cx.stop_propagation();

    let writable = !shell.state.store.is_readonly_sqlite();
    let focus = selection.read(cx).confirmation_focus.clone();
    match event.keystroke.key.as_str() {
        "escape" => resolve_confirmation(shell, &selection, false, window, cx),
        "tab"
            if event.keystroke.modifiers.number_of_modifiers()
                == u8::from(event.keystroke.modifiers.shift) =>
        {
            if let Some(focus) = focus {
                let next = if writable && focus.cancel.is_focused(window) {
                    &focus.delete
                } else {
                    &focus.cancel
                };
                window.focus(next, cx);
            }
        }
        _ if is_activation_key(event) && !event.is_held => {
            if let Some(focus) = focus {
                if focus.cancel.is_focused(window) {
                    resolve_confirmation(shell, &selection, false, window, cx);
                } else if writable && focus.delete.is_focused(window) {
                    resolve_confirmation(shell, &selection, true, window, cx);
                }
            }
        }
        _ => {}
    }
    true
}

fn is_activation_key(event: &KeyDownEvent) -> bool {
    matches!(event.keystroke.key.as_str(), "enter" | "space" | " ")
        && !event.keystroke.modifiers.modified()
}

#[derive(Clone)]
struct ConfirmationFocus {
    cancel: FocusHandle,
    delete: FocusHandle,
    return_focus: Option<WeakFocusHandle>,
}

fn resolve_confirmation(
    shell: &mut DesktopShellView,
    selection: &Entity<TrashSelection>,
    confirm: bool,
    window: &mut Window,
    cx: &mut Context<DesktopShellView>,
) {
    if confirm && shell.state.store.is_readonly_sqlite() {
        return;
    }
    let return_focus = selection.update(cx, |selection, cx| {
        let focus = selection.confirmation_focus.take();
        if confirm {
            selection.confirm(&mut shell.state);
        } else {
            selection.dismiss();
        }
        cx.notify();
        focus.and_then(|focus| focus.return_focus)
    });
    let shell_id = cx.entity_id();
    cx.global_mut::<TrashConfirmations>().0.remove(&shell_id);
    let target = return_focus
        .filter(|_| !confirm)
        .and_then(|focus| focus.upgrade())
        .unwrap_or_else(|| shell.focus_handle(cx));
    window.focus(&target, cx);
    cx.notify();
}

struct DeleteRequest {
    ids: Vec<String>,
    empty_trash: bool,
}

impl TrashSelection {
    fn dismiss(&mut self) {
        self.pending = None;
    }

    fn confirm(&mut self, state: &mut DesktopAppState) {
        let Some(request) = self.pending.take() else {
            return;
        };
        self.failed = false;
        for id in request.ids {
            if state.permanently_delete_doc(&id) {
                self.selected.remove(&id);
            } else {
                self.failed = true;
            }
        }
    }
}

struct TrashView {
    pane_idx: usize,
    palette: DesktopPalette,
    shell: Entity<DesktopShellView>,
}

type TrashAction = fn(&mut TrashSelection, &mut DesktopAppState, Vec<String>);

#[derive(Clone)]
struct TrashControls {
    shell: Entity<DesktopShellView>,
    location: PaneLocation,
    selection: Entity<TrashSelection>,
}

impl TrashControls {
    /// Opens a trashed document as a read-only preview: `Cmd/Ctrl` in a new tab, `Shift` in a
    /// split when the window is wide enough, otherwise in this pane.
    fn open(&self, id: String) -> impl Fn(&ui::ClickEvent, &mut Window, &mut App) + 'static {
        let this = self.clone();
        move |event, window, app| {
            let modifiers = event.modifiers();
            let split = modifiers.shift && window.viewport_size().width >= px(640.0);
            this.shell.update(app, |shell, cx| {
                let Some(pane_index) = this.location.pane_index(shell) else {
                    return;
                };
                shell.state.split.focus_pane(pane_index);
                if modifiers.platform || modifiers.control {
                    shell.state.open_header_doc_in_new_tab(&id);
                } else if split {
                    shell.state.open_doc_in_split(&id);
                } else {
                    shell.state.open_doc_in_active_pane(&id);
                }
                cx.notify();
            });
        }
    }

    fn action(
        &self,
        ids: Vec<String>,
        action: TrashAction,
    ) -> impl Fn(&ui::ClickEvent, &mut Window, &mut App) + 'static {
        let this = self.clone();
        move |_, window, app| {
            this.shell.update(app, |shell, cx| {
                let Some(pane_index) = this.location.pane_index(shell) else {
                    return;
                };
                if shell.state.store.is_readonly_sqlite() {
                    return;
                }
                let pending = this.selection.update(cx, |selection, cx| {
                    action(selection, &mut shell.state, ids.clone());
                    if selection.pending.is_some() && selection.confirmation_focus.is_none() {
                        let focus = ConfirmationFocus {
                            cancel: cx.focus_handle(),
                            delete: cx.focus_handle(),
                            return_focus: window.focused(cx).map(|focus| focus.downgrade()),
                        };
                        window.focus(&focus.delete, cx);
                        selection.confirmation_focus = Some(focus);
                    }
                    cx.notify();
                    selection.pending.is_some()
                });
                let shell_id = cx.entity_id();
                if pending {
                    shell.state.split.focus_pane(pane_index);
                    let confirmations = &mut cx.default_global::<TrashConfirmations>().0;
                    confirmations.retain(|_, (_, selection)| selection.upgrade().is_some());
                    confirmations.insert(
                        shell_id,
                        (this.location.clone(), this.selection.downgrade()),
                    );
                }
                cx.notify();
            });
        }
    }

    fn resolve(&self, confirm: bool) -> impl Fn(&ui::ClickEvent, &mut Window, &mut App) + 'static {
        let this = self.clone();
        move |_, window, app| {
            this.shell.update(app, |shell, cx| {
                if this.location.pane_index(shell) == Some(shell.state.split.active_pane)
                    && cx
                        .global::<TrashConfirmations>()
                        .owns(cx.entity_id(), &this.selection)
                {
                    resolve_confirmation(shell, &this.selection, confirm, window, cx);
                }
            });
        }
    }
}

impl RenderOnce for TrashView {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let Some(location) = PaneLocation::read(self.shell.read(app), self.pane_idx) else {
            return div().into_any_element();
        };
        let selection = window.use_keyed_state(location.key("desktop.trash.state"), app, |_, _| {
            TrashSelection::default()
        });
        let controls = TrashControls {
            shell: self.shell.clone(),
            location,
            selection,
        };
        let palette = self.palette;
        let shell = self.shell.read(app);
        let store = &shell.state.store;
        let docs = store.trashed_docs();
        let writable = !store.is_readonly_sqlite();
        let state = controls.selection.read(app);
        let selected: Vec<_> = docs
            .iter()
            .filter(|doc| state.selected.contains(&doc.id))
            .map(|doc| doc.id.clone())
            .collect();
        let has_rows = !docs.is_empty();
        let all_selected = has_rows && docs.len() == selected.len();
        let has_selection = !selected.is_empty();
        let mut heading = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(
                svg()
                    .data(TRASH_ICON_SVG)
                    .size(px(20.0))
                    .text_color(palette.text_secondary),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(20.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Trash"),
            );

        if has_rows {
            let select_all = button(
                "desktop.trash.select_all",
                if all_selected { "Clear" } else { "Select all" },
                palette,
                writable,
            );
            let empty = button("desktop.trash.empty", "Empty Trash", palette, writable)
                .snapshot("desktop.trash.empty", Some("desktop.trash.view"))
                .text_color(palette.danger);
            heading = if writable {
                let all: Vec<_> = docs.iter().map(|doc| doc.id.clone()).collect();
                heading
                    .child(select_all.on_click(controls.action(
                        all.clone(),
                        |selection, _, ids| {
                            if ids.iter().all(|id| selection.selected.contains(id)) {
                                selection.selected.clear();
                            } else {
                                selection.selected = ids.into_iter().collect();
                            }
                        },
                    )))
                    .child(confirmation_trigger(
                        empty,
                        palette,
                        controls.action(all, |selection, _, ids| {
                            selection.pending = Some(DeleteRequest {
                                ids,
                                empty_trash: true,
                            });
                        }),
                    ))
            } else {
                heading.child(select_all).child(empty)
            };
        }

        let mut root = div()
            .id("desktop.trash.view")
            .snapshot("desktop.trash.view", Some("desktop.workbench"))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .px(px(24.0))
            .pt(px(16.0))
            .gap(px(12.0))
            .font_family(FONT_SANS)
            .text_color(palette.text_primary)
            .child(heading);
        if has_selection {
            root = root.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(format!("{} selected", selected.len()))
                    .child(restore_button(
                        "desktop.trash.restore_selected",
                        ui::snap_id!("desktop.trash.restore_selected"),
                        selected.clone(),
                        palette,
                        writable,
                        &controls,
                    ))
                    .child(delete_button(
                        "desktop.trash.delete_selected",
                        ui::snap_id!("desktop.trash.delete_selected"),
                        selected,
                        palette,
                        writable,
                        &controls,
                    )),
            );
        }
        if state.failed {
            root = root.child(
                div()
                    .text_color(palette.danger)
                    .child("Some documents could not be deleted."),
            );
        }

        let pending = state.pending.is_some();
        let scroll_key = controls.location.key("desktop.trash.scroll");
        root = if has_rows {
            let render_controls = controls.clone();
            root.child(virtual_scroll(
                scroll_key,
                controls.location.key("desktop.trash.rows"),
                docs.into_iter().map(DocRowKey::trash).collect(),
                RowStyle::Trash,
                move |keys, app| {
                    let store = &render_controls.shell.read(app).state.store;
                    let selection = render_controls.selection.read(app);
                    keys.first()
                        .and_then(|key| store.get_doc(&key.id))
                        .map_or_else(
                            || div().into_any_element(),
                            |doc| {
                                trash_row(&doc.meta, selection, palette, writable, &render_controls)
                            },
                        )
                },
            ))
        } else {
            root.child(vertical_scroll(
                scroll_key,
                div()
                    .py(px(64.0))
                    .flex()
                    .justify_center()
                    .text_color(palette.text_muted)
                    .child("Trash is empty."),
            ))
        };
        if pending
            && self.pane_idx == shell.state.split.active_pane
            && app.has_global::<TrashConfirmations>()
            && app
                .global::<TrashConfirmations>()
                .owns(self.shell.entity_id(), &controls.selection)
        {
            root = root.child(confirmation(window, app, &controls, palette));
        }
        root.into_any_element()
    }
}

fn trash_row(
    doc: &DesktopDocMeta,
    state: &TrashSelection,
    palette: DesktopPalette,
    writable: bool,
    controls: &TrashControls,
) -> AnyElement {
    let identity = doc_identity(&doc.id);
    let checked = state.selected.contains(&doc.id);
    let select = button(("DesktopTrashSelect", identity), "", palette, writable)
        .child(selection_icon(checked, palette));
    let select = if writable {
        select.on_click(controls.action(vec![doc.id.clone()], |selection, _, ids| {
            if let Some(id) = ids.into_iter().next()
                && !selection.selected.remove(&id)
            {
                selection.selected.insert(id);
            }
        }))
    } else {
        select
    };
    div()
        .id(("DesktopTrashRow", identity))
        .snapshot(
            ui::snap_id!("desktop.trash.row.{}", doc.id),
            Some("desktop.workbench"),
        )
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .py(px(5.0))
        .rounded(px(6.0))
        .hover(move |style| style.bg(palette.hover_overlay))
        .child(select)
        .child(
            div()
                .id(("DesktopTrashOpen", identity))
                .snapshot(
                    ui::snap_id!("desktop.trash.open.{}", doc.id),
                    Some("desktop.trash.view"),
                )
                .flex_1()
                .min_w(px(100.0))
                .truncate()
                .cursor_pointer()
                .child(doc.title.clone())
                .on_click(controls.open(doc.id.clone())),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(palette.text_muted)
                .child(display_time(Some(doc.updated_at_ms))),
        )
        .child(restore_button(
            "restore",
            ui::snap_id!("desktop.trash.restore.{}", doc.id),
            vec![doc.id.clone()],
            palette,
            writable,
            controls,
        ))
        .child(delete_button(
            "delete",
            ui::snap_id!("desktop.trash.delete.{}", doc.id),
            vec![doc.id.clone()],
            palette,
            writable,
            controls,
        ))
        .into_any_element()
}

fn restore_button(
    id: &'static str,
    snapshot: ui::SnapshotId,
    ids: Vec<String>,
    palette: DesktopPalette,
    writable: bool,
    controls: &TrashControls,
) -> ui::Stateful<Div> {
    let button =
        button(id, "Restore", palette, writable).snapshot(snapshot, Some("desktop.trash.view"));
    if !writable {
        return button;
    }
    button.on_click(controls.action(ids, |selection, state, ids| {
        for id in ids {
            if state.restore_doc(&id) {
                selection.selected.remove(&id);
            }
        }
    }))
}

fn delete_button(
    id: &'static str,
    snapshot: ui::SnapshotId,
    ids: Vec<String>,
    palette: DesktopPalette,
    writable: bool,
    controls: &TrashControls,
) -> ui::Stateful<Div> {
    let button = button(id, "Delete permanently", palette, writable)
        .snapshot(snapshot, Some("desktop.trash.view"))
        .text_color(palette.danger);
    if !writable {
        return button;
    }
    confirmation_trigger(
        button,
        palette,
        controls.action(ids, |selection, _, ids| {
            selection.pending = Some(DeleteRequest {
                ids,
                empty_trash: false,
            });
        }),
    )
}

fn confirmation_trigger(
    button: ui::Stateful<Div>,
    palette: DesktopPalette,
    action: impl Fn(&ui::ClickEvent, &mut Window, &mut App) + 'static,
) -> ui::Stateful<Div> {
    let action = std::rc::Rc::new(action);
    let on_click = action.clone();
    button
        .tab_index(0)
        .focus_visible(move |style| style.bg(palette.hover_color))
        .on_click(move |event, window, app| on_click(event, window, app))
        .on_key_down(move |event, window, app| {
            if is_activation_key(event) {
                window.prevent_default();
                app.stop_propagation();
                if !event.is_held {
                    action(&ui::ClickEvent::default(), window, app);
                }
            }
        })
}

fn confirmation(
    window: &mut Window,
    app: &mut App,
    controls: &TrashControls,
    palette: DesktopPalette,
) -> AnyElement {
    let state = controls.selection.read(app);
    let (Some(request), Some(focus)) = (&state.pending, &state.confirmation_focus) else {
        return div().into_any_element();
    };
    let count = request.ids.len();
    let title = if request.empty_trash {
        "Empty Trash?"
    } else {
        "Delete permanently?"
    };
    let shell = controls.shell.read(app);
    let writable = !shell.state.store.is_readonly_sqlite();
    let theme = shell.state.theme;
    let focus = focus.clone();
    if !writable && !focus.cancel.is_focused(window) {
        window.focus(&focus.cancel, app);
    }
    let viewport = window.viewport_size();
    let confirm = button_with_fill(
        "desktop.trash.confirm.delete",
        "Delete permanently",
        palette,
        writable,
        Some(palette.danger),
    )
    .snapshot(
        "desktop.trash.confirm.delete",
        Some("desktop.trash.confirm"),
    )
    .border_2()
    .border_color(ui::transparent_black());
    let confirm = if writable {
        confirm
            .track_focus(&focus.delete)
            .snapshot_focused(focus.delete.is_focused(window))
            .focus(move |style| style.border_color(palette.text_primary))
            .on_click(controls.resolve(true))
    } else {
        confirm
    };
    let cancel = button("desktop.trash.confirm.cancel", "Cancel", palette, true)
        .snapshot(
            "desktop.trash.confirm.cancel",
            Some("desktop.trash.confirm"),
        )
        .track_focus(&focus.cancel)
        .snapshot_focused(focus.cancel.is_focused(window))
        .border_2()
        .border_color(ui::transparent_black())
        .focus(move |style| style.border_color(palette.text_primary))
        .on_click(controls.resolve(false));
    let description = if count == 1 {
        "This document will be permanently deleted. This action cannot be undone.".to_string()
    } else {
        format!(
            "These {count} documents will be permanently deleted. This action cannot be undone."
        )
    };
    let body = div()
        .snapshot("desktop.trash.confirm.body", Some("desktop.trash.confirm"))
        .min_h_0()
        .flex()
        .flex_col()
        .child(vertical_scroll(
            "desktop.trash.confirm.scroll",
            div()
                .snapshot(
                    "desktop.trash.confirm.description",
                    Some("desktop.trash.confirm"),
                )
                .line_height(px(22.0))
                .text_size(px(14.0))
                .text_color(palette.text_secondary)
                .child(description),
        ));
    let mut footer = div()
        .flex()
        .flex_wrap()
        .flex_shrink(0.0)
        .mt(px(40.0))
        .gap(px(20.0))
        .child(cancel)
        .child(confirm);
    footer.style().justify_content = Some(ui::JustifyContent::FlexEnd);
    let mut card = max_width(div().id("desktop.trash.confirm").occlude(), px(440.0))
        .snapshot("desktop.trash.confirm", Some("desktop.shell.root"))
        .relative()
        .flex()
        .flex_col()
        .w_full()
        .py(px(20.0))
        .px(px(24.0))
        .rounded(px(12.0))
        .bg(palette.bg_elevated)
        .shadow(crate::theme_shadow(theme, "--affine-popover-shadow"))
        .child(
            div()
                .flex_shrink(0.0)
                .text_size(px(18.0))
                .line_height(px(26.0))
                .mb(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(body)
        .child(footer);
    card.style().max_size.height = Some((viewport.height - px(32.0)).max(px(0.0)).into());
    let dialog = div()
        .w(viewport.width)
        .h(viewport.height)
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .p(px(16.0))
        .font_family(FONT_SANS)
        .text_color(palette.text_primary)
        .child(
            div()
                .id("desktop.trash.confirm.backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .bg(palette.scrim)
                .on_click(controls.resolve(false)),
        )
        .child(card);
    ui::deferred(
        ui::anchored()
            .position(ui::point(px(0.0), px(0.0)))
            .child(dialog),
    )
    .priority(1)
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permanent_delete_removes_only_confirmed_documents() {
        for confirm in [false, true] {
            let mut state =
                DesktopAppState::seed_showcase(ui_tokens::ThemeMode::Light, "2026-12-02");
            let id = state.store.trashed_docs()[0].id.clone();
            let active_id = state.store.visible_docs()[0].id.clone();
            let mut selection = TrashSelection {
                pending: Some(DeleteRequest {
                    ids: vec![id.clone()],
                    empty_trash: false,
                }),
                ..TrashSelection::default()
            };
            let before = state
                .store
                .directory
                .db()
                .root()
                .encode_update_v1()
                .unwrap();
            assert!(state.store.get_doc(&id).is_some());

            if confirm {
                selection.confirm(&mut state);
            } else {
                selection.dismiss();
            }

            let after = state
                .store
                .directory
                .db()
                .root()
                .encode_update_v1()
                .unwrap();
            assert_eq!(before == after, !confirm);
            assert_eq!(state.store.get_doc(&id).is_none(), confirm);
            assert!(state.store.get_doc(&active_id).is_some());
            assert!(selection.pending.is_none());
        }
    }

    #[test]
    fn row_restore_button_restores_the_targeted_document() {
        use ui::AppContext as _;

        let mut state = DesktopAppState::seed_showcase(ui_tokens::ThemeMode::Light, "2026-12-02");
        let id = state.store.trashed_docs()[0].id.clone();
        state.navigate_active_pane(crate::split_view::DesktopRoute::Trash);

        let platform = ui::HeadlessPlatform::new(1280, 800, 1.0);
        let app = ui::Application::with_platform(platform.clone()).run_embedded(|_| {});
        let handle = app.update(|cx| {
            crate::register_desktop_fonts(cx).expect("desktop fonts");
            cx.open_window(
                ui::WindowOptions {
                    window_bounds: Some(ui::WindowBounds::Windowed(ui::Bounds::new(
                        ui::point(px(0.0), px(0.0)),
                        ui::size(px(1280.0), px(800.0)),
                    ))),
                    ..ui::WindowOptions::default()
                },
                |_, cx| cx.new(|cx| DesktopShellView::new(state, cx)),
            )
            .expect("desktop window")
        });
        let window = platform.windows().into_iter().next().expect("window");
        window.request_frame();

        let center = app.update(|cx| {
            handle
                .update(cx, |_, window, _| {
                    let elements = &window.frame_snapshot().elements;
                    assert!(elements.contains_key(&format!("desktop.trash.row.{id}")));
                    assert!(elements.contains_key(&format!("desktop.trash.delete.{id}")));
                    let b = elements[&format!("desktop.trash.restore.{id}")].bounds;
                    ui::point(px(b.x + b.width / 2.0), px(b.y + b.height / 2.0))
                })
                .unwrap()
        });
        window.simulate_click(center);
        window.request_frame();

        app.update(|cx| {
            handle
                .update(cx, |shell, window, _| {
                    assert!(!shell.state.store.get_doc(&id).unwrap().meta.trashed);
                    assert!(
                        !window
                            .frame_snapshot()
                            .elements
                            .contains_key(&format!("desktop.trash.restore.{id}"))
                    );
                })
                .unwrap();
        });
    }
}
