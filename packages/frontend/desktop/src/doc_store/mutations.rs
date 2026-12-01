//! Document creation, editing, search, outline, SQLite hydration, and remote sync
//! methods for [`DesktopDocStore`].

use affine_client::{LinkGraph, SearchDocument, SearchHit};
use affine_store::directory::{CreateDocId, CreateDocRequest, DocId, DocMode};
use blocksuite_playground_doc::{
    read::BlockContent,
    refs::{DocRefEdge, OutboundRefKind},
    schema::{BlockSpec, ParagraphType},
    session::PageDocSession,
    try_random_client_id,
};

use crate::showcase::{build_basic_doc_session, populate_note_and_surface_ids};

use super::{DesktopDocMeta, DesktopDocStore, DocHydrationState, LiveDocEntry, OutlineHeading};

impl DesktopDocStore {
    /// Create a new live document backed by both `WorkspaceDirectory` and `PageDocSession`.
    pub fn create_doc(
        &mut self,
        title: impl Into<String>,
        mode: DocMode,
        journal_date: Option<String>,
        now_ms: i64,
    ) -> String {
        let Ok(client_id) = try_random_client_id() else {
            return String::new();
        };
        self.next_seq += 1;
        let id = format!("doc-{}", self.next_seq);
        let Ok(typed_id) = DocId::new(id.clone()) else {
            return String::new();
        };
        let title = title.into();
        let Some((session, note_id, surface_id)) =
            build_basic_doc_session(&id, &title, now_ms as u64, client_id)
        else {
            return String::new();
        };
        let Ok(snapshot) = session.read_page_snapshot() else {
            return String::new();
        };
        if self
            .directory
            .create_doc(CreateDocRequest {
                id: CreateDocId::explicit(typed_id),
                title: title.clone(),
                mode,
                now_ms,
            })
            .is_err()
        {
            return String::new();
        }
        let revision = session.revision();
        let tags = if journal_date.is_some() {
            vec!["journal".into()]
        } else {
            Vec::new()
        };
        let meta = DesktopDocMeta {
            id: id.clone(),
            title,
            summary: "New document ready for collaborative Page and Edgeless editing.".into(),
            default_mode: mode,
            tags,
            is_favorite: false,
            trashed: false,
            journal_date,
            updated_at_ms: now_ms,
            outgoing_refs: Vec::new(),
        };
        self.docs.insert(
            id.clone(),
            LiveDocEntry {
                meta,
                session,
                note_id,
                surface_id,
                snapshot,
                revision,
                hydration: DocHydrationState::Hydrated,
            },
        );
        self.rebuild_derived();
        id
    }

    /// Open or create the daily journal document for `date` (`YYYY-MM-DD`).
    pub fn open_or_create_journal(&mut self, date: &str, now_ms: i64) -> String {
        if let Some(existing) = self
            .docs
            .values()
            .find(|e| !e.meta.trashed && e.meta.journal_date.as_deref() == Some(date))
            .map(|e| e.meta.id.clone())
        {
            return existing;
        }
        self.create_doc(
            format!("Journal {date}"),
            DocMode::Page,
            Some(date.to_string()),
            now_ms,
        )
    }

    /// Append a live paragraph block to the shared `PageDocSession` (visible immediately in both
    /// Page and Edgeless panes viewing this `doc_id`!).
    pub fn append_paragraph(&mut self, doc_id: &str, text: &str, now_ms: i64) -> Option<String> {
        self.next_seq += 1;
        let block_id = format!("p-{}", self.next_seq);
        let entry = self.docs.get_mut(doc_id)?;
        let note_id = entry.note_id.clone();
        entry
            .session
            .add_block(
                &block_id,
                BlockSpec::Paragraph {
                    paragraph_type: ParagraphType::Text,
                    text: text.to_string(),
                },
                Some(&note_id),
                None,
                now_ms as u64,
            )
            .ok()?;
        entry.snapshot = entry.session.read_page_snapshot().ok()?;
        entry.revision = entry.session.revision();
        entry.meta.updated_at_ms = now_ms;
        entry.meta.summary = text.to_string();
        self.env_rev += 1;
        Some(block_id)
    }

    /// Rename a document across both `WorkspaceDirectory` and its live `PageDocSession`.
    ///
    /// Mutates the real root block's `prop:title` `Y.Text` in place via `set_block_title_text`
    /// so concurrent character-level CRDT edits are preserved and non-`"root"` NanoIDs work.
    pub fn rename_doc(&mut self, doc_id: &str, new_title: &str, now_ms: i64) -> bool {
        if self.ensure_doc_hydrated(doc_id).is_err() {
            return false;
        }
        if !self.docs.contains_key(doc_id) {
            return false;
        }
        let Ok(id) = DocId::new(doc_id) else {
            return false;
        };
        if self.directory.db().root().is_meta_initialized()
            && self.directory.rename_doc(&id, new_title).is_err()
        {
            return false;
        }
        let Some(entry) = self.docs.get_mut(doc_id) else {
            return false;
        };
        entry.meta.title = new_title.to_string();
        entry.meta.updated_at_ms = now_ms;
        if let Some(root_id) = entry.snapshot.root.as_ref().map(|r| r.id.clone()) {
            let _ = entry
                .session
                .set_block_title_text(&root_id, new_title, now_ms as u64);
        }
        if let Ok(snap) = entry.session.read_page_snapshot() {
            populate_note_and_surface_ids(entry, &snap);
            entry.snapshot = snap;
            entry.revision = entry.session.revision();
        }
        self.env_rev += 1;
        true
    }

