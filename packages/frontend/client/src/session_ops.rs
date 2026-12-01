//! Authoritative document-lifecycle mutations on [`WorkspaceSession`] (rename, trash, restore,
//! permanent delete, journal binding, folder placement, and WAL flush queue management).

use std::collections::BTreeMap;

use affine_store::{
    sync::{PushDocIntent, SpaceSyncState},
    workspace_db::{DocPropertiesRow, FolderRow, PendingDocUpdate, WorkspaceDbTableName},
};
use blocksuite_editor::EditorDocId;
use blocksuite_playground_doc::read::BlockContent;

use crate::{
    ClientError, ClientResult,
    doc_sync::driver::{is_non_empty_update, parse_db_table_doc_id},
    session::{WorkspaceSession, rotate_page_client_if_required},
};

impl WorkspaceSession {
    pub(crate) fn push_local_doc_update(
        &mut self,
        doc_id: impl Into<String>,
        update: Vec<u8>,
        intent: PushDocIntent,
        now_ms: i64,
    ) -> ClientResult<i64> {
        let doc_id = doc_id.into();
        let watermark_ms = self.doc_sync.next_local_clock_ms(&doc_id, now_ms);
        self.sync
            .push_doc_update(doc_id.clone(), update, intent, now_ms)?;
        self.doc_sync.mark_local_write(&doc_id);
        Ok(watermark_ms)
    }

    /// Resend existing local state of `doc_id` for cold-start reconciliation. The push writes no
    /// new SQLite row, so it never advances the local clock of the document.
    pub(crate) fn push_reconcile_doc_update(
        &mut self,
        doc_id: &str,
        update: Vec<u8>,
        intent: PushDocIntent,
        now_ms: i64,
    ) -> ClientResult<()> {
        self.sync
            .push_doc_update(doc_id.to_string(), update, intent, now_ms)?;
        self.doc_sync.record_reconcile_push_dispatched(doc_id);
        Ok(())
    }

    pub(crate) fn drain_directory_updates_stamped(&mut self, watermark_ms: i64) {
        let updates = self
            .directory
            .lock_directory()
            .db_mut()
            .drain_pending_updates();
        for u in updates {
            self.pending_persist_updates.push((u, Some(watermark_ms)));
        }
    }

