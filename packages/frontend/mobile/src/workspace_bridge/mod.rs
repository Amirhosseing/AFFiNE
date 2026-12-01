//! Live bridge connecting [`affine_client::WorkspaceSession`] (SQLite WAL + `SpaceSync` +
//! `StoreBackedDocDirectory` + blob ingestion) with [`MobileAppState`].

use std::collections::{BTreeMap, HashMap, HashSet};

use affine_client::{
    BlobUploadState, ClientResult, DirectKind, DirectoryError, DocQueryPage, DocQueryRequest,
    EditorDocMode, EditorDocSummary, IngestedBlobRecord, InsertedMediaBlock, Origin,
    PickedMediaInput, WorkspaceSession,
};
#[cfg(not(target_family = "wasm"))]
use affine_client::{HostBridge, SqliteWorkspaceStore};
#[cfg(not(target_family = "wasm"))]
use affine_store::sync::SpaceSyncEvent;
use affine_store::workspace_db::{DocPropertiesRow, PendingDocUpdate, WorkspaceDbTableName};
use blocksuite_playground_doc::read::{BlockContent, PageSnapshot};

use crate::state::{MobileAppState, MobileDocBlock, MobileDocRecord};

fn body_preview_from_blocks(blocks: &[MobileDocBlock]) -> String {
    blocks
        .iter()
        .find_map(|block| match block {
            MobileDocBlock::Paragraph { text, .. } => {
                let trimmed = text.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_string())
            }
            _ => None,
        })
        .unwrap_or_default()
}

/// Convert a typed [`PageSnapshot`] into renderable mobile document blocks.
pub fn blocks_from_snapshot(
    snapshot: &PageSnapshot,
    blob_lookup: &impl Fn(&str) -> Option<IngestedBlobRecord>,
) -> Vec<MobileDocBlock> {
    let Some(root) = &snapshot.root else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for node in root.walk() {
        match &node.content {
            BlockContent::Paragraph { text, .. } | BlockContent::List { text, .. } => {
                if !text.plain.trim().is_empty() {
                    out.push(MobileDocBlock::Paragraph {
                        id: node.id.clone(),
                        text: text.plain.clone(),
                    });
                }
            }
            BlockContent::Image {
                source_id,
                caption,
                width,
                height,
                ..
            } => {
                let key = source_id.clone();
                let meta = blob_lookup(&key);
                out.push(MobileDocBlock::Image {
                    id: node.id.clone(),
                    blob_key: key,
                    caption: caption.clone(),
                    width: width.map(|v| v.max(1.0) as u32).unwrap_or(640),
                    height: height.map(|v| v.max(1.0) as u32).unwrap_or(400),
                    byte_size: meta.as_ref().map_or(0, |m| m.byte_size),
                    mime_type: meta
                        .as_ref()
                        .map_or_else(|| "image/png".to_string(), |m| m.mime_type.clone()),
                    upload_state: meta
                        .as_ref()
                        .map_or(BlobUploadState::Queued, |m| m.upload_state),
                });
            }
            BlockContent::Attachment {
                name,
                size,
                mime_type,
                source_id,
                ..
            } => {
                let key = source_id.clone();
                let meta = blob_lookup(&key);
                out.push(MobileDocBlock::Attachment {
                    id: node.id.clone(),
                    blob_key: key,
                    name: name.clone(),
                    mime_type: mime_type.clone(),
                    byte_size: (*size).max(0) as usize,
                    upload_state: meta
                        .as_ref()
                        .map_or(BlobUploadState::Queued, |m| m.upload_state),
                });
            }
            _ => {}
        }
    }
    out
}

fn bytes_digest(bytes: &[u8]) -> (usize, u64) {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    (bytes.len(), h)
}

/// Live workspace controller synchronizing [`WorkspaceSession`] into [`MobileAppState`].
pub struct MobileWorkspaceBridge {
    session: WorkspaceSession,
    synced_state_update_hash: HashMap<String, (usize, u64)>,
    synced_state_title: HashMap<String, String>,
    // Advance only after projecting the session back into the shell. A local merge can
    // also contain peer edits that the shell has not observed yet.
    projected_session_rev: HashMap<String, u64>,
    projected_root_rev: Option<u64>,
    projected_folders_rev: Option<u64>,
    projected_doc_props_rev: Option<u64>,
    pruned_non_session_docs: bool,
}

