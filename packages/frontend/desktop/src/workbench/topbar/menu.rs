use ui::{
    AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::{
    CLOSE_ICON_SVG, DesktopFlexExt, INFO_ICON_SVG, PEEK_ICON_SVG, SPLIT_ICON_SVG, STAR_ICON_SVG,
    TRASH_ICON_SVG,
};

use super::{
    DesktopPalette, DesktopShellView, DocTarget, SPLIT_BREAKPOINT, button, button_with_hover,
    glyph, icon_button,
};

pub(in crate::workbench) struct HeaderOverlay {
    target: DocTarget,
    kind: OverlayKind,
}

enum OverlayKind {
    Menu {
        right: f32,
        top: f32,
        show_share: bool,
    },
    Trash,
    Info,
    Share,
}

impl HeaderOverlay {
    pub(super) fn menu(target: DocTarget, right: f32, top: f32, show_share: bool) -> Self {
        Self {
            target,
            kind: OverlayKind::Menu {
                right,
                top,
                show_share,
            },
        }
    }

    pub(super) fn info(target: DocTarget) -> Self {
        Self {
            target,
            kind: OverlayKind::Info,
        }
    }

    pub(super) fn share(target: DocTarget) -> Self {
        Self {
            target,
            kind: OverlayKind::Share,
        }
    }
}

impl DesktopShellView {
    pub(in crate::workbench) fn drop_stale_header_controls(&mut self, cx: &mut Context<Self>) {
        if self
            .header_overlay
            .as_ref()
            .is_some_and(|overlay| overlay.target.pane_index(self).is_none())
        {
            self.header_overlay = None;
        }
        if self
            .title_edit
            .as_ref()
            .is_some_and(|edit| edit.target.pane_index(self).is_none())
        {
            self.finish_title_edit(true, cx);
        }
    }

    pub(super) fn show_header_overlay(
        &mut self,
        overlay: HeaderOverlay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_title_edit(true, cx);
        self.header_overlay = Some(overlay);
        self.update_shell_focus(Some(self.header_focus.clone()), window, cx);
        cx.notify();
    }

    pub(in crate::workbench) fn close_header_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.header_overlay.take().is_some() {
            self.update_shell_focus(None, window, cx);
            cx.notify();
        }
    }
}

#[derive(Clone, Copy)]
enum MenuAction {
    Favorite,
    Info,
    Peek,
    Split,
    Duplicate,
    Trash,
    Share,
}

fn run_menu_action(
    action: MenuAction,
    target: &DocTarget,
    shell: &mut DesktopShellView,
    window: &mut Window,
    cx: &mut Context<DesktopShellView>,
) {
    if !target.activate(shell) {
        shell.close_header_overlay(window, cx);
        return;
    }
    let read_only = shell.state.store.is_readonly_sqlite()
        || !shell
            .state
            .store
            .get_doc(&target.doc)
            .is_some_and(|entry| !entry.meta.trashed);
    if read_only
        && matches!(
            action,
            MenuAction::Favorite | MenuAction::Duplicate | MenuAction::Trash
        )
    {
        return;
    }
    match action {
        MenuAction::Trash => {
            shell.show_header_overlay(
                HeaderOverlay {
                    target: target.clone(),
                    kind: OverlayKind::Trash,
                },
                window,
                cx,
            );
            return;
        }
        MenuAction::Info => {
            shell.show_header_overlay(HeaderOverlay::info(target.clone()), window, cx);
            return;
        }
        MenuAction::Share => {
            shell.show_header_overlay(HeaderOverlay::share(target.clone()), window, cx);
            return;
        }
        MenuAction::Favorite => {
            shell.state.store.toggle_favorite(&target.doc);
        }
        MenuAction::Peek => {
            shell.sync_editors(cx);
            shell.state.open_peek_view(&target.doc);
        }
        MenuAction::Split if f32::from(window.viewport_size().width) >= SPLIT_BREAKPOINT => {
            shell.sync_editors(cx);
            let mode = shell.state.split.active().active_mode();
            shell
                .state
                .open_doc_in_split_with_mode(target.doc.clone(), mode);
        }
        MenuAction::Duplicate => {
            shell.sync_editors(cx);
            if let Some(copy) = shell.state.duplicate_header_doc(&target.doc) {
                shell.state.open_doc_in_active_pane(&copy);
            }
        }
        MenuAction::Split => {}
    }
    shell.close_header_overlay(window, cx);
}

