//! Multi-tab workbench panes, side-by-side Split View, and per-pane independent
//! navigation history (`Alt/Cmd+[` and `Alt/Cmd+]`) backed by `affine_client::NavHistory`.

use std::collections::{BTreeMap, BTreeSet};

use affine_client::{DirectKind, NavEntry, NavHistory, NavTarget, Origin, Scope};
use blocksuite_editor::{block_flow::BlockFlow, edgeless::EdgelessCanvasState};

/// Unique identifier for a workbench pane.
pub type PaneId = u64;

/// Viewing mode for a document inside a pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DocViewMode {
    #[default]
    Page,
    Edgeless,
}

impl DocViewMode {
    pub const fn toggle(self) -> Self {
        match self {
            Self::Page => Self::Edgeless,
            Self::Edgeless => Self::Page,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Page => "Page",
            Self::Edgeless => "Edgeless",
        }
    }
}

/// Destination shown inside a desktop workbench tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesktopRoute {
    Doc(String),
    AllDocs,
    Favorites,
    Journals,
    Folder(String),
    Collection(String),
    Tag(String),
    Trash,
}

impl DesktopRoute {
    pub fn doc_id(&self) -> Option<&str> {
        match self {
            Self::Doc(id) => Some(id.as_str()),
            _ => None,
        }
    }

    pub fn to_nav_target(&self) -> NavTarget {
        match self {
            Self::Doc(id) => NavTarget::Doc(id.clone()),
            Self::AllDocs => NavTarget::AllDocs,
            Self::Favorites => NavTarget::Home,
            Self::Journals => NavTarget::Journals,
            Self::Folder(id) => NavTarget::Folder(id.clone()),
            Self::Collection(id) => NavTarget::Collection(id.clone()),
            Self::Tag(tag) => NavTarget::Tag(tag.clone()),
            Self::Trash => NavTarget::Trash,
        }
    }

    pub fn from_nav_target(target: &NavTarget) -> Self {
        match target {
            NavTarget::Doc(id) => Self::Doc(id.clone()),
            NavTarget::AllDocs => Self::AllDocs,
            NavTarget::Home | NavTarget::Search | NavTarget::Settings => Self::Favorites,
            NavTarget::Journals => Self::Journals,
            NavTarget::Folder(id) => Self::Folder(id.clone()),
            NavTarget::Collection(id) => Self::Collection(id.clone()),
            NavTarget::Tag(tag) => Self::Tag(tag.clone()),
            NavTarget::Trash => Self::Trash,
        }
    }
}

/// One open tab inside a [`PaneState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabItem {
    pub id: u64,
    pub route: DesktopRoute,
    pub mode: DocViewMode,
}

/// State of a single workbench pane (independent tabs, history stack, scroll, and canvas camera).
pub struct PaneState {
    pub id: PaneId,
    pub tabs: Vec<TabItem>,
    pub active_tab: usize,
    pub history: NavHistory,
    pub scroll_y: f32,
    pub block_flow: BlockFlow,
    pub edgeless: EdgelessCanvasState,
    next_tab_id: u64,
    inactive_history: BTreeMap<u64, NavHistory>,
}

impl PaneState {
    pub fn new(id: PaneId, scope: Scope, initial_route: DesktopRoute, mode: DocViewMode) -> Self {
        let mut history = NavHistory::default();
        history.push(
            scope,
            initial_route.to_nav_target(),
            Origin::Direct(DirectKind::Home),
            None,
        );
        Self {
            id,
            tabs: vec![TabItem {
                id: 1,
                route: initial_route,
                mode,
            }],
            active_tab: 0,
            history,
            scroll_y: 0.0,
            block_flow: BlockFlow::new(),
            edgeless: EdgelessCanvasState::new(),
            next_tab_id: 2,
            inactive_history: BTreeMap::new(),
        }
    }

    pub fn active_tab(&self) -> &TabItem {
        &self.tabs[self.active_tab]
    }

    pub fn active_tab_mut(&mut self) -> &mut TabItem {
        &mut self.tabs[self.active_tab]
    }

    pub fn active_route(&self) -> &DesktopRoute {
        &self.active_tab().route
    }

    pub fn active_mode(&self) -> DocViewMode {
        self.active_tab().mode
    }