    pub fn toggle_favorite(&mut self, doc_id: &str) -> bool {
        let Some(entry) = self.docs.get_mut(doc_id) else {
            return false;
        };
        entry.meta.is_favorite = !entry.meta.is_favorite;
        self.env_rev += 1;
        entry.meta.is_favorite
    }

    /// Soft-delete a document into Trash.
    pub fn trash_doc(&mut self, doc_id: &str, now_ms: i64) -> bool {
        let Some(trashed) = self.docs.get(doc_id).map(|e| e.meta.trashed) else {
            return false;
        };
        if trashed {
            return false;
        }
        let Ok(id) = DocId::new(doc_id) else {
            return false;
        };
        if self.directory.db().root().is_meta_initialized()
            && self.directory.trash_doc(&id, now_ms).is_err()
        {
            return false;
        }
        let Some(entry) = self.docs.get_mut(doc_id) else {
            return false;
        };
        entry.meta.trashed = true;
        entry.meta.updated_at_ms = now_ms;
        self.rebuild_derived();
        true
    }

    /// Restore a soft-deleted document from Trash.
    pub fn restore_doc(&mut self, doc_id: &str, now_ms: i64) -> bool {
        let Some(trashed) = self.docs.get(doc_id).map(|e| e.meta.trashed) else {
            return false;
        };
        if !trashed {
            return false;
        }
        let Ok(id) = DocId::new(doc_id) else {
            return false;
        };
        if self.directory.db().root().is_meta_initialized()
            && self.directory.restore_doc(&id).is_err()
        {
            return false;
        }
        let Some(entry) = self.docs.get_mut(doc_id) else {
            return false;
        };
        entry.meta.trashed = false;
        entry.meta.updated_at_ms = now_ms;
        self.rebuild_derived();
        true
    }

    /// Permanently delete a trashed document from the workspace.
    pub fn permanently_delete_doc(&mut self, doc_id: &str) -> bool {
        let Some(entry) = self.docs.get(doc_id) else {
            return false;
        };
        if !entry.meta.trashed {
            return false;
        }
        let Ok(id) = DocId::new(doc_id) else {
            return false;
        };
        if self.directory.db().root().is_meta_initialized()
            && self.directory.delete_doc(&id).is_err()
        {
            return false;
        }
        self.docs.remove(doc_id);
        self.folder_rows
            .retain(|r| !(r.folder_type == "doc" && r.data == doc_id));
        self.rebuild_derived();
        true
    }

