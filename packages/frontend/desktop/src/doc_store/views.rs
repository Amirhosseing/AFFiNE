//! Revision-keyed derived views of the active workspace: ordered document lists, sidebar
//! counts, the sidebar folder tree, and the Quick Search index with its recent results.
//!
//! Every view is built at most once per metadata revision. Ordinary frames that read the same
//! revision reuse the cached views and do no sorting, grouping, or index building.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use affine_client::{FolderForest, FolderForestState, SearchDocument, SearchHit};

use super::{DesktopDocMeta, DesktopDocStore};

/// Most recent distinct Quick Search queries kept per revision.
const SEARCH_RESULT_SLOTS: usize = 16;

/// Deterministic counts of derived work done by a [`DesktopDocStore`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DerivedWork {
    /// Builds of the ordered document lists, counts, and sidebar folder tree.
    pub view_builds: u64,
    /// Builds of the Quick Search document index.
    pub search_index_builds: u64,
    /// Search runs that missed the result cache.
    pub search_runs: u64,
    /// Documents whose outbound link edges were replaced in the link graph.
    pub link_index_updates: u64,
}

/// Folder rows in sidebar order, built once per revision from the sanitized folder forest.
#[derive(Debug, Default)]
pub(crate) struct SidebarFolderTree {
    roots: Vec<String>,
    nodes: HashMap<String, FolderNode>,
}

#[derive(Debug, Default)]
struct FolderNode {
    name: String,
    folders: Vec<String>,
    docs: Vec<String>,
}

impl SidebarFolderTree {
    fn build(forest: Option<&FolderForest>, store: &DesktopDocStore) -> Self {
        let Some(forest) = forest else {
            return Self::default();
        };
        let folders = forest.list_valid_folders();
        let mut nodes: HashMap<String, FolderNode> = folders
            .iter()
            .map(|row| {
                (
                    row.id.clone(),
                    FolderNode {
                        name: row.data.clone(),
                        ..FolderNode::default()
                    },
                )
            })
            .collect();
        let mut roots = Vec::new();
        for row in &folders {
            match row.parent_id.as_deref() {
                None => roots.push(row.id.clone()),
                Some(parent) => {
                    if let Some(node) = nodes.get_mut(parent) {
                        node.folders.push(row.id.clone());
                    }
                }
            }
        }
        let mut placed: BTreeMap<&str, Vec<(&str, &str, &str)>> = BTreeMap::new();
        for entry in store.docs.values().filter(|e| !e.meta.trashed) {
            for placement in forest.placements_for_doc(&entry.meta.id) {
                if let Some(parent) = placement.ancestors.last() {
                    placed.entry(parent.folder_id.as_str()).or_default().push((
                        placement.leaf_index.as_str(),
                        placement.link_id.as_str(),
                        entry.meta.id.as_str(),
                    ));
                }
            }
        }
        for (folder_id, mut docs) in placed {
            docs.sort_unstable();
            if let Some(node) = nodes.get_mut(folder_id) {
                node.docs = docs.into_iter().map(|(_, _, id)| id.to_owned()).collect();
            }
        }
        Self { roots, nodes }
    }

    pub(crate) fn roots(&self) -> &[String] {
        &self.roots
    }

    pub(crate) fn name(&self, folder_id: &str) -> Option<&str> {
        self.nodes.get(folder_id).map(|n| n.name.as_str())
    }

    pub(crate) fn child_folders(&self, folder_id: &str) -> &[String] {
        self.nodes.get(folder_id).map_or(&[], |n| &n.folders)
    }

    pub(crate) fn docs(&self, folder_id: &str) -> &[String] {
        self.nodes.get(folder_id).map_or(&[], |n| &n.docs)
    }
}

