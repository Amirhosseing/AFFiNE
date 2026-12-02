//! Quick Search results, commands, and keyboard selection.

use affine_client::Scope;
use affine_store::directory::DocMode;
use ui::{Bounds, Context, Pixels, Window};

use crate::{
    doc_store::{DesktopDocStore, QUICK_SEARCH_DOC_LIMIT},
    split_view::SplitLayout,
    workbench::DesktopShellView,
};

mod modal;

pub(crate) use modal::render_quick_search_modal;

/// Built-in command actions available from `Cmd/Ctrl+K`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickCommandId {
    NewPage,
    NewEdgeless,
    ToggleTheme,
    OpenTodayJournal,
    ToggleSidebar,
    SplitView,
}

impl QuickCommandId {
    pub const ALL: [Self; 6] = [
        Self::NewPage,
        Self::NewEdgeless,
        Self::ToggleTheme,
        Self::OpenTodayJournal,
        Self::ToggleSidebar,
        Self::SplitView,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::NewPage => "New Page",
            Self::NewEdgeless => "New Edgeless Whiteboard",
            Self::ToggleTheme => "Toggle Theme (Light / Dark)",
            Self::OpenTodayJournal => "Open Today's Journal",
            Self::ToggleSidebar => "Toggle Sidebar",
            Self::SplitView => "Split View (Page + Edgeless)",
        }
    }

    pub const fn shortcut(self) -> &'static str {
        match self {
            Self::ToggleSidebar => "⌘/",
            Self::NewPage
            | Self::NewEdgeless
            | Self::ToggleTheme
            | Self::OpenTodayJournal
            | Self::SplitView => "",
        }
    }
}

/// One selectable entry in the QuickSearch results list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickSearchItem {
    Doc {
        doc_id: String,
        title: String,
        summary: String,
        is_edgeless: bool,
        recent: bool,
    },
    Command(QuickCommandId),
}

impl QuickSearchItem {
    fn group(&self) -> &'static str {
        match self {
            Self::Doc { recent: true, .. } => "Recent",
            Self::Doc { .. } => "Docs",
            Self::Command(_) => "Actions",
        }
    }
}

/// Interactive state for the `Cmd/Ctrl+K` QuickSearch modal.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuickSearchState {
    pub open: bool,
    pub query: String,
    pub selected_index: usize,
    pub scroll_y: f32,
    pub(crate) text_bounds: Option<Bounds<Pixels>>,
}

impl QuickSearchState {
    pub fn open(&mut self) {
        self.open = true;
        self.query.clear();
        self.text_bounds = None;
        self.selected_index = 0;
        self.scroll_y = 0.0;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.text_bounds = None;
        self.selected_index = 0;
        self.scroll_y = 0.0;
    }

    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.selected_index = 0;
        self.scroll_y = 0.0;
    }

    /// Compute ordered document matches + matching quick commands.
    pub fn items(&self, store: &DesktopDocStore) -> Vec<QuickSearchItem> {
        self.items_with_recent(store, &[])
    }

    pub(crate) fn items_with_split(
        &self,
        store: &DesktopDocStore,
        split: &SplitLayout,
    ) -> Vec<QuickSearchItem> {
        if !self.query.trim().is_empty() {
            return self.items(store);
        }

        let scope = Scope::new(
            "local-user",
            "https://app.affine.pro",
            &store.active_workspace().id,
        );
        let active = split.active();
        let active_doc = active.active_route().doc_id().filter(|_| {
            active
                .history
                .current()
                .is_none_or(|entry| entry.scope == scope)
        });
        let mut visits: Vec<_> = split
            .history_entries()
            .filter(|entry| entry.scope == scope)
            .filter_map(|entry| Some((entry.visit_seq(), entry.target.doc_id()?)))
            .collect();
        visits.sort_by_key(|(seq, _)| std::cmp::Reverse(*seq));

        let mut recent = Vec::with_capacity(RECENT_COUNT);
        for id in active_doc
            .into_iter()
            .chain(visits.into_iter().map(|(_, id)| id))
        {
            if !recent.contains(&id) && store.get_doc(id).is_some_and(|entry| !entry.meta.trashed) {
                recent.push(id);
                if recent.len() == RECENT_COUNT {
                    break;
                }
            }
        }
        self.items_with_recent(store, &recent)
    }

    fn items_with_recent(&self, store: &DesktopDocStore, recent: &[&str]) -> Vec<QuickSearchItem> {
        let query = self.query.trim();
        let (text_hits, tag_hits) = if let Some(name) = query.strip_prefix('#') {
            (
                Vec::new(),
                store.search_tag_docs(name, QUICK_SEARCH_DOC_LIMIT),
            )
        } else {
            let limit = if query.is_empty() {
                16
            } else {
                QUICK_SEARCH_DOC_LIMIT
            };
            (store.search_docs(query, limit), Default::default())
        };
        let visited = recent.iter().map(|&id| (id, &[][..], true));
        let matched = text_hits
            .iter()
            .map(|hit| (hit.doc_id.as_str(), hit.matched_tags.as_slice()))
            .chain(
                tag_hits
                    .iter()
                    .map(|hit| (hit.doc_id.as_str(), hit.matched_tags.as_slice())),
            )
            .filter(|(id, _)| !recent.contains(id))
            .map(|(id, tags)| (id, tags, false));
        let mut out: Vec<_> = visited
            .chain(matched)
            .filter_map(|(doc_id, tags, recent)| {
                let entry = store.get_doc(doc_id)?;
                let summary = if tags.is_empty() {
                    entry.meta.summary.clone()
                } else {
                    tags.iter()
                        .map(|name| format!("#{name}"))
                        .collect::<Vec<_>>()
                        .join("  ")
                };
                Some(QuickSearchItem::Doc {
                    doc_id: entry.meta.id.clone(),
                    title: entry.meta.title.clone(),
                    summary,
                    is_edgeless: entry.meta.default_mode == DocMode::Edgeless,
                    recent,
                })
            })
            .take(QUICK_SEARCH_DOC_LIMIT)
            .collect();
        let q = query.to_ascii_lowercase();
        for cmd in QuickCommandId::ALL {
            if !q.is_empty() && matches!(cmd, QuickCommandId::NewPage | QuickCommandId::NewEdgeless)
            {
                continue;
            }
            if q.is_empty() || cmd.label().to_ascii_lowercase().contains(&q) {
                out.push(QuickSearchItem::Command(cmd));
            }
        }
        if !query.is_empty() && !store.is_readonly_sqlite() {
            out.push(QuickSearchItem::Command(QuickCommandId::NewPage));
            out.push(QuickSearchItem::Command(QuickCommandId::NewEdgeless));
        }
        out
    }

    pub fn move_selection(&mut self, delta: isize, total: usize) {
        if total == 0 {
            self.selected_index = 0;
            return;
        }
        let cur = self.selected_index.min(total - 1) as isize;
        self.selected_index = (cur + delta).rem_euclid(total as isize) as usize;
    }
}

