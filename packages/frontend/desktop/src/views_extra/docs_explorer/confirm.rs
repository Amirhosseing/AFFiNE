//! The `Delete doc?` confirmation that every document `Move to trash` entry opens.

use ui::{
    AnyElement, App, Entity, FocusHandle, Focusable as _, FontWeight, InteractiveElement,
    IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use ui_tokens::{FONT_SANS, ThemeMode};

use crate::{
    DesktopPalette,
    views_extra::{button, button_with_fill, max_width},
    workbench::DesktopShellView,
};

/// Documents that wait for the user to confirm `Move to trash`.
pub(in crate::views_extra) struct TrashPrompt {
    ids: Vec<String>,
    focus: FocusHandle,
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
            opener: None,
        })
    }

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
        let focus = prompt.update(app, |prompt, cx| {
            prompt.ids = ids;
            prompt.opener = opener;
            cx.notify();
            prompt.focus.clone()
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
    let focus = state.focus.clone();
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
    let cancel = {
        let (prompt, shell) = (prompt.clone(), shell.clone());
        move |_: &ui::ClickEvent, window: &mut Window, app: &mut App| {
            app.stop_propagation();
            close(&prompt, &shell, window, app);
        }
    };
    let confirm = {
        let (prompt, shell) = (prompt.clone(), shell.clone());
        move |_: &ui::ClickEvent, window: &mut Window, app: &mut App| {
            app.stop_propagation();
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
            close(&prompt, &shell, window, app);
            on_trashed(&trashed, app);
        }
    };
    let escape = {
        let (prompt, shell) = (prompt.clone(), shell.clone());
        move |event: &ui::KeyDownEvent, window: &mut Window, app: &mut App| {
            if event.keystroke.key == "escape" {
                window.prevent_default();
                app.stop_propagation();
                close(&prompt, &shell, window, app);
            }
        }
    };
    let writable = !shell.read(app).state.store.is_readonly_sqlite();
    let delete = button_with_fill(
        "desktop.trash_prompt.confirm",
        "Delete",
        palette,
        writable,
        Some(palette.danger),
    )
    .snapshot("desktop.trash_prompt.confirm", Some("desktop.trash_prompt"));
    let delete = if writable {
        delete.on_click(confirm)
    } else {
        delete
    };
    let viewport = window.viewport_size();
    let dialog = div()
        .id("desktop.trash_prompt.layer")
        .track_focus(&focus)
        .on_key_down(escape)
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
                .on_click(cancel.clone()),
        )
        .child(
            max_width(div().id("desktop.trash_prompt").occlude(), px(480.0))
                .snapshot("desktop.trash_prompt", Some("desktop.shell.root"))
                .relative()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .w_full()
                .p(px(20.0))
                .rounded(px(12.0))
                .bg(palette.bg_elevated)
                .shadow(crate::theme_shadow(theme, "--affine-popover-shadow"))
                .child(
                    div()
                        .text_size(px(18.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .snapshot("desktop.trash_prompt.body", Some("desktop.trash_prompt"))
                        .snapshot_text(description.clone())
                        .text_size(px(15.0))
                        .text_color(palette.text_secondary)
                        .child(description),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.0))
                        .pt(px(8.0))
                        .child(div().flex_1())
                        .child(
                            button("desktop.trash_prompt.cancel", "Cancel", palette, true)
                                .snapshot(
                                    "desktop.trash_prompt.cancel",
                                    Some("desktop.trash_prompt"),
                                )
                                .border_1()
                                .border_color(palette.border)
                                .px(px(12.0))
                                .on_click(cancel),
                        )
                        .child(delete.px(px(12.0))),
                ),
        );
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
