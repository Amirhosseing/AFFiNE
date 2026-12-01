//! Virtualized navigation tree of `AppSidebar`: primary navigation, Favorites, the
//! hierarchical Folders tree, Collections, and Tags.
//!
//! The tree is first flattened into ordered rows by expansion state. The row index is rebuilt
//! only when the document metadata revision or the expansion state changes. Each frame then
//! asks [`ui_kit::VirtualList`] for the rows that intersect the viewport and the overscan, and
//! builds elements for those rows only.

use std::collections::BTreeSet;

use ui::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px, svg,
};
use ui_kit::{VirtualList, VirtualWindow};

use crate::{
    CHEVRON_DOWN_SVG, CHEVRON_RIGHT_SVG, COLLECTION_ICON_SVG, DOC_ICON_SVG, DesktopFlexExt,
    DesktopPalette, FOLDER_ICON_SVG, JOURNAL_ICON_SVG, PLUS_ICON_SVG, STAR_ICON_SVG, TAG_ICON_SVG,
    doc_store::{DesktopDocStore, DocViews, SidebarFolderTree},
    sidebar::{SidebarSection, SidebarState, clip_label},
    split_view::DesktopRoute,
    workbench::DesktopShellView,
};

/// Vertical gap between consecutive tree rows.
const ROW_GAP: f32 = 2.0;
/// Rows mounted above and below the viewport, in pixels.
const OVERSCAN_PX: f32 = 240.0;
/// Deepest folder level whose children the tree still shows.
const MAX_EXPANDED_DEPTH: usize = 3;

/// One flattened row of the sidebar navigation tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SidebarRow {
    AllDocs,
    Journals,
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
}