    /// Merge authoritative local Yjs V1 CRDT update bytes (for example produced by an embedded
    /// `PlaygroundView`) into this session's `PageDocSession`, updating the directory snapshot,
    /// `SpaceSyncEngine`, and `pending_persist_updates` whenever the encoded CRDT state
    /// (`StructStore` or `DeleteSet`) advances.
    pub fn merge_local_doc_update(
        &mut self,
        doc_id: &str,
        update_v1: &[u8],
        now_ms: i64,
    ) -> ClientResult<bool> {
        if update_v1.is_empty()
            || update_v1 == [0, 0]
            || self.doc_sync.is_permanently_deleted(doc_id)
        {
            return Ok(false);
        }
        let is_open = self.open_docs.contains_key(doc_id);
        let page_opt = if is_open {
            self.open_docs.get_mut(doc_id)
        } else {
            self.unopened_unpushed_docs.get_mut(doc_id)
        };
        let Some(page) = page_opt else {
            // Document is not yet hydrated from SQLite; stage the delta without inserting an
            // empty PageDocSession into `open_docs` so later hydration merges with the disk base.
            let wm = self.push_local_doc_update(
                doc_id,
                update_v1.to_vec(),
                PushDocIntent::Update,
                now_ms,
            )?;
            self.unhydrated_pending_deltas
                .entry(doc_id.to_string())
                .or_default()
                .push((update_v1.to_vec(), Some(wm), false));
            self.push_stamped_persist_update(
                PendingDocUpdate {
                    doc_id: doc_id.to_string(),
                    update: update_v1.to_vec(),
                },
                Some(wm),
            );
            return Ok(true);
        };
        let before_sv = page
            .encode_state_vector_v1()
            .map_err(|e| ClientError::Store(e.to_string()))?;
        let before_state = page
            .encode_update_v1()
            .map_err(|e| ClientError::Store(e.to_string()))?;
        page.apply_remote_update_v1(update_v1)
            .map_err(|e| ClientError::Store(e.to_string()))?;
        rotate_page_client_if_required(page)?;
        let after_state = page
            .encode_update_v1()
            .map_err(|e| ClientError::Store(e.to_string()))?;
        if before_state == after_state {
            return Ok(false);
        }
        let diff = page
            .encode_diff_v1(&before_sv)
            .ok()
            .filter(|b| !b.is_empty() && b.as_slice() != [0, 0])
            .unwrap_or(after_state);
        let page_snap = page.read_page_snapshot().ok();
        let page_rev = page.revision();
        if is_open && let Some(snap) = page_snap {
            if let Some(root) = &snap.root
                && let BlockContent::Page { title } = &root.content
            {
                let root_update = {
                    let mut dir = self.directory.lock_directory();
                    let current = dir
                        .db()
                        .root()
                        .get_page(doc_id)
                        .ok()
                        .flatten()
                        .map(|p| p.title);
                    if current
                        .as_deref()
                        .is_some_and(|t| t != title.plain.as_str())
                    {
                        dir.db_mut()
                            .rename_page(doc_id, &title.plain)
                            .map_err(|e| ClientError::Store(e.to_string()))?
                    } else {
                        None
                    }
                };
                if let Some(bytes) = root_update {
                    let root_wm = self.push_local_doc_update(
                        self.space_id.clone(),
                        bytes,
                        PushDocIntent::Update,
                        now_ms,
                    )?;
                    self.drain_directory_updates_stamped(root_wm);
                }
            }
            self.directory.upsert_doc_snapshot(
                &EditorDocId::new(doc_id),
                std::sync::Arc::new(snap),
                page_rev,
            );
        }
        let wm = self.push_local_doc_update(doc_id, diff.clone(), PushDocIntent::Update, now_ms)?;
        self.push_stamped_persist_update(
            PendingDocUpdate {
                doc_id: doc_id.to_string(),
                update: diff,
            },
            Some(wm),
        );
        Ok(true)
    }

    /// Rename `doc_id` authoritatively in both `WorkspaceRootDoc` (`meta.pages`) and its open
    /// `PageDocSession` (`affine:page` `prop:title`), queuing root and page CRDT updates for
    /// `SpaceSyncEngine` and SQLite WAL persistence.
    pub fn rename_document(
        &mut self,
        doc_id: &str,
        new_title: &str,
        now_ms: i64,
    ) -> ClientResult<bool> {
        let mut changed = false;
        let root_update = {
            let mut dir = self.directory.lock_directory();
            dir.db_mut()
                .rename_page(doc_id, new_title)
                .map_err(|e| ClientError::Store(e.to_string()))?
        };
        if let Some(bytes) = root_update {
            let wm = self.push_local_doc_update(
                self.space_id.clone(),
                bytes,
                PushDocIntent::Update,
                now_ms,
            )?;
            self.drain_directory_updates_stamped(wm);
            changed = true;
        }
        if let Some(page) = self.open_docs.get_mut(doc_id) {
            let snap = page
                .read_page_snapshot()
                .map_err(|e| ClientError::Store(e.to_string()))?;
            if let Some(root) = &snap.root
                && let BlockContent::Page { title } = &root.content
                && title.plain != new_title
            {
                let before_sv = page
                    .encode_state_vector_v1()
                    .map_err(|e| ClientError::Store(e.to_string()))?;
                let before_state = page
                    .encode_update_v1()
                    .map_err(|e| ClientError::Store(e.to_string()))?;
                let ts = now_ms.max(0) as u64;
                let old_len = title.plain.encode_utf16().count() as u64;
                if old_len > 0 {
                    page.remove_text(&root.id, "prop:title", 0, old_len, ts)
                        .map_err(|e| ClientError::Store(e.to_string()))?;
                }
                if !new_title.is_empty() {
                    page.insert_text(&root.id, "prop:title", 0, new_title, ts)
                        .map_err(|e| ClientError::Store(e.to_string()))?;
                }
                let after_state = page
                    .encode_update_v1()
                    .map_err(|e| ClientError::Store(e.to_string()))?;
                if before_state != after_state {
                    let encoded_diff = page
                        .encode_diff_v1(&before_sv)
                        .map_err(|e| ClientError::Store(e.to_string()))?;
                    let diff = if is_non_empty_update(&encoded_diff) {
                        encoded_diff
                    } else {
                        after_state
                    };
                    let updated_snap = page
                        .read_page_snapshot()
                        .map_err(|e| ClientError::Store(e.to_string()))?;
                    let page_rev = page.revision();
                    self.directory.upsert_doc_snapshot(
                        &EditorDocId::new(doc_id),
                        std::sync::Arc::new(updated_snap),
                        page_rev,
                    );
                    let wm = self.push_local_doc_update(
                        doc_id,
                        diff.clone(),
                        PushDocIntent::Update,
                        now_ms,
                    )?;
                    self.push_stamped_persist_update(
                        PendingDocUpdate {
                            doc_id: doc_id.to_string(),
                            update: diff,
                        },
                        Some(wm),
                    );
                    changed = true;
                }
            }
        }
        Ok(changed)
    }