/// Ordered document lists and sidebar counts of one metadata revision.
#[derive(Debug, Default)]
pub(crate) struct DocViews {
    pub(crate) visible: Vec<String>,
    pub(crate) favorites: Vec<String>,
    pub(crate) trashed: Vec<String>,
    pub(crate) journals: Vec<String>,
    pub(crate) tags: Vec<(String, u32, usize)>,
    pub(crate) tag_labels: BTreeMap<String, String>,
    /// Matching visible document count of each collection, in `DesktopDocStore::collections` order.
    pub(crate) collection_counts: Vec<usize>,
    pub(crate) folders: SidebarFolderTree,
}

impl DocViews {
    fn build(store: &DesktopDocStore) -> Self {
        let ids = |metas: Vec<&DesktopDocMeta>| metas.into_iter().map(|m| m.id.clone()).collect();
        let mut visible: Vec<&DesktopDocMeta> = store
            .docs
            .values()
            .filter(|e| !e.meta.trashed)
            .map(|e| &e.meta)
            .collect();
        visible.sort_by(|a, b| {
            b.updated_at_ms
                .cmp(&a.updated_at_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        let favorites = visible.iter().copied().filter(|d| d.is_favorite).collect();
        let mut trashed: Vec<&DesktopDocMeta> = store
            .docs
            .values()
            .filter(|e| e.meta.trashed)
            .map(|e| &e.meta)
            .collect();
        trashed.sort_by_key(|a| std::cmp::Reverse(a.updated_at_ms));
        let mut journals: Vec<&DesktopDocMeta> = visible
            .iter()
            .copied()
            .filter(|d| d.journal_date.is_some())
            .collect();
        journals.sort_by(|a, b| b.journal_date.cmp(&a.journal_date).then(a.id.cmp(&b.id)));

        let mut tag_counts = BTreeMap::<&str, usize>::new();
        for tag in store.tag_colors.keys() {
            tag_counts.insert(tag, 0);
        }
        for doc in &visible {
            for tag in &doc.tags {
                *tag_counts.entry(tag).or_insert(0) += 1;
            }
        }
        let tags = tag_counts
            .into_iter()
            .map(|(tag, n)| {
                let color = store.tag_colors.get(tag).copied().unwrap_or(0x1E96EB);
                (tag.to_owned(), color, n)
            })
            .collect();
        let collection_counts = store
            .collections
            .iter()
            .map(|c| visible.iter().filter(|d| c.matches(d)).count())
            .collect();
        let tag_labels = store
            .derived
            .navigation
            .get(&store.active_workspace().id)
            .and_then(|navigation| navigation.tags.clone())
            .unwrap_or_default();
        Self {
            tag_labels,
            folders: SidebarFolderTree::build(store.folder_forest().as_deref(), store),
            visible: ids(visible),
            favorites: ids(favorites),
            trashed: ids(trashed),
            journals: ids(journals),
            tags,
            collection_counts,
        }
    }
}

#[derive(Default)]
struct SearchCache {
    key: Option<(usize, u64)>,
    docs: Vec<SearchDocument>,
    results: Vec<(String, usize, Vec<SearchHit>)>,
}

/// Revision counter and lazily built caches of the derived views.
#[derive(Default)]
pub(crate) struct DerivedCache {
    pub(super) navigation: BTreeMap<String, super::navigation::NavigationProjection>,
    /// Advances on every change to document metadata, membership, or folder placement.
    pub(crate) meta_rev: u64,
    /// Advances on every change to folder rows; keys the sanitized folder forest.
    folder_rev: u64,
    views: RefCell<Option<(u64, Arc<DocViews>)>>,
    search: RefCell<SearchCache>,
    work: Cell<DerivedWork>,
}

impl DerivedCache {
    fn count(&self, f: impl FnOnce(&mut DerivedWork)) {
        let mut work = self.work.get();
        f(&mut work);
        self.work.set(work);
    }

    pub(crate) fn count_link_update(&self) {
        self.count(|w| w.link_index_updates += 1);
    }
}

impl DesktopDocStore {
    /// Deterministic counts of derived work since this store was created.
    pub fn derived_work(&self) -> DerivedWork {
        self.derived.work.get()
    }

    /// Record a change to document metadata, membership, or ordering.
    pub(crate) fn touch_meta(&mut self) {
        self.env_rev += 1;
        self.derived.meta_rev += 1;
    }

    /// Record a change to folder rows. The folder forest is resolved again on next read.
    pub(crate) fn folders_changed(&mut self) {
        self.touch_meta();
        self.derived.folder_rev += 1;
    }

    /// The sanitized folder forest of the current folder rows, built once per folder revision.
    fn folder_forest(&self) -> Option<Arc<FolderForest>> {
        match self.folder_cache.borrow_mut().resolve(
            true,
            self.derived.folder_rev,
            &self.folder_rows,
        ) {
            FolderForestState::Ready(forest) => Some(forest),
            FolderForestState::Unresolved => None,
        }
    }

    pub(crate) fn views(&self) -> Arc<DocViews> {
        let rev = self.derived.meta_rev;
        if let Some((cached_rev, views)) = self.derived.views.borrow().as_ref()
            && *cached_rev == rev
        {
            return Arc::clone(views);
        }
        let views = Arc::new(DocViews::build(self));
        self.derived.count(|w| w.view_builds += 1);
        *self.derived.views.borrow_mut() = Some((rev, Arc::clone(&views)));
        views
    }

    /// Search visible documents using `WeightedSearchEngine`. When weighted search finds no
    /// hit, falls back to a case-insensitive subsequence match on titles and summaries.
    pub fn search_docs(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        let key = (self.active_workspace_idx, self.derived.meta_rev);
        let mut cache = self.derived.search.borrow_mut();
        if cache.key != Some(key) {
            cache.docs = self
                .visible_docs()
                .into_iter()
                .map(|d| SearchDocument {
                    id: d.id.clone(),
                    title: d.title.clone(),
                    tags: d.tags.clone(),
                    body_preview: d.summary.clone(),
                    updated_at_ms: d.updated_at_ms,
                })
                .collect();
            cache.results.clear();
            cache.key = Some(key);
            self.derived.count(|w| w.search_index_builds += 1);
        }
        if let Some((_, _, hits)) = cache
            .results
            .iter()
            .find(|(q, l, _)| q == query && *l == limit)
        {
            return hits.clone();
        }
        let hits = run_search(self, &cache.docs, query, limit);
        self.derived.count(|w| w.search_runs += 1);
        if cache.results.len() == SEARCH_RESULT_SLOTS {
            cache.results.remove(0);
        }
        cache.results.push((query.to_owned(), limit, hits.clone()));
        hits
    }
}

fn run_search(
    store: &DesktopDocStore,
    docs: &[SearchDocument],
    query: &str,
    limit: usize,
) -> Vec<SearchHit> {
    let mut hits = store.search_engine.search(docs, query, limit);
    if hits.is_empty() && !query.trim().is_empty() {
        let q = query.trim().to_ascii_lowercase();
        for d in docs {
            if is_subsequence(&q, &d.title.to_ascii_lowercase())
                || is_subsequence(&q, &d.body_preview.to_ascii_lowercase())
            {
                hits.push(SearchHit {
                    doc_id: d.id.clone(),
                    title: d.title.clone(),
                    score: 0.5,
                    title_highlights: Vec::new(),
                    matched_tags: Vec::new(),
                    body_highlights: Vec::new(),
                    updated_at_ms: d.updated_at_ms,
                });
            }
        }
        hits.truncate(limit);
    }
    hits
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut chars = needle.chars();
    let mut current = match chars.next() {
        Some(c) => c,
        None => return true,
    };
    for h in haystack.chars() {
        if h == current {
            match chars.next() {
                Some(next) => current = next,
                None => return true,
            }
        }
    }
    false
}