pub(crate) const QUICK_SEARCH_HEIGHT: f32 = 422.0;
const INPUT_HEIGHT: f32 = 66.0;
const RESULT_ROW: f32 = 44.0;
const SECTION_HEADER: f32 = 28.0;
const LIST_PAD: f32 = 8.0;
const RECENT_COUNT: usize = 3;
const MAX_LIST_HEIGHT: f32 = 330.0;

fn row_ends(items: &[QuickSearchItem]) -> Vec<f32> {
    let mut end = LIST_PAD;
    let mut previous = "";
    items
        .iter()
        .map(|item| {
            let group = item.group();
            if group != previous {
                end += SECTION_HEADER;
                previous = group;
            }
            end += RESULT_ROW;
            end
        })
        .collect()
}

fn modal_top(vh: f32) -> f32 {
    (vh * 0.13).min((vh - INPUT_HEIGHT - 16.0).max(0.0)).round()
}

fn list_height(ends: &[f32], content_height: f32, vw: f32, vh: f32, modal_height: f32) -> f32 {
    let limit = if vw < 640.0 {
        vh - 32.0
    } else {
        vh - modal_top(vh) - 16.0
    };
    let budget = (modal_height.min(limit) - INPUT_HEIGHT - LIST_PAD).clamp(0.0, MAX_LIST_HEIGHT);
    if content_height <= budget {
        content_height
    } else {
        ends.iter()
            .rev()
            .copied()
            .find(|&end| end <= budget)
            .unwrap_or(budget)
    }
}

impl QuickSearchState {
    pub(crate) fn reveal_selection(
        &mut self,
        items: &[QuickSearchItem],
        vw: f32,
        vh: f32,
        modal_height: f32,
    ) {
        let ends = row_ends(items);
        let (Some(&bottom), Some(&content_height)) = (ends.get(self.selected_index), ends.last())
        else {
            return;
        };
        let visible = list_height(&ends, content_height, vw, vh, modal_height);
        self.scroll_y = self
            .scroll_y
            .round()
            .min(bottom - RESULT_ROW)
            .max(bottom - visible)
            .clamp(0.0, (content_height - visible).max(0.0));
    }
}