    pub fn set_mode(&mut self, mode: DocViewMode) {
        self.active_tab_mut().mode = mode;
        if mode == DocViewMode::Edgeless {
            self.edgeless.camera_initialized = false;
        }
    }

    /// Navigate the active tab to `route`, pushing onto this pane's independent `NavHistory`.
    pub fn navigate(&mut self, scope: Scope, route: DesktopRoute, mode: Option<DocViewMode>) {
        if self.active_tab().route == route && mode.is_none_or(|m| m == self.active_tab().mode) {
            return;
        }
        let target = route.to_nav_target();
        self.active_tab_mut().route = route;
        if let Some(m) = mode {
            self.active_tab_mut().mode = m;
        }
        self.scroll_y = 0.0;
        self.edgeless.camera_initialized = false;
        self.history
            .push(scope, target, Origin::Direct(DirectKind::AllDocs), None);
    }

    /// Open `route` in a new tab (or focus an existing tab with the same route & mode).
    pub fn open_tab(&mut self, scope: Scope, route: DesktopRoute, mode: DocViewMode) {
        if let Some(pos) = self
            .tabs
            .iter()
            .position(|t| t.route == route && t.mode == mode)
        {
            let already_active = self.active_tab == pos;
            self.select_tab(pos);
            let target = route.to_nav_target();
            if self
                .history
                .current()
                .is_none_or(|entry| entry.target != target)
            {
                self.history
                    .push(scope, target, Origin::Direct(DirectKind::AllDocs), None);
            } else if already_active {
                self.history.touch_current_visit();
            }
            return;
        }
        self.push_tab(scope, route, mode);
    }

    pub(crate) fn push_tab(&mut self, scope: Scope, route: DesktopRoute, mode: DocViewMode) {
        let tab_id = self.next_tab_id;
        self.next_tab_id += 1;
        let target = route.to_nav_target();
        self.tabs.push(TabItem {
            id: tab_id,
            route,
            mode,
        });
        self.select_tab(self.tabs.len() - 1);
        self.history
            .push(scope, target, Origin::Direct(DirectKind::AllDocs), None);
    }

    pub fn select_tab(&mut self, idx: usize) {
        if idx < self.tabs.len() && idx != self.active_tab {
            let history = self
                .inactive_history
                .remove(&self.tabs[idx].id)
                .unwrap_or_default();
            let old_history = std::mem::replace(&mut self.history, history);
            self.inactive_history
                .insert(self.active_tab().id, old_history);
            self.active_tab = idx;
            self.history.touch_current_visit();
            self.scroll_y = 0.0;
            self.edgeless.camera_initialized = false;
        }
    }

    pub(crate) fn history_entries(&self) -> impl Iterator<Item = &NavEntry> {
        self.history
            .entries()
            .iter()
            .chain(self.inactive_history.values().flat_map(NavHistory::entries))
    }

    /// Close tab at `idx`; keeps at least one tab open (returns `true` if closed).
    pub fn close_tab(&mut self, idx: usize) -> bool {
        if self.tabs.len() <= 1 || idx >= self.tabs.len() {
            return false;
        }
        if idx == self.active_tab {
            self.select_tab(if idx + 1 < self.tabs.len() {
                idx + 1
            } else {
                idx - 1
            });
        }
        let closed = self.tabs.remove(idx);
        self.inactive_history.remove(&closed.id);
        if idx < self.active_tab {
            self.active_tab -= 1;
        }
        true
    }

    pub fn can_go_back(&self) -> bool {
        self.history.can_back()
    }

    pub fn can_go_forward(&self) -> bool {
        self.history.can_forward()
    }

    /// Step backward in this pane's independent history (`Alt/Cmd+[`).
    pub fn go_back(&mut self) -> bool {
        let Some(entry) = self.history.back().cloned() else {
            return false;
        };
        self.active_tab_mut().route = DesktopRoute::from_nav_target(&entry.target);
        self.scroll_y = 0.0;
        self.edgeless.camera_initialized = false;
        true
    }

    /// Step forward in this pane's independent history (`Alt/Cmd+]`).
    pub fn go_forward(&mut self) -> bool {
        let Some(entry) = self.history.forward().cloned() else {
            return false;
        };
        self.active_tab_mut().route = DesktopRoute::from_nav_target(&entry.target);
        self.scroll_y = 0.0;
        self.edgeless.camera_initialized = false;
        true
    }
}