impl MobileWorkspaceBridge {
    pub fn new(session: WorkspaceSession) -> Self {
        Self {
            session,
            synced_state_update_hash: HashMap::new(),
            synced_state_title: HashMap::new(),
            projected_session_rev: HashMap::new(),
            projected_root_rev: None,
            projected_folders_rev: None,
            projected_doc_props_rev: None,
            pruned_non_session_docs: false,
        }
    }

    pub fn session(&self) -> &WorkspaceSession {
        &self.session
    }

    pub fn session_mut(&mut self) -> &mut WorkspaceSession {
        &mut self.session
    }

    /// Merge an incremental Yjs V1 diff (`encode_diff_v1`) from the embedded editor directly into
    /// `self.session` without re-hashing or cloning the whole document.
    pub fn merge_local_doc_diff(
        &mut self,
        doc_id: &str,
        diff_v1: &[u8],
        now_ms: i64,
    ) -> ClientResult<bool> {
        if diff_v1.is_empty() || diff_v1 == [0, 0] {
            return Ok(false);
        }
        self.session.merge_local_doc_update(doc_id, diff_v1, now_ms)
    }

    /// Merge any newer authoritative Yjs V1 CRDT updates written by the embedded `PlaygroundView`
    /// and any shell-level title renames in `state` back into `self.session`, skipping unchanged
    /// documents in O(1) without redundant CRDT merges or root-doc locks.
    pub fn sync_from_state(&mut self, state: &MobileAppState, now_ms: i64) -> ClientResult<usize> {
        self.sync_from_workspace(state.active_workspace(), now_ms)
    }

    pub(crate) fn sync_from_workspace(
        &mut self,
        ws: &crate::state::WorkspaceData,
        now_ms: i64,
    ) -> ClientResult<usize> {
        let mut merged = 0usize;
        for (doc_id, update_v1) in &ws.doc_crdt_updates {
            let digest = bytes_digest(update_v1);
            if self.synced_state_update_hash.get(doc_id) == Some(&digest) {
                continue;
            }
            if self
                .session
                .merge_local_doc_update(doc_id, update_v1, now_ms)?
            {
                merged += 1;
            }
            self.synced_state_update_hash.insert(doc_id.clone(), digest);
        }
        for doc in &ws.docs {
            if doc.title.is_empty() {
                continue;
            }
            if self.synced_state_title.get(&doc.id).map(String::as_str) == Some(doc.title.as_str())
            {
                continue;
            }
            let current_root_title = self
                .session
                .directory()
                .lock_directory()
                .db()
                .root()
                .get_page(&doc.id)
                .ok()
                .flatten()
                .map(|p| p.title);
            if current_root_title
                .as_deref()
                .is_some_and(|title| title != doc.title.as_str())
                && self.session.rename_document(&doc.id, &doc.title, now_ms)?
            {
                merged += 1;
            }
            self.synced_state_title
                .insert(doc.id.clone(), doc.title.clone());
        }
        Ok(merged)
    }

    /// Merge live shell CRDT edits in `state` into `self.session`, then flush the session through
    /// [`SqliteWorkspaceStore::flush_session_mutations`] in one SQLite transaction: CRDT updates
    /// with their local clocks, permanent deletions, remote-delete tombstones, and `pushed_clock`
    /// advances. Returns the number of committed update rows.
    #[cfg(not(target_family = "wasm"))]
    pub async fn flush_session_mutations(
        &mut self,
        state: &MobileAppState,
        store: &SqliteWorkspaceStore,
        now_ms: i64,
    ) -> ClientResult<usize> {
        self.sync_from_state(state, now_ms)?;
        store
            .flush_session_mutations(&mut self.session, None, now_ms)
            .await
    }

    /// Flush the mounted session and send its pending frames on the bound transport.
    #[cfg(not(target_family = "wasm"))]
    pub async fn on_sync_tick(
        &mut self,
        store: &SqliteWorkspaceStore,
        host: &mut dyn HostBridge,
        ws_url: &str,
        now_ms: i64,
    ) -> ClientResult<Vec<SpaceSyncEvent>> {
        store
            .on_sync_tick(&mut self.session, host, ws_url, now_ms)
            .await
    }

