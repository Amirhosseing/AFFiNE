//! Virtualized workspace navigation tree.

use std::collections::BTreeSet;

use ui::{Context, ParentElement, Styled, div, px};
use ui_kit::{VirtualList, VirtualWindow};

use crate::{
    DesktopPalette,
    doc_store::{DesktopDocMeta, DesktopDocStore, SidebarFolderTree},
    sidebar::{SidebarSection, SidebarState},
    split_view::DesktopRoute,
    workbench::DesktopShellView,
};

mod rows;
pub(crate) use rows::nav_row;
use rows::render_row;

const ROW_GAP: f32 = 2.0;
const OVERSCAN_PX: f32 = 240.0;
const TREE_BOTTOM: f32 = 12.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SidebarRow {
    Trash,
    Empty(&'static str, usize),
    Section(SidebarSection),
    Favorite(String),
    Folder {
        id: String,
        depth: usize,
    },
    FolderDoc {
        folder_id: String,
        doc_id: String,
        depth: usize,
    },
    Collection(usize),
    Tag(usize),
    GroupDoc {
        group: TreeGroup,
        doc_id: String,
    },
}

impl SidebarRow {
    fn extent(&self) -> f32 {
        let height = match self {
            Self::Section(_) => 24.0,
            Self::Empty(_, _) => 36.0,
            _ => 30.0,
        };
        height + ROW_GAP
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RowKey {
    meta_rev: u64,
    sections: BTreeSet<SidebarSection>,
    folders: BTreeSet<String>,
    groups: BTreeSet<TreeGroup>,
    workspace_id: String,
}

/// Ordered sidebar rows and their [`VirtualList`] for one metadata revision and expansion state.
#[derive(Debug, Default)]
pub struct SidebarRowIndex {
    key: Option<RowKey>,
    rows: Vec<SidebarRow>,
    list: Option<VirtualList>,
    viewport_height: f32,
    builds: u64,
    last_window: Option<VirtualWindow>,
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

    fn sync(&mut self, sidebar: &SidebarState, store: &DesktopDocStore) {
        let meta_rev = store.derived.meta_rev;
        if self.key.as_ref().is_some_and(|k| {
            k.meta_rev == meta_rev
                && k.sections == sidebar.expanded_sections
                && k.folders == sidebar.expanded_folders
                && k.groups == sidebar.expanded_groups
                && k.workspace_id == store.active_workspace().id
        }) {
            return;
        }
        self.rows = build_rows(sidebar, store);
        self.list = Some(VirtualList::variable(
            self.rows.iter().map(SidebarRow::extent).collect(),
        ));
        self.key = Some(RowKey {
            meta_rev,
            sections: sidebar.expanded_sections.clone(),
            folders: sidebar.expanded_folders.clone(),
            groups: sidebar.expanded_groups.clone(),
            workspace_id: store.active_workspace().id.clone(),
        });
        self.builds += 1;
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum TreeGroup {
    Collection(String),
    Tag(String),
}

fn build_rows(sidebar: &SidebarState, store: &DesktopDocStore) -> Vec<SidebarRow> {
    let views = store.views();
    let mut rows = Vec::new();
    for (section, empty) in [
        (SidebarSection::Favorites, "No favorites"),
        (SidebarSection::Folders, "Empty"),
        (SidebarSection::Tags, "No tags"),
        (SidebarSection::Collections, "No collections"),
        (SidebarSection::Others, "Empty"),
    ] {
        rows.push(SidebarRow::Section(section));
        if !sidebar.expanded_sections.contains(&section) {
            continue;
        }
        let start = rows.len();
        match section {
            SidebarSection::Favorites => {
                rows.extend(views.favorites.iter().cloned().map(SidebarRow::Favorite));
            }
            SidebarSection::Folders => push_folder_rows(&mut rows, &views.folders, sidebar),
            SidebarSection::Tags => {
                for (index, tag) in views.tags.iter().enumerate() {
                    rows.push(SidebarRow::Tag(index));
                    let group = TreeGroup::Tag(tag.definition.id.clone());
                    if sidebar.expanded_groups.contains(&group) {
                        if tag.docs.is_empty() {
                            rows.push(SidebarRow::Empty("Empty", 1));
                        } else {
                            push_group_docs(
                                &mut rows,
                                &group,
                                store.docs_for_tag(&tag.definition.id),
                            );
                        }
                    }
                }
            }
            SidebarSection::Collections => {
                for (index, collection) in store.collections.iter().enumerate() {
                    rows.push(SidebarRow::Collection(index));
                    let group = TreeGroup::Collection(collection.id.clone());
                    if sidebar.expanded_groups.contains(&group) {
                        if views.collection_counts.get(index) == Some(&0) {
                            rows.push(SidebarRow::Empty("Empty", 1));
                        } else {
                            push_group_docs(
                                &mut rows,
                                &group,
                                store.docs_for_collection(&collection.id),
                            );
                        }
                    }
                }
            }
            SidebarSection::Others => rows.push(SidebarRow::Trash),
        }
        if start == rows.len() {
            rows.push(SidebarRow::Empty(empty, 0));
        }
    }
    rows
}

fn push_group_docs(rows: &mut Vec<SidebarRow>, group: &TreeGroup, docs: Vec<&DesktopDocMeta>) {
    rows.extend(docs.into_iter().map(|doc| SidebarRow::GroupDoc {
        group: group.clone(),
        doc_id: doc.id.clone(),
    }));
}

fn push_folder_rows(rows: &mut Vec<SidebarRow>, tree: &SidebarFolderTree, sidebar: &SidebarState) {
    enum Visit<'a> {
        Folder(&'a str, usize),
        ChildrenDocs(&'a str, usize),
    }
    let mut pending = Vec::new();
    pending.extend(tree.roots().iter().rev().map(|id| Visit::Folder(id, 0)));
    while let Some(visit) = pending.pop() {
        match visit {
            Visit::Folder(id, depth) => {
                rows.push(SidebarRow::Folder {
                    id: id.to_owned(),
                    depth,
                });
                if sidebar.expanded_folders.contains(id) {
                    let child_folders = tree.child_folders(id);
                    if child_folders.is_empty() && tree.docs(id).is_empty() {
                        rows.push(SidebarRow::Empty("Empty", depth + 1));
                    }
                    pending.push(Visit::ChildrenDocs(id, depth + 1));
                    pending.extend(
                        child_folders
                            .iter()
                            .rev()
                            .map(|child| Visit::Folder(child, depth + 1)),
                    );
                }
            }
            Visit::ChildrenDocs(folder_id, depth) => {
                rows.extend(
                    tree.docs(folder_id)
                        .iter()
                        .map(|doc_id| SidebarRow::FolderDoc {
                            folder_id: folder_id.to_owned(),
                            doc_id: doc_id.clone(),
                            depth,
                        }),
                );
            }
        }
    }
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
    index.sync(sidebar, store);
    index.viewport_height = viewport_height;
    sidebar.scroll_y = sidebar.scroll_y.clamp(0.0, index.max_scroll());
    let Some(list) = &index.list else {
        return div();
    };
    let window = list.window(viewport_height, sidebar.scroll_y, OVERSCAN_PX);
    let views = store.views();
    let mut col = div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(ROW_GAP))
        .flex_1()
        .min_h_0();
    // The flex gap after each spacer is part of the extent of the rows it stands in for.
    if window.visible_range.start > 0 {
        col = col.child(div().w_full().h(px(window.leading_spacer - ROW_GAP)));
    }
    for row in &index.rows[window.visible_range.clone()] {
        col = col.child(render_row(
            row,
            sidebar,
            store,
            &views,
            active_route,
            palette,
            cx,
        ));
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
            [&SidebarRow::Tag(0), &SidebarRow::Empty("Empty", 1)]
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
        let leaf = SidebarRow::FolderDoc {
            folder_id: deepest.clone(),
            doc_id: "doc-arch".into(),
            depth: 6,
        };
        assert!(build_rows(&sidebar, &store).contains(&leaf));
        sidebar.toggle_folder(&deepest);
        assert!(!build_rows(&sidebar, &store).contains(&leaf));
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
}
