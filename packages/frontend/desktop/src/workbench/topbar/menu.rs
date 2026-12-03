use affine_store::directory::DocMode;
use ui::{
    AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::{
    DesktopFlexExt, INFO_ICON_SVG, PEEK_ICON_SVG, TRASH_ICON_SVG, doc_store::PageWidth,
    settings_modal::page_width_picker, split_view::DocViewMode, state::DocInspectorTab,
};

use ui_tokens::icons;

use super::{
    DesktopPalette, DesktopShellView, DocTarget, SPLIT_BREAKPOINT, button, button_with_hover,
    doc_link::{ShareUrlBase, build_share_doc_url},
    glyph, icon_button,
};

// Menu glyphs from @blocksuite/icons 2.2.17.
const EDIT_ICON_SVG: &[u8] = icons::EDIT.svg.as_bytes();
const SHARE_ICON_SVG: &[u8] = icons::SHARE.svg.as_bytes();
const OPEN_IN_NEW_ICON_SVG: &[u8] = icons::OPEN_IN_NEW.svg.as_bytes();
const PAGE_WIDTH_ICON_SVG: &[u8] = icons::PAGE_WIDTH.svg.as_bytes();
const TOC_ICON_SVG: &[u8] = icons::TOC.svg.as_bytes();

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
    Share {
        choices: bool,
        copied: bool,
    },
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
            kind: OverlayKind::Share {
                choices: false,
                copied: false,
            },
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
        if matches!(overlay.kind, OverlayKind::Menu { .. })
            && !self.state.is_openable_doc(&overlay.target.doc)
        {
            return;
        }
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
    Rename,
    SwitchMode(DocMode, DocViewMode),
    SetWidth(PageWidth),
    NewTab,
    Outline,
    Favorite,
    Info,
    Peek,
    Split,
    Duplicate,
    Trash,
    Share,
}

impl MenuAction {
    fn edits_doc(self) -> bool {
        matches!(
            self,
            Self::Rename
                | Self::SwitchMode(..)
                | Self::SetWidth(_)
                | Self::Favorite
                | Self::Duplicate
                | Self::Trash
        )
    }
}