/// Workbench split layout managing 1..=3 horizontal panes.
pub struct SplitLayout {
    pub panes: Vec<PaneState>,
    pub active_pane: usize,
    /// Relative width ratio of the first pane in 2-pane horizontal split (`0.25..=0.75`).
    pub split_ratio: f32,
    next_pane_id: PaneId,
    three_pane_dividers: [f32; 2],
    app_tab_owner: u64,
    app_tab_splits: BTreeMap<u64, AppTabSplit>,
}

struct AppTabSplit {
    panes: Vec<PaneState>,
    active: usize,
    split_ratio: f32,
    dividers: [f32; 2],
}

impl SplitLayout {
    pub const MIN_RATIO: f32 = 0.25;
    pub const MAX_RATIO: f32 = 0.75;
    pub const MAX_PANES: usize = 3;

    pub fn single(scope: Scope, initial_route: DesktopRoute, mode: DocViewMode) -> Self {
        Self {
            panes: vec![PaneState::new(1, scope, initial_route, mode)],
            active_pane: 0,
            split_ratio: 0.5,
            next_pane_id: 2,
            three_pane_dividers: [1.0 / 3.0, 2.0 / 3.0],
            app_tab_owner: 1,
            app_tab_splits: BTreeMap::new(),
        }
    }

    pub fn is_split(&self) -> bool {
        self.panes.len() > 1
    }

    pub fn active(&self) -> &PaneState {
        &self.panes[self.active_pane]
    }

    pub fn active_mut(&mut self) -> &mut PaneState {
        &mut self.panes[self.active_pane]
    }

    pub fn focus_pane(&mut self, idx: usize) {
        if idx < self.panes.len() && idx != self.active_pane {
            self.active_pane = idx;
            self.panes[idx].history.touch_current_visit();
        }
    }

    pub(crate) fn history_entries(&self) -> impl Iterator<Item = &NavEntry> {
        self.panes
            .iter()
            .chain(self.app_tab_splits.values().flat_map(|split| &split.panes))
            .flat_map(PaneState::history_entries)
    }

    pub(crate) fn retain_doc_routes(&mut self, scope: &Scope, openable: impl Fn(&str) -> bool) {
        for pane in self.panes.iter_mut().chain(
            self.app_tab_splits
                .values_mut()
                .flat_map(|split| &mut split.panes),
        ) {
            for history in
                std::iter::once(&mut pane.history).chain(pane.inactive_history.values_mut())
            {
                let invalid: BTreeSet<_> = history
                    .entries()
                    .iter()
                    .filter_map(|entry| {
                        entry
                            .target
                            .doc_id()
                            .filter(|id| !openable(id))
                            .map(ToOwned::to_owned)
                    })
                    .collect();
                for id in invalid {
                    history.remove_target(scope, &NavTarget::Doc(id));
                }
            }
            let active_removed = pane.active_route().doc_id().is_some_and(|id| !openable(id));
            for tab in &mut pane.tabs {
                if tab.route.doc_id().is_some_and(|id| !openable(id)) {
                    tab.route = DesktopRoute::AllDocs;
                    tab.mode = DocViewMode::Page;
                    if let Some(history) = pane.inactive_history.get_mut(&tab.id)
                        && history
                            .current()
                            .is_none_or(|entry| entry.target != NavTarget::AllDocs)
                    {
                        history.push(
                            scope.clone(),
                            NavTarget::AllDocs,
                            Origin::Direct(DirectKind::AllDocs),
                            None,
                        );
                    }
                }
            }
            if active_removed {
                if pane
                    .history
                    .current()
                    .is_none_or(|entry| entry.target != NavTarget::AllDocs)
                {
                    pane.history.push(
                        scope.clone(),
                        NavTarget::AllDocs,
                        Origin::Direct(DirectKind::AllDocs),
                        None,
                    );
                }
                pane.scroll_y = 0.0;
                pane.edgeless.camera_initialized = false;
            }
        }
    }

    pub fn set_split_ratio(&mut self, ratio: f32) {
        self.split_ratio = ratio.clamp(Self::MIN_RATIO, Self::MAX_RATIO);
    }

