//! Sidebar tree commands and rename menu.

use affine_store::directory::DocMode;
use ui::{
    AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement, Pixels,
    Point, Stateful, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    prelude::FluentBuilder as _, px, svg,
};

use super::{
    Popup, SidebarSection, SidebarState, close_drawer, controls::popup_panel, name_input::NameInput,
};
use crate::{
    DOC_ICON_SVG, DesktopFlexExt, DesktopPalette, FOLDER_ICON_SVG, PLUS_ICON_SVG, TRASH_ICON_SVG,
    split_view::DesktopRoute, workbench::DesktopShellView,
};

#[derive(Clone, Debug)]
pub(crate) enum TreeTarget {
    Section(SidebarSection),
    Doc {
        id: String,
        folder_id: Option<String>,
    },
    Folder(String),
    Group(DesktopRoute),
}

impl TreeTarget {
    pub(crate) fn has_placement(&self) -> bool {
        matches!(
            self,
            Self::Doc {
                folder_id: Some(_),
                ..
            }
        )
    }
}

pub(crate) fn add_doc_or_folder(
    shell: &mut DesktopShellView,
    target: &TreeTarget,
    position: Point<Pixels>,
    window: &mut Window,
    cx: &mut Context<DesktopShellView>,
) {
    if shell.state.store.is_readonly_sqlite() {
        return;
    }
    match target {
        TreeTarget::Section(
            SidebarSection::Folders | SidebarSection::Tags | SidebarSection::Collections,
        ) => {
            shell.state.sidebar.popup = Some(Popup::Tree(TreeMenu::new(target.clone(), position)));
            begin_rename(shell, target, window, cx);
        }
        TreeTarget::Section(SidebarSection::Favorites) => {
            let id = shell.state.create_new_doc(DocMode::Page);
            if !id.is_empty() {
                shell.state.store.toggle_favorite(&id);
                shell
                    .state
                    .sidebar
                    .expanded_sections
                    .insert(SidebarSection::Favorites);
                close_drawer(&mut shell.state.sidebar, window);
            }
        }
        TreeTarget::Folder(folder) => {
            let id = shell.state.create_new_doc(DocMode::Page);
            if !id.is_empty() {
                shell.state.store.move_doc_to_folder(&id, Some(folder));
                shell.state.sidebar.expanded_folders.insert(folder.clone());
                close_drawer(&mut shell.state.sidebar, window);
            }
        }
        _ => {}
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TreeMenu {
    target: TreeTarget,
    position: Point<Pixels>,
    rename: Option<Entity<NameInput>>,
}
impl TreeMenu {
    pub(crate) fn new(target: TreeTarget, position: Point<Pixels>) -> Self {
        Self {
            target,
            position,
            rename: None,
        }
    }
}

pub(super) fn tree_popup(
    sidebar: &SidebarState,
    readonly: bool,
    palette: DesktopPalette,
    cx: &Context<DesktopShellView>,
) -> Option<impl IntoElement + use<>> {
    let Some(Popup::Tree(tree)) = &sidebar.popup else {
        return None;
    };
    let mut menu = popup_panel("desktop.sidebar.tree_menu", 214.0, palette, None, cx);
    if let Some(rename) = &tree.rename {
        menu = menu.child(
            div()
                .id("desktop.sidebar.rename_menu")
                .child(rename.clone())
                .on_key_down(cx.listener(edit_name)),
        );
    } else {
        let items: &[(Command, &str, &[u8])] = match &tree.target {
            TreeTarget::Doc { .. } => &[
                (Command::Rename, "Rename", DOC_ICON_SVG),
                (
                    Command::RemovePlacement,
                    "Remove from folder",
                    FOLDER_ICON_SVG,
                ),
                (Command::Trash, "Move to trash", TRASH_ICON_SVG),
            ],
            TreeTarget::Folder(_) => &[
                (Command::ChildDoc, "New Page", PLUS_ICON_SVG),
                (Command::ChildFolder, "New folder", FOLDER_ICON_SVG),
                (Command::Rename, "Rename", DOC_ICON_SVG),
                (Command::DeleteFolder, "Delete folder", TRASH_ICON_SVG),
            ],
            TreeTarget::Group(_) => &[
                (Command::OpenGroup, "Open", DOC_ICON_SVG),
                (Command::Rename, "Rename", DOC_ICON_SVG),
                (Command::DeleteGroup, "Delete", TRASH_ICON_SVG),
            ],
            TreeTarget::Section(_) => &[],
        };
        for &(command, label, icon) in items {
            if matches!(command, Command::RemovePlacement) && !tree.target.has_placement() {
                continue;
            }
            let target = tree.target.clone();
            let enabled = !readonly || matches!(command, Command::OpenGroup);
            menu = menu.child(
                tree_menu_row(label, icon, palette, enabled)
                    .snapshot(label, Some("desktop.sidebar.tree_menu"))
                    .when(enabled, |el| {
                        el.on_click(cx.listener(move |this, _, window, cx| {
                            command.run(this, &target, window, cx);
                            cx.notify();
                        }))
                    }),
            );
        }
    }
    Some(deferred(anchored().position(tree.position).child(menu)))
}

fn tree_menu_row(
    label: &'static str,
    icon: &'static [u8],
    palette: DesktopPalette,
    enabled: bool,
) -> Stateful<Div> {
    div()
        .id(label)
        .flex()
        .items_center()
        .gap(px(8.0))
        .w_full()
        .h(px(30.0))
        .flex_shrink(0.0)
        .px(px(6.0))
        .rounded(px(4.0))
        .overflow_hidden()
        .child(
            svg()
                .data(icon)
                .size(px(20.0))
                .flex_shrink(0.0)
                .text_color(palette.text_secondary),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(14.0))
                .text_color(palette.text_primary)
                .child(label),
        )
        .when(enabled, |row| {
            row.cursor_pointer()
                .hover(move |s| s.bg(palette.hover_color))
        })
        .when(!enabled, |row| row.cursor_default().opacity(0.3))
}

#[derive(Clone, Copy)]
enum Command {
    OpenGroup,
    Rename,
    RemovePlacement,
    Trash,
    ChildDoc,
    ChildFolder,
    DeleteFolder,
    DeleteGroup,
}

impl Command {
    fn run(
        self,
        shell: &mut DesktopShellView,
        target: &TreeTarget,
        window: &mut Window,
        cx: &mut Context<DesktopShellView>,
    ) {
        if shell.state.store.is_readonly_sqlite() && !matches!(self, Self::OpenGroup) {
            return;
        }
        if matches!(self, Self::Rename) {
            begin_rename(shell, target, window, cx);
            return;
        }
        let position = match &shell.state.sidebar.popup {
            Some(Popup::Tree(menu)) => menu.position,
            _ => window.mouse_position(),
        };
        shell.state.sidebar.dismiss_popups();
        match (self, target) {
            (Self::OpenGroup, TreeTarget::Group(route)) => {
                shell.state.navigate_active_pane(route.clone());
                close_drawer(&mut shell.state.sidebar, window);
            }
            (Self::RemovePlacement, TreeTarget::Doc { id, folder_id }) => {
                if let Some(folder) = folder_id {
                    shell.state.store.remove_doc_from_folder(id, folder);
                }
            }
            (Self::Trash, TreeTarget::Doc { id, .. }) => {
                shell.state.trash_doc(id);
            }
            (Self::ChildDoc, TreeTarget::Folder(_)) => {
                add_doc_or_folder(shell, target, position, window, cx);
            }
            (Self::DeleteGroup, TreeTarget::Group(route)) => {
                match route {
                    DesktopRoute::Tag(id) => {
                        shell.state.store.delete_tag(id);
                    }
                    DesktopRoute::Collection(id) => {
                        shell.state.store.delete_collection(id);
                    }
                    _ => return,
                }
                if shell.state.split.active().active_route() == route {
                    shell.state.navigate_active_pane(DesktopRoute::AllDocs);
                }
            }
            (Self::ChildFolder, TreeTarget::Folder(id)) => {
                shell.state.create_folder("New Folder", Some(id.clone()));
                shell.state.sidebar.expanded_folders.insert(id.clone());
            }
            (Self::DeleteFolder, TreeTarget::Folder(id)) => {
                for removed in shell.state.store.delete_folder_subtree(id) {
                    shell.state.sidebar.expanded_folders.remove(&removed);
                }
            }
            _ => {}
        }
    }
}

fn begin_rename(
    shell: &mut DesktopShellView,
    target: &TreeTarget,
    window: &mut Window,
    cx: &mut Context<DesktopShellView>,
) {
    let store = &shell.state.store;
    let name = match target {
        TreeTarget::Doc { id, .. } => store.get_doc(id).map(|doc| doc.meta.title.clone()),
        TreeTarget::Folder(id) => store
            .folder_rows
            .iter()
            .find(|row| &row.id == id)
            .map(|row| row.data.clone()),
        TreeTarget::Group(DesktopRoute::Tag(id)) => Some(store.tag_label(id)),
        TreeTarget::Group(DesktopRoute::Collection(id)) => store
            .collections
            .iter()
            .find(|c| &c.id == id)
            .map(|c| c.name.clone()),
        TreeTarget::Section(_) => Some(String::new()),
        _ => None,
    };
    if let (Some(value), Some(Popup::Tree(tree))) = (name, &mut shell.state.sidebar.popup) {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        window.request_virtual_keyboard();
        tree.rename =
            Some(cx.new(|_| NameInput::new(value, focus, crate::palette_for(shell.state.theme))));
    }
}

fn edit_name(
    shell: &mut DesktopShellView,
    event: &ui::KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<DesktopShellView>,
) {
    let Some(Popup::Tree(TreeMenu {
        target,
        rename: Some(rename),
        ..
    })) = &shell.state.sidebar.popup
    else {
        return;
    };
    let key = &event.keystroke;
    match key.key.as_str() {
        "escape" => shell.state.sidebar.dismiss_popups(),
        "enter" => {
            let name = rename.read(cx).text().trim().to_owned();
            let target = target.clone();
            if !name.is_empty() && !shell.state.store.is_readonly_sqlite() {
                match &target {
                    TreeTarget::Doc { id, .. } => {
                        shell.state.logical_clock_ms += 10;
                        shell
                            .state
                            .store
                            .rename_doc(id, &name, shell.state.logical_clock_ms);
                    }
                    TreeTarget::Folder(id) => {
                        shell.state.store.rename_folder(id, &name);
                    }
                    TreeTarget::Group(DesktopRoute::Tag(id)) => {
                        shell.state.store.rename_tag(id, &name);
                    }
                    TreeTarget::Group(DesktopRoute::Collection(id)) => {
                        shell.state.store.rename_collection(id, &name);
                    }
                    TreeTarget::Section(section) => {
                        match section {
                            SidebarSection::Folders => {
                                shell.state.create_folder(&name, None);
                            }
                            SidebarSection::Tags => {
                                shell.state.store.create_tag(&name);
                            }
                            SidebarSection::Collections => {
                                shell.state.store.create_collection(&name);
                            }
                            _ => {}
                        }
                        shell.state.sidebar.expanded_sections.insert(*section);
                    }
                    _ => {}
                }
            }
            shell.state.sidebar.dismiss_popups();
        }
        _ => return,
    }
    window.prevent_default();
    cx.stop_propagation();
    cx.notify();
}
