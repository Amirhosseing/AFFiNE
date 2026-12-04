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
    Journals,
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
            Self::Journals => NavTarget::Journals,
            Self::Collection(id) => NavTarget::Collection(id.clone()),
            Self::Tag(tag) => NavTarget::Tag(tag.clone()),
            Self::Trash => NavTarget::Trash,
        }
    }

    /// The workbench has no page for home, search, settings, or a folder: they show All Docs.
    pub fn from_nav_target(target: &NavTarget) -> Self {
        match target {
            NavTarget::Doc(id) => Self::Doc(id.clone()),
            NavTarget::AllDocs
            | NavTarget::Home
            | NavTarget::Search
            | NavTarget::Settings
            | NavTarget::Folder(_) => Self::AllDocs,
            NavTarget::Journals => Self::Journals,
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
    /// Pinned tabs come before the other tabs.
    pub pinned: bool,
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
    inactive_history: BTreeMap<u64, (NavHistory, BTreeMap<u64, DocViewMode>)>,
    active_history_modes: BTreeMap<u64, DocViewMode>,
}

impl PaneState {
    pub fn new(id: PaneId, scope: Scope, initial_route: DesktopRoute, mode: DocViewMode) -> Self {
        let mut history = NavHistory::default();
        let (target, origin) = (
            initial_route.to_nav_target(),
            Origin::Direct(DirectKind::Home),
        );
        let seq = history.push(scope, target, origin, None);
        let tab = TabItem {
            id: 1,
            route: initial_route,
            mode,
            pinned: false,
        };
        Self {
            id,
            tabs: vec![tab],
            active_tab: 0,
            history,
            scroll_y: 0.0,
            block_flow: BlockFlow::new(),
            edgeless: EdgelessCanvasState::new(),
            next_tab_id: 2,
            inactive_history: BTreeMap::new(),
            active_history_modes: BTreeMap::from([(seq, mode)]),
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

    fn reset_viewport(&mut self) {
        self.scroll_y = 0.0;
        self.edgeless.camera_initialized = false;
    }

    pub fn set_mode(&mut self, mode: DocViewMode) {
        self.active_tab_mut().mode = mode;
        if let Some(seq) = self.history.current().map(|entry| entry.seq) {
            self.active_history_modes.insert(seq, mode);
        }
        if mode == DocViewMode::Edgeless {
            self.edgeless.camera_initialized = false;
        }
    }

    fn record_history(&mut self, scope: Scope, target: NavTarget, mode: DocViewMode) {
        let seq = self
            .history
            .push(scope, target, Origin::Direct(DirectKind::AllDocs), None);
        self.active_history_modes.insert(seq, mode);
        let history = &self.history;
        self.active_history_modes
            .retain(|s, _| history.entry_by_seq(*s).is_some());
    }

    /// Navigate the active tab to `route`, pushing onto this pane's independent `NavHistory`.
    pub fn navigate(&mut self, scope: Scope, route: DesktopRoute, mode: Option<DocViewMode>) {
        if self.active_tab().route == route && mode.is_none_or(|m| m == self.active_tab().mode) {
            return;
        }
        let target = route.to_nav_target();
        let active_mode = mode.unwrap_or_else(|| self.active_tab().mode);
        let tab = self.active_tab_mut();
        (tab.route, tab.mode) = (route, active_mode);
        self.reset_viewport();
        self.record_history(scope, target, active_mode);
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
                self.active_tab_mut().mode = mode;
                self.record_history(scope, target, mode);
            } else if already_active {
                self.history.touch_current_visit();
            }
            return;
        }
        self.push_tab(scope, route, mode);
    }

    pub(crate) fn push_tab(&mut self, scope: Scope, route: DesktopRoute, mode: DocViewMode) {
        self.add_tab(scope, route, mode, false, true);
    }

    pub(crate) fn push_background_tab(
        &mut self,
        scope: Scope,
        route: DesktopRoute,
        mode: DocViewMode,
    ) -> u64 {
        self.add_tab(scope, route, mode, false, false)
    }

    /// Add a tab at the end of its pinned or unpinned group and return its ID.
    fn add_tab(
        &mut self,
        scope: Scope,
        route: DesktopRoute,
        mode: DocViewMode,
        pinned: bool,
        select: bool,
    ) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let index = if pinned {
            self.pinned_count()
        } else {
            self.tabs.len()
        };
        let target = route.to_nav_target();
        self.tabs.insert(
            index,
            TabItem {
                id,
                route,
                mode,
                pinned,
            },
        );
        if index <= self.active_tab {
            self.active_tab += 1;
        }
        if select {
            self.select_tab(index);
            self.record_history(scope, target, mode);
        } else {
            let mut history = NavHistory::default();
            let seq = history.push(scope, target, Origin::Direct(DirectKind::AllDocs), None);
            self.inactive_history
                .insert(id, (history, BTreeMap::from([(seq, mode)])));
        }
        id
    }

    fn pinned_count(&self) -> usize {
        self.tabs.iter().take_while(|tab| tab.pinned).count()
    }

    /// Pin or unpin the tab at `idx`. The tab moves to the end of the pinned tabs, which is
    /// also the start of the unpinned tabs.
    pub fn set_tab_pinned(&mut self, idx: usize, pinned: bool) {
        if self.tabs.get(idx).is_none_or(|tab| tab.pinned == pinned) {
            return;
        }
        let active = self.active_tab().id;
        let mut tab = self.tabs.remove(idx);
        tab.pinned = pinned;
        let index = self.pinned_count();
        self.tabs.insert(index, tab);
        self.active_tab = self.tab_index(active).unwrap_or(0);
    }

    pub(crate) fn tab_index(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    /// Close every tab except `idx` and the pinned tabs, and select `idx`.
    pub fn close_other_tabs(&mut self, idx: usize) {
        let Some(keep) = self.tabs.get(idx).map(|tab| tab.id) else {
            return;
        };
        self.select_tab(idx);
        self.tabs.retain(|tab| tab.id == keep || tab.pinned);
        let tabs = &self.tabs;
        self.inactive_history
            .retain(|id, _| tabs.iter().any(|tab| tab.id == *id));
        self.active_tab = self.tab_index(keep).unwrap_or(0);
    }

    pub fn select_tab(&mut self, idx: usize) {
        if idx < self.tabs.len() && idx != self.active_tab {
            let next_id = self.tabs[idx].id;
            let prev_id = self.active_tab().id;
            let (history, modes) = self.inactive_history.remove(&next_id).unwrap_or_default();
            let old = (
                std::mem::replace(&mut self.history, history),
                std::mem::replace(&mut self.active_history_modes, modes),
            );
            self.inactive_history.insert(prev_id, old);
            self.active_tab = idx;
            self.history.touch_current_visit();
            self.reset_viewport();
        }
    }

    pub(crate) fn history_entries(&self) -> impl Iterator<Item = &NavEntry> {
        let inactive = self
            .inactive_history
            .values()
            .flat_map(|(h, _)| h.entries());
        self.history.entries().iter().chain(inactive)
    }

    /// Close tab at `idx`; keeps at least one tab open (returns `true` if closed).
    pub fn close_tab(&mut self, idx: usize) -> bool {
        if self.tabs.len() <= 1 || idx >= self.tabs.len() {
            return false;
        }
        if idx == self.active_tab {
            let next = if idx + 1 < self.tabs.len() {
                idx + 1
            } else {
                idx - 1
            };
            self.select_tab(next);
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

    fn step_history(&mut self, forward: bool) -> bool {
        let entry = if forward {
            self.history.forward()
        } else {
            self.history.back()
        };
        let Some(entry) = entry.cloned() else {
            return false;
        };
        let mode = self.active_history_modes.get(&entry.seq).copied();
        let tab = self.active_tab_mut();
        tab.route = DesktopRoute::from_nav_target(&entry.target);
        if let Some(mode) = mode {
            tab.mode = mode;
        }
        self.reset_viewport();
        true
    }

    /// Step backward in this pane's independent history (`Alt/Cmd+[`).
    pub fn go_back(&mut self) -> bool {
        self.step_history(false)
    }

    /// Step forward in this pane's independent history (`Alt/Cmd+]`).
    pub fn go_forward(&mut self) -> bool {
        self.step_history(true)
    }
}

/// Workbench split layout managing 1..=3 horizontal panes.
pub struct SplitLayout {
    pub panes: Vec<PaneState>,
    pub active_pane: usize,
    /// Relative width ratio of the first pane in 2-pane horizontal split (`0.25..=0.75`).
    pub split_ratio: f32,
    /// The shell has read the local tab layouts before applying any startup route.
    pub(crate) local_tabs_loaded: bool,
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

impl AppTabSplit {
    fn new(panes: Vec<PaneState>, split_ratio: f32, dividers: [f32; 2]) -> Self {
        Self {
            panes,
            active: 0,
            split_ratio,
            dividers,
        }
    }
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
            local_tabs_loaded: false,
            next_pane_id: 2,
            three_pane_dividers: [1.0 / 3.0, 2.0 / 3.0],
            app_tab_owner: 1,
            app_tab_splits: BTreeMap::new(),
        }
    }

    /// A layout of app tabs, each with its pin state and its views. Pinned tabs come first.
    /// Returns `None` without a tab or for a tab without a view.
    pub(crate) fn from_tabs(
        scope: Scope,
        tabs: Vec<(bool, Vec<(DesktopRoute, DocViewMode)>)>,
        active_tab: usize,
        active_pane: usize,
    ) -> Option<Self> {
        let (pinned, unpinned): (Vec<_>, Vec<_>) = tabs.into_iter().partition(|tab| tab.0);
        let mut tabs = pinned.into_iter().chain(unpinned);
        let (pinned, mut views) = tabs.next()?;
        let (route, mode) = views.first().cloned()?;
        views.remove(0);
        let mut layout = Self::single(scope.clone(), route, mode);
        layout.panes[0].tabs[0].pinned = pinned;
        let mut splits = vec![(layout.panes[0].tabs[0].id, views)];
        for (pinned, mut views) in tabs {
            let (route, mode) = views.first().cloned()?;
            views.remove(0);
            let id = layout.panes[0].add_tab(scope.clone(), route, mode, pinned, false);
            splits.push((id, views));
        }
        for (id, views) in splits {
            let panes: Vec<_> = views
                .into_iter()
                .take(Self::MAX_PANES - 1)
                .map(|(route, mode)| layout.new_pane(scope.clone(), route, mode))
                .collect();
            if !panes.is_empty() {
                layout
                    .app_tab_splits
                    .insert(id, AppTabSplit::new(panes, 0.5, [1.0 / 3.0, 2.0 / 3.0]));
            }
        }
        let owner = layout.panes[0].tabs[0].id;
        if let Some(split) = layout.app_tab_splits.remove(&owner) {
            layout.panes.extend(split.panes);
        }
        let last = layout.panes[0].tabs.len() - 1;
        layout.panes[0].select_tab(active_tab.min(last));
        layout.sync_app_tab();
        layout.focus_pane(active_pane);
        Some(layout)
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
            for (history, modes) in
                std::iter::once((&mut pane.history, &mut pane.active_history_modes))
                    .chain(pane.inactive_history.values_mut().map(|(h, m)| (h, m)))
            {
                let invalid: BTreeSet<_> = history
                    .entries()
                    .iter()
                    .filter_map(|e| {
                        e.target
                            .doc_id()
                            .filter(|id| !openable(id))
                            .map(str::to_owned)
                    })
                    .collect();
                for id in invalid {
                    history.remove_target(scope, &NavTarget::Doc(id));
                }
                modes.retain(|seq, _| history.entry_by_seq(*seq).is_some());
            }
            let active_removed = pane.active_route().doc_id().is_some_and(|id| !openable(id));
            let ensure_all_docs =
                |history: &mut NavHistory, modes: &mut BTreeMap<u64, DocViewMode>| {
                    if history
                        .current()
                        .is_none_or(|entry| entry.target != NavTarget::AllDocs)
                    {
                        let target = NavTarget::AllDocs;
                        let origin = Origin::Direct(DirectKind::AllDocs);
                        let seq = history.push(scope.clone(), target, origin, None);
                        modes.insert(seq, DocViewMode::Page);
                    }
                };
            for tab in &mut pane.tabs {
                if tab.route.doc_id().is_some_and(|id| !openable(id)) {
                    (tab.route, tab.mode) = (DesktopRoute::AllDocs, DocViewMode::Page);
                    if let Some((history, modes)) = pane.inactive_history.get_mut(&tab.id) {
                        ensure_all_docs(history, modes);
                    }
                }
            }
            if active_removed {
                ensure_all_docs(&mut pane.history, &mut pane.active_history_modes);
                pane.reset_viewport();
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
                (self.active_pane, self.split_ratio, self.three_pane_dividers) =
                    (0, 0.5, [1.0 / 3.0, 2.0 / 3.0]);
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

    /// Show view `view` of app tab `tab_id`: select the tab and focus that pane.
    pub(crate) fn activate_app_tab_view(&mut self, tab_id: u64, view: usize) -> bool {
        let Some(index) = self.panes[0].tab_index(tab_id) else {
            return false;
        };
        self.panes[0].select_tab(index);
        self.sync_app_tab();
        self.focus_pane(view);
        true
    }

    pub(crate) fn close_app_tab(&mut self, tab_id: u64) -> bool {
        let closed = self.panes[0]
            .tab_index(tab_id)
            .is_some_and(|index| self.panes[0].close_tab(index));
        self.sync_app_tab();
        closed
    }

    /// Close the unpinned app tabs other than `tab_id` and select it.
    pub(crate) fn close_other_app_tabs(&mut self, tab_id: u64) {
        if let Some(index) = self.panes[0].tab_index(tab_id) {
            self.panes[0].close_other_tabs(index);
            self.sync_app_tab();
        }
    }

    pub(crate) fn set_app_tab_pinned(&mut self, tab_id: u64, pinned: bool) {
        if let Some(index) = self.panes[0].tab_index(tab_id) {
            self.panes[0].set_tab_pinned(index, pinned);
        }
    }

    fn new_pane(&mut self, scope: Scope, route: DesktopRoute, mode: DocViewMode) -> PaneState {
        let id = self.next_pane_id;
        self.next_pane_id += 1;
        PaneState::new(id, scope, route, mode)
    }

    /// Open All Docs beside the single view of app tab `tab_id` and keep the focus where it is.
    pub(crate) fn open_all_docs_beside_app_tab(&mut self, scope: Scope, tab_id: u64) -> bool {
        if self.panes[0].tab_index(tab_id).is_none() || !self.app_tab_split_panes(tab_id).is_empty()
        {
            return false;
        }
        let pane = self.new_pane(scope, DesktopRoute::AllDocs, DocViewMode::Page);
        if tab_id == self.app_tab_owner {
            self.panes.push(pane);
        } else {
            let split = AppTabSplit::new(vec![pane], 0.5, [1.0 / 3.0, 2.0 / 3.0]);
            self.app_tab_splits.insert(tab_id, split);
        }
        true
    }

    /// Move view `view` of app tab `tab_id` to a new tab with the same pin state, and select it.
    pub(crate) fn separate_app_tab_view(&mut self, scope: Scope, tab_id: u64, view: usize) -> bool {
        let Some(index) = self.panes[0].tab_index(tab_id) else {
            return false;
        };
        let pinned = self.panes[0].tabs[index].pinned;
        self.panes[0].select_tab(index);
        self.sync_app_tab();
        let Some(pane) = self.panes.get(view).filter(|_| self.is_split()) else {
            return false;
        };
        let (route, mode) = (pane.active_route().clone(), pane.active_mode());
        self.close_pane(view);
        self.panes[0].add_tab(scope, route, mode, pinned, true);
        self.sync_app_tab();
        true
    }

    /// Add an unpinned copy of app tab `tab_id` and its views at the end, without selecting it.
    pub(crate) fn duplicate_app_tab(&mut self, scope: Scope, tab_id: u64) -> bool {
        let Some(tab) = self.panes[0]
            .tab_index(tab_id)
            .map(|index| self.panes[0].tabs[index].clone())
        else {
            return false;
        };
        let views: Vec<_> = self
            .app_tab_split_panes(tab_id)
            .iter()
            .map(|pane| (pane.active_route().clone(), pane.active_mode()))
            .collect();
        let (split_ratio, dividers) = match self.app_tab_splits.get(&tab_id) {
            Some(split) => (split.split_ratio, split.dividers),
            None => (self.split_ratio, self.three_pane_dividers),
        };
        let id = self.panes[0].add_tab(scope.clone(), tab.route, tab.mode, false, false);
        if !views.is_empty() {
            let panes = views
                .into_iter()
                .map(|(route, mode)| self.new_pane(scope.clone(), route, mode))
                .collect();
            let split = AppTabSplit::new(panes, split_ratio, dividers);
            self.app_tab_splits.insert(id, split);
        }
        true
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
            let pane = self.new_pane(scope, route, mode);
            self.panes.push(pane);
            self.active_pane = self.panes.len() - 1;
        } else {
            let last = self.panes.len() - 1;
            self.panes[last].navigate(scope, route, Some(mode));
            self.active_pane = last;
        }
        self.active_pane
    }

    pub(crate) fn replace_active_split(
        &mut self,
        scope: Scope,
        route: DesktopRoute,
        mode: DocViewMode,
    ) {
        self.panes.truncate(1);
        (self.active_pane, self.split_ratio, self.three_pane_dividers) =
            (0, 0.5, [1.0 / 3.0, 2.0 / 3.0]);
        self.panes[0].navigate(scope.clone(), route.clone(), Some(mode));
        self.open_in_split(scope, route, mode.toggle());
    }

    /// Split the currently active document side-by-side in the opposite mode (`Page` <-> `Edgeless`).
    pub fn split_active_doc_opposite_mode(&mut self, scope: Scope) -> bool {
        let (route, opposite) = (
            self.active().active_route().clone(),
            self.active().active_mode().toggle(),
        );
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
        layout.open_in_split(
            test_scope(),
            DesktopRoute::Collection("c".into()),
            DocViewMode::Page,
        );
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
        assert_eq!(
            layout.active().active_route(),
            &DesktopRoute::Collection("c".into())
        );
    }

    #[test]
    fn nav_targets_without_a_workbench_page_fall_back_to_all_docs() {
        for target in [
            NavTarget::Home,
            NavTarget::Search,
            NavTarget::Settings,
            NavTarget::Folder("folder".into()),
        ] {
            assert_eq!(
                DesktopRoute::from_nav_target(&target),
                DesktopRoute::AllDocs
            );
        }
    }

    fn tab_routes(layout: &SplitLayout) -> Vec<(DesktopRoute, bool)> {
        let pane = &layout.panes[0];
        pane.tabs
            .iter()
            .map(|tab| (tab.route.clone(), tab.pinned))
            .collect()
    }

    #[test]
    fn app_tab_pin_close_duplicate_split_and_separate_follow_the_tab_menu() {
        let doc = |id: &str| DesktopRoute::Doc(id.into());
        let mut layout = SplitLayout::single(test_scope(), doc("a"), DocViewMode::Page);
        for id in ["b", "c"] {
            layout.panes[0].push_tab(test_scope(), doc(id), DocViewMode::Page);
        }
        layout.sync_app_tab();
        let ids: Vec<_> = layout.panes[0].tabs.iter().map(|tab| tab.id).collect();

        // Pinning moves the tab to the end of the pinned tabs and keeps the selection.
        layout.set_app_tab_pinned(ids[2], true);
        layout.set_app_tab_pinned(ids[1], true);
        assert_eq!(
            tab_routes(&layout),
            [(doc("c"), true), (doc("b"), true), (doc("a"), false)]
        );
        assert_eq!(layout.panes[0].active_route(), &doc("c"));
        layout.set_app_tab_pinned(ids[2], false);
        assert_eq!(
            tab_routes(&layout),
            [(doc("b"), true), (doc("c"), false), (doc("a"), false)]
        );

        // Open in split view adds All Docs beside an inactive tab without selecting it.
        assert!(layout.open_all_docs_beside_app_tab(test_scope(), ids[0]));
        assert!(!layout.open_all_docs_beside_app_tab(test_scope(), ids[0]));
        assert!(!layout.is_split());
        assert_eq!(layout.app_tab_split_panes(ids[0]).len(), 1);

        // Duplicate copies the views to a new unpinned tab at the end.
        assert!(layout.duplicate_app_tab(test_scope(), ids[0]));
        let copy = layout.panes[0].tabs[3].id;
        assert_eq!(layout.panes[0].tabs[3].route, doc("a"));
        assert_eq!(
            layout.app_tab_split_panes(copy)[0].active_route(),
            &DesktopRoute::AllDocs
        );
        assert_eq!(layout.panes[0].active_route(), &doc("c"));

        // A click on the second view selects the tab and focuses that pane.
        assert!(layout.activate_app_tab_view(ids[0], 1));
        assert_eq!(layout.active_pane, 1);
        assert_eq!(layout.panes[0].active_route(), &doc("a"));

        // Separate moves the first view to a new selected tab and keeps the other view.
        assert!(layout.separate_app_tab_view(test_scope(), ids[0], 0));
        assert_eq!(layout.panes[0].active_route(), &doc("a"));
        assert!(!layout.is_split());
        let source = layout.panes[0].tabs[2].id;
        assert_eq!(source, ids[0]);
        assert_eq!(layout.panes[0].tabs[2].route, DesktopRoute::AllDocs);
        assert!(layout.app_tab_split_panes(source).is_empty());
        assert!(!layout.separate_app_tab_view(test_scope(), source, 1));

        // Close other tabs keeps the pinned tabs and selects the target.
        layout.close_other_app_tabs(copy);
        assert_eq!(tab_routes(&layout), [(doc("b"), true), (doc("a"), false)]);
        assert_eq!(layout.panes[0].active_route(), &doc("a"));
        assert!(layout.is_split());
        assert!(layout.close_app_tab(ids[1]));
        assert!(!layout.close_app_tab(copy));
        assert_eq!(tab_routes(&layout), [(doc("a"), false)]);
    }

    #[test]
    fn three_pane_dividers_move_only_the_adjacent_panes_and_keep_focus_on_close() {
        let mut layout =
            SplitLayout::single(test_scope(), DesktopRoute::AllDocs, DocViewMode::Page);
        layout.open_in_split(test_scope(), DesktopRoute::Journals, DocViewMode::Page);
        layout.open_in_split(
            test_scope(),
            DesktopRoute::Collection("c".into()),
            DocViewMode::Page,
        );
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
    fn pane_history_restores_doc_view_mode_on_back_and_forward() {
        let scope = test_scope();
        let doc_a = DesktopRoute::Doc("doc-a".into());
        let doc_b = DesktopRoute::Doc("doc-b".into());
        let mut pane = PaneState::new(1, scope.clone(), doc_a.clone(), DocViewMode::Page);
        let tab_id = pane.active_tab().id;

        pane.navigate(scope, doc_b.clone(), Some(DocViewMode::Edgeless));
        assert_eq!(pane.active_tab().id, tab_id);
        assert_eq!(pane.active_route(), &doc_b);
        assert_eq!(pane.active_mode(), DocViewMode::Edgeless);

        assert!(pane.go_back());
        assert_eq!(pane.active_tab().id, tab_id);
        assert_eq!(pane.active_route(), &doc_a);
        assert_eq!(pane.active_mode(), DocViewMode::Page);

        assert!(pane.go_forward());
        assert_eq!(pane.active_tab().id, tab_id);
        assert_eq!(pane.active_route(), &doc_b);
        assert_eq!(pane.active_mode(), DocViewMode::Edgeless);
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