    pub(crate) fn sync_app_tab(&mut self) {
        let active_tab_id = self.panes[0].active_tab().id;
        if active_tab_id != self.app_tab_owner {
            let previous = self.app_tab_owner;
            let panes = self.panes.split_off(1);
            if !panes.is_empty() && self.panes[0].tabs.iter().any(|tab| tab.id == previous) {
                self.app_tab_splits.insert(
                    previous,
                    AppTabSplit {
                        panes,
                        active: self.active_pane,
                        split_ratio: self.split_ratio,
                        dividers: self.three_pane_dividers,
                    },
                );
            }
            if let Some(tab) = self.app_tab_splits.remove(&active_tab_id) {
                self.panes.extend(tab.panes);
                self.active_pane = tab.active;
                self.split_ratio = tab.split_ratio;
                self.three_pane_dividers = tab.dividers;
            } else {
                self.active_pane = 0;
                self.split_ratio = 0.5;
                self.three_pane_dividers = [1.0 / 3.0, 2.0 / 3.0];
            }
            self.app_tab_owner = active_tab_id;
        }
        self.app_tab_splits
            .retain(|id, _| self.panes[0].tabs.iter().any(|tab| tab.id == *id));
    }

    pub(crate) fn app_tab_split_panes(&self, tab_id: u64) -> &[PaneState] {
        if tab_id == self.app_tab_owner {
            &self.panes[1..]
        } else {
            self.app_tab_splits
                .get(&tab_id)
                .map_or(&[], |tab| tab.panes.as_slice())
        }
    }

    pub(crate) fn mounted_pane_ids(&self) -> Vec<PaneId> {
        self.panes
            .iter()
            .chain(self.app_tab_splits.values().flat_map(|tab| &tab.panes))
            .map(|pane| pane.id)
            .collect()
    }

    pub(crate) fn pane_fractions(&self) -> [f32; 3] {
        match self.panes.len() {
            1 => [1.0, 0.0, 0.0],
            2 => [self.split_ratio, 1.0 - self.split_ratio, 0.0],
            _ => {
                let [first, second] = self.three_pane_dividers;
                [first, second - first, 1.0 - second]
            }
        }
    }

    pub(crate) fn move_three_pane_divider(&mut self, divider: usize, ratio: f32) {
        let [first, second] = self.three_pane_dividers;
        let minimum = Self::MIN_RATIO;
        self.three_pane_dividers[divider] = if divider == 0 {
            ratio.clamp(minimum, second - minimum)
        } else {
            ratio.clamp(first + minimum, 1.0 - minimum)
        };
    }

    /// Open `route` in a side-by-side split pane (creating one if currently single-pane,
    /// or reusing the rightmost split pane when already at `MAX_PANES`).
    pub fn open_in_split(&mut self, scope: Scope, route: DesktopRoute, mode: DocViewMode) -> usize {
        if self.panes.len() < Self::MAX_PANES {
            let pane_id = self.next_pane_id;
            self.next_pane_id += 1;
            self.panes.push(PaneState::new(pane_id, scope, route, mode));
            self.active_pane = self.panes.len() - 1;
            self.active_pane
        } else {
            let last = self.panes.len() - 1;
            self.panes[last].navigate(scope, route, Some(mode));
            self.active_pane = last;
            last
        }
    }

    /// Split the currently active document side-by-side in the opposite mode (`Page` <-> `Edgeless`).
    pub fn split_active_doc_opposite_mode(&mut self, scope: Scope) -> bool {
        let route = self.active().active_route().clone();
        let opposite = self.active().active_mode().toggle();
        self.open_in_split(scope, route, opposite);
        true
    }