    /// Search visible documents using `WeightedSearchEngine` plus fuzzy subsequence fallback.
    pub fn search_docs(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        let docs: Vec<SearchDocument> = self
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
        let mut hits = self.search_engine.search(&docs, query, limit);
        if hits.is_empty() && !query.trim().is_empty() {
            let q = query.trim().to_ascii_lowercase();
            for d in &docs {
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

    /// Extract H1-H6 outline headings from a live document snapshot.
    pub fn outline_headings(&self, doc_id: &str) -> Vec<OutlineHeading> {
        let Some(entry) = self.docs.get(doc_id) else {
            return Vec::new();
        };
        let Some(root) = &entry.snapshot.root else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for node in root.walk() {
            if let BlockContent::Paragraph { kind, text, .. } = &node.content {
                let level = match kind {
                    ParagraphType::H1 => 1,
                    ParagraphType::H2 => 2,
                    ParagraphType::H3 => 3,
                    ParagraphType::H4 => 4,
                    ParagraphType::H5 => 5,
                    ParagraphType::H6 => 6,
                    _ => continue,
                };
                out.push(OutlineHeading {
                    block_id: node.id.clone(),
                    level,
                    text: text.plain.clone(),
                });
            }
        }
        out
    }

    /// Return backlinks pointing to `doc_id`.
    pub fn backlinks_for(&self, doc_id: &str) -> Vec<&DesktopDocMeta> {
        self.docs
            .values()
            .filter(|e| !e.meta.trashed && e.meta.outgoing_refs.iter().any(|r| r == doc_id))
            .map(|e| &e.meta)
            .collect()
    }

    pub(crate) fn rebuild_derived(&mut self) {
        self.env_rev += 1;
        let _ = self
            .folder_cache
            .resolve(true, self.env_rev, &self.folder_rows);
        self.link_graph = LinkGraph::default();
        for entry in self.docs.values() {
            let edges: Vec<DocRefEdge> = entry
                .meta
                .outgoing_refs
                .iter()
                .map(|target| DocRefEdge {
                    source_doc_id: entry.meta.id.clone(),
                    target_doc_id: target.clone(),
                    source_block_id: entry.note_id.clone(),
                    kind: OutboundRefKind::InlineMention,
                })
                .collect();
            self.link_graph
                .replace_edges(&entry.meta.id, edges, entry.revision);
        }
    }

    pub(crate) fn register_seeded(
        &mut self,
        meta: DesktopDocMeta,
        session: PageDocSession,
        note_id: String,
        surface_id: String,
    ) {
        let Ok(doc_id) = DocId::new(meta.id.clone()) else {
            return;
        };
        let Ok(snapshot) = session.read_page_snapshot() else {
            return;
        };
        let _ = self.directory.create_doc(CreateDocRequest {
            id: CreateDocId::explicit(doc_id.clone()),
            title: meta.title.clone(),
            mode: meta.default_mode,
            now_ms: meta.updated_at_ms,
        });
        if meta.trashed {
            let _ = self.directory.trash_doc(&doc_id, meta.updated_at_ms);
        }
        let revision = session.revision();
        self.docs.insert(
            meta.id.clone(),
            LiveDocEntry {
                meta,
                session,
                note_id,
                surface_id,
                snapshot,
                revision,
                hydration: DocHydrationState::Hydrated,
            },
        );
    }

    /// Returns `true` when this store is backed by an opened read-only SQLite `.affine` file.
    pub fn is_readonly_sqlite(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            self.sqlite_backing.is_some()
        }
        #[cfg(target_family = "wasm")]
        {
            false
        }
    }

    /// Open a real `.affine` / `<spaceId>.db` SQLite workspace in place with lazy hydration.
    #[cfg(not(target_family = "wasm"))]
    pub fn open_sqlite_file(
        path: impl AsRef<std::path::Path>,
    ) -> anyhow::Result<(Self, crate::sqlite_loader::SqliteLoadStats)> {
        crate::sqlite_loader::open_sqlite_workspace(path)
    }

    /// Lazily hydrate one document's CRDT state from its SQLite backing store if not yet loaded.
    ///
    /// Distinguishes confirmed local documents from uncached remote documents: when SQLite has no
    /// row for `doc_id`, marks the entry as [`DocHydrationState::DocumentLoading`] and returns
    /// `Err` so callers never render an unhydrated remote document as an editable blank page.
    pub fn ensure_doc_hydrated(&mut self, doc_id: &str) -> Result<bool, String> {
        let Some(entry) = self.docs.get(doc_id) else {
            return Ok(false);
        };
        if entry.is_hydrated() {
            return Ok(true);
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(backing) = self.sqlite_backing.clone() {
            let maybe_bytes = backing
                .load_doc_update(doc_id)
                .map_err(|e| format!("failed to read SQLite doc `{doc_id}`: {e}"))?;
            let Some(entry) = self.docs.get_mut(doc_id) else {
                return Ok(false);
            };
            let Some(bytes) = maybe_bytes else {
                entry.hydration = DocHydrationState::DocumentLoading;
                return Err(format!(
                    "DocumentLoading: `{doc_id}` has no local SQLite data"
                ));
            };
            if !bytes.is_empty() && bytes.as_slice() != [0, 0] {
                entry
                    .session
                    .apply_remote_update_v1(&bytes)
                    .map_err(|e| format!("failed to apply CRDT update for `{doc_id}`: {e}"))?;
                if entry.session.inner().client_required()
                    && let Ok(cid) = try_random_client_id()
                {
                    entry.session.inner_mut().set_client(cid);
                }
            }
            let snap = entry
                .session
                .read_page_snapshot()
                .map_err(|e| format!("failed to read page snapshot for `{doc_id}`: {e}"))?;
            populate_note_and_surface_ids(entry, &snap);
            if entry.meta.summary.is_empty() {
                entry.meta.summary = crate::sqlite_loader::extract_snapshot_summary(&snap);
            }
            entry.snapshot = snap;
            entry.revision = entry.session.revision();
            entry.hydration = DocHydrationState::Hydrated;
            return Ok(true);
        }
        if let Some(entry) = self.docs.get_mut(doc_id) {
            entry.hydration = DocHydrationState::Hydrated;
            return Ok(true);
        }
        Ok(false)
    }

    /// Apply a Yjs V1 update originated by a mounted `Entity<PlaygroundView>` into the shared doc.
    pub fn apply_remote_doc_update(&mut self, doc_id: &str, update: &[u8]) -> bool {
        if update.is_empty() {
            return false;
        }
        let Some(entry) = self.docs.get_mut(doc_id) else {
            return false;
        };
        if entry.session.apply_remote_update_v1(update).is_err() {
            return false;
        }
        if entry.session.inner().client_required()
            && let Ok(cid) = try_random_client_id()
        {
            entry.session.inner_mut().set_client(cid);
        }
        if let Ok(snap) = entry.session.read_page_snapshot() {
            populate_note_and_surface_ids(entry, &snap);
            if let Some(root) = &snap.root
                && let BlockContent::Page { title } = &root.content
                && !title.plain.trim().is_empty()
            {
                entry.meta.title = title.plain.clone();
            }
            entry.snapshot = snap;
        }
        entry.revision = entry.session.revision();
        entry.hydration = DocHydrationState::Hydrated;
        self.env_rev += 1;
        true
    }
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