    /// Project root-doc metadata and `db$folders` into `state` only when their revisions changed,
    /// using O(N) hash-map indexing and evicting non-session showcase docs on first sync.
    fn sync_root_and_folders_into_state(&mut self, state: &mut MobileAppState) {
        let (root_rev, folders_rev, props_rev) = {
            let dir = self.session.directory().lock_directory();
            let db = dir.db();
            let root_rev = db.root().revision();
            let folders_rev = db
                .db_table(WorkspaceDbTableName::Folders)
                .map(|t| t.revision())
                .unwrap_or(0);
            let props_rev = db
                .db_table(WorkspaceDbTableName::DocProperties)
                .map(|table| table.revision())
                .unwrap_or(0);
            (root_rev, folders_rev, props_rev)
        };

        if self.projected_folders_rev != Some(folders_rev) {
            let persisted_folders: Vec<affine_store::workspace_db::FolderRow> = {
                let dir = self.session.directory().lock_directory();
                dir.db()
                    .db_table(WorkspaceDbTableName::Folders)
                    .and_then(|table| {
                        table
                            .list_rows::<affine_store::workspace_db::FolderRow>()
                            .ok()
                    })
                    .unwrap_or_default()
            };
            let persisted_ids: HashSet<String> =
                persisted_folders.iter().map(|r| r.id.clone()).collect();
            let ws = state.active_workspace_mut();
            let before_len = ws.folder_rows.len();
            ws.folder_rows.retain(|r| persisted_ids.contains(&r.id));
            let mut folders_changed = ws.folder_rows.len() != before_len;
            let mut folder_idx: HashMap<String, usize> = ws
                .folder_rows
                .iter()
                .enumerate()
                .map(|(i, r)| (r.id.clone(), i))
                .collect();
            for row in persisted_folders {
                if let Some(&idx) = folder_idx.get(&row.id) {
                    if ws.folder_rows[idx] != row {
                        ws.folder_rows[idx] = row;
                        folders_changed = true;
                    }
                } else {
                    let idx = ws.folder_rows.len();
                    folder_idx.insert(row.id.clone(), idx);
                    ws.folder_rows.push(row);
                    folders_changed = true;
                }
            }
            if folders_changed {
                ws.folder_revision += 1;
            }
            self.projected_folders_rev = Some(folders_rev);
        }

        if self.projected_root_rev != Some(root_rev)
            || self.projected_doc_props_rev != Some(props_rev)
        {
            let (persisted_pages, journals, favorites) = {
                let dir = self.session.directory().lock_directory();
                let db = dir.db();
                let pages = db.root().list_pages().unwrap_or_default();
                let prop_rows = db
                    .db_table(WorkspaceDbTableName::DocProperties)
                    .and_then(|table| table.list_rows::<DocPropertiesRow>().ok())
                    .unwrap_or_default();
                let mut journals = BTreeMap::new();
                let mut favorites = HashSet::new();
                for row in prop_rows {
                    if let Some(date) = row.journal {
                        journals.insert(row.id.clone(), date);
                    }
                    if row
                        .custom_fields
                        .get("favorite")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                    {
                        favorites.insert(row.id);
                    }
                }
                (pages, journals, favorites)
            };
            let persisted_ids: HashSet<String> =
                persisted_pages.iter().map(|p| p.id.clone()).collect();
            let ws = state.active_workspace_mut();
            if !self.pruned_non_session_docs {
                ws.docs.retain(|d| persisted_ids.contains(&d.id));
                ws.doc_crdt_updates
                    .retain(|id, _| persisted_ids.contains(id));
                self.synced_state_update_hash
                    .retain(|id, _| persisted_ids.contains(id));
                self.synced_state_title
                    .retain(|id, _| persisted_ids.contains(id));
                self.projected_session_rev
                    .retain(|id, _| persisted_ids.contains(id));
                self.pruned_non_session_docs = true;
            }
            let mut doc_index: HashMap<String, usize> = ws
                .docs
                .iter()
                .enumerate()
                .map(|(i, d)| (d.id.clone(), i))
                .collect();
            for page in persisted_pages {
                let updated_at_ms = page.updated_date_ms.unwrap_or(page.create_date_ms);
                let journal_date = journals.get(&page.id).cloned();
                let is_favorite = favorites.contains(&page.id);
                if let Some(&idx) = doc_index.get(&page.id) {
                    let existing = &mut ws.docs[idx];
                    if !page.title.is_empty() {
                        existing.title = page.title;
                    }
                    existing.tags = page.tags;
                    existing.updated_at_ms = updated_at_ms;
                    existing.is_favorite = is_favorite;
                    existing.trashed = page.trashed;
                    existing.journal_date = journal_date;
                    self.synced_state_title
                        .insert(existing.id.clone(), existing.title.clone());
                } else {
                    let idx = ws.docs.len();
                    doc_index.insert(page.id.clone(), idx);
                    self.synced_state_title
                        .insert(page.id.clone(), page.title.clone());
                    ws.docs.push(MobileDocRecord {
                        id: page.id.clone(),
                        title: page.title,
                        body_preview: String::new(),
                        tags: page.tags,
                        updated_at_ms,
                        is_favorite,
                        trashed: page.trashed,
                        journal_date,
                        clock: 1,
                        outgoing_edges: Vec::new(),
                        blocks: Vec::new(),
                    });
                    ws.link_graph.replace_edges(&page.id, Vec::new(), 1);
                }
            }
            ws.summary.doc_count = ws.active_doc_count();
            self.projected_root_rev = Some(root_rev);
            self.projected_doc_props_rev = Some(props_rev);
        }
    }

