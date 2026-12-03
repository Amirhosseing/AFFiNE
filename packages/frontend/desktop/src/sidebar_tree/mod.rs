//! Virtualized workspace navigation tree.

use std::collections::BTreeSet;

use ui::{Context, ParentElement, Styled, div, px};
use ui_kit::{VirtualList, VirtualWindow};

use crate::{
    DesktopPalette,
    doc_store::{DesktopDocMeta, DesktopDocStore, FolderChild, SidebarFolderTree},
    sidebar::{SidebarSection, SidebarState},
    split_view::DesktopRoute,
    workbench::DesktopShellView,
};

mod drag;
mod rows;
pub(crate) use drag::SidebarDrag;
use drag::{DragRows, drop_row};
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
    let mut pending = Vec::new();
    pending.extend(
        tree.children(None)
            .iter()
            .rev()
            .map(|child| (None, child, 0)),
    );
    while let Some((parent, child, depth)) = pending.pop() {
        match child {
            FolderChild::Folder(id) => {
                rows.push(SidebarRow::Folder {
                    id: id.clone(),
                    depth,
                });
                if sidebar.expanded_folders.contains(id) {
                    let children = tree.children(Some(id));
                    if children.is_empty() {
                        rows.push(SidebarRow::Empty("Empty", depth + 1));
                    }
                    pending.extend(
                        children
                            .iter()
                            .rev()
                            .map(|child| (Some(id.as_str()), child, depth + 1)),
                    );
                }
            }
            FolderChild::Doc { link, doc } => rows.push(SidebarRow::FolderDoc {
                folder_id: parent.map(str::to_owned),
                link_id: link.clone(),
                doc_id: doc.clone(),
                depth,
            }),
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
    index.drag_rows = DragRows::default();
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
        let element = render_row(row, sidebar, store, &views, active_route, palette, cx);
        col = col.child(drop_row(row, element, index, store, palette, cx));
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
    fn sidebar_navigation_and_section_rows_use_hover_overlay_and_tree_nodes_use_hover_color()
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
}
