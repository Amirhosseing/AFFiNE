//! The `Delete doc?` confirmation that every document `Move to trash` entry opens.

use std::rc::Rc;

use ui::{
    AnyElement, App, Entity, FocusHandle, Focusable as _, FontWeight, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use ui_tokens::{FONT_SANS, ThemeMode};

use crate::{
    DesktopPalette,
    views_extra::{button, button_with_fill, max_width, vertical_scroll},
    workbench::DesktopShellView,
};

/// Documents that wait for the user to confirm `Move to trash`.
pub(in crate::views_extra) struct TrashPrompt {
    ids: Vec<String>,
    /// Holds the focus when a press inside the card leaves both buttons.
    focus: FocusHandle,
    cancel: FocusHandle,
    delete: FocusHandle,
    /// Takes the focus back when the confirmation closes. Without it the shell takes it.
    opener: Option<FocusHandle>,
}

impl TrashPrompt {
    pub(in crate::views_extra) fn keyed(
        key: SharedString,
        window: &mut Window,
        app: &mut App,
    ) -> Entity<Self> {
        window.use_keyed_state(key, app, |_, cx| Self {
            ids: Vec::new(),
            focus: cx.focus_handle(),
            cancel: cx.focus_handle(),
            delete: cx.focus_handle(),
            opener: None,
        })
    }

    /// Opens the confirmation with the focus on `Delete`, or on `Cancel` in a read-only workspace.
    pub(in crate::views_extra) fn open(
        prompt: &Entity<Self>,
        ids: Vec<String>,
        opener: Option<FocusHandle>,
        window: &mut Window,
        app: &mut App,
    ) {
        if ids.is_empty() {
            return;
        }
        let writable = window
            .root::<DesktopShellView>()
            .flatten()
            .is_some_and(|shell| !shell.read(app).state.store.is_readonly_sqlite());
        let focus = prompt.update(app, |prompt, cx| {
            prompt.ids = ids;
            prompt.opener = opener;
            cx.notify();
            if writable {
                prompt.delete.clone()
            } else {
                prompt.cancel.clone()
            }
        });
        window.focus(&focus, app);
    }
}

fn close(
    prompt: &Entity<TrashPrompt>,
    shell: &Entity<DesktopShellView>,
    window: &mut Window,
    app: &mut App,
) {
    let opener = prompt.update(app, |prompt, cx| {
        prompt.ids.clear();
        cx.notify();
        prompt.opener.take()
    });
    let focus = opener.unwrap_or_else(|| shell.read(app).focus_handle(app));
    window.focus(&focus, app);
}

type OnTrashed = Rc<dyn Fn(&[String], &mut App)>;

fn confirm(
    prompt: &Entity<TrashPrompt>,
    shell: &Entity<DesktopShellView>,
    on_trashed: &OnTrashed,
    window: &mut Window,
    app: &mut App,
) {
    if shell.read(app).state.store.is_readonly_sqlite() {
        return;
    }
    let ids = prompt.read(app).ids.clone();
    let trashed: Vec<String> = shell.update(app, |shell, cx| {
        shell.sync_editors(cx);
        let trashed = ids
            .into_iter()
            .filter(|id| shell.state.trash_doc(id))
            .collect();
        cx.notify();
        trashed
    });
    close(prompt, shell, window, app);
    on_trashed(&trashed, app);
}

/// Keeps every key inside the open confirmation: `Escape` cancels, `Tab` and `Shift+Tab` move
/// between `Cancel` and `Delete`, and `Enter` or `Space` presses the focused button once.
fn trap_keys(
    prompt: &Entity<TrashPrompt>,
    shell: &Entity<DesktopShellView>,
    on_trashed: &OnTrashed,
    event: &KeyDownEvent,
    window: &mut Window,
    app: &mut App,
) {
    window.prevent_default();
    app.stop_propagation();
    let writable = !shell.read(app).state.store.is_readonly_sqlite();
    let state = prompt.read(app);
    let (cancel, delete) = (state.cancel.clone(), state.delete.clone());
    // A read-only workspace leaves only `Cancel` to press.
    if !writable && delete.is_focused(window) {
        window.focus(&cancel, app);
    }
    let modifiers = &event.keystroke.modifiers;
    match event.keystroke.key.as_str() {
        "escape" => close(prompt, shell, window, app),
        "tab" if modifiers.number_of_modifiers() == u8::from(modifiers.shift) => {
            let next = if writable && cancel.is_focused(window) {
                &delete
            } else {
                &cancel
            };
            window.focus(next, app);
        }
        "enter" | "space" | " " if !modifiers.modified() && !event.is_held => {
            if cancel.is_focused(window) {
                close(prompt, shell, window, app);
            } else if writable && delete.is_focused(window) {
                confirm(prompt, shell, on_trashed, window, app);
            }
        }
        _ => {}
    }
}

/// Render the open confirmation over the whole window. `on_trashed` receives the documents that
/// moved to Trash.
pub(in crate::views_extra) fn render_trash_prompt(
    prompt: &Entity<TrashPrompt>,
    shell: &Entity<DesktopShellView>,
    (palette, theme): (DesktopPalette, ThemeMode),
    window: &Window,
    app: &App,
    on_trashed: impl Fn(&[String], &mut App) + 'static,
) -> Option<AnyElement> {
    let state = prompt.read(app);
    let ids = state.ids.clone();
    let (focus, cancel_focus, delete_focus) = (
        state.focus.clone(),
        state.cancel.clone(),
        state.delete.clone(),
    );
    let (title, description) = match ids.as_slice() {
        [] => return None,
        [id] => (
            "Delete doc?".to_string(),
            format!(
                "{} will be moved to trash",
                shell
                    .read(app)
                    .state
                    .route_title(&crate::split_view::DesktopRoute::Doc(id.clone()))
            ),
        ),
        _ => (
            format!("Delete {} docs?", ids.len()),
            format!("{} docs will be moved to Trash", ids.len()),
        ),
    };
    let on_trashed: OnTrashed = Rc::new(on_trashed);
    let cancel = {
        let (prompt, shell) = (prompt.clone(), shell.clone());
        move |_: &ui::ClickEvent, window: &mut Window, app: &mut App| {
            app.stop_propagation();
            close(&prompt, &shell, window, app);
        }
    };
    let keys = {
        let (prompt, shell, on_trashed) = (prompt.clone(), shell.clone(), on_trashed.clone());
        move |event: &KeyDownEvent, window: &mut Window, app: &mut App| {
            trap_keys(&prompt, &shell, &on_trashed, event, window, app);
        }
    };
    let writable = !shell.read(app).state.store.is_readonly_sqlite();
    let ring = move |style: ui::StyleRefinement| style.border_color(palette.text_primary);
    let delete = button_with_fill(
        "desktop.trash_prompt.confirm",
        "Delete",
        palette,
        writable,
        Some(palette.danger),
    )
    .snapshot("desktop.trash_prompt.confirm", Some("desktop.trash_prompt"))
    .border_2()
    .border_color(ui::transparent_black());
    // `Delete` keeps its focus handle in a read-only workspace, so a workspace that turns
    // read-only under an open confirmation keeps the keys inside it.
    let delete = delete.track_focus(&delete_focus);
    let delete = if writable {
        let (prompt, shell) = (prompt.clone(), shell.clone());
        delete
            .snapshot_focused(delete_focus.is_focused(window))
            .focus(ring)
            .on_click(move |_, window, app| {
                app.stop_propagation();
                confirm(&prompt, &shell, &on_trashed, window, app);
            })
    } else {
        delete
    };
    let cancel_button = button("desktop.trash_prompt.cancel", "Cancel", palette, true)
        .snapshot("desktop.trash_prompt.cancel", Some("desktop.trash_prompt"))
        .track_focus(&cancel_focus)
        .snapshot_focused(cancel_focus.is_focused(window))
        .border_2()
        .border_color(ui::transparent_black())
        .focus(ring)
        .on_click(cancel.clone());
    let body = div()
        .snapshot("desktop.trash_prompt.body", Some("desktop.trash_prompt"))
        .snapshot_text(description.clone())
        .min_h_0()
        .flex()
        .flex_col()
        .child(vertical_scroll(
            "desktop.trash_prompt.scroll",
            div()
                .snapshot(
                    "desktop.trash_prompt.description",
                    Some("desktop.trash_prompt"),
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
        .child(cancel_button)
        .child(delete);
    footer.style().justify_content = Some(ui::JustifyContent::FlexEnd);
    let viewport = window.viewport_size();
    let mut card = max_width(div().id("desktop.trash_prompt").occlude(), px(440.0))
        .snapshot("desktop.trash_prompt", Some("desktop.shell.root"))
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
        .id("desktop.trash_prompt.layer")
        .track_focus(&focus)
        .capture_key_down(keys)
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
                .id("desktop.trash_prompt.backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .bg(palette.scrim)
                .on_click(cancel),
        )
        .child(card);
    Some(
        ui::deferred(
            ui::anchored()
                .position(ui::point(px(0.0), px(0.0)))
                .child(dialog),
        )
        .priority(1)
        .into_any_element(),
    )
}