impl SidebarRow {
    /// Layout height of the row, its top margin, and the gap below it.
    fn extent(&self) -> f32 {
        let height = match self {
            Self::AllDocs
            | Self::Journals
            | Self::Favorite(_)
            | Self::Collection(_)
            | Self::Tag(_) => 30.0,
            // 24 px header below a 6 px top margin.
            Self::Section(_) => 30.0,
            Self::Folder { .. } => 28.0,
            Self::FolderDoc { .. } => 26.0,
        };
        height + ROW_GAP
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RowKey {
    meta_rev: u64,
    sections: BTreeSet<SidebarSection>,
    folders: BTreeSet<String>,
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
    /// Number of row index builds since the shell started.
    pub fn builds(&self) -> u64 {
        self.builds
    }

    /// Total number of rows of the expanded tree.
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Rows the last frame built elements for.
    pub fn mounted_rows(&self) -> usize {
        self.last_window
            .as_ref()
            .map_or(0, |w| w.visible_range.len())
    }

    /// Height of the scrollable tree viewport of the last frame.
    pub fn viewport_height(&self) -> f32 {
        self.viewport_height
    }

    /// Largest scroll offset that keeps the last row inside the viewport.
    pub fn max_scroll(&self) -> f32 {
        let content = self
            .list
            .as_ref()
            .map_or(0.0, |l| (l.total_height() - ROW_GAP).max(0.0));
        (content - self.viewport_height).max(0.0)
    }

    fn sync(&mut self, sidebar: &SidebarState, store: &DesktopDocStore) {
        let meta_rev = store.derived.meta_rev;
        if self.key.as_ref().is_some_and(|k| {
            k.meta_rev == meta_rev
                && k.sections == sidebar.expanded_sections
                && k.folders == sidebar.expanded_folders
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
        });
        self.builds += 1;
    }
}

fn build_rows(sidebar: &SidebarState, store: &DesktopDocStore) -> Vec<SidebarRow> {
    let views = store.views();
    let open = |s| sidebar.expanded_sections.contains(&s);
    let mut rows = vec![SidebarRow::AllDocs, SidebarRow::Journals];
    rows.push(SidebarRow::Section(SidebarSection::Favorites));
    if open(SidebarSection::Favorites) {
        rows.extend(views.favorites.iter().cloned().map(SidebarRow::Favorite));
    }
    rows.push(SidebarRow::Section(SidebarSection::Folders));
    if open(SidebarSection::Folders) {
        for id in views.folders.roots() {
            push_folder_rows(&mut rows, &views.folders, sidebar, id, 0);
        }
    }
    rows.push(SidebarRow::Section(SidebarSection::Collections));
    if open(SidebarSection::Collections) {
        rows.extend((0..store.collections.len()).map(SidebarRow::Collection));
    }
    rows.push(SidebarRow::Section(SidebarSection::Tags));
    if open(SidebarSection::Tags) {
        rows.extend((0..views.tags.len()).map(SidebarRow::Tag));
    }
    rows
}

fn push_folder_rows(
    rows: &mut Vec<SidebarRow>,
    tree: &SidebarFolderTree,
    sidebar: &SidebarState,
    folder_id: &str,
    depth: usize,
) {
    rows.push(SidebarRow::Folder {
        id: folder_id.to_owned(),
        depth,
    });
    if !sidebar.expanded_folders.contains(folder_id) || depth >= MAX_EXPANDED_DEPTH {
        return;
    }
    for child in tree.child_folders(folder_id) {
        push_folder_rows(rows, tree, sidebar, child, depth + 1);
    }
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
    let window = index
        .list
        .as_ref()
        .map(|l| l.window(viewport_height, sidebar.scroll_y, OVERSCAN_PX))
        .unwrap_or(VirtualWindow {
            visible_range: 0..0,
            leading_spacer: 0.0,
            trailing_spacer: 0.0,
            total_height: 0.0,
        });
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
fn render_row(
    row: &SidebarRow,
    sidebar: &SidebarState,
    store: &DesktopDocStore,
    views: &DocViews,
    active_route: &DesktopRoute,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> ui::AnyElement {
    match row {
        SidebarRow::AllDocs => nav_row(
            "desktop.sidebar.all_docs",
            DOC_ICON_SVG,
            "All Docs",
            Some(views.visible.len().to_string()),
            matches!(active_route, DesktopRoute::AllDocs),
            palette,
        )
        .snapshot("desktop.sidebar.all_docs", Some("desktop.sidebar"))
        .on_click(cx.listener(|this, _, _, cx| {
            this.state.navigate_active_pane(DesktopRoute::AllDocs);
            cx.notify();
        }))
        .into_any_element(),
        SidebarRow::Journals => nav_row(
            "desktop.sidebar.journals",
            JOURNAL_ICON_SVG,
            "Journals",
            Some(views.journals.len().to_string()),
            matches!(active_route, DesktopRoute::Journals),
            palette,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.state.open_today_journal();
            cx.notify();
        }))
        .into_any_element(),
        SidebarRow::Section(section) => render_section(*section, sidebar, store, palette, cx),
        SidebarRow::Favorite(doc_id) => {
            let title = store
                .get_doc(doc_id)
                .map(|e| e.meta.title.clone())
                .unwrap_or_default();
            let active = matches!(active_route, DesktopRoute::Doc(id) if id == doc_id);
            let doc_id = doc_id.clone();
            nav_row(
                format!("desktop.sidebar.fav.{doc_id}"),
                STAR_ICON_SVG,
                title,
                None,
                active,
                palette,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state.open_doc_in_active_pane(&doc_id);
                cx.notify();
            }))
            .into_any_element()
        }
        SidebarRow::Folder { id, depth } => {
            let name = views.folders.name(id).unwrap_or_default().to_owned();
            render_folder(id, &name, *depth, sidebar, active_route, palette, cx)
        }
        SidebarRow::FolderDoc {
            folder_id,
            doc_id,
            depth,
        } => {
            let title = store
                .get_doc(doc_id)
                .map(|e| e.meta.title.as_str())
                .unwrap_or_default();
            render_folder_doc(folder_id, doc_id, title, *depth, active_route, palette, cx)
        }
        SidebarRow::Collection(index) => {
            let Some(col) = store.collections.get(*index) else {
                return div().into_any_element();
            };
            let count = views.collection_counts.get(*index).copied().unwrap_or(0);
            let col_id = col.id.clone();
            let active = matches!(active_route, DesktopRoute::Collection(id) if id == &col_id);
            nav_row(
                format!("desktop.sidebar.col.{col_id}"),
                COLLECTION_ICON_SVG,
                col.name.clone(),
                Some(count.to_string()),
                active,
                palette,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state
                    .navigate_active_pane(DesktopRoute::Collection(col_id.clone()));
                cx.notify();
            }))
            .into_any_element()
        }
        SidebarRow::Tag(index) => {
            let Some((tag, _color, count)) = views.tags.get(*index) else {
                return div().into_any_element();
            };
            let tag = tag.clone();
            let active = matches!(active_route, DesktopRoute::Tag(t) if t == &tag);
            nav_row(
                format!("desktop.sidebar.tag.{tag}"),
                TAG_ICON_SVG,
                format!("#{tag}"),
                Some(count.to_string()),
                active,
                palette,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state
                    .navigate_active_pane(DesktopRoute::Tag(tag.clone()));
                cx.notify();
            }))
            .into_any_element()
        }
    }
}