impl DesktopShellView {
    /// Create a document with the query as its title and open it.
    pub(crate) fn submit_search_command(
        &mut self,
        command: QuickCommandId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self.state.quick_search.query.trim();
        let mode = match command {
            QuickCommandId::NewPage => Some(DocMode::Page),
            QuickCommandId::NewEdgeless => Some(DocMode::Edgeless),
            _ => None,
        };
        if let Some(mode) = mode.filter(|_| !query.is_empty()) {
            if self.state.store.is_readonly_sqlite() {
                return;
            }
            let title = query.to_owned();
            self.state.logical_clock_ms += 10;
            let id = self
                .state
                .store
                .create_doc(title, mode, None, self.state.logical_clock_ms);
            if !id.is_empty() {
                self.open_search_result(&id, false, window, cx);
            }
        } else {
            self.run_search_command(command, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::split_view::{DesktopRoute, DocViewMode};

    use super::*;

    fn recent_titles(store: &DesktopDocStore, split: &SplitLayout) -> Vec<String> {
        QuickSearchState::default()
            .items_with_split(store, split)
            .into_iter()
            .map_while(|item| match item {
                QuickSearchItem::Doc {
                    title,
                    recent: true,
                    ..
                } => Some(title),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn recent_prioritizes_the_restored_pane_visit() {
        let mut store = DesktopDocStore::seed_showcase("2026-12-02");
        let scope = test_scope(&store);
        let routes: Vec<_> = "ABCDEFGHIJKLXYZ"
            .chars()
            .map(|name| {
                DesktopRoute::Doc(store.create_doc(name.to_string(), DocMode::Page, None, 0))
            })
            .collect();
        let mut split = SplitLayout::single(scope.clone(), routes[0].clone(), DocViewMode::Page);
        for route in &routes[1..12] {
            split
                .active_mut()
                .navigate(scope.clone(), route.clone(), None);
        }
        split.open_in_split(scope.clone(), routes[12].clone(), DocViewMode::Page);
        split
            .active_mut()
            .navigate(scope.clone(), routes[13].clone(), None);
        split.focus_pane(0);
        split.active_mut().navigate(scope, routes[14].clone(), None);

        assert_eq!(&recent_titles(&store, &split)[..3], ["Z", "L", "Y"]);
    }

    #[test]
    fn recent_tracks_reopened_tabs_in_visit_order() {
        let mut store = DesktopDocStore::seed_showcase("2026-12-02");
        let scope = test_scope(&store);
        let [board, sync, journal] = ["白板", "同步", "日记"]
            .map(|name| DesktopRoute::Doc(store.create_doc(name, DocMode::Page, None, 0)));
        let mut split = SplitLayout::single(scope.clone(), board.clone(), DocViewMode::Page);
        for route in [&sync, &journal, &board, &sync, &journal, &board, &journal] {
            split
                .active_mut()
                .open_tab(scope.clone(), route.clone(), DocViewMode::Page);
        }

        assert_eq!(split.active().tabs.len(), 3);
        assert_eq!(recent_titles(&store, &split), ["日记", "白板", "同步"]);
    }

    #[test]
    fn recent_includes_background_app_tab_splits() {
        let store = DesktopDocStore::seed_showcase("2026-12-02");
        let scope = test_scope(&store);
        let doc = |id: &str| DesktopRoute::Doc(id.to_owned());
        let mut split = SplitLayout::single(scope.clone(), doc("doc-arch"), DocViewMode::Page);
        split.open_in_split(scope.clone(), doc("doc-sync"), DocViewMode::Page);
        split.focus_pane(0);
        split
            .active_mut()
            .open_tab(scope, doc("doc-board"), DocViewMode::Edgeless);
        split.sync_app_tab();

        assert!(!split.is_split());
        let wanted = ["doc-board", "doc-arch", "doc-sync"]
            .map(|id| store.get_doc(id).unwrap().meta.title.clone());
        assert_eq!(recent_titles(&store, &split), wanted);
    }

    fn test_scope(store: &DesktopDocStore) -> Scope {
        Scope::new(
            "local-user",
            "https://app.affine.pro",
            &store.active_workspace().id,
        )
    }

    #[test]
    fn recent_orders_visits_and_revisits_across_panes() {
        for (left, right, expected, after_back) in [
            (
                &["A", "B", "C", "D", "L"][..],
                ["X", "Y"],
                ["Y", "X", "L"],
                None,
            ),
            (
                &["白板", "架构", "同步"][..],
                ["白板", "日记"],
                ["日记", "白板", "同步"],
                Some(["同步", "白板", "日记"]),
            ),
        ] {
            let mut store = DesktopDocStore::seed_showcase("2026-12-02");
            let mut ids = std::collections::HashMap::new();
            for (index, name) in left.iter().chain(&right).copied().enumerate() {
                ids.entry(name)
                    .or_insert_with(|| store.create_doc(name, DocMode::Page, None, index as i64));
            }
            let scope = Scope::new(
                "local-user",
                "https://app.affine.pro",
                &store.active_workspace().id,
            );
            let route = |name: &str| DesktopRoute::Doc(ids[name].clone());
            let mut split = SplitLayout::single(scope.clone(), route(left[0]), DocViewMode::Page);
            for name in &left[1..] {
                split
                    .active_mut()
                    .navigate(scope.clone(), route(name), None);
            }
            split.open_in_split(scope.clone(), route(right[0]), DocViewMode::Page);
            split.active_mut().navigate(scope, route(right[1]), None);

            assert_eq!(recent_titles(&store, &split), expected);
            if let Some(expected) = after_back {
                assert!(split.active_mut().go_back());
                split.focus_pane(0);
                assert_eq!(recent_titles(&store, &split), expected);
                split.focus_pane(1);
                assert!(split.active_mut().go_forward());
                split.focus_pane(0);
                assert_eq!(recent_titles(&store, &split), ["同步", "日记", "白板"]);
            }
        }
    }
}
