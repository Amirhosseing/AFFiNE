//! Visible sidebar rows and their interactions.

use affine_store::directory::DocMode;
use ui::{
    ClickEvent, Context, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px, svg,
};

use super::{
    DocPath, DocRoot, RowOpenMode, SPLIT_BREAKPOINT, SidebarRow, SidebarRowKey, TreeGroup,
    click_open_mode, linked::can_expand, open_sidebar_route,
};
use crate::{
    CHEVRON_DOWN_SVG, CHEVRON_RIGHT_SVG, COLLECTION_ICON_SVG, DOC_ICON_SVG, DesktopFlexExt,
    DesktopPalette, EDGELESS_ICON_SVG, FOLDER_ICON_SVG, JOURNAL_ICON_SVG, PLUS_ICON_SVG,
    TAG_ICON_SVG, TRASH_ICON_SVG,
    doc_store::{DesktopDocMeta, DesktopDocStore, DocViews},
    sidebar::{
        Popup, SidebarSection, SidebarState, TreeMenu, TreeTarget, add_doc_or_folder, route_row,
    },
    split_view::DesktopRoute,
    theme_color, theme_tokens_for,
    workbench::DesktopShellView,
};

pub(super) fn render_row(
    row: &SidebarRow,
    sidebar: &SidebarState,
    store: &DesktopDocStore,
    views: &DocViews,
    active_route: &DesktopRoute,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> ui::AnyElement {
    let presentation = RowPresentation {
        sidebar,
        active_route,
        readonly: store.is_readonly_sqlite(),
        palette,
        cx,
    };
    match row {
        SidebarRow::Trash => route_row(
            "desktop.sidebar.trash",
            TRASH_ICON_SVG,
            "Trash",
            DesktopRoute::Trash,
            matches!(active_route, DesktopRoute::Trash),
            palette,
            cx,
        )
        .into_any_element(),
        SidebarRow::Import => nav_row(
            "desktop.sidebar.import",
            ui_tokens::icons::IMPORT.svg.as_bytes(),
            "Import",
            false,
            palette,
        )
        .snapshot(
            ui::snap_id!("desktop.sidebar.import"),
            Some("desktop.sidebar"),
        )
        .when(presentation.readonly, |el| el.opacity(0.3))
        .when(!presentation.readonly, |el| {
            el.on_click(cx.listener(|this, _, window, cx| this.show_doc_import(window, cx)))
        })
        .into_any_element(),
        SidebarRow::Section(section) => presentation.section(*section).into_any_element(),
        SidebarRow::Empty(message, depth) => {
            let theme = presentation.theme();
            div()
                .flex()
                .items_center()
                .h(px(30.0))
                .flex_shrink(0.0)
                .pl(px(indent(*depth) + 28.0))
                .text_size(px(13.0))
                .line_height(px(22.0))
                .text_color(theme_color(
                    theme,
                    "--affine-v2-text-disable",
                    theme.text_secondary,
                ))
                .child(*message)
                .into_any_element()
        }
        SidebarRow::EmptySection(section) => {
            presentation.empty_section(*section).into_any_element()
        }
        SidebarRow::Favorite(doc_id) => presentation.document(
            SidebarRowKey::Favorite(doc_id.clone()),
            ui::snap_id!("desktop.sidebar.fav.{doc_id}"),
            store.get_doc(doc_id).map(|doc| &doc.meta),
            None,
            DocPath::new(DocRoot::Favorites, doc_id),
            0,
        ),
        SidebarRow::FolderDoc {
            folder_id,
            link_id,
            doc_id,
            depth,
        } => presentation.document(
            SidebarRowKey::FolderDoc {
                folder_id: folder_id.clone(),
                link_id: link_id.clone(),
                doc_id: doc_id.clone(),
            },
            ui::snap_id!(
                "desktop.sidebar.fdoc.{}.{doc_id}",
                folder_id.as_deref().unwrap_or("")
            ),
            store.get_doc(doc_id).map(|doc| &doc.meta),
            folder_id.clone(),
            DocPath::new(DocRoot::Folder(link_id.clone()), doc_id),
            *depth,
        ),
        SidebarRow::GroupDoc { group, doc_id } => {
            let (key, snap_id, root) = match group {
                TreeGroup::Collection(id) => (
                    SidebarRowKey::CollectionDoc {
                        col_id: id.clone(),
                        doc_id: doc_id.clone(),
                    },
                    ui::snap_id!("desktop.sidebar.col_doc.{id}.{doc_id}"),
                    DocRoot::Collection(id.clone()),
                ),
                TreeGroup::Tag(tag) => (
                    SidebarRowKey::TagDoc {
                        tag_id: tag.clone(),
                        doc_id: doc_id.clone(),
                    },
                    ui::snap_id!("desktop.sidebar.tag_doc.{tag}.{doc_id}"),
                    DocRoot::Tag(tag.clone()),
                ),
            };
            presentation.document(
                key,
                snap_id,
                store.get_doc(doc_id).map(|doc| &doc.meta),
                None,
                DocPath::new(root, doc_id),
                1,
            )
        }
        SidebarRow::LinkedDoc { path, depth } => presentation.document(
            SidebarRowKey::LinkedDoc(path.clone()),
            ui::snap_id!("desktop.sidebar.linked_doc.{path}"),
            store.get_doc(path.doc_id()).map(|doc| &doc.meta),
            None,
            path.clone(),
            *depth,
        ),
        SidebarRow::Folder { id, depth } => {
            let key = SidebarRowKey::Folder(id.clone());
            let name = views.folders.name(id).unwrap_or_default().to_owned();
            let expanded = sidebar.expanded_folders.contains(id);
            let folder = id.clone();
            let target = TreeTarget::Folder(id.clone());
            let row = presentation
                .node(
                    &key,
                    ui::snap_id!("desktop.sidebar.folder.{id}"),
                    NodeIcon::Svg(FOLDER_ICON_SVG),
                    name,
                    *depth,
                    Some(expanded),
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.sidebar.toggle_folder(&folder);
                    this.state.sidebar.dismiss_popups();
                    cx.notify();
                }));
            presentation
                .actions(row, &key, target, true)
                .into_any_element()
        }
        SidebarRow::Collection(index) => {
            let Some(collection) = store.collections.get(*index) else {
                return div().into_any_element();
            };
            let id = collection.id.clone();
            presentation.group(
                SidebarRowKey::Collection(id.clone()),
                ui::snap_id!("desktop.sidebar.col.{id}"),
                NodeIcon::Svg(COLLECTION_ICON_SVG),
                collection.name.clone(),
                TreeGroup::Collection(id.clone()),
                DesktopRoute::Collection(id),
            )
        }
        SidebarRow::Tag(index) => {
            let Some(tag) = views.tags.get(*index) else {
                return div().into_any_element();
            };
            let theme = presentation.theme();
            let id = &tag.definition.id;
            presentation.group(
                SidebarRowKey::Tag(id.clone()),
                ui::snap_id!("desktop.sidebar.tag.{id}"),
                NodeIcon::Dot(tag.color(theme)),
                tag.definition.name.clone(),
                TreeGroup::Tag(id.clone()),
                DesktopRoute::Tag(id.clone()),
            )
        }
    }
}