    /// Soft-delete (trash) `doc_id` in `WorkspaceRootDoc` and queue the root update for sync/WAL.
    pub fn trash_document(&mut self, doc_id: &str, now_ms: i64) -> ClientResult<bool> {
        let root_update = {
            let mut dir = self.directory.lock_directory();
            dir.db_mut()
                .trash_page(doc_id, now_ms)
                .map_err(|e| ClientError::Store(e.to_string()))?
        };
        if let Some(bytes) = root_update {
            let wm = self.push_local_doc_update(
                self.space_id.clone(),
                bytes,
                PushDocIntent::Update,
                now_ms,
            )?;
            self.drain_directory_updates_stamped(wm);
            return Ok(true);
        }
        Ok(false)
    }

    /// Restore a trashed `doc_id` in `WorkspaceRootDoc` and queue the root update for sync/WAL.
    pub fn restore_document(&mut self, doc_id: &str, now_ms: i64) -> ClientResult<bool> {
        let root_update = {
            let mut dir = self.directory.lock_directory();
            dir.db_mut()
                .restore_page(doc_id)
                .map_err(|e| ClientError::Store(e.to_string()))?
        };
        if let Some(bytes) = root_update {
            let wm = self.push_local_doc_update(
                self.space_id.clone(),
                bytes,
                PushDocIntent::Update,
                now_ms,
            )?;
            self.drain_directory_updates_stamped(wm);
            return Ok(true);
        }
        Ok(false)
    }