fn render_section(
    section: SidebarSection,
    sidebar: &SidebarState,
    store: &DesktopDocStore,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> ui::AnyElement {
    let expanded = sidebar.expanded_sections.contains(&section);
    let (id, title) = match section {
        SidebarSection::Favorites => ("desktop.sidebar.sec.favorites", "Favorites"),
        SidebarSection::Folders => ("desktop.sidebar.sec.folders", "Folders"),
        SidebarSection::Collections => ("desktop.sidebar.sec.collections", "Collections"),
        SidebarSection::Tags => ("desktop.sidebar.sec.tags", "Tags"),
    };
    let header = section_header(id, title, expanded, palette, section, cx);
    if section != SidebarSection::Folders {
        return header.into_any_element();
    }
    let readonly = store.is_readonly_sqlite();
    let btn = div()
        .id("desktop.sidebar.new_folder")
        .w(px(22.0))
        .h(px(22.0))
        .mr(px(6.0))
        .mt(px(6.0))
        .rounded(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .when(readonly, |el| el.opacity(0.35))
        .child(
            svg()
                .data(PLUS_ICON_SVG)
                .w(px(13.0))
                .h(px(13.0))
                .text_color(palette.text_muted),
        );
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .child(header)
        .child(if readonly {
            btn
        } else {
            btn.on_click(cx.listener(|this, _, _, cx| {
                this.state.create_folder("New Folder", None);
                cx.notify();
            }))
        })
        .into_any_element()
}

fn render_folder(
    folder_id: &str,
    name: &str,
    depth: usize,
    sidebar: &SidebarState,
    active_route: &DesktopRoute,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> ui::AnyElement {
    let expanded = sidebar.expanded_folders.contains(folder_id);
    let fid = folder_id.to_owned();
    let fid_nav = folder_id.to_owned();
    let indent = (depth as f32) * 14.0;
    let active = matches!(active_route, DesktopRoute::Folder(id) if id == folder_id);
    div()
        .id(ui::SharedString::from(format!(
            "desktop.sidebar.folder.{folder_id}"
        )))
        .snapshot(
            format_args!("desktop.sidebar.folder.{folder_id}"),
            Some("desktop.sidebar"),
        )
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(28.0))
        .pl(px(8.0 + indent))
        .pr(px(8.0))
        .gap(px(6.0))
        .rounded(px(6.0))
        .bg(if active {
            palette.bg_active
        } else {
            ui::hsla(0.0, 0.0, 0.0, 0.0)
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.state.sidebar.toggle_folder(&fid);
            this.state
                .navigate_active_pane(DesktopRoute::Folder(fid_nav.clone()));
            cx.notify();
        }))
        .child(
            svg()
                .data(if expanded {
                    CHEVRON_DOWN_SVG
                } else {
                    CHEVRON_RIGHT_SVG
                })
                .w(px(11.0))
                .h(px(11.0))
                .text_color(palette.text_muted),
        )
        .child(
            svg()
                .data(FOLDER_ICON_SVG)
                .w(px(14.0))
                .h(px(14.0))
                .text_color(palette.text_secondary),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(palette.text_primary)
                .child(name.to_owned()),
        )
        .into_any_element()
}

fn render_folder_doc(
    folder_id: &str,
    doc_id: &str,
    title: &str,
    depth: usize,
    active_route: &DesktopRoute,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> ui::AnyElement {
    let indent = (depth as f32) * 14.0;
    let doc_active = matches!(active_route, DesktopRoute::Doc(id) if id == doc_id);
    let doc_label = clip_label(title, 22usize.saturating_sub(depth * 2));
    let open_id = doc_id.to_owned();
    div()
        .id(ui::SharedString::from(format!(
            "desktop.sidebar.fdoc.{folder_id}.{doc_id}"
        )))
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(26.0))
        .pl(px(26.0 + indent))
        .pr(px(8.0))
        .gap(px(6.0))
        .rounded(px(6.0))
        .overflow_hidden()
        .bg(if doc_active {
            palette.bg_active
        } else {
            ui::hsla(0.0, 0.0, 0.0, 0.0)
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.state.open_doc_in_active_pane(&open_id);
            cx.notify();
        }))
        .child(
            svg()
                .data(DOC_ICON_SVG)
                .w(px(13.0))
                .h(px(13.0))
                .flex_shrink(0.0)
                .text_color(if doc_active {
                    palette.accent
                } else {
                    palette.text_muted
                }),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(if doc_active {
                    palette.accent
                } else {
                    palette.text_secondary
                })
                .child(doc_label),
        )
        .into_any_element()
}