    /// Project a single document's authoritative CRDT update and blocks into `state` on demand.
    fn sync_single_doc_into_state(
        &mut self,
        state: &mut MobileAppState,
        doc_id: &str,
        include_crdt_bytes: bool,
    ) {
        let Some(rev) = self.session.doc_revision(doc_id) else {
            return;
        };
        let rev_unchanged = self.projected_session_rev.get(doc_id) == Some(&rev);
        let needs_crdt = include_crdt_bytes
            && !state
                .active_workspace()
                .doc_crdt_updates
                .contains_key(doc_id);
        if rev_unchanged && !needs_crdt {
            return;
        }
        let ws = state.active_workspace_mut();
        if (include_crdt_bytes || ws.doc_crdt_updates.contains_key(doc_id))
            && let Some(update_v1) = self.session.doc_update_v1(doc_id)
            && !update_v1.is_empty()
        {
            let digest = bytes_digest(&update_v1);
            ws.doc_crdt_updates.insert(doc_id.to_string(), update_v1);
            self.synced_state_update_hash
                .insert(doc_id.to_string(), digest);
        }
        if !rev_unchanged
            && let Some(doc) = ws.docs.iter_mut().find(|d| d.id == doc_id)
            && let Some(snap) = self.session.doc_snapshot(doc_id)
        {
            let blocks = blocks_from_snapshot(&snap, &|k| self.session.blob_record(k).cloned());
            if !blocks.is_empty() || !doc.blocks.is_empty() {
                doc.body_preview = body_preview_from_blocks(&blocks);
                doc.blocks = blocks;
            }
        }
        self.projected_session_rev.insert(doc_id.to_string(), rev);
    }

    /// Synchronize bidirectionally: first merge any newer embedded-editor CRDT edits from `state`
    /// into `self.session`, then incrementally project changed root metadata and dirty loaded
    /// documents into `state` in O(1) when nothing changed.
    pub fn sync_into_state(&mut self, state: &mut MobileAppState, now_ms: i64) {
        if self.sync_from_state(state, now_ms).is_err() {
            state.set_sync_status(affine_client::WorkspaceSyncStatus::Offline);
        } else {
            let status = self.session.sync_status();
            state.set_sync_status(status);
        }
        self.sync_root_and_folders_into_state(state);

        let dirty_docs: Vec<(String, u64)> = self
            .session
            .open_doc_revisions()
            .filter(|(id, rev)| self.projected_session_rev.get(*id) != Some(rev))
            .map(|(id, rev)| (id.to_string(), rev))
            .collect();
        if dirty_docs.is_empty() {
            return;
        }
        let active_doc_id = match &state.route {
            crate::state::MobileRoute::Page(id) => Some(id.clone()),
            _ => None,
        };
        let ws = state.active_workspace_mut();
        let doc_index: HashMap<String, usize> = ws
            .docs
            .iter()
            .enumerate()
            .map(|(i, d)| (d.id.clone(), i))
            .collect();
        for (doc_id, rev) in dirty_docs {
            let include_crdt = active_doc_id.as_deref() == Some(doc_id.as_str())
                || ws.doc_crdt_updates.contains_key(&doc_id);
            if include_crdt
                && let Some(update_v1) = self.session.doc_update_v1(&doc_id)
                && !update_v1.is_empty()
            {
                let digest = bytes_digest(&update_v1);
                ws.doc_crdt_updates.insert(doc_id.clone(), update_v1);
                self.synced_state_update_hash.insert(doc_id.clone(), digest);
            }
            if let Some(&idx) = doc_index.get(&doc_id)
                && let Some(snap) = self.session.doc_snapshot(&doc_id)
            {
                let blocks = blocks_from_snapshot(&snap, &|k| self.session.blob_record(k).cloned());
                if !blocks.is_empty() || !ws.docs[idx].blocks.is_empty() {
                    ws.docs[idx].body_preview = body_preview_from_blocks(&blocks);
                    ws.docs[idx].blocks = blocks;
                }
            }
            self.projected_session_rev.insert(doc_id, rev);
        }
    }