#[derive(Clone, Copy)]
enum NodeIcon {
    Svg(&'static [u8]),
    Dot(u32),
}

struct RowPresentation<'a, 'b> {
    sidebar: &'a SidebarState,
    active_route: &'a DesktopRoute,
    readonly: bool,
    palette: DesktopPalette,
    cx: &'a Context<'b, DesktopShellView>,
}

impl RowPresentation<'_, '_> {
    fn theme(&self) -> &'static ui_tokens::ThemeTokens {
        theme_tokens_for(if self.palette.bg_canvas.l < 0.5 {
            ui_tokens::ThemeMode::Dark
        } else {
            ui_tokens::ThemeMode::Light
        })
    }

    fn empty_section(&self, section: SidebarSection) -> ui::Div {
        let (message, icon, action) = match section {
            SidebarSection::Favorites => (
                "No favorites",
                ui_tokens::icons::FAVORITE.svg.as_bytes(),
                None,
            ),
            SidebarSection::Folders => (
                "No folders",
                FOLDER_ICON_SVG,
                Some(("desktop.sidebar.empty.new_folder", "New folder")),
            ),
            SidebarSection::Collections => (
                "No collections",
                COLLECTION_ICON_SVG,
                Some(("desktop.sidebar.empty.new_collection", "New collection")),
            ),
            SidebarSection::Tags => ("No tags", TAG_ICON_SVG, None),
            SidebarSection::Others => return div(),
        };
        let palette = self.palette;
        let theme = self.theme();
        let icon_bg = theme_color(
            theme,
            "--affine-v2-button-emptyIconBackground",
            theme.background_secondary,
        );
        let icon_color = theme_color(theme, "--affine-v2-icon-secondary", theme.text_secondary);
        let message_color = theme_color(theme, "--affine-v2-text-tertiary", theme.text_secondary);
        let button_bg = theme_color(
            theme,
            "--affine-v2-button-secondary",
            theme.background_primary,
        );
        div()
            .w_full()
            .flex()
            .flex_col()
            .flex_shrink(0.0)
            .items_center()
            .py(px(12.0))
            .gap(px(4.0))
            .text_size(px(13.0))
            .text_color(message_color)
            .child(
                div()
                    .size(px(36.0))
                    .rounded(px(18.0))
                    .bg(icon_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon_view(icon, palette).text_color(icon_color)),
            )
            .child(div().line_height(px(22.0)).child(message))
            .children(action.map(|(id, label)| {
                div()
                    .id(id)
                    .snapshot(id, Some("desktop.sidebar"))
                    .mt(px(8.0))
                    .h(px(30.0))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.border)
                    .bg(button_bg)
                    .text_color(palette.text_primary)
                    .child(label)
                    .when(self.readonly, |button| button.opacity(0.3))
                    .when(!self.readonly, |button| {
                        button
                            .cursor_pointer()
                            .hover(move |style| style.bg(palette.hover_overlay))
                            .on_click(self.cx.listener(
                                move |this, event: &ui::ClickEvent, window, cx| {
                                    this.state.sidebar.dismiss_popups();
                                    add_doc_or_folder(
                                        this,
                                        &TreeTarget::Section(section),
                                        event.position(),
                                        window,
                                        cx,
                                    );
                                    cx.stop_propagation();
                                    cx.notify();
                                },
                            ))
                    })
            }))
    }

    fn section(&self, section: SidebarSection) -> ui::Stateful<ui::Div> {
        let (snap_id, parent_id, add_snap_id, label) = match section {
            SidebarSection::Favorites => (
                ui::snap_id!("desktop.sidebar.sec.favorites"),
                "desktop.sidebar.sec.favorites",
                ui::snap_id!("desktop.sidebar.sec.favorites.add"),
                "Favorites",
            ),
            SidebarSection::Folders => (
                ui::snap_id!("desktop.sidebar.sec.folders"),
                "desktop.sidebar.sec.folders",
                ui::snap_id!("desktop.sidebar.sec.folders.add"),
                "Organize",
            ),
            SidebarSection::Collections => (
                ui::snap_id!("desktop.sidebar.sec.collections"),
                "desktop.sidebar.sec.collections",
                ui::snap_id!("desktop.sidebar.sec.collections.add"),
                "Collections",
            ),
            SidebarSection::Tags => (
                ui::snap_id!("desktop.sidebar.sec.tags"),
                "desktop.sidebar.sec.tags",
                ui::snap_id!("desktop.sidebar.sec.tags.add"),
                "Tags",
            ),
            SidebarSection::Others => (
                ui::snap_id!("desktop.sidebar.sec.others"),
                "desktop.sidebar.sec.others",
                ui::snap_id!("desktop.sidebar.sec.others.add"),
                "Others",
            ),
        };
        let key = SidebarRowKey::Section(section);
        let palette = self.palette;
        let arrow = disclosure(self.sidebar.expanded_sections.contains(&section));
        let row = div()
            .id(key.element_id())
            .snapshot(snap_id, Some("desktop.sidebar"))
            .w_full()
            .h(px(20.0))
            .mt(px(4.0))
            .flex_shrink(0.0)
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(8.0))
            .text_size(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(palette.text_muted)
            .rounded(px(4.0))
            .cursor_pointer()
            .hover(move |s| s.bg(palette.hover_overlay))
            .child(label)
            .child(icon_view(arrow, palette).size(px(12.0)))
            .on_click(self.cx.listener(move |this, _, _, cx| {
                this.state.sidebar.toggle_section(section);
                this.state.sidebar.dismiss_popups();
                cx.notify();
            }));
        match section {
            SidebarSection::Favorites
            | SidebarSection::Folders
            | SidebarSection::Tags
            | SidebarSection::Collections => {
                let show = self.show_actions(&key);
                self.hover_row(row, key).when(show, |el| {
                    el.child(div().flex_1()).child(
                        self.action_button("add", TreeTarget::Section(section), true)
                            .snapshot(add_snap_id, Some(parent_id)),
                    )
                })
            }
            _ => row,
        }
    }

    fn document(
        &self,
        key: SidebarRowKey,
        snap_id: ui::SnapshotId,
        doc: Option<&DesktopDocMeta>,
        folder_id: Option<String>,
        path: DocPath,
        depth: usize,
    ) -> ui::AnyElement {
        let Some(doc) = doc else {
            return div().into_any_element();
        };
        let icon = if doc.journal_date.is_some() {
            JOURNAL_ICON_SVG
        } else if doc.default_mode == DocMode::Edgeless {
            EDGELESS_ICON_SVG
        } else {
            DOC_ICON_SVG
        };
        let doc_id = doc.id.clone();
        let expandable = can_expand(self.sidebar, &path);
        let expanded = expandable && self.sidebar.expanded_docs.contains(&path);
        let target = TreeTarget::Doc {
            id: doc_id.clone(),
            folder_id,
            path: Some(path.clone()),
        };
        let disclosure = div()
            .id("disclosure")
            .size(px(20.0))
            .flex_shrink(0.0)
            .child(self.node_icon(&key, NodeIcon::Svg(icon), expandable.then_some(expanded)))
            .when(expandable, |el| {
                el.on_click(self.cx.listener(move |this, _, _, cx| {
                    if !this.state.sidebar.expanded_docs.remove(&path) {
                        // The links of a document that is not loaded yet are not known.
                        let _ = this.state.store.ensure_doc_hydrated(path.doc_id());
                        this.state.sidebar.expanded_docs.insert(path.clone());
                    }
                    this.state.sidebar.dismiss_popups();
                    cx.stop_propagation();
                    cx.notify();
                }))
            });
        let palette = self.palette;
        let row = row_shell(
            key.element_id(),
            matches!(self.active_route, DesktopRoute::Doc(id) if id == &doc_id),
            palette.hover_color,
        )
        .snapshot(snap_id, Some("desktop.sidebar"))
        .pl(px(indent(depth)))
        .child(disclosure)
        .child(title_label(doc.title.clone(), palette));
        let row = self.hover_row(row, key.clone());
        let row = self.bind_route_open(row, DesktopRoute::Doc(doc_id), true);
        self.actions(row, &key, target, !self.readonly)
            .into_any_element()
    }

    fn group(
        &self,
        key: SidebarRowKey,
        snap_id: ui::SnapshotId,
        icon: NodeIcon,
        label: String,
        group: TreeGroup,
        route: DesktopRoute,
    ) -> ui::AnyElement {
        let expanded = self.sidebar.expanded_groups.contains(&group);
        let palette = self.palette;
        let disclosure = div()
            .id("disclosure")
            .size(px(20.0))
            .flex_shrink(0.0)
            .child(self.node_icon(&key, icon, Some(expanded)))
            .on_click(self.cx.listener(move |this, _, _, cx| {
                if !this.state.sidebar.expanded_groups.remove(&group) {
                    this.state.sidebar.expanded_groups.insert(group.clone());
                }
                this.state.sidebar.dismiss_popups();
                cx.stop_propagation();
                cx.notify();
            }));
        let add_child = matches!(route, DesktopRoute::Tag(_)) && !self.readonly;
        let target = TreeTarget::Group(route.clone());
        let row = row_shell(
            key.element_id(),
            self.active_route == &route,
            palette.hover_color,
        )
        .snapshot(snap_id, Some("desktop.sidebar"))
        .child(disclosure)
        .child(title_label(label, palette));
        let row = self.bind_route_open(row, route, false);
        let row = self.hover_row(row, key.clone());
        self.actions(row, &key, target, add_child)
            .into_any_element()
    }

    fn bind_route_open(
        &self,
        row: ui::Stateful<ui::Div>,
        route: DesktopRoute,
        allow_peek: bool,
    ) -> ui::Stateful<ui::Div> {
        let aux_route = route.clone();
        let mut row = row.on_click(self.cx.listener(
            move |this, event: &ClickEvent, window, cx| {
                let split_allowed = window.viewport_size().width >= SPLIT_BREAKPOINT;
                if let Some(mode) = click_open_mode(event.modifiers(), split_allowed, allow_peek) {
                    open_sidebar_route(this, &route, mode, window, cx);
                }
            },
        ));
        row.interactivity().on_aux_click(self.cx.listener(
            move |this, event: &ClickEvent, window, cx| {
                if matches!(
                    event,
                    ClickEvent::Mouse(click)
                        if click.down.button == MouseButton::Middle
                            && click.up.button == MouseButton::Middle
                ) {
                    open_sidebar_route(this, &aux_route, RowOpenMode::NewTab, window, cx);
                    cx.stop_propagation();
                }
            },
        ));
        row
    }

    fn node(
        &self,
        key: &SidebarRowKey,
        snap_id: ui::SnapshotId,
        icon: NodeIcon,
        label: String,
        depth: usize,
        expanded: Option<bool>,
        active: bool,
    ) -> ui::Stateful<ui::Div> {
        let palette = self.palette;
        let row = row_shell(key.element_id(), active, palette.hover_color)
            .snapshot(snap_id, Some("desktop.sidebar"))
            .pl(px(indent(depth)))
            .child(self.node_icon(key, icon, expanded))
            .when(!label.is_empty(), |el| {
                el.child(title_label(label, palette))
            });
        self.hover_row(row, key.clone())
    }

    fn node_icon(
        &self,
        key: &SidebarRowKey,
        icon: NodeIcon,
        expanded: Option<bool>,
    ) -> ui::AnyElement {
        let palette = self.palette;
        match (icon, expanded, self.show_actions(key)) {
            (_, Some(open), true) => icon_view(disclosure(open), palette).into_any_element(),
            (NodeIcon::Svg(svg), _, _) => icon_view(svg, palette).into_any_element(),
            (NodeIcon::Dot(color), _, _) => div()
                .size(px(20.0))
                .flex_shrink(0.0)
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(px(10.0)).rounded(px(5.0)).bg(ui::rgb(color)))
                .into_any_element(),
        }
    }

    fn show_actions(&self, key: &SidebarRowKey) -> bool {
        self.sidebar.hovered_row.as_ref() == Some(key)
    }

    fn hover_row(
        &self,
        mut row: ui::Stateful<ui::Div>,
        key: SidebarRowKey,
    ) -> ui::Stateful<ui::Div> {
        row.interactivity()
            .on_hover(self.cx.listener(move |this, hover, _, cx| {
                let current = &mut this.state.sidebar.hovered_row;
                if *hover && current.as_ref() != Some(&key) {
                    *current = Some(key.clone());
                    cx.notify();
                } else if !*hover && current.as_ref() == Some(&key) {
                    *current = None;
                    cx.notify();
                }
            }));
        row
    }

    fn actions(
        &self,
        row: ui::Stateful<ui::Div>,
        key: &SidebarRowKey,
        target: TreeTarget,
        add_child: bool,
    ) -> ui::Stateful<ui::Div> {
        let menu = target.clone();
        row.on_mouse_down(
            MouseButton::Right,
            self.cx
                .listener(move |this, event: &ui::MouseDownEvent, _, cx| {
                    this.state.sidebar.dismiss_popups();
                    this.state.sidebar.popup = Some(Popup::Tree(TreeMenu::new(
                        menu.clone(),
                        event.position,
                        &this.state,
                    )));
                    cx.stop_propagation();
                    cx.notify();
                }),
        )
        .when(self.show_actions(key), |el| {
            el.when(add_child, |el| {
                el.child(
                    self.action_button("add", target.clone(), true)
                        .size(px(24.0))
                        .snapshot("desktop.sidebar.node.add", Some("desktop.sidebar")),
                )
            })
            .child(
                self.action_button("more", target, false)
                    .size(px(24.0))
                    .snapshot("desktop.sidebar.node.more", Some("desktop.sidebar")),
            )
        })
    }

    fn action_button(
        &self,
        id: &'static str,
        target: TreeTarget,
        add: bool,
    ) -> ui::Stateful<ui::Div> {
        let palette = self.palette;
        let disabled = add && self.readonly;
        let icon = if add {
            PLUS_ICON_SVG
        } else {
            ui_tokens::icons::MORE_HORIZONTAL.svg.as_bytes()
        };
        div()
            .id(id)
            .flex_shrink(0.0)
            .flex()
            .items_center()
            .justify_center()
            .size(px(22.0))
            .rounded(px(4.0))
            .child(icon_view(icon, palette).size(px(14.0)))
            .when(disabled, |el| el.opacity(0.3))
            .when(!disabled, |el| {
                el.cursor_pointer()
                    .hover(move |s| s.bg(palette.hover_overlay))
                    .on_click(
                        self.cx
                            .listener(move |this, event: &ui::ClickEvent, window, cx| {
                                this.state.sidebar.dismiss_popups();
                                if add {
                                    add_doc_or_folder(this, &target, event.position(), window, cx);
                                } else {
                                    this.state.sidebar.popup = Some(Popup::Tree(TreeMenu::new(
                                        target.clone(),
                                        event.position(),
                                        &this.state,
                                    )));
                                }
                                cx.stop_propagation();
                                cx.notify();
                            }),
                    )
            })
    }
}