pub(crate) fn nav_row(
    id: impl Into<ui::SharedString>,
    icon: &'static [u8],
    label: impl Into<String>,
    badge: Option<String>,
    active: bool,
    palette: DesktopPalette,
) -> ui::Stateful<ui::Div> {
    let id_str: ui::SharedString = id.into();
    let label_text = clip_label(&label.into(), 25);
    let mut row = div()
        .id(id_str)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(30.0))
        .px(px(10.0))
        .rounded(px(7.0))
        .overflow_hidden()
        .bg(if active {
            palette.bg_active
        } else {
            ui::hsla(0.0, 0.0, 0.0, 0.0)
        })
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(
                    svg()
                        .data(icon)
                        .w(px(15.0))
                        .h(px(15.0))
                        .flex_shrink(0.0)
                        .text_color(if active {
                            palette.accent
                        } else {
                            palette.text_secondary
                        }),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active {
                            palette.accent
                        } else {
                            palette.text_primary
                        })
                        .child(label_text),
                ),
        );
    if let Some(badge_text) = badge {
        row = row.child(
            div()
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(5.0))
                .bg(palette.bg_pill)
                .text_size(px(11.0))
                .text_color(palette.text_muted)
                .child(badge_text),
        );
    }
    row
}

fn section_header(
    id: &'static str,
    title: &'static str,
    expanded: bool,
    palette: DesktopPalette,
    section: SidebarSection,
    cx: &mut Context<DesktopShellView>,
) -> ui::Stateful<ui::Div> {
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .w_full()
        .h(px(24.0))
        .px(px(8.0))
        .mt(px(6.0))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.state.sidebar.toggle_section(section);
            cx.notify();
        }))
        .child(
            svg()
                .data(if expanded {
                    CHEVRON_DOWN_SVG
                } else {
                    CHEVRON_RIGHT_SVG
                })
                .w(px(12.0))
                .h(px(12.0))
                .text_color(palette.text_muted),
        )
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.text_muted)
                .child(title),
        )
}