    /// Close pane at `idx`; never closes the final remaining pane.
    pub fn close_pane(&mut self, idx: usize) -> bool {
        if self.panes.len() <= 1 || idx >= self.panes.len() {
            return false;
        }
        let widths = self.pane_fractions();
        let mut closed = self.panes.remove(idx);
        if idx == 0 {
            let pane = &mut self.panes[0];
            closed.active_tab_mut().route = pane.active_route().clone();
            closed.active_tab_mut().mode = pane.active_mode();
            pane.tabs = closed.tabs;
            pane.active_tab = closed.active_tab;
            pane.inactive_history = closed.inactive_history;
            pane.next_tab_id = closed.next_tab_id;
        }
        if idx < self.active_pane || self.active_pane == self.panes.len() {
            self.active_pane -= 1;
        }
        if self.panes.len() == 2 {
            let first = widths[usize::from(idx == 0)];
            self.set_split_ratio(first / (1.0 - widths[idx]));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_scope() -> Scope {
        Scope::new("u-1", "https://app.affine.pro", "ws-1")
    }

    #[test]
    fn app_tabs_keep_independent_history_and_split_panes() {
        let mut layout =
            SplitLayout::single(test_scope(), DesktopRoute::AllDocs, DocViewMode::Page);
        layout
            .active_mut()
            .navigate(test_scope(), DesktopRoute::Journals, None);
        layout.open_in_split(test_scope(), DesktopRoute::Favorites, DocViewMode::Page);
        let right = layout.active().id;

        layout.panes[0].push_tab(test_scope(), DesktopRoute::Trash, DocViewMode::Page);
        layout.sync_app_tab();
        assert_eq!(layout.panes.len(), 1);
        assert!(!layout.active().can_go_back());

        layout.panes[0].select_tab(0);
        layout.sync_app_tab();
        assert_eq!(layout.active().id, right);
        assert!(layout.panes[0].go_back());
        assert_eq!(layout.panes[0].active_route(), &DesktopRoute::AllDocs);
        assert!(layout.close_pane(0));
        assert_eq!(layout.active().tabs.len(), 2);
        assert_eq!(layout.active().active_route(), &DesktopRoute::Favorites);
    }

    #[test]
    fn three_pane_dividers_move_only_the_adjacent_panes_and_keep_focus_on_close() {
        let mut layout =
            SplitLayout::single(test_scope(), DesktopRoute::AllDocs, DocViewMode::Page);
        layout.open_in_split(test_scope(), DesktopRoute::Journals, DocViewMode::Page);
        layout.open_in_split(test_scope(), DesktopRoute::Favorites, DocViewMode::Page);
        let [first, _, third] = layout.pane_fractions();
        layout.move_three_pane_divider(0, 0.35);
        let [new_first, _, new_third] = layout.pane_fractions();
        assert_eq!(new_first, 0.35);
        assert_eq!(new_third, third);
        layout.move_three_pane_divider(1, 0.73);
        let [still_first, second, new_third] = layout.pane_fractions();
        assert_ne!(still_first, first);
        assert_eq!(still_first, new_first);
        assert!((second - 0.38).abs() < 1e-6);
        assert!((new_third - 0.27).abs() < 1e-6);

        layout.focus_pane(1);
        let focused = layout.active().id;
        assert!(layout.close_pane(0));
        assert_eq!(layout.active().id, focused);
    }

    #[test]
    fn split_view_independent_pane_history_and_opposite_mode_split() {
        let mut layout = SplitLayout::single(
            test_scope(),
            DesktopRoute::Doc("doc-arch".into()),
            DocViewMode::Page,
        );
        assert!(!layout.is_split());

        // Split same doc into right pane in Edgeless mode.
        layout.split_active_doc_opposite_mode(test_scope());
        assert!(layout.is_split());
        assert_eq!(layout.panes.len(), 2);
        assert_eq!(layout.panes[0].active_mode(), DocViewMode::Page);
        assert_eq!(layout.panes[1].active_mode(), DocViewMode::Edgeless);
        assert_eq!(
            layout.panes[0].active_route(),
            layout.panes[1].active_route()
        );

        // Navigate pane 0 independently and verify pane 1 history is untouched.
        layout.panes[0].navigate(test_scope(), DesktopRoute::Doc("doc-sync".into()), None);
        assert_eq!(
            layout.panes[0].active_route(),
            &DesktopRoute::Doc("doc-sync".into())
        );
        assert!(layout.panes[0].can_go_back());
        assert!(!layout.panes[1].can_go_back());

        // Back / Forward on pane 0.
        assert!(layout.panes[0].go_back());
        assert_eq!(
            layout.panes[0].active_route(),
            &DesktopRoute::Doc("doc-arch".into())
        );
        assert!(layout.panes[0].can_go_forward());
        assert!(layout.panes[0].go_forward());
        assert_eq!(
            layout.panes[0].active_route(),
            &DesktopRoute::Doc("doc-sync".into())
        );

        // Ratio clamp and closing split pane.
        layout.set_split_ratio(0.95);
        assert!((layout.split_ratio - SplitLayout::MAX_RATIO).abs() < 1e-6);
        assert!(layout.close_pane(1));
        assert!(!layout.is_split());
        assert!(!layout.close_pane(0));
    }
}