    /// Permanently delete `doc_id` from `WorkspaceRootDoc` (`meta.pages` and `spaces`), evict any
    /// in-memory open page session, discard queued offline pushes for `doc_id`, issue
    /// `space:delete-doc` when connected, and queue `doc_id` for SQLite WAL row deletion
    /// (`updates`, `snapshots`, `clocks`, `indexer_sync`) plus a durable tombstone in `peer_clocks`.
    pub fn delete_document_permanently(&mut self, doc_id: &str, now_ms: i64) -> ClientResult<bool> {
        let root_update = {
            let mut dir = self.directory.lock_directory();
            dir.db_mut()
                .delete_page(doc_id)
                .map_err(|e| ClientError::Store(e.to_string()))?
        };
        self.open_docs.remove(doc_id);
        self.unopened_unpushed_docs.remove(doc_id);
        self.unhydrated_pending_deltas.remove(doc_id);
        self.sync.discard_offline_writes_for_doc(doc_id);
        self.doc_sync.mark_permanently_deleted(doc_id);
        if self.active_doc_id.as_deref() == Some(doc_id) {
            self.active_doc_id = None;
        }
        self.pending_persist_updates
            .retain(|(u, _)| u.doc_id != doc_id);
        if !self.pending_deleted_docs.iter().any(|d| d == doc_id) {
            self.pending_deleted_docs.push(doc_id.to_string());
        }
        if self.sync.state() == SpaceSyncState::Ready
            && self.sync.delete_doc(doc_id, now_ms).is_ok()
        {
            self.doc_sync.mark_delete_in_flight(doc_id);
        }
        if let Some(bytes) = root_update {
            let wm = self.push_local_doc_update(
                self.space_id.clone(),
                bytes,
                PushDocIntent::Update,
                now_ms,
            )?;
            self.drain_directory_updates_stamped(wm);
            return Ok(true);
        }
        Ok(false)
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn seed_persisted_delete_tombstones(&mut self, doc_ids: Vec<String>) {
        self.doc_sync.seed_persisted_delete_tombstones(doc_ids);
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn seed_acked_local_delete_tombstones(&mut self, doc_ids: Vec<String>) {
        self.doc_sync.seed_acked_local_delete_tombstones(doc_ids);
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn seed_unpushed_docs(&mut self, doc_clocks: Vec<(String, i64)>) {
        self.doc_sync.seed_unpushed_docs(doc_clocks);
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn seed_unpushed_subdoc_baseline(
        &mut self,
        doc_id: String,
        page: blocksuite_playground_doc::session::PageDocSession,
    ) {
        if !self.doc_sync.is_permanently_deleted(&doc_id) && !self.open_docs.contains_key(&doc_id) {
            self.unopened_unpushed_docs.insert(doc_id, page);
        }
    }

    /// Unopened subdocs with local changes that the server has not acknowledged, up to the free
    /// slots of a batch of `limit` in-memory unopened subdocs. Empty while the session is offline.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn unpushed_subdocs_to_hydrate(&self, limit: usize) -> Vec<String> {
        if self.sync.state() != SpaceSyncState::Ready {
            return Vec::new();
        }
        self.doc_sync
            .pending_push_doc_ids()
            .into_iter()
            .filter(|id| {
                !self.has_local_state(id)
                    && self.doc_sync.needs_reconcile_push(id)
                    && !self.doc_sync.is_load_in_flight(id)
            })
            .take(limit.saturating_sub(self.unopened_unpushed_docs.len()))
            .collect()
    }

    /// Drop unopened subdocs whose local changes the server holds and SQLite records as pushed.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn release_settled_unopened_docs(&mut self) {
        let doc_sync = &self.doc_sync;
        self.unopened_unpushed_docs
            .retain(|id, _| !doc_sync.is_settled(id));
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn take_unopened_unpushed_doc(
        &mut self,
        doc_id: &str,
    ) -> Option<blocksuite_playground_doc::session::PageDocSession> {
        self.unopened_unpushed_docs.remove(doc_id)
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn has_unhydrated_pending_deltas(&self, doc_id: &str) -> bool {
        self.unhydrated_pending_deltas
            .get(doc_id)
            .is_some_and(|deltas| !deltas.is_empty())
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn replay_unhydrated_deltas_into(
        &self,
        doc_id: &str,
        page: &mut blocksuite_playground_doc::session::PageDocSession,
    ) {
        if let Some(deltas) = self.unhydrated_pending_deltas.get(doc_id) {
            for (delta, _, _) in deltas {
                if is_non_empty_update(delta) && page.apply_remote_update_v1(delta).is_ok() {
                    let _ = rotate_page_client_if_required(page);
                }
            }
        }
    }

    pub fn is_permanently_deleted(&self, doc_id: &str) -> bool {
        self.doc_sync.is_permanently_deleted(doc_id)
    }

    pub(crate) fn apply_remote_update_bytes(
        &mut self,
        doc_id: &str,
        update_v1: &[u8],
        now_ms: i64,
    ) -> ClientResult<Option<i64>> {
        if !is_non_empty_update(update_v1) {
            return Ok(None);
        }
        if doc_id == self.space_id {
            self.directory
                .lock_directory()
                .db_mut()
                .apply_remote_root_update(update_v1)?;
            let wm = self.doc_sync.next_local_clock_ms(doc_id, now_ms);
            self.push_stamped_persist_update(
                PendingDocUpdate {
                    doc_id: doc_id.to_string(),
                    update: update_v1.to_vec(),
                },
                Some(wm),
            );
            return Ok(Some(wm));
        }
        if doc_id.starts_with("db$") {
            return self.apply_remote_db_table_update(doc_id, update_v1, now_ms);
        }
        if self.doc_sync.is_permanently_deleted(doc_id) {
            return Ok(None);
        }
        let wm = self.doc_sync.next_local_clock_ms(doc_id, now_ms);
        if let Some(page) = self.open_docs.get_mut(doc_id) {
            page.apply_remote_update_v1(update_v1)
                .map_err(|e| ClientError::Store(e.to_string()))?;
            rotate_page_client_if_required(page)?;
            if let Ok(snap) = page.read_page_snapshot() {
                self.directory.upsert_doc_snapshot(
                    &EditorDocId::new(doc_id),
                    std::sync::Arc::new(snap),
                    page.revision(),
                );
            }
            self.push_stamped_persist_update(
                PendingDocUpdate {
                    doc_id: doc_id.to_string(),
                    update: update_v1.to_vec(),
                },
                Some(wm),
            );
        } else if let Some(page) = self.unopened_unpushed_docs.get_mut(doc_id) {
            page.apply_remote_update_v1(update_v1)
                .map_err(|e| ClientError::Store(e.to_string()))?;
            rotate_page_client_if_required(page)?;
            self.push_stamped_persist_update(
                PendingDocUpdate {
                    doc_id: doc_id.to_string(),
                    update: update_v1.to_vec(),
                },
                Some(wm),
            );
        } else {
            // Unhydrated non-tombstoned subdoc: stage in memory; SQLite flush persists it only
            // when a baseline already exists on disk (never writing a skeletonless partial row).
            self.unhydrated_pending_deltas
                .entry(doc_id.to_string())
                .or_default()
                .push((update_v1.to_vec(), Some(wm), true));
        }
        Ok(Some(wm))
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn unhydrated_delta_doc_ids(&self) -> Vec<String> {
        self.unhydrated_pending_deltas
            .iter()
            .filter(|(_, deltas)| deltas.iter().any(|(_, _, persist)| *persist))
            .map(|(id, _)| id.clone())
            .collect()
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn drain_unhydrated_deltas_for_docs(
        &mut self,
        doc_ids: &[String],
    ) -> Vec<(PendingDocUpdate, Option<i64>)> {
        let mut out = Vec::new();
        for id in doc_ids {
            if let Some(deltas) = self.unhydrated_pending_deltas.remove(id) {
                for (update, ts, persist) in deltas {
                    if persist {
                        out.push((
                            PendingDocUpdate {
                                doc_id: id.clone(),
                                update,
                            },
                            ts,
                        ));
                    }
                }
            }
        }
        out
    }

    /// Restore drained deletion, tombstone-clear, server-held, and update queues after a failed
    /// or cancelled atomic SQLite flush so a subsequent retry commits the exact same mutations
    /// without loss.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn restore_failed_flush(
        &mut self,
        mut deleted_docs: Vec<String>,
        acked_remote_deletes: Vec<String>,
        server_held_docs: Vec<String>,
        mut updates: Vec<(PendingDocUpdate, Option<i64>)>,
    ) {
        for existing in std::mem::take(&mut self.pending_deleted_docs) {
            if !deleted_docs.iter().any(|d| d == &existing) {
                deleted_docs.push(existing);
            }
        }
        self.pending_deleted_docs = deleted_docs;
        self.doc_sync
            .restore_acked_deletes_after_failed_flush(acked_remote_deletes);
        self.doc_sync.restore_server_held_docs(server_held_docs);
        let mut tail = std::mem::take(&mut self.pending_persist_updates);
        updates.append(&mut tail);
        self.pending_persist_updates = updates;
    }

    /// Drain document IDs permanently deleted since the last SQLite flush.
    pub fn drain_pending_deleted_docs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_deleted_docs)
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn drain_acked_remote_deletes_for_flush(&mut self) -> Vec<String> {
        self.doc_sync.drain_acked_deletes_for_flush()
    }

    /// Encode the in-memory state of each document that the server holds in whole, for the next
    /// flush to advance `peer_clocks.pushed_clock`. A document without in-memory state stays
    /// pending, and a later session reconciles it.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn drain_server_held_states_for_flush(&mut self) -> Vec<(String, Vec<u8>)> {
        self.doc_sync
            .drain_server_held_docs()
            .into_iter()
            .filter_map(|id| {
                let state = self.local_doc_state_v1(&id)?;
                Some((id, state))
            })
            .collect()
    }

    /// Bind `doc_id` to a journal `date` in `db$docProperties` while preserving any existing
    /// properties on that row, and queue the table update for `SpaceSyncEngine` and SQLite WAL.
    pub fn set_doc_journal_date(
        &mut self,
        doc_id: &str,
        date: &str,
        now_ms: i64,
    ) -> ClientResult<()> {
        let diff = {
            let mut dir = self.directory.lock_directory();
            let existing = match dir.db().db_table(WorkspaceDbTableName::DocProperties) {
                Some(table) => table
                    .get_row::<DocPropertiesRow>(doc_id)
                    .map_err(|e| ClientError::Store(e.to_string()))?,
                None => None,
            };
            let mut row = existing.unwrap_or_else(|| DocPropertiesRow {
                id: doc_id.to_string(),
                primary_mode: Some("page".to_string()),
                edgeless_color_theme: None,
                journal: None,
                page_width: None,
                is_template: None,
                integration_type: None,
                created_by: None,
                updated_by: None,
                custom_fields: BTreeMap::new(),
            });
            row.journal = Some(date.to_string());
            dir.db_mut()
                .upsert_db_row(WorkspaceDbTableName::DocProperties, &row)
                .map_err(|e| ClientError::Store(e.to_string()))?
        };
        if is_non_empty_update(&diff) {
            let wm = self.push_local_doc_update(
                WorkspaceDbTableName::DocProperties.local_doc_id(),
                diff,
                PushDocIntent::Update,
                now_ms,
            )?;
            self.drain_directory_updates_stamped(wm);
        }
        Ok(())
    }

    /// Upsert a folder placement row in `db$folders` and queue the table update for
    /// `SpaceSyncEngine` and SQLite WAL persistence.
    pub fn upsert_folder_row(&mut self, row: &FolderRow, now_ms: i64) -> ClientResult<()> {
        let diff = {
            let mut dir = self.directory.lock_directory();
            dir.db_mut()
                .upsert_db_row(WorkspaceDbTableName::Folders, row)
                .map_err(|e| ClientError::Store(e.to_string()))?
        };
        if is_non_empty_update(&diff) {
            let wm = self.push_local_doc_update(
                WorkspaceDbTableName::Folders.local_doc_id(),
                diff,
                PushDocIntent::Update,
                now_ms,
            )?;
            self.drain_directory_updates_stamped(wm);
        }
        Ok(())
    }

    /// Enqueue externally returned `PendingDocUpdate`s so a subsequent `drain_pending_persist_updates`
    /// persists them atomically to SQLite WAL.
    pub fn enqueue_pending_persist_updates(&mut self, updates: Vec<PendingDocUpdate>) {
        for u in updates {
            self.pending_persist_updates.push((u, None));
        }
    }

    pub(crate) fn apply_remote_db_table_update(
        &mut self,
        doc_id: &str,
        update_v1: &[u8],
        now_ms: i64,
    ) -> ClientResult<Option<i64>> {
        if let Some(table) = parse_db_table_doc_id(doc_id) {
            self.directory
                .lock_directory()
                .db_mut()
                .load_db_table(table, update_v1)?;
        }
        let wm = self.doc_sync.next_local_clock_ms(doc_id, now_ms);
        self.push_stamped_persist_update(
            PendingDocUpdate {
                doc_id: doc_id.to_string(),
                update: update_v1.to_vec(),
            },
            Some(wm),
        );
        Ok(Some(wm))
    }
}