pub(in crate::workbench) fn render_header_overlay(
    shell: &DesktopShellView,
    size: (f32, f32),
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> Option<AnyElement> {
    let overlay = shell.header_overlay.as_ref()?;
    let target = &overlay.target;
    let entry = shell.state.store.get_doc(&target.doc)?;
    target.pane_index(shell)?;
    let (width, height) = size;
    if let OverlayKind::Menu {
        right,
        top,
        show_share,
    } = overlay.kind
    {
        let menu_width = (width - 16.0).clamp(0.0, 228.0);
        let locked = shell.state.store.is_readonly_sqlite() || entry.meta.trashed;
        let mut menu = div()
            .id("desktop.header.menu")
            .snapshot("desktop.header.menu", Some("desktop.shell.root"))
            .track_focus(&shell.header_focus)
            .absolute()
            .left(px(
                (right - menu_width).clamp(8.0, (width - menu_width - 8.0).max(8.0))
            ))
            .top(px(top.min((height - 248.0).max(0.0))))
            .w(px(menu_width))
            .flex()
            .flex_col()
            .p(px(4.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(palette.border)
            .bg(palette.bg_elevated)
            .shadow(crate::theme_shadow(
                shell.state.theme,
                "--affine-menu-shadow",
            ))
            .occlude();
        let rows = [
            (
                MenuAction::Share,
                "share",
                "Share",
                ui_tokens::icons::LOCK.svg.as_bytes(),
                false,
                show_share,
            ),
            (
                MenuAction::Favorite,
                "favorite",
                if entry.meta.is_favorite {
                    "Remove from favorites"
                } else {
                    "Favorite"
                },
                STAR_ICON_SVG,
                locked,
                true,
            ),
            (
                MenuAction::Info,
                "doc_info",
                "View info",
                INFO_ICON_SVG,
                false,
                true,
            ),
            (
                MenuAction::Peek,
                "peek",
                "Open in center peek",
                PEEK_ICON_SVG,
                false,
                true,
            ),
            (
                MenuAction::Split,
                "split",
                "Open in split view",
                SPLIT_ICON_SVG,
                false,
                width >= SPLIT_BREAKPOINT,
            ),
            (
                MenuAction::Duplicate,
                "duplicate",
                "Duplicate",
                ui_tokens::icons::DUPLICATE.svg.as_bytes(),
                locked || !entry.is_hydrated(),
                true,
            ),
            (
                MenuAction::Trash,
                "trash",
                "Move to Trash",
                TRASH_ICON_SVG,
                locked,
                true,
            ),
        ];
        for (action, id, label, icon, disabled, visible) in rows {
            if !visible {
                continue;
            }
            let color = if matches!(action, MenuAction::Trash) {
                menu = menu.child(div().h(px(1.0)).my(px(4.0)).bg(palette.border));
                palette.danger
            } else {
                palette.text_primary
            };
            let target = target.clone();
            menu = menu.child(
                button(
                    format!("desktop.header.menu.{id}"),
                    disabled,
                    palette,
                    cx.listener(move |shell, _, window, cx| {
                        run_menu_action(action, &target, shell, window, cx);
                    }),
                )
                .px(px(8.0))
                .text_size(px(14.0))
                .text_color(color)
                .child(
                    div()
                        .flex()
                        .w_full()
                        .items_center()
                        .gap(px(8.0))
                        .child(glyph(icon, color))
                        .child(label),
                ),
            );
        }
        return Some(
            div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .id("desktop.header.menu.dismiss")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .on_click(cx.listener(|shell, _, window, cx| {
                            shell.close_header_overlay(window, cx)
                        })),
                )
                .child(menu)
                .into_any_element(),
        );
    }

    let title = match overlay.kind {
        OverlayKind::Trash => "Move to Trash?",
        OverlayKind::Info => "Page information",
        OverlayKind::Share => "Share",
        OverlayKind::Menu { .. } => return None,
    };
    let heading = div()
        .flex()
        .flex_shrink(0.0)
        .items_center()
        .justify_between()
        .text_size(px(18.0))
        .font_weight(ui::FontWeight::SEMIBOLD)
        .child(title)
        .child(icon_button(
            "desktop.header.dialog.close",
            CLOSE_ICON_SVG,
            false,
            palette,
            cx.listener(|shell, _, window, cx| shell.close_header_overlay(window, cx)),
        ));
    let name = shell
        .state
        .route_title(&crate::split_view::DesktopRoute::Doc(target.doc.clone()));
    let mut card = div()
        .id("desktop.header.dialog")
        .snapshot("desktop.header.dialog", Some("desktop.shell.root"))
        .track_focus(&shell.header_focus)
        .w(px((width - 32.0).clamp(0.0, 480.0)))
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .p(px(20.0))
        .rounded(px(12.0))
        .bg(palette.bg_elevated)
        .shadow(crate::theme_shadow(
            shell.state.theme,
            "--affine-popover-shadow",
        ))
        .text_color(palette.text_primary)
        .occlude()
        .child(heading);
    card.style().max_size.height = Some(px((height - 32.0).max(0.0)).into());
    match overlay.kind {
        OverlayKind::Trash => {
            let target = target.clone();
            card = card
                .child(
                    div()
                        .snapshot("desktop.header.trash.body", Some("desktop.header.dialog"))
                        .min_h_0()
                        .overflow_hidden()
                        .text_size(px(14.0))
                        .child(div().truncate().child(name))
                        .child("This page will move to Trash. You can restore it from there."),
                )
                .child(
                    div()
                        .flex()
                        .flex_shrink(0.0)
                        .gap(px(8.0))
                        .child(div().flex_1())
                        .child(
                            button(
                                "desktop.header.trash.cancel",
                                false,
                                palette,
                                cx.listener(|shell, _, window, cx| {
                                    shell.close_header_overlay(window, cx)
                                }),
                            )
                            .px(px(12.0))
                            .text_size(px(14.0))
                            .child("Cancel"),
                        )
                        .child(
                            button_with_hover(
                                "desktop.header.trash.confirm",
                                false,
                                palette.danger.opacity(0.88),
                                palette,
                                cx.listener(move |shell, _, window, cx| {
                                    if target.activate(shell) {
                                        shell.sync_editors(cx);
                                        shell.state.trash_header_doc(&target.doc);
                                    }
                                    shell.close_header_overlay(window, cx);
                                }),
                            )
                            .px(px(12.0))
                            .bg(palette.danger)
                            .text_color(ui::white())
                            .text_size(px(14.0))
                            .child("Move to Trash"),
                        ),
                );
        }
        OverlayKind::Info => {
            let mode = shell.state.split.panes[target.pane_index(shell)?].active_mode();
            let tags = entry.meta.tags.join(", ");
            let mut details = div()
                .id("desktop.header.info.details")
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(div().truncate().child(name))
                .child(info_row("Mode", mode.label(), palette));
            if !tags.is_empty() {
                details = details.child(info_row("Tags", &tags, palette));
            }
            if let Some(date) = &entry.meta.journal_date {
                details = details.child(info_row("Journal", date, palette));
            }
            let links = shell.state.store.backlinks_for(&target.doc);
            if !links.is_empty() {
                let names = links
                    .iter()
                    .map(|doc| doc.title.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                details = details.child(info_row("Backlinks", &names, palette));
            }
            let refs = entry
                .meta
                .outgoing_refs
                .iter()
                .filter_map(|id| shell.state.store.get_doc(id))
                .map(|doc| doc.meta.title.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            if !refs.is_empty() {
                details = details.child(info_row("Outgoing links", &refs, palette));
            }
            details.style().overflow.y = Some(ui::Overflow::Scroll);
            card = card.child(details);
        }
        OverlayKind::Share => {
            let link = document_link(shell, target);
            card = card.child(div().truncate().child(name)).child(
                button(
                    "desktop.header.share.copy",
                    false,
                    palette,
                    cx.listener(move |shell, _, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
                        shell.close_header_overlay(window, cx);
                    }),
                )
                .px(px(12.0))
                .text_size(px(14.0))
                .text_color(palette.accent)
                .child("Copy link"),
            );
        }
        OverlayKind::Menu { .. } => return None,
    }
    Some(
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(super::backdrop(
                "desktop.header.dialog.backdrop",
                palette,
                cx.listener(|shell, _, window, cx| shell.close_header_overlay(window, cx)),
            ))
            .child(card)
            .into_any_element(),
    )
}

fn info_row(label: &'static str, value: &str, palette: DesktopPalette) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .flex_shrink(0.0)
        .text_size(px(14.0))
        .child(
            div()
                .w(px(104.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .flex_shrink(0.0)
                .text_color(palette.text_secondary)
                .child(glyph(INFO_ICON_SVG, palette.text_secondary))
                .child(label),
        )
        .child(div().min_w_0().truncate().child(value.to_owned()))
}

fn document_link(shell: &DesktopShellView, target: &DocTarget) -> String {
    let origin = shell
        .editor_host
        .workspace_origins
        .get(&target.workspace)
        .cloned()
        .unwrap_or_else(playground::default_block_link_origin);
    let encode = |value: &str| {
        use std::fmt::Write;
        let mut result = String::new();
        for byte in value.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                result.push(char::from(byte));
            } else {
                let _ = write!(result, "%{byte:02X}");
            }
        }
        result
    };
    let workspace = encode(&target.workspace);
    let doc = encode(&target.doc);
    if shell.state.web_chrome {
        format!("{origin}/desktop/?workspace={workspace}&doc={doc}")
    } else {
        format!("{origin}/workspace/{workspace}/{doc}")
    }
}