fn run_menu_action(
    action: MenuAction,
    target: &DocTarget,
    shell: &mut DesktopShellView,
    palette: DesktopPalette,
    window: &mut Window,
    cx: &mut Context<DesktopShellView>,
) {
    if !target.activate(shell) || !shell.state.is_openable_doc(&target.doc) {
        shell.close_header_overlay(window, cx);
        return;
    }
    if shell.state.store.is_readonly_sqlite() && action.edits_doc() {
        return;
    }
    match action {
        MenuAction::Rename => {
            if let Some(entry) = shell.state.store.get_doc(&target.doc) {
                shell.begin_title_edit(
                    target.clone(),
                    entry.meta.title.clone(),
                    palette,
                    window,
                    cx,
                );
            }
            return;
        }
        MenuAction::SwitchMode(mode, view_mode) => {
            shell.sync_editors(cx);
            if shell.state.store.set_doc_default_mode(&target.doc, mode) {
                shell.state.split.active_mut().set_mode(view_mode);
                shell.flush_persistence();
            }
        }
        MenuAction::SetWidth(width) => {
            shell.apply_doc_page_width(&target.doc, width, cx);
        }
        MenuAction::NewTab => {
            shell.sync_editors(cx);
            #[cfg(target_arch = "wasm32")]
            if shell.state.web_chrome {
                shell.save_local_workspaces();
                crate::wasm_entry::open_document_tab(
                    &build_share_doc_url(ShareUrlBase::Web(""), target, None),
                    "_blank",
                    "noopener",
                );
                shell.close_header_overlay(window, cx);
                return;
            }
            shell.state.open_header_doc_in_new_tab(&target.doc);
        }
        MenuAction::Outline => {
            shell.state.inspector_tab = Some(DocInspectorTab::Outline);
        }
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
    let mode = shell.state.split.panes[target.pane_index(shell)?].active_mode();
    let locked = shell.state.store.is_readonly_sqlite() || entry.meta.trashed;
    let full_width = shell.state.effective_page_full_width(&target.doc);
    let (width, height) = size;
    if let OverlayKind::Menu {
        right,
        top,
        show_share,
    } = overlay.kind
    {
        if entry.meta.trashed {
            return None;
        }
        let is_page = mode == DocViewMode::Page;
        let is_journal = entry.meta.journal_date.is_some();
        let (mode, view_mode, convert_label, convert_icon) = match entry.meta.default_mode {
            DocMode::Page => (
                DocMode::Edgeless,
                DocViewMode::Edgeless,
                "Convert to Edgeless",
                icons::EDGELESS,
            ),
            DocMode::Edgeless => (
                DocMode::Page,
                DocViewMode::Page,
                "Convert to Page",
                icons::PAGE,
            ),
        };
        let (next_width, width_label) = if full_width {
            (PageWidth::Standard, "Standard width")
        } else {
            (PageWidth::Full, "Full width")
        };
        let (favorite_label, favorite_icon) = if entry.meta.is_favorite {
            ("Remove from favorites", icons::FAVORITED)
        } else {
            ("Favorite", icons::FAVORITE)
        };
        use MenuAction::*;
        let row = |action, id, label, icon| Some((action, id, label, icon));
        let convert = SwitchMode(mode, view_mode);
        let groups: &[&[_]] = &[
            &[show_share.then_some((Share, "share", "Share", SHARE_ICON_SVG))],
            &[
                (!is_journal).then_some((Rename, "rename", "Rename", EDIT_ICON_SVG)),
                row(
                    convert,
                    "switch_mode",
                    convert_label,
                    convert_icon.svg.as_bytes(),
                ),
                is_page.then_some((
                    SetWidth(next_width),
                    "full_width",
                    width_label,
                    PAGE_WIDTH_ICON_SVG,
                )),
                row(
                    Favorite,
                    "favorite",
                    favorite_label,
                    favorite_icon.svg.as_bytes(),
                ),
            ],
            &[
                row(NewTab, "new_tab", "Open in new tab", OPEN_IN_NEW_ICON_SVG),
                row(Peek, "peek", "Open in center peek", PEEK_ICON_SVG),
                (width >= SPLIT_BREAKPOINT).then_some((
                    Split,
                    "split",
                    "Open in split view",
                    icons::SPLIT_VIEW.svg.as_bytes(),
                )),
            ],
            &[
                row(Info, "doc_info", "View info", INFO_ICON_SVG),
                is_page.then_some((Outline, "toc", "View table of contents", TOC_ICON_SVG)),
            ],
            &[(!is_journal).then_some((
                Duplicate,
                "duplicate",
                "Duplicate",
                icons::DUPLICATE.svg.as_bytes(),
            ))],
            &[row(Trash, "trash", "Move to Trash", TRASH_ICON_SVG)],
        ];
        let groups = groups
            .iter()
            .filter(|group| group.iter().any(Option::is_some));

        let menu_width = (width - 16.0).clamp(0.0, 228.0);
        let menu_height = 1.0
            + groups
                .clone()
                .map(|group| 9.0 + 32.0 * group.iter().flatten().count() as f32)
                .sum::<f32>();
        let top = top.min((height - menu_height - 8.0).max(8.0));
        let mut menu = div()
            .id("desktop.header.menu")
            .snapshot("desktop.header.menu", Some("desktop.shell.root"))
            .track_focus(&shell.header_focus)
            .absolute()
            .left(px(
                (right - menu_width).clamp(8.0, (width - menu_width - 8.0).max(8.0))
            ))
            .top(px(top))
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
        menu.style().max_size.height = Some(px((height - top - 8.0).max(0.0)).into());
        menu.style().overflow.y = Some(ui::Overflow::Scroll);
        for (index, group) in groups.enumerate() {
            if index != 0 {
                menu = menu.child(
                    div()
                        .h(px(1.0))
                        .my(px(4.0))
                        .flex_shrink(0.0)
                        .bg(palette.border),
                );
            }
            for &(action, id, label, icon) in group.iter().flatten() {
                let disabled = (locked && action.edits_doc())
                    || (matches!(action, Duplicate) && !entry.is_hydrated());
                let color = if matches!(action, Trash) {
                    palette.danger
                } else {
                    palette.text_primary
                };
                let target = target.clone();
                menu = menu.child(
                    button(
                        super::ControlId::new(id, ui::snap_id!("desktop.header.menu.{id}")),
                        disabled,
                        palette,
                        cx.listener(move |shell, _, window, cx| {
                            run_menu_action(action, &target, shell, palette, window, cx);
                        }),
                    )
                    .snapshot_text(label)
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

    let (title, max_width) = match overlay.kind {
        OverlayKind::Trash => ("Move to Trash?", 480.0),
        OverlayKind::Info => ("Page information", 504.0),
        OverlayKind::Share { .. } => ("Share", 480.0),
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
            icons::CLOSE.svg.as_bytes(),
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
        .w(px((width - 32.0).clamp(0.0, max_width)))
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
            let tags = entry
                .meta
                .tags
                .iter()
                .map(|tag| shell.state.store.tag_label(tag))
                .collect::<Vec<_>>()
                .join(", ");
            let mut details = div()
                .id("desktop.header.info.details")
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(div().truncate().child(name))
                .child(info_row("Mode", mode.label(), palette))
                .child(info_width_row(target, full_width, locked, palette, cx));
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
        OverlayKind::Share { choices, copied } => {
            let default = (mode == DocViewMode::Edgeless).then_some(mode);
            let origin = if shell.state.web_chrome {
                playground::default_block_link_origin()
            } else {
                shell
                    .editor_host
                    .workspace_origins
                    .get(&target.workspace)
                    .cloned()
                    .unwrap_or_else(playground::default_block_link_origin)
            };
            let base = if shell.state.web_chrome {
                ShareUrlBase::Web(&origin)
            } else {
                ShareUrlBase::Native(&origin)
            };
            let copy = |id, label, mode| {
                let link = build_share_doc_url(base, target, mode);
                button(
                    id,
                    false,
                    palette,
                    cx.listener(move |shell, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
                        if let Some(overlay) = &mut shell.header_overlay {
                            overlay.kind = OverlayKind::Share {
                                choices: false,
                                copied: true,
                            };
                        }
                        cx.notify();
                    }),
                )
                .px(px(12.0))
                .text_size(px(14.0))
                .child(label)
            };
            card = card
                .child(div().truncate().child(name))
                .child(
                    div()
                        .flex()
                        .gap(px(4.0))
                        .child(
                            copy(
                                "desktop.header.share.copy",
                                if copied { "Link copied" } else { "Copy link" },
                                default,
                            )
                            .flex_1()
                            .text_color(palette.accent),
                        )
                        .child(icon_button(
                            "desktop.header.share.modes",
                            crate::CHEVRON_DOWN_SVG,
                            false,
                            palette,
                            cx.listener(move |shell, _, _, cx| {
                                if let Some(overlay) = &mut shell.header_overlay {
                                    overlay.kind = OverlayKind::Share {
                                        choices: !choices,
                                        copied: false,
                                    };
                                }
                                cx.notify();
                            }),
                        )),
                )
                .children(choices.then(|| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(copy(
                            "desktop.header.share.page",
                            "Copy Page link",
                            Some(DocViewMode::Page),
                        ))
                        .child(copy(
                            "desktop.header.share.edgeless",
                            "Copy Edgeless link",
                            Some(DocViewMode::Edgeless),
                        ))
                }));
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

fn info_label(
    label: &'static str,
    icon: &'static [u8],
    palette: DesktopPalette,
) -> impl IntoElement {
    div()
        .w(px(128.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .flex_shrink(0.0)
        .text_size(px(14.0))
        .text_color(palette.text_secondary)
        .child(
            div()
                .flex_shrink(0.0)
                .child(glyph(icon, palette.text_secondary)),
        )
        .child(label)
}

fn info_row(label: &'static str, value: &str, palette: DesktopPalette) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .flex_shrink(0.0)
        .text_size(px(14.0))
        .child(info_label(label, INFO_ICON_SVG, palette))
        .child(div().min_w_0().truncate().child(value.to_owned()))
}

fn info_width_row(
    target: &DocTarget,
    full_width: bool,
    locked: bool,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement {
    let picker = page_width_picker(
        &cx.entity(),
        &target.doc,
        &target.workspace,
        (
            [
                "desktop.header.info.page_width.standard",
                "desktop.header.info.page_width.full",
            ],
            Some("desktop.header.dialog"),
        ),
        full_width,
        !locked,
        palette,
    );
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .flex_wrap()
        .child(info_label("Page width", PAGE_WIDTH_ICON_SVG, palette))
        .child(picker)
}

#[cfg(test)]
mod tests {
    use ui_tokens::ThemeMode;

    use super::*;
    use crate::{DesktopAppState, editor_host::tests::open_test_shell, palette_for};

    #[test]
    fn share_dialog_copies_default_and_explicit_modes_on_both_hosts() {
        for web in [false, true] {
            for current in [DocViewMode::Page, DocViewMode::Edgeless] {
                let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
                state.web_chrome = web;
                state.split.active_mut().set_mode(current);
                let (_, app, handle, window) = open_test_shell(state, 1280, 800);
                let base = app.update(|app| {
                    handle
                        .update(app, |shell, window, cx| {
                            let pane = shell.state.split.active();
                            let target = DocTarget {
                                doc: pane.active_route().doc_id().unwrap().to_owned(),
                                workspace: shell.state.store.active_workspace().id.clone(),
                                pane: pane.id,
                                tab: pane.active_tab().id,
                            };
                            let base = if web {
                                format!(
                                    "https://app.affine.pro/desktop/?workspace={}&doc={}",
                                    target.workspace, target.doc
                                )
                            } else {
                                format!(
                                    "https://app.affine.pro/workspace/{}/{}",
                                    target.workspace, target.doc
                                )
                            };
                            shell.show_header_overlay(HeaderOverlay::share(target), window, cx);
                            base
                        })
                        .unwrap()
                });
                window.request_frame();
                let click = |id: &str| {
                    let position = app.update(|app| {
                        handle
                            .update(app, |_, window, _| {
                                let bounds = window.frame_snapshot().elements[id].bounds;
                                ui::point(
                                    px(bounds.x + bounds.width / 2.0),
                                    px(bounds.y + bounds.height / 2.0),
                                )
                            })
                            .unwrap()
                    });
                    window.simulate_click(position);
                    window.request_frame();
                };
                let default = (current == DocViewMode::Edgeless).then_some("edgeless");
                for (action, mode) in [
                    ("copy", default),
                    ("page", Some("page")),
                    ("edgeless", Some("edgeless")),
                ] {
                    if action != "copy" {
                        click("desktop.header.share.modes");
                    }
                    click(&format!("desktop.header.share.{action}"));
                    let query = mode.map_or(String::new(), |mode| {
                        let separator = if web { '&' } else { '?' };
                        format!("{separator}mode={mode}")
                    });
                    app.update(|app| {
                        assert_eq!(
                            app.read_from_clipboard().and_then(|item| item.text()),
                            Some(format!("{base}{query}"))
                        );
                        handle
                            .update(app, |shell, _, _| {
                                assert!(matches!(
                                    shell.header_overlay.as_ref().unwrap().kind,
                                    OverlayKind::Share {
                                        choices: false,
                                        copied: true
                                    }
                                ));
                            })
                            .unwrap();
                    });
                }
            }
        }
    }

    #[test]
    fn trashed_documents_cannot_open_an_existing_header_menu() {
        let state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
        let (_, app, handle, _) = open_test_shell(state, 1280, 800);
        app.update(|app| {
            handle
                .update(app, |shell, window, cx| {
                    let pane = shell.state.split.active();
                    let doc = pane.active_route().doc_id().unwrap().to_owned();
                    let target = DocTarget {
                        doc: doc.clone(),
                        workspace: shell.state.store.active_workspace().id.clone(),
                        pane: pane.id,
                        tab: pane.active_tab().id,
                    };
                    shell.state.store.docs.get_mut(&doc).unwrap().meta.trashed = true;
                    shell.show_header_overlay(
                        HeaderOverlay::menu(target.clone(), 1200.0, 80.0, false),
                        window,
                        cx,
                    );
                    assert!(shell.header_overlay.is_none());
                    shell.header_overlay = Some(HeaderOverlay::menu(target, 1200.0, 80.0, false));
                    assert!(
                        render_header_overlay(
                            shell,
                            (1280.0, 800.0),
                            palette_for(ThemeMode::Light),
                            cx
                        )
                        .is_none()
                    );
                })
                .unwrap();
        });
    }
}