    /// Create a document in the live `WorkspaceSession` + `StoreBackedDocDirectory`,
    /// mirror it into `MobileAppState`, and open it immediately.
    pub fn create_and_open_document(
        &mut self,
        state: &mut MobileAppState,
        title: &str,
        intent_id: Option<&str>,
        now_ms: i64,
    ) -> ClientResult<(EditorDocSummary, Vec<PendingDocUpdate>)> {
        self.sync_from_state(state, now_ms)?;
        let (summary, pending) =
            self.session
                .create_document(title, EditorDocMode::Page, intent_id, now_ms)?;
        let doc_id = summary.id.as_str().to_string();
        let ws = state.active_workspace_mut();
        if !ws.docs.iter().any(|d| d.id == doc_id) {
            ws.docs.insert(
                0,
                MobileDocRecord {
                    id: doc_id.clone(),
                    title: summary.title.clone(),
                    body_preview: String::new(),
                    tags: Vec::new(),
                    updated_at_ms: summary.updated_at_ms,
                    is_favorite: false,
                    trashed: false,
                    journal_date: None,
                    clock: 1,
                    outgoing_edges: Vec::new(),
                    blocks: Vec::new(),
                },
            );
            ws.link_graph.replace_edges(&doc_id, Vec::new(), 1);
            ws.summary.doc_count = ws.active_doc_count();
        }
        state.open_doc(&doc_id, Origin::Direct(DirectKind::AllDocs));
        self.sync_into_state(state, now_ms);
        Ok((summary, pending))
    }

    /// Millisecond switch to `doc_id` across both `WorkspaceSession` and `MobileAppState`.
    ///
    /// Flushes any dirty embedded editor CRDT edits in O(1), ensures root metadata is current,
    /// projects only `doc_id`'s CRDT update and blocks on demand (O(1) independent of total
    /// workspace doc count), and switches the active route to `doc_id`.
    pub fn open_document(
        &mut self,
        state: &mut MobileAppState,
        doc_id: &str,
        now_ms: i64,
    ) -> ClientResult<()> {
        self.sync_from_state(state, now_ms)?;
        let _ = self.session.open_document(doc_id)?;
        self.sync_root_and_folders_into_state(state);
        self.sync_single_doc_into_state(state, doc_id, true);
        state.open_document(doc_id, now_ms as f64);
        Ok(())
    }

    /// Query `@` mention candidates through the live `WorkspaceDocDirectory`.
    pub fn query_linked_docs(&self, req: &DocQueryRequest) -> Result<DocQueryPage, DirectoryError> {
        self.session.query_linked_docs(req)
    }

    /// Ingest a host-picked image or attachment into `doc_id` at `(parent_id, insert_index)`,
    /// storing content-addressed blob metadata and updating `MobileAppState` blocks.
    pub fn ingest_picked_media(
        &mut self,
        state: &mut MobileAppState,
        doc_id: &str,
        parent_id: &str,
        insert_index: Option<u64>,
        input: &PickedMediaInput,
        now_ms: i64,
    ) -> ClientResult<InsertedMediaBlock> {
        let inserted =
            self.session
                .ingest_picked_media(doc_id, parent_id, insert_index, input, now_ms)?;
        self.sync_into_state(state, now_ms);
        Ok(inserted)
    }

    /// Perform a single-step CRDT undo on `doc_id` and synchronize the updated blocks into `state`.
    pub fn undo_doc(
        &mut self,
        state: &mut MobileAppState,
        doc_id: &str,
        now_ms: i64,
    ) -> ClientResult<bool> {
        let undone = self.session.undo_doc(doc_id, now_ms)?.is_some();
        self.sync_into_state(state, now_ms);
        Ok(undone)
    }
}

mod ops;
