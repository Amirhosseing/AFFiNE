//! Virtualized workspace navigation tree.

use std::collections::{BTreeSet, HashSet};

use ui::{Context, ParentElement, Styled, div, px};
use ui_kit::{VirtualList, VirtualWindow};

use crate::{
    DesktopPalette,
    doc_store::{DesktopDocStore, DocViews, FolderChild, SidebarFolderTree},
    sidebar::{SidebarSection, SidebarState, close_drawer},
    split_view::{DesktopRoute, DocViewMode},
    workbench::DesktopShellView,
};

mod drag;
mod linked;
mod rows;
pub(crate) use drag::SidebarDrag;
use drag::{DragRows, drop_row};
use linked::LinkedRows;
pub(crate) use linked::{DocPath, DocRoot};
pub(crate) use rows::nav_row;
use rows::render_row;

const ROW_GAP: f32 = 2.0;
const OVERSCAN_PX: f32 = 240.0;
const TREE_BOTTOM: f32 = 8.0;
pub(super) const SPLIT_BREAKPOINT: ui::Pixels = px(640.0);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RowOpenMode {
    ActiveView,
    NewTab,
    SplitView,
    CenterPeek,
}

pub(super) fn click_open_mode(
    modifiers: ui::Modifiers,
    split_allowed: bool,
    allow_peek: bool,
) -> Option<RowOpenMode> {
    if modifiers.alt && !modifiers.shift {
        Some(if split_allowed {
            RowOpenMode::SplitView
        } else {
            RowOpenMode::ActiveView
        })
    } else if (modifiers.platform || modifiers.control) && !modifiers.shift {
        Some(RowOpenMode::NewTab)
    } else if allow_peek
        && modifiers.shift
        && !modifiers.alt
        && !modifiers.platform
        && !modifiers.control
    {
        Some(RowOpenMode::CenterPeek)
    } else if !modifiers.shift && !modifiers.alt && !modifiers.platform && !modifiers.control {
        Some(RowOpenMode::ActiveView)
    } else {
        None
    }
}