fn indent(depth: usize) -> f32 {
    6.0 + depth as f32 * 20.0
}

fn disclosure(open: bool) -> &'static [u8] {
    if open {
        CHEVRON_DOWN_SVG
    } else {
        CHEVRON_RIGHT_SVG
    }
}

fn icon_view(icon: &'static [u8], palette: DesktopPalette) -> ui::Svg {
    svg()
        .data(icon)
        .size(px(20.0))
        .flex_shrink(0.0)
        .text_color(palette.text_secondary)
}

fn title_label(label: String, palette: DesktopPalette) -> ui::Div {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_size(px(14.0))
        .text_color(palette.text_primary)
        .child(if label.is_empty() {
            "Untitled".to_owned()
        } else {
            label
        })
}

/// Web paints hover and the active route with one color: `hoverOverlay` on navigation rows
/// and `--affine-hover-color` on tree nodes.
fn row_shell(id: ui::ElementId, active: bool, highlight: Hsla) -> ui::Stateful<ui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(8.0))
        .w_full()
        .h(px(30.0))
        .flex_shrink(0.0)
        .px(px(6.0))
        .rounded(px(4.0))
        .overflow_hidden()
        .cursor_pointer()
        .hover(move |s| s.bg(highlight))
        .when(active, |el| el.bg(highlight))
}

pub(crate) fn nav_row(
    id: impl Into<ui::SharedString>,
    icon: &'static [u8],
    label: impl Into<String>,
    active: bool,
    palette: DesktopPalette,
) -> ui::Stateful<ui::Div> {
    row_shell(id.into().into(), active, palette.hover_overlay)
        .child(icon_view(icon, palette))
        .child(title_label(label.into(), palette))
}