pub(super) fn open_sidebar_route(
    shell: &mut DesktopShellView,
    route: &DesktopRoute,
    mode: RowOpenMode,
    window: &mut ui::Window,
    cx: &mut Context<DesktopShellView>,
) {
    shell.sync_editors(cx);
    match mode {
        RowOpenMode::CenterPeek => {
            if let DesktopRoute::Doc(id) = route {
                shell.state.open_peek_view_with_mode(id, None);
            }
        }
        RowOpenMode::NewTab => {
            #[cfg(target_arch = "wasm32")]
            if shell.state.web_chrome
                && let Some((key, id)) = match route {
                    DesktopRoute::Doc(id) => Some(("doc", id)),
                    DesktopRoute::Tag(id) => Some(("tag", id)),
                    DesktopRoute::Collection(id) => Some(("collection", id)),
                    _ => None,
                }
            {
                let workspace = String::from(js_sys::encode_uri_component(
                    &shell.state.store.active_workspace().id,
                ));
                let id = String::from(js_sys::encode_uri_component(id));
                shell.save_local_workspaces();
                crate::wasm_entry::open_document_tab(
                    &format!("/desktop/?workspace={workspace}&{key}={id}"),
                    "_blank",
                    "noopener",
                );
                close_drawer(&mut shell.state.sidebar, window);
                return;
            }
            match route {
                DesktopRoute::Doc(id) => shell.state.open_header_doc_in_background_tab(id),
                DesktopRoute::Tag(_) | DesktopRoute::Collection(_) => {
                    let scope = shell.state.current_scope();
                    shell.state.split.panes[0].push_background_tab(
                        scope,
                        route.clone(),
                        DocViewMode::Page,
                    );
                    shell.state.split.sync_app_tab();
                }
                _ => return,
            }
            shell.save_local_workspaces();
        }
        RowOpenMode::SplitView => match route {
            DesktopRoute::Doc(id) => shell.state.open_doc_in_split(id),
            DesktopRoute::Tag(_) | DesktopRoute::Collection(_) => {
                let scope = shell.state.current_scope();
                shell
                    .state
                    .split
                    .open_in_split(scope, route.clone(), DocViewMode::Page);
            }
            _ => return,
        },
        RowOpenMode::ActiveView => match route {
            DesktopRoute::Doc(id) => shell.state.open_doc_in_active_pane(id),
            _ => {
                shell.state.navigate_active_pane(route.clone());
                if !shell.state.web_chrome {
                    shell.state.split.sync_app_tab();
                }
            }
        },
    }
    close_drawer(&mut shell.state.sidebar, window);
    cx.notify();
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SidebarRow {
    Trash,
    Import,
    Empty(&'static str, usize),
    EmptySection(SidebarSection),
    Section(SidebarSection),
    Favorite(String),
    Folder {
        id: String,
        depth: usize,
    },
    FolderDoc {
        folder_id: Option<String>,
        link_id: String,
        doc_id: String,
        depth: usize,
    },
    Collection(usize),
    Tag(usize),
    GroupDoc {
        group: TreeGroup,
        doc_id: String,
    },
    LinkedDoc {
        path: DocPath,
        depth: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SidebarRowKey {
    Section(SidebarSection),
    Favorite(String),
    Folder(String),
    FolderDoc {
        folder_id: Option<String>,
        link_id: String,
        doc_id: String,
    },
    Collection(String),
    CollectionDoc {
        col_id: String,
        doc_id: String,
    },
    Tag(String),
    TagDoc {
        tag_id: String,
        doc_id: String,
    },
    LinkedDoc(DocPath),
}

impl SidebarRowKey {
    pub(super) fn element_id(&self) -> ui::ElementId {
        let (kind, hash) = match self {
            Self::Section(section) => ("sidebar-sec", *section as u64),
            Self::Favorite(doc_id) => ("sidebar-fav", ui::hash(doc_id)),
            Self::Folder(id) => ("sidebar-folder", ui::hash(id)),
            Self::FolderDoc {
                folder_id,
                link_id,
                doc_id,
            } => (
                "sidebar-fdoc",
                ui::hash(&(
                    folder_id.as_deref().unwrap_or(""),
                    link_id.as_str(),
                    doc_id.as_str(),
                )),
            ),
            Self::Collection(id) => ("sidebar-col", ui::hash(id)),
            Self::CollectionDoc { col_id, doc_id } => (
                "sidebar-col-doc",
                ui::hash(&(col_id.as_str(), doc_id.as_str())),
            ),
            Self::Tag(id) => ("sidebar-tag", ui::hash(id)),
            Self::TagDoc { tag_id, doc_id } => (
                "sidebar-tag-doc",
                ui::hash(&(tag_id.as_str(), doc_id.as_str())),
            ),
            Self::LinkedDoc(path) => ("sidebar-linked-doc", ui::hash(path)),
        };
        ui::ElementId::NamedInteger(ui::SharedString::new_static(kind), hash)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowRef {
    Trash,
    Import,
    Empty(&'static str, u16),
    EmptySection(SidebarSection),
    Section(SidebarSection),
    Favorite(u32),
    Folder {
        parent_row: Option<u32>,
        child_idx: u32,
        depth: u16,
    },
    FolderDoc {
        parent_row: Option<u32>,
        child_idx: u32,
        depth: u16,
    },
    Collection(u32),
    Tag(u32),
    CollectionDoc {
        col_idx: u32,
        visible_idx: u32,
    },
    TagDoc {
        tag_idx: u32,
        doc_idx: u32,
    },
    /// A linked document row, by its index in [`LinkedRows`].
    Linked(u32),
}

impl RowRef {
    fn extent(&self) -> f32 {
        let height = match self {
            Self::Section(_) => 24.0,
            Self::EmptySection(SidebarSection::Folders | SidebarSection::Collections) => 128.0,
            Self::EmptySection(_) => 86.0,
            _ => 30.0,
        };
        height + ROW_GAP
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RowKey {
    meta_rev: u64,
    /// Collection members also change with the custom property tables.
    properties_key: Option<(usize, bool, Option<u64>, Option<u64>)>,
    sections: BTreeSet<SidebarSection>,
    folders: BTreeSet<String>,
    groups: BTreeSet<TreeGroup>,
    docs: BTreeSet<DocPath>,
    show_linked: bool,
    workspace_id: String,
}

/// Ordered sidebar rows and their [`VirtualList`] for one metadata revision and expansion state.
#[derive(Debug, Default)]
pub struct SidebarRowIndex {
    key: Option<RowKey>,
    rows: Vec<RowRef>,
    linked: LinkedRows,
    list: Option<VirtualList>,
    viewport_height: f32,
    builds: u64,
    last_window: Option<VirtualWindow>,
    pub(crate) drag: Option<SidebarDrag>,
    pub(crate) drag_rows: DragRows,
}

impl SidebarRowIndex {
    pub fn builds(&self) -> u64 {
        self.builds
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn mounted_rows(&self) -> usize {
        self.last_window
            .as_ref()
            .map_or(0, |w| w.visible_range.len())
    }

    pub fn viewport_height(&self) -> f32 {
        self.viewport_height
    }

    pub fn max_scroll(&self) -> f32 {
        let content = self
            .list
            .as_ref()
            .map_or(0.0, |l| (l.total_height() - ROW_GAP).max(0.0));
        (content + TREE_BOTTOM - self.viewport_height).max(0.0)
    }

    /// Build the rows again when the metadata, the custom properties, or the expansion state
    /// changed. Call it after `DesktopDocStore::views`, which reads the custom properties.
    pub(crate) fn sync(
        &mut self,
        sidebar: &SidebarState,
        store: &DesktopDocStore,
        views: &DocViews,
    ) {
        let meta_rev = store.derived.meta_rev;
        let properties_key = store.properties_cache_key();
        if self.key.as_ref().is_some_and(|k| {
            k.meta_rev == meta_rev
                && k.properties_key == properties_key
                && k.sections == sidebar.expanded_sections
                && k.folders == sidebar.expanded_folders
                && k.groups == sidebar.expanded_groups
                && k.docs == sidebar.expanded_docs
                && k.show_linked == sidebar.show_linked_doc_in_sidebar()
                && k.workspace_id == store.active_workspace().id
        }) {
            return;
        }
        self.rows.clear();
        self.linked.0.clear();
        build_row_refs(&mut self.rows, &mut self.linked, sidebar, store, views);
        self.list = Some(VirtualList::variable(
            self.rows.iter().map(RowRef::extent).collect(),
        ));
        match &mut self.key {
            Some(key) => {
                key.meta_rev = meta_rev;
                key.properties_key = properties_key;
                key.sections.clone_from(&sidebar.expanded_sections);
                key.folders.clone_from(&sidebar.expanded_folders);
                key.groups.clone_from(&sidebar.expanded_groups);
                key.docs.clone_from(&sidebar.expanded_docs);
                key.show_linked = sidebar.show_linked_doc_in_sidebar();
                key.workspace_id.clone_from(&store.active_workspace().id);
            }
            None => {
                self.key = Some(RowKey {
                    meta_rev,
                    properties_key,
                    sections: sidebar.expanded_sections.clone(),
                    folders: sidebar.expanded_folders.clone(),
                    groups: sidebar.expanded_groups.clone(),
                    docs: sidebar.expanded_docs.clone(),
                    show_linked: sidebar.show_linked_doc_in_sidebar(),
                    workspace_id: store.active_workspace().id.clone(),
                });
            }
        }
        self.builds += 1;
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum TreeGroup {
    Collection(String),
    Tag(String),
}

struct ExpandedGroupsLookup<'a> {
    collections: HashSet<&'a str>,
    tags: HashSet<&'a str>,
    #[cfg(test)]
    probes: std::cell::Cell<usize>,
}

impl<'a> ExpandedGroupsLookup<'a> {
    fn from_groups(groups: &'a BTreeSet<TreeGroup>) -> Option<Self> {
        if groups.is_empty() {
            return None;
        }
        let mut collections = HashSet::new();
        let mut tags = HashSet::new();
        for group in groups {
            match group {
                TreeGroup::Collection(id) => {
                    collections.insert(id.as_str());
                }
                TreeGroup::Tag(id) => {
                    tags.insert(id.as_str());
                }
            }
        }
        Some(Self {
            collections,
            tags,
            #[cfg(test)]
            probes: std::cell::Cell::new(0),
        })
    }

    fn has_collection(&self, id: &str) -> bool {
        #[cfg(test)]
        self.probes.set(self.probes.get() + 1);
        self.collections.contains(id)
    }

    fn has_tag(&self, id: &str) -> bool {
        #[cfg(test)]
        self.probes.set(self.probes.get() + 1);
        self.tags.contains(id)
    }
}

fn build_row_refs(
    rows: &mut Vec<RowRef>,
    linked: &mut LinkedRows,
    sidebar: &SidebarState,
    store: &DesktopDocStore,
    views: &DocViews,
) {
    let expanded_groups = ExpandedGroupsLookup::from_groups(&sidebar.expanded_groups);
    build_row_refs_with_lookup(
        rows,
        linked,
        sidebar,
        store,
        views,
        expanded_groups.as_ref(),
    );
}

fn build_row_refs_with_lookup(
    rows: &mut Vec<RowRef>,
    linked: &mut LinkedRows,
    sidebar: &SidebarState,
    store: &DesktopDocStore,
    views: &DocViews,
    expanded_groups: Option<&ExpandedGroupsLookup<'_>>,
) {
    for section in [
        SidebarSection::Favorites,
        SidebarSection::Folders,
        SidebarSection::Tags,
        SidebarSection::Collections,
        SidebarSection::Others,
    ] {
        rows.push(RowRef::Section(section));
        if !sidebar.expanded_sections.contains(&section) {
            continue;
        }
        let start = rows.len();
        match section {
            SidebarSection::Favorites => {
                rows.reserve(views.favorites.len());
                for (index, doc_id) in views.favorites.iter().enumerate() {
                    rows.push(RowRef::Favorite(index as u32));
                    linked.push_children(rows, sidebar, store, || DocRoot::Favorites, doc_id, 0);
                }
            }
            SidebarSection::Folders => {
                push_folder_row_refs(rows, linked, &views.folders, sidebar, store)
            }
            SidebarSection::Tags => {
                for (index, tag) in views.tags.iter().enumerate() {
                    rows.push(RowRef::Tag(index as u32));
                    if expanded_groups
                        .as_ref()
                        .is_some_and(|groups| groups.has_tag(&tag.definition.id))
                    {
                        if tag.docs.is_empty() {
                            rows.push(RowRef::Empty("No docs", 1));
                        } else {
                            rows.reserve(tag.docs.len());
                            for (doc_idx, doc_id) in tag.docs.iter().enumerate() {
                                rows.push(RowRef::TagDoc {
                                    tag_idx: index as u32,
                                    doc_idx: doc_idx as u32,
                                });
                                linked.push_children(
                                    rows,
                                    sidebar,
                                    store,
                                    || DocRoot::Tag(tag.definition.id.clone()),
                                    doc_id,
                                    1,
                                );
                            }
                        }
                    }
                }
            }
            SidebarSection::Collections => {
                for (index, collection) in store.collections.iter().enumerate() {
                    rows.push(RowRef::Collection(index as u32));
                    if expanded_groups
                        .as_ref()
                        .is_some_and(|groups| groups.has_collection(&collection.id))
                    {
                        if views.collection_counts.get(index) == Some(&0) {
                            rows.push(RowRef::Empty("Empty collection", 1));
                        } else {
                            for (visible_idx, doc_id) in views.visible.iter().enumerate() {
                                if store
                                    .get_doc(doc_id)
                                    .is_some_and(|doc| collection.matches(&doc.meta))
                                {
                                    rows.push(RowRef::CollectionDoc {
                                        col_idx: index as u32,
                                        visible_idx: visible_idx as u32,
                                    });
                                    linked.push_children(
                                        rows,
                                        sidebar,
                                        store,
                                        || DocRoot::Collection(collection.id.clone()),
                                        doc_id,
                                        1,
                                    );
                                }
                            }
                        }
                    }
                }
            }
            SidebarSection::Others => {
                rows.push(RowRef::Trash);
                rows.push(RowRef::Import);
            }
        }
        if start == rows.len() {
            rows.push(RowRef::EmptySection(section));
        }
    }
}

fn push_folder_row_refs(
    rows: &mut Vec<RowRef>,
    linked: &mut LinkedRows,
    tree: &SidebarFolderTree,
    sidebar: &SidebarState,
    store: &DesktopDocStore,
) {
    let roots = tree.children(None);
    let mut pending = Vec::with_capacity(roots.len());
    pending.extend((0..roots.len()).rev().map(|i| (None, None, i as u32, 0u16)));
    while let Some((parent_id, parent_row, child_idx, depth)) = pending.pop() {
        match &tree.children(parent_id)[child_idx as usize] {
            FolderChild::Folder(id) => {
                let row_idx = rows.len() as u32;
                rows.push(RowRef::Folder {
                    parent_row,
                    child_idx,
                    depth,
                });
                if sidebar.expanded_folders.contains(id) {
                    let children = tree.children(Some(id));
                    if children.is_empty() {
                        rows.push(RowRef::Empty("Empty folder", depth + 1));
                    } else {
                        rows.reserve(children.len());
                        pending.extend(
                            (0..children.len())
                                .rev()
                                .map(|i| (Some(id.as_str()), Some(row_idx), i as u32, depth + 1)),
                        );
                    }
                }
            }
            FolderChild::Doc { link, doc } => {
                rows.push(RowRef::FolderDoc {
                    parent_row,
                    child_idx,
                    depth,
                });
                linked.push_children(
                    rows,
                    sidebar,
                    store,
                    || DocRoot::Folder(link.clone()),
                    doc,
                    depth,
                );
            }
        }
    }
}

fn resolve_folder_child<'a>(
    rows: &[RowRef],
    tree: &'a SidebarFolderTree,
    parent_row: Option<u32>,
    child_idx: u32,
) -> Option<(Option<&'a str>, &'a FolderChild)> {
    let parent_id = match parent_row {
        None => None,
        Some(idx) => {
            let RowRef::Folder {
                parent_row: grand_parent,
                child_idx: parent_child_idx,
                ..
            } = rows.get(idx as usize)?
            else {
                return None;
            };
            let (_, FolderChild::Folder(id)) =
                resolve_folder_child(rows, tree, *grand_parent, *parent_child_idx)?
            else {
                return None;
            };
            Some(id.as_str())
        }
    };
    let child = tree.children(parent_id).get(child_idx as usize)?;
    Some((parent_id, child))
}

fn materialize_row(
    row_ref: &RowRef,
    rows: &[RowRef],
    linked: &LinkedRows,
    views: &DocViews,
    store: &DesktopDocStore,
) -> Option<SidebarRow> {
    match row_ref {
        RowRef::Trash => Some(SidebarRow::Trash),
        RowRef::Import => Some(SidebarRow::Import),
        RowRef::EmptySection(section) => Some(SidebarRow::EmptySection(*section)),
        RowRef::Empty(msg, depth) => Some(SidebarRow::Empty(msg, usize::from(*depth))),
        RowRef::Section(section) => Some(SidebarRow::Section(*section)),
        RowRef::Favorite(idx) => views
            .favorites
            .get(*idx as usize)
            .cloned()
            .map(SidebarRow::Favorite),
        RowRef::Folder {
            parent_row,
            child_idx,
            depth,
        } => {
            let (_, FolderChild::Folder(id)) =
                resolve_folder_child(rows, &views.folders, *parent_row, *child_idx)?
            else {
                return None;
            };
            Some(SidebarRow::Folder {
                id: id.clone(),
                depth: usize::from(*depth),
            })
        }
        RowRef::FolderDoc {
            parent_row,
            child_idx,
            depth,
        } => {
            let (folder_id, FolderChild::Doc { link, doc }) =
                resolve_folder_child(rows, &views.folders, *parent_row, *child_idx)?
            else {
                return None;
            };
            Some(SidebarRow::FolderDoc {
                folder_id: folder_id.map(str::to_owned),
                link_id: link.clone(),
                doc_id: doc.clone(),
                depth: usize::from(*depth),
            })
        }
        RowRef::Collection(idx) => Some(SidebarRow::Collection(*idx as usize)),
        RowRef::Tag(idx) => Some(SidebarRow::Tag(*idx as usize)),
        RowRef::CollectionDoc {
            col_idx,
            visible_idx,
        } => {
            let col = store.collections.get(*col_idx as usize)?;
            let doc_id = views.visible.get(*visible_idx as usize)?;
            Some(SidebarRow::GroupDoc {
                group: TreeGroup::Collection(col.id.clone()),
                doc_id: doc_id.clone(),
            })
        }
        RowRef::TagDoc { tag_idx, doc_idx } => {
            let tag = views.tags.get(*tag_idx as usize)?;
            let doc_id = tag.docs.get(*doc_idx as usize)?;
            Some(SidebarRow::GroupDoc {
                group: TreeGroup::Tag(tag.definition.id.clone()),
                doc_id: doc_id.clone(),
            })
        }
        RowRef::Linked(index) => {
            let (path, depth) = linked.0.get(*index as usize)?;
            Some(SidebarRow::LinkedDoc {
                path: path.clone(),
                depth: usize::from(*depth),
            })
        }
    }
}

#[cfg(test)]
fn build_rows(sidebar: &SidebarState, store: &DesktopDocStore) -> Vec<SidebarRow> {
    let views = store.views();
    let (mut refs, mut linked) = (Vec::new(), LinkedRows::default());
    build_row_refs(&mut refs, &mut linked, sidebar, store, &views);
    refs.iter()
        .filter_map(|row_ref| materialize_row(row_ref, &refs, &linked, &views, store))
        .collect()
}

/// Build the elements of the visible tree rows plus the spacers that stand in for the rest.
pub(crate) fn render_tree_rows(
    index: &mut SidebarRowIndex,
    sidebar: &mut SidebarState,
    store: &DesktopDocStore,
    active_route: &DesktopRoute,
    viewport_height: f32,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> ui::Div {
    let views = store.views();
    index.sync(sidebar, store, &views);
    index.drag_rows = DragRows::default();
    index.viewport_height = viewport_height;
    sidebar.scroll_y = sidebar.scroll_y.clamp(0.0, index.max_scroll());
    let Some(list) = &index.list else {
        return div();
    };
    let window = list.window(viewport_height, sidebar.scroll_y, OVERSCAN_PX);
    let mut col = div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(ROW_GAP))
        .pb(px(TREE_BOTTOM))
        .flex_1()
        .min_h_0();
    // The flex gap after each spacer is part of the extent of the rows it stands in for.
    if window.visible_range.start > 0 {
        col = col.child(div().w_full().h(px(window.leading_spacer - ROW_GAP)));
    }
    for row_ref in &index.rows[window.visible_range.clone()] {
        let Some(row) = materialize_row(row_ref, &index.rows, &index.linked, &views, store) else {
            continue;
        };
        let element = render_row(&row, sidebar, store, &views, active_route, palette, cx);
        col = col.child(drop_row(&row, element, index, store, &views, palette, cx));
    }
    if window.visible_range.end < index.rows.len() {
        col = col.child(div().w_full().h(px(window.trailing_spacer - ROW_GAP)));
    }
    index.last_window = Some(window);
    col
}

#[allow(clippy::too_many_arguments)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_counts_and_search_hide_deleted_tags_and_keep_empty_definitions() {
        use affine_store::{
            directory::DocMode,
            workspace_db::{NavigationEdit, WorkspaceTag},
        };

        let mut store = DesktopDocStore::seed_showcase("2026-12-02");
        store.switch_workspace(1);
        let docs = ["First", "Second"].map(|title| {
            let id = store.create_doc(title, DocMode::Page, None, 1);
            store.docs.get_mut(&id).unwrap().meta.tags = vec!["architecture".into()];
            id
        });
        let mut sidebar = SidebarState::default();
        sidebar.expanded_sections.insert(SidebarSection::Tags);
        for id in ["architecture", "unassigned"] {
            assert!(
                store
                    .directory
                    .db_mut()
                    .edit_navigation(
                        &NavigationEdit::CreateTag(WorkspaceTag {
                            id: id.into(),
                            name: id.into(),
                            color: "--affine-tag-blue".into(),
                        }),
                        1,
                    )
                    .unwrap()
                    .is_some()
            );
        }
        store.reindex_all();
        assert_eq!(store.docs_for_tag("architecture").len(), 2);
        assert_eq!(store.search_tag_docs("architecture", 8).len(), 2);

        store
            .directory
            .db_mut()
            .edit_navigation(&NavigationEdit::DeleteTag("architecture".into()), 2)
            .unwrap();
        // A concurrent page update can reintroduce the deleted ID.
        let meta = &mut store.docs.get_mut(&docs[0]).unwrap().meta;
        meta.tags = vec!["architecture".into()];
        store.reindex_all();

        assert_eq!(
            store.all_tags_with_counts(),
            [("unassigned".into(), 0xe1eeff, 0)]
        );
        let empty_group = TreeGroup::Tag("unassigned".into());
        sidebar.expanded_groups.insert(empty_group);
        let rows = build_rows(&sidebar, &store);
        let tag_rows: Vec<_> = rows
            .iter()
            .skip_while(|row| **row != SidebarRow::Section(SidebarSection::Tags))
            .skip(1)
            .take_while(|row| !matches!(row, SidebarRow::Section(_)))
            .collect();
        assert_eq!(
            tag_rows,
            [&SidebarRow::Tag(0), &SidebarRow::Empty("No docs", 1)]
        );
        assert!(store.docs_for_tag("architecture").is_empty());
        assert!(store.search_tag_docs("architecture", 8).is_empty());
        assert!(
            store
                .search_docs("architecture", 0)
                .iter()
                .all(|hit| hit.matched_tags.is_empty())
        );
        assert_eq!(store.docs[&docs[0]].meta.tags, ["architecture"]);
    }

    #[test]
    fn sidebar_empty_children_use_their_node_labels() {
        let mut store = DesktopDocStore::seed_showcase("2026-12-02");
        store.switch_workspace(1);
        let mut sidebar = SidebarState::default();
        let folder = store.create_folder("Folder", None);
        sidebar.expanded_folders.insert(folder);
        assert!(store.create_collection("Collection"));
        assert!(store.create_tag("Tag"));
        sidebar.expanded_groups.extend([
            TreeGroup::Collection(store.collections[0].id.clone()),
            TreeGroup::Tag(store.views().tags[0].definition.id.clone()),
        ]);

        let rows = build_rows(&sidebar, &store);
        for (node, message) in [
            (SidebarSection::Folders, "Empty folder"),
            (SidebarSection::Tags, "No docs"),
            (SidebarSection::Collections, "Empty collection"),
        ] {
            let section = rows
                .iter()
                .position(|row| *row == SidebarRow::Section(node))
                .unwrap();
            assert_eq!(rows[section + 2], SidebarRow::Empty(message, 1));
        }
    }

    #[test]
    fn sidebar_tree_keeps_documents_below_four_nested_folders() {
        let mut store = DesktopDocStore::seed_showcase("2026-12-02");
        let mut sidebar = SidebarState::default();
        let mut parent = None;
        for depth in 0..6 {
            let id = store.create_folder(format!("Level {depth}"), parent);
            sidebar.expanded_folders.insert(id.clone());
            parent = Some(id);
        }
        let deepest = parent.expect("deepest folder");
        store.move_doc_to_folder("doc-arch", Some(&deepest));
        let leaf_is_mounted = |sidebar: &SidebarState| {
            build_rows(sidebar, &store).iter().any(|row| {
                matches!(row,
                SidebarRow::FolderDoc { folder_id: Some(id), doc_id, depth: 6, .. }
                    if id == &deepest && doc_id == "doc-arch")
            })
        };
        assert!(leaf_is_mounted(&sidebar));
        sidebar.toggle_folder(&deepest);
        assert!(!leaf_is_mounted(&sidebar));
    }

    #[test]
    fn sidebar_tree_group_children_follow_expansion() {
        let store = DesktopDocStore::seed_showcase("2026-12-02");
        let collection = &store.collections[0];
        let tag = store
            .all_tags_with_counts()
            .into_iter()
            .find(|t| t.2 > 0)
            .expect("a populated showcase tag")
            .0;
        for (group, docs) in [
            (
                TreeGroup::Collection(collection.id.clone()),
                store.docs_for_collection(&collection.id),
            ),
            (TreeGroup::Tag(tag.clone()), store.docs_for_tag(&tag)),
        ] {
            let mut sidebar = SidebarState::default();
            let doc = docs.first().expect("a matching showcase document");
            let child = SidebarRow::GroupDoc {
                group: group.clone(),
                doc_id: doc.id.clone(),
            };
            assert!(!build_rows(&sidebar, &store).contains(&child));
            sidebar.expanded_groups.insert(group);
            assert!(build_rows(&sidebar, &store).contains(&child));
        }
    }

    #[test]
    fn sidebar_navigation_rows_section_rows_and_action_buttons_use_hover_overlay_and_tree_nodes_use_hover_color()
    -> anyhow::Result<()> {
        use anyhow::Context as _;
        use ui::{
            AppContext, Application, Background, Bounds, HeadlessPlatform, Modifiers,
            MouseMoveEvent, PlatformInput, WindowBounds, WindowOptions, point, size,
        };
        use ui_tokens::{Rgba, ThemeMode};

        use crate::{DesktopAppState, register_desktop_fonts, rgba_to_hsla};

        for (theme, overlay, hover_color) in [
            (
                ThemeMode::Light,
                Rgba::new(0, 0, 0, 13),
                Rgba::new(0, 0, 0, 10),
            ),
            (
                ThemeMode::Dark,
                Rgba::new(255, 255, 255, 23),
                Rgba::new(255, 255, 255, 26),
            ),
        ] {
            let platform = HeadlessPlatform::new(1440, 900, 1.0);
            let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
            let handle = app.update(|cx| {
                register_desktop_fonts(cx)?;
                let state = DesktopAppState::seed_showcase(theme, "2026-12-02");
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.0), px(0.0)),
                            size(px(1440.0), px(900.0)),
                        ))),
                        ..WindowOptions::default()
                    },
                    |_, cx| cx.new(|cx| DesktopShellView::new(state, cx)),
                )
            })?;
            let window = platform
                .windows()
                .into_iter()
                .next()
                .context("get the headless window")?;
            window.request_frame();
            let favorite = app.update(|cx| {
                handle.update(cx, |_, window, _| {
                    window
                        .frame_snapshot()
                        .elements
                        .keys()
                        .find_map(|id| id.strip_prefix("desktop.sidebar.fav."))
                        .map(ToOwned::to_owned)
                })
            })?;
            let favorite = favorite.context("a favorite document row")?;
            let favorite_row = format!("desktop.sidebar.fav.{favorite}");
            for (route, hovered, row, expected) in [
                (
                    DesktopRoute::AllDocs,
                    None,
                    "desktop.sidebar.all_docs",
                    overlay,
                ),
                (
                    DesktopRoute::AllDocs,
                    Some("desktop.sidebar.journals"),
                    "desktop.sidebar.journals",
                    overlay,
                ),
                (
                    DesktopRoute::AllDocs,
                    Some("desktop.sidebar.sec.favorites"),
                    "desktop.sidebar.sec.favorites",
                    overlay,
                ),
                (
                    DesktopRoute::AllDocs,
                    Some("desktop.sidebar.sec.favorites.add"),
                    "desktop.sidebar.sec.favorites.add",
                    overlay,
                ),
                (
                    DesktopRoute::Doc(favorite.clone()),
                    None,
                    favorite_row.as_str(),
                    hover_color,
                ),
                (
                    DesktopRoute::AllDocs,
                    Some("desktop.sidebar.folder.f-eng"),
                    "desktop.sidebar.folder.f-eng",
                    hover_color,
                ),
            ] {
                app.update(|cx| {
                    handle.update(cx, |shell, _, cx| {
                        match &route {
                            DesktopRoute::Doc(id) => shell.state.open_doc_in_active_pane(id),
                            route => shell.state.navigate_active_pane(route.clone()),
                        }
                        cx.notify();
                    })
                })?;
                window.request_frame();
                let position = app.update(|cx| {
                    handle.update(cx, |_, window, _| {
                        let elements = &window.frame_snapshot().elements;
                        hovered.map_or(point(px(1000.0), px(450.0)), |id| {
                            let bounds = elements[id].bounds;
                            point(
                                px(bounds.x + bounds.width * 0.5),
                                px(bounds.y + bounds.height * 0.5),
                            )
                        })
                    })
                })?;
                window.dispatch_input(PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }));
                window.request_frame();
                app.update(|cx| {
                    handle.update(cx, |_, window, _| {
                        let bounds = window.frame_snapshot().elements[row].bounds;
                        let bounds = Bounds::new(
                            point(px(bounds.x), px(bounds.y)),
                            size(px(bounds.width), px(bounds.height)),
                        )
                        .scale(1.0);
                        let background = Background::from(rgba_to_hsla(expected));
                        assert!(
                            window
                                .rendered_scene()
                                .quads
                                .iter()
                                .any(|quad| quad.bounds == bounds && quad.background == background),
                            "{theme:?}: {row} must paint {expected:?}"
                        );
                    })
                })?;
            }
        }
        Ok(())
    }

    #[test]
    fn sidebar_row_index_virtualizes_1024_docs_and_keeps_distinct_row_keys() -> anyhow::Result<()> {
        use std::collections::{BTreeSet, HashSet};

        use affine_store::directory::DocMode;
        use anyhow::Context as _;
        use ui::{
            AppContext, Application, Bounds, HeadlessPlatform, Modifiers, MouseMoveEvent,
            PlatformInput, WindowBounds, WindowOptions, point, px, size,
        };
        use ui_tokens::ThemeMode;

        use crate::{DesktopAppState, register_desktop_fonts};

        let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
        let folder = state.create_folder("Scale", None);
        state.sidebar.expanded_folders.remove(&folder);
        let shared_doc = state.store.favorite_docs()[0].id.clone();
        let col_id = state.store.collections[0].id.clone();
        let tag_id = state
            .store
            .all_tags_with_counts()
            .into_iter()
            .find(|t| t.2 > 0)
            .context("a populated tag")?
            .0;
        let tagged_doc = state.store.docs_for_tag(&tag_id)[0].id.clone();
        for i in 0..1024 {
            let id = state.store.create_doc(
                format!("Scale Doc {i:04}"),
                DocMode::Page,
                None,
                1_764_400_000 + i as i64,
            );
            state.store.move_doc_to_folder(&id, Some(&folder));
        }

        let keys = [
            SidebarRowKey::Favorite(shared_doc.clone()),
            SidebarRowKey::FolderDoc {
                folder_id: Some(folder.clone()),
                link_id: "link-1".into(),
                doc_id: shared_doc.clone(),
            },
            SidebarRowKey::CollectionDoc {
                col_id: col_id.clone(),
                doc_id: shared_doc.clone(),
            },
            SidebarRowKey::TagDoc {
                tag_id: tag_id.clone(),
                doc_id: shared_doc.clone(),
            },
        ];
        assert_eq!(
            keys.iter().collect::<HashSet<_>>().len(),
            keys.len(),
            "SidebarRowKey must distinguish every placement kind"
        );
        assert_eq!(
            keys.iter()
                .map(|k| format!("{:?}", k.element_id()))
                .collect::<BTreeSet<_>>()
                .len(),
            keys.len(),
            "ElementId must distinguish every placement kind"
        );

        let platform = HeadlessPlatform::new(1280, 720, 1.0);
        let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
        let handle = app.update(|cx| {
            register_desktop_fonts(cx)?;
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.0), px(0.0)),
                        size(px(1280.0), px(720.0)),
                    ))),
                    ..WindowOptions::default()
                },
                |_, cx| cx.new(|cx| DesktopShellView::new(state, cx)),
            )
        })?;
        let window = platform
            .windows()
            .into_iter()
            .next()
            .context("get the headless window")?;
        window.request_frame();
        let collapsed = app.update(|cx| {
            handle.update(cx, |view, _, _| {
                (
                    view.sidebar_rows().builds(),
                    view.sidebar_rows().row_count(),
                    view.sidebar_rows().mounted_rows(),
                )
            })
        })?;
        assert_eq!(collapsed.0, 1);
        assert!(collapsed.2 <= 32, "collapsed mounted {}", collapsed.2);

        app.update(|cx| {
            handle.update(cx, |view, _, cx| {
                view.state.sidebar.toggle_folder(&folder);
                view.state
                    .sidebar
                    .expanded_groups
                    .insert(TreeGroup::Tag(tag_id.clone()));
                cx.notify();
            })
        })?;
        window.request_frame();
        let expanded = app.update(|cx| {
            handle.update(cx, |view, _, _| {
                (
                    view.sidebar_rows().builds(),
                    view.sidebar_rows().row_count(),
                    view.sidebar_rows().mounted_rows(),
                    view.sidebar_rows().max_scroll(),
                )
            })
        })?;
        assert_eq!(expanded.0, 2);
        assert!(expanded.1 > 1024, "expected >1024 rows, got {}", expanded.1);
        assert!(expanded.2 <= 32, "expanded mounted {}", expanded.2);

        // Redraw and scroll must not rebuild the row index.
        app.update(|cx| {
            handle.update(cx, |view, _, cx| {
                view.state.sidebar.scroll_y = expanded.3 * 0.5;
                cx.notify();
            })
        })?;
        window.request_frame();
        app.update(|cx| {
            handle.update(cx, |view, _, _| {
                assert_eq!(view.sidebar_rows().builds(), 2);
                assert!(view.sidebar_rows().mounted_rows() <= 32);
            })
        })?;

        // Scroll back to top and hover the same doc in Favorites vs Organize folder.
        app.update(|cx| {
            handle.update(cx, |view, _, cx| {
                view.state.sidebar.scroll_y = 0.0;
                cx.notify();
            })
        })?;
        window.request_frame();
        let (doc_folder, folder_doc) = app.update(|cx| {
            handle.update(cx, |_, window, _| {
                window
                    .frame_snapshot()
                    .elements
                    .keys()
                    .find_map(|id| {
                        let rest = id.strip_prefix("desktop.sidebar.fdoc.")?;
                        let (folder, doc) = rest.split_once('.')?;
                        (!folder.is_empty()).then(|| (folder.to_owned(), doc.to_owned()))
                    })
                    .context("a mounted folder document row")
            })
        })??;
        app.update(|cx| {
            handle.update(cx, |view, _, cx| {
                if !view
                    .state
                    .store
                    .get_doc(&folder_doc)
                    .expect("doc")
                    .meta
                    .is_favorite
                {
                    view.state.store.toggle_favorite(&folder_doc);
                    cx.notify();
                }
            })
        })?;
        window.request_frame();
        for (snap_id, expected_key) in [
            (
                format!("desktop.sidebar.fav.{folder_doc}"),
                SidebarRowKey::Favorite(folder_doc.clone()),
            ),
            (
                format!("desktop.sidebar.fdoc.{doc_folder}.{folder_doc}"),
                SidebarRowKey::FolderDoc {
                    folder_id: Some(doc_folder),
                    link_id: String::new(),
                    doc_id: folder_doc.clone(),
                },
            ),
        ] {
            let pos = app.update(|cx| {
                handle.update(cx, |_, window, _| {
                    let b = window.frame_snapshot().elements[&snap_id].bounds;
                    point(px(b.x + b.width * 0.5), px(b.y + b.height * 0.5))
                })
            })?;
            window.dispatch_input(PlatformInput::MouseMove(MouseMoveEvent {
                position: pos,
                pressed_button: None,
                modifiers: Modifiers::default(),
            }));
            window.request_frame();
            app.update(|cx| {
                handle.update(cx, |view, _, _| {
                    match (&view.state.sidebar.hovered_row, &expected_key) {
                        (Some(SidebarRowKey::Favorite(got)), SidebarRowKey::Favorite(exp)) => {
                            assert_eq!(got, exp)
                        }
                        (
                            Some(SidebarRowKey::FolderDoc {
                                folder_id,
                                link_id,
                                doc_id,
                            }),
                            SidebarRowKey::FolderDoc {
                                folder_id: exp_folder,
                                doc_id: exp_doc,
                                ..
                            },
                        ) => {
                            assert_eq!(folder_id, exp_folder);
                            assert_eq!(doc_id, exp_doc);
                            assert!(!link_id.is_empty());
                        }
                        other => panic!("unexpected hovered_row: {other:?}"),
                    }
                })
            })?;
        }
        let _ = tagged_doc;
        Ok(())
    }

    #[test]
    fn build_row_refs_handles_mixed_and_full_expanded_groups_without_quadratic_scan() {
        use affine_store::{
            directory::DocMode,
            workspace_db::{NavigationEdit, WorkspaceCollection, WorkspaceTag},
        };

        let mut store = DesktopDocStore::seed_showcase("2026-12-03");
        store.switch_workspace(1);
        store.collections.clear();
        let doc_id = store.create_doc("Grouped Doc", DocMode::Page, None, 10);
        let group_count = 1024usize;
        for i in 0..group_count {
            let tag_id = format!("tag-{i:04}");
            let col_id = format!("col-{i:04}");
            assert!(
                store
                    .directory
                    .db_mut()
                    .edit_navigation(
                        &NavigationEdit::CreateTag(WorkspaceTag {
                            id: tag_id.clone(),
                            name: format!("Tag {i}"),
                            color: "--affine-tag-blue".into(),
                        }),
                        (i as i64) + 1,
                    )
                    .unwrap()
                    .is_some()
            );
            assert!(
                store
                    .directory
                    .db_mut()
                    .edit_navigation(
                        &NavigationEdit::CreateCollection(WorkspaceCollection {
                            id: col_id,
                            name: format!("Collection {i}"),
                            allow_list: if i == 0 {
                                vec![doc_id.clone()]
                            } else {
                                Vec::new()
                            },
                            filters: Vec::new(),
                        }),
                        (i as i64) + 1,
                    )
                    .unwrap()
                    .is_some()
            );
            if i == 0 {
                store.docs.get_mut(&doc_id).unwrap().meta.tags = vec![tag_id];
            }
        }
        store.load_navigation();
        store.reindex_all();
        let views = store.views();
        assert_eq!(views.tags.len(), group_count);
        assert_eq!(store.collections.len(), group_count);

        let mut sidebar = SidebarState::default();
        sidebar.expanded_sections =
            BTreeSet::from([SidebarSection::Tags, SidebarSection::Collections]);

        // 1. Empty expanded_groups skips building lookup sets cleanly.
        assert!(ExpandedGroupsLookup::from_groups(&sidebar.expanded_groups).is_none());
        let mut refs = Vec::new();
        build_row_refs(
            &mut refs,
            &mut LinkedRows::default(),
            &sidebar,
            &store,
            &views,
        );
        assert_eq!(refs.len(), 5 + group_count * 2);

        // 2. Mixed expanded set: even tags + odd collections expanded.
        for i in 0..group_count {
            if i % 2 == 0 {
                sidebar
                    .expanded_groups
                    .insert(TreeGroup::Tag(format!("tag-{i:04}")));
            } else {
                sidebar
                    .expanded_groups
                    .insert(TreeGroup::Collection(format!("col-{i:04}")));
            }
        }
        let lookup =
            ExpandedGroupsLookup::from_groups(&sidebar.expanded_groups).expect("mixed lookup");
        assert_eq!(lookup.tags.len(), group_count / 2);
        assert_eq!(lookup.collections.len(), group_count / 2);
        let mut probed_refs = Vec::new();
        build_row_refs_with_lookup(
            &mut probed_refs,
            &mut LinkedRows::default(),
            &sidebar,
            &store,
            &views,
            Some(&lookup),
        );
        assert_eq!(lookup.probes.get(), group_count * 2);
        refs.clear();
        build_row_refs(
            &mut refs,
            &mut LinkedRows::default(),
            &sidebar,
            &store,
            &views,
        );
        assert_eq!(refs, probed_refs);
        assert_eq!(refs.len(), 5 + group_count * 2 + group_count);
        let tag0_pos = refs
            .iter()
            .position(|row| matches!(row, RowRef::Tag(0)))
            .unwrap();
        assert!(matches!(
            refs[tag0_pos + 1],
            RowRef::TagDoc {
                tag_idx: 0,
                doc_idx: 0
            }
        ));
        assert!(matches!(refs[tag0_pos + 2], RowRef::Tag(1)));
        assert!(matches!(refs[tag0_pos + 3], RowRef::Tag(2)));
        assert!(matches!(refs[tag0_pos + 4], RowRef::Empty("No docs", 1)));

        // 3. Full expansion (all 1024 tags + all 1024 collections = 2048 expanded groups).
        for i in 0..group_count {
            sidebar
                .expanded_groups
                .insert(TreeGroup::Tag(format!("tag-{i:04}")));
            sidebar
                .expanded_groups
                .insert(TreeGroup::Collection(format!("col-{i:04}")));
        }
        let full_lookup =
            ExpandedGroupsLookup::from_groups(&sidebar.expanded_groups).expect("full lookup");
        assert_eq!(full_lookup.tags.len(), group_count);
        assert_eq!(full_lookup.collections.len(), group_count);
        probed_refs.clear();
        build_row_refs_with_lookup(
            &mut probed_refs,
            &mut LinkedRows::default(),
            &sidebar,
            &store,
            &views,
            Some(&full_lookup),
        );
        assert_eq!(full_lookup.probes.get(), group_count * 2);
        refs.clear();
        build_row_refs(
            &mut refs,
            &mut LinkedRows::default(),
            &sidebar,
            &store,
            &views,
        );
        assert_eq!(refs, probed_refs);
        assert_eq!(refs.len(), 5 + group_count * 4);
        let col0_pos = refs
            .iter()
            .position(|row| matches!(row, RowRef::Collection(0)))
            .unwrap();
        assert!(matches!(
            refs[col0_pos + 1],
            RowRef::CollectionDoc { col_idx: 0, .. }
        ));
    }
}
