//! Native SQLite WAL persistence adapter for [`WorkspaceSession`].
//!
//! Opens `<base_dir>/<spaceId>.db` in place using `affine_store::sqlite::SqliteDocStorage`
//! (5-step frozen `0.27.5` schema, WAL mode, `synchronous = FULL`, `foreign_keys = ON`).

use std::path::Path;

use affine_store::{
    sqlite::{
        BlobRecord, PendingBlobUpload, SetBlob, SqliteDocStorage, millis_to_naive_utc,
        naive_utc_to_millis, resolve_workspace_db_path,
    },
    sync::SpaceSyncEvent,
    workspace_db::{PendingDocUpdate, WORKSPACE_DB_TABLE_NAMES, WorkspaceDb, WorkspaceDbTableName},
};
use blocksuite_playground_doc::session::PageDocSession;

use crate::{
    ClientError, ClientResult,
    blob_ingest::IngestedBlobRecord,
    host::{HostBridge, HostKind},
    session::WorkspaceSession,
};

/// Most unopened subdocs with unpushed local changes that a session holds in memory at once.
const UNPUSHED_SUBDOC_BATCH: usize = 16;

/// Native SQLite WAL workspace store bound to a single `<spaceId>.db`.
pub struct SqliteWorkspaceStore {
    space_id: String,
    storage: SqliteDocStorage,
}

impl SqliteWorkspaceStore {
    /// Open or create `<base_dir>/workspaces/<space_type>/<peer>/<space_id>.db` in WAL mode and
    /// apply the 5-step schema migrations.
    pub async fn open(
        base_dir: &Path,
        space_type: &str,
        peer: &str,
        space_id: &str,
    ) -> ClientResult<Self> {
        let db_path = resolve_workspace_db_path(base_dir, space_type, peer, space_id)?;
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| ClientError::Store(format!("creating workspace dir: {e}")))?;
        }
        let storage = SqliteDocStorage::new(db_path.to_string_lossy().to_string());
        storage.connect().await?;
        storage.set_space_id(space_id).await?;
        Ok(Self {
            space_id: space_id.to_string(),
            storage,
        })
    }

    /// Open an existing `.db` / `.affine` SQLite workspace file in read-only mode
    /// (`read_only(true)`, `immutable(false)`): zero migrations and zero compaction writeback
    /// while preserving SHM/WAL visibility for concurrent writers.
    pub async fn open_existing_file(db_path: &Path) -> ClientResult<Self> {
        let storage = SqliteDocStorage::open_read_only(db_path.to_string_lossy().to_string());
        let space_id = storage.get_space_id().await?.ok_or_else(|| {
            ClientError::Store("workspace SQLite file has no stored space_id".into())
        })?;
        Ok(Self { space_id, storage })
    }

    /// Open a standalone static `.affine` / `.db` backup archive with `immutable(true)` and zero
    /// `-wal` / `-shm` sidecar creation.
    pub async fn open_backup_immutable_file(db_path: &Path) -> ClientResult<Self> {
        let storage =
            SqliteDocStorage::open_backup_immutable(db_path.to_string_lossy().to_string())?;
        let space_id = storage.get_space_id().await?.ok_or_else(|| {
            ClientError::Store("workspace SQLite file has no stored space_id".into())
        })?;
        Ok(Self { space_id, storage })
    }

    /// Open an isolated in-memory SQLite store for deterministic tests.
    pub async fn open_in_memory(space_id: &str) -> ClientResult<Self> {
        let storage = SqliteDocStorage::new(":memory:");
        storage.connect().await?;
        storage.set_space_id(space_id).await?;
        Ok(Self {
            space_id: space_id.to_string(),
            storage,
        })
    }

    pub fn space_id(&self) -> &str {
        &self.space_id
    }

    pub fn storage(&self) -> &SqliteDocStorage {
        &self.storage
    }

    /// Load or initialize a [`WorkspaceSession`] from the persisted root document and `db$*`
    /// metadata tables. Subdocs hydrate lazily on demand via [`Self::open_or_hydrate_document`].
    /// When `server_id` is not empty, the session records the IDs and clocks of the documents
    /// whose local changes are not yet pushed to that server, and loads no subdoc for them:
    /// [`Self::flush_session_mutations`] loads them in small batches once connected.
    pub async fn load_workspace_session(
        &self,
        user_id: &str,
        client_id: u64,
        host_kind: HostKind,
        server_id: &str,
        base_url: &str,
        now_ms: i64,
    ) -> ClientResult<WorkspaceSession> {
        let root_opt = self.storage.get_doc(&self.space_id).await?;
        let db = if let Some(root_rec) = root_opt {
            let mut loaded_tables: Vec<(WorkspaceDbTableName, Vec<u8>)> = Vec::new();
            for &table in WORKSPACE_DB_TABLE_NAMES {
                if let Some(rec) = self.storage.get_doc(&table.local_doc_id()).await? {
                    loaded_tables.push((table, rec.bin));
                }
            }
            let table_refs: Vec<(WorkspaceDbTableName, &[u8])> = loaded_tables
                .iter()
                .map(|(t, bin)| (*t, bin.as_slice()))
                .collect();
            WorkspaceDb::from_root_update_v1(
                &self.space_id,
                user_id,
                client_id,
                &root_rec.bin,
                &table_refs,
            )?
        } else if self.storage.is_read_only() {
            return Err(ClientError::Store(
                "read-only workspace SQLite file has no root document".into(),
            ));
        } else {
            let mut fresh = WorkspaceDb::new(&self.space_id, user_id, client_id);
            fresh.initialize_meta()?;
            let init_updates = fresh.drain_pending_updates();
            if !init_updates.is_empty() {
                let committed = self
                    .storage
                    .push_updates_batch(&init_updates, None, now_ms)
                    .await?;
                if let Some((_, ts)) = committed.iter().find(|(id, _)| id == &self.space_id) {
                    self.storage
                        .set_peer_pushed_clock(server_id, &self.space_id, *ts)
                        .await?;
                }
            }
            fresh
        };

        let root_is_empty_bootstrap = db
            .root()
            .list_pages()
            .map(|pages| pages.is_empty())
            .unwrap_or(false)
            && db
                .root()
                .subdoc_guids()
                .map(|guids| guids.is_empty())
                .unwrap_or(false);

        let mut session = WorkspaceSession::from_workspace_db(
            db, client_id, host_kind, server_id, base_url, now_ms,
        )?;
        session.has_sqlite_backing = !self.storage.is_read_only();
        let all_deleted = self.storage.list_permanently_deleted_doc_ids().await?;
        let deleted_set: std::collections::HashSet<&str> =
            all_deleted.iter().map(String::as_str).collect();
        let disk_docs: Vec<String> = self
            .storage
            .get_doc_clocks(None)
            .await?
            .into_iter()
            .map(|c| c.doc_id)
            .filter(|doc_id| !deleted_set.contains(doc_id.as_str()))
            .collect();
        if !self.storage.is_read_only() {
            let pending_remote_deletes =
                self.storage.list_pending_remote_delete_tombstones().await?;
            let unpushed: Vec<(String, i64)> = if server_id.trim().is_empty() {
                Vec::new()
            } else {
                self.storage.list_unpushed_doc_clocks(server_id).await?
            }
            .into_iter()
            .filter(|(doc_id, _)| {
                !deleted_set.contains(doc_id.as_str())
                    && !(root_is_empty_bootstrap && doc_id == &self.space_id)
            })
            .collect();
            session.seed_persisted_delete_tombstones(pending_remote_deletes);
            session.seed_unpushed_docs(unpushed);
        }
        session.seed_acked_local_delete_tombstones(all_deleted);
        session.seed_disk_baseline_docs(disk_docs);
        Ok(session)
    }

    /// Lazily open `doc_id` from local SQLite WAL (`updates` + `snapshots`): returns immediately
    /// if already hydrated in `session`, verifies that a complete root page baseline is present,
    /// and registers it in `session`. When connected, initiates a deduplicated incremental or
    /// full `space:load-doc`. Returns [`ClientError::DocNotFound`] if tombstoned, confirmed
    /// absent on the server, or absent in a strictly read-only backup, and
    /// [`ClientError::DocumentLoading`] while waiting for remote hydration.
    pub async fn open_or_hydrate_document<'a>(
        &self,
        session: &'a mut WorkspaceSession,
        doc_id: &str,
        now_ms: i64,
    ) -> ClientResult<&'a PageDocSession> {
        if session.is_permanently_deleted(doc_id) {
            return Err(ClientError::DocNotFound(doc_id.to_string()));
        }
        if session.is_doc_loaded(doc_id) {
            session.ensure_loaded_doc_synced(doc_id, now_ms);
            return session.open_document(doc_id);
        }
        let from_unopened = session.take_unopened_unpushed_doc(doc_id);
        let was_unopened = from_unopened.is_some();
        let has_pending_deltas = session.has_unhydrated_pending_deltas(doc_id);
        let candidate = match from_unopened {
            Some(page) => Some((page, None)),
            None => match self.load_doc_page(doc_id, session.client_id()).await? {
                Some((page, clock_ms)) => Some((page, Some(clock_ms))),
                None if has_pending_deltas => Some((
                    PageDocSession::new(doc_id, session.client_id())
                        .map_err(|e| ClientError::Store(e.to_string()))?,
                    None,
                )),
                None => None,
            },
        };
        if let Some((mut page, clock_ms)) = candidate {
            if has_pending_deltas {
                session.replay_unhydrated_deltas_into(doc_id, &mut page);
            }
            let has_root_baseline = page
                .read_page_snapshot()
                .ok()
                .and_then(|snap| snap.root)
                .is_some();
            if has_root_baseline {
                // Another session can write this document after this session started: push those
                // rows through reconciliation instead of counting them as already pushed.
                let server_id = session.auth().server_id().to_string();
                if let Some(clock_ms) = clock_ms
                    && !server_id.trim().is_empty()
                    && !self.storage.is_read_only()
                    && !session.doc_sync().needs_reconcile_push(doc_id)
                    && self
                        .storage
                        .get_peer_pushed_clock(&server_id, doc_id)
                        .await?
                        .is_none_or(|pushed| naive_utc_to_millis(pushed.timestamp) < clock_ms)
                {
                    session.seed_unpushed_docs(vec![(doc_id.to_string(), clock_ms)]);
                }
                session.register_loaded_doc(doc_id, page);
                session.ensure_loaded_doc_synced(doc_id, now_ms);
                return session.open_document(doc_id);
            }
            if was_unopened {
                session.seed_unpushed_subdoc_baseline(doc_id.to_string(), page);
            }
        }
        if self.storage.is_read_only() {
            return Err(ClientError::DocNotFound(doc_id.to_string()));
        }
        session.request_remote_doc_load(doc_id, now_ms)
    }

    /// Atomically flush all pending CRDT updates, permanent document deletions, durable
    /// remote-delete tombstones, server-acknowledged tombstone removals, and `pushed_clock`
    /// advances from `session` inside one `BEGIN IMMEDIATE` SQLite transaction.
    /// `pushed_clock` advances only over the SQLite rows that the in-memory state of a document
    /// contains while the server holds that whole state, so rows of another writer stay pending.
    ///
    /// Host contract: while the session is connected, or while it has unsettled sync work or
    /// unpushed subdocs, the host must call this method periodically even when no new local edit
    /// waits. Only this call pushes the documents that changed offline and were never opened, and
    /// only this call releases the subdocs that the server acknowledged. A host that flushes only
    /// after local edits leaves those documents unpushed. [`Self::on_sync_tick`] runs this flush on
    /// each sync timer tick.
    ///
    /// After the commit, unopened subdocs with no change left to push leave memory, and while
    /// the session is connected the flush loads the next batch of unopened subdocs with unpushed
    /// local changes and starts their reconciliation, so the periodic flush of a host drives them
    /// to the server.
    /// Cancellation-safe: if the returned future is dropped before commit or fails, an RAII guard
    /// restores all drained queues in `session` so a subsequent retry commits without loss.
    /// Returns the number of committed update rows.
    pub async fn flush_session_mutations(
        &self,
        session: &mut WorkspaceSession,
        peer: Option<&str>,
        now_ms: i64,
    ) -> ClientResult<usize> {
        let written = self.commit_session_mutations(session, peer, now_ms).await?;
        session.release_settled_unopened_docs();
        self.hydrate_unpushed_subdocs(session, now_ms).await?;
        Ok(written)
    }

    /// Run one periodic sync tick of a host: flush `session` with
    /// [`Self::flush_session_mutations`], then advance its sync timers and send the frames that
    /// the flush and the timers queued to `host`. Hosts call this on every sync timer tick and
    /// give each returned event to the shell.
    pub async fn on_sync_tick(
        &self,
        session: &mut WorkspaceSession,
        host: &mut dyn HostBridge,
        ws_url: &str,
        now_ms: i64,
    ) -> ClientResult<Vec<SpaceSyncEvent>> {
        self.flush_session_mutations(session, None, now_ms).await?;
        session.on_tick(host, ws_url, now_ms)
    }

    pub(crate) async fn commit_session_mutations(
        &self,
        session: &mut WorkspaceSession,
        peer: Option<&str>,
        now_ms: i64,
    ) -> ClientResult<usize> {
        struct FlushRollbackGuard<'a> {
            session: &'a mut WorkspaceSession,
            deleted: Vec<String>,
            acked_remote_deletes: Vec<String>,
            server_held_states: Vec<(String, Vec<u8>)>,
            stamped_updates: Vec<(PendingDocUpdate, Option<i64>)>,
            committed: bool,
        }

        impl Drop for FlushRollbackGuard<'_> {
            fn drop(&mut self) {
                if !self.committed {
                    let deleted = std::mem::take(&mut self.deleted);
                    let acked_remote_deletes = std::mem::take(&mut self.acked_remote_deletes);
                    let server_held_docs = std::mem::take(&mut self.server_held_states)
                        .into_iter()
                        .map(|(id, _)| id)
                        .collect();
                    let stamped_updates = std::mem::take(&mut self.stamped_updates);
                    self.session.restore_failed_flush(
                        deleted,
                        acked_remote_deletes,
                        server_held_docs,
                        stamped_updates,
                    );
                }
            }
        }

        let mut existing_unhydrated = Vec::new();
        let mut missing_unhydrated = Vec::new();
        for doc_id in session.unhydrated_delta_doc_ids() {
            if self.storage.get_doc_clock(&doc_id).await?.is_some() {
                existing_unhydrated.push(doc_id);
            } else {
                missing_unhydrated.push(doc_id);
            }
        }
        if !missing_unhydrated.is_empty() {
            session.discard_remote_unhydrated_deltas_without_baseline(&missing_unhydrated);
        }
        let deleted = session.drain_pending_deleted_docs();
        let acked_remote_deletes = session.drain_acked_remote_deletes_for_flush();
        let server_held_states = session.drain_server_held_states_for_flush();
        let mut stamped_updates = session.drain_stamped_persist_updates();
        stamped_updates.extend(session.drain_unhydrated_deltas_for_docs(&existing_unhydrated));
        if deleted.is_empty()
            && acked_remote_deletes.is_empty()
            && server_held_states.is_empty()
            && stamped_updates.is_empty()
        {
            return Ok(0);
        }
        let sync_peer = peer
            .map(str::to_string)
            .unwrap_or_else(|| session.auth().server_id().to_string());
        let mut rollback = FlushRollbackGuard {
            session,
            deleted,
            acked_remote_deletes,
            server_held_states,
            stamped_updates,
            committed: false,
        };
        let acked_set: std::collections::HashSet<&str> = rollback
            .acked_remote_deletes
            .iter()
            .map(String::as_str)
            .collect();
        let tombstone_remote_deletes: Vec<String> = rollback
            .deleted
            .iter()
            .filter(|id| !acked_set.contains(id.as_str()))
            .cloned()
            .collect();
        let updates: Vec<PendingDocUpdate> = rollback
            .stamped_updates
            .iter()
            .map(|(u, _)| u.clone())
            .collect();
        let update_timestamps: Vec<Option<i64>> =
            rollback.stamped_updates.iter().map(|(_, ts)| *ts).collect();
        let written = self
            .storage
            .apply_session_mutations_atomic(
                &rollback.deleted,
                &tombstone_remote_deletes,
                &rollback.acked_remote_deletes,
                &updates,
                &update_timestamps,
                peer,
                Some((sync_peer.as_str(), &rollback.server_held_states)),
                now_ms,
            )
            .await?;
        rollback.committed = true;
        rollback
            .session
            .seed_disk_baseline_docs(updates.into_iter().map(|u| u.doc_id));
        Ok(written)
    }

    /// Load the next batch of unopened subdocs whose local changes the server has not
    /// acknowledged, and start their reconciliation. Loads nothing while the session is offline,
    /// and holds at most 16 such subdocs in memory.
    async fn hydrate_unpushed_subdocs(
        &self,
        session: &mut WorkspaceSession,
        now_ms: i64,
    ) -> ClientResult<()> {
        for doc_id in session.unpushed_subdocs_to_hydrate(UNPUSHED_SUBDOC_BATCH) {
            let Some((mut page, _)) = self.load_doc_page(&doc_id, session.client_id()).await?
            else {
                continue;
            };
            session.replay_unhydrated_deltas_into(&doc_id, &mut page);
            session.seed_unpushed_subdoc_baseline(doc_id.clone(), page);
            session.ensure_loaded_doc_synced(&doc_id, now_ms);
        }
        Ok(())
    }

    /// Atomically persist a batch of pending CRDT updates in one `BEGIN IMMEDIATE` WAL transaction.
    pub async fn persist_pending_updates(
        &self,
        updates: &[PendingDocUpdate],
        peer: Option<&str>,
        now_ms: i64,
    ) -> ClientResult<usize> {
        let committed = self
            .storage
            .push_updates_batch(updates, peer, now_ms)
            .await?;
        Ok(committed.len())
    }

    /// Persist a single incremental CRDT update for `doc_id` into `updates` + `clocks`.
    pub async fn persist_doc_update(
        &self,
        doc_id: &str,
        update_v1: &[u8],
        now_ms: i64,
    ) -> ClientResult<()> {
        self.storage.push_update(doc_id, update_v1, now_ms).await?;
        Ok(())
    }

    /// Load a single document's CRDT state into a live [`PageDocSession`] (using `get_doc_readonly`
    /// without compaction writeback when the store is read-only).
    pub async fn load_doc_session(
        &self,
        doc_id: &str,
        client_id: u64,
    ) -> ClientResult<Option<PageDocSession>> {
        Ok(self
            .load_doc_page(doc_id, client_id)
            .await?
            .map(|(page, _)| page))
    }

    /// Load `doc_id` like [`Self::load_doc_session`], with the `clocks.timestamp` (Unix ms) of
    /// the loaded state.
    async fn load_doc_page(
        &self,
        doc_id: &str,
        client_id: u64,
    ) -> ClientResult<Option<(PageDocSession, i64)>> {
        let rec_opt = self.storage.get_doc(doc_id).await?;
        let Some(rec) = rec_opt else {
            return Ok(None);
        };
        let mut page = PageDocSession::new(doc_id, client_id)
            .map_err(|e| ClientError::Store(e.to_string()))?;
        if !rec.bin.is_empty() && rec.bin != [0, 0] {
            page.apply_remote_update_v1(&rec.bin)
                .map_err(|e| ClientError::Store(e.to_string()))?;
            crate::session::rotate_page_client_if_required(&mut page)?;
        }
        Ok(Some((page, naive_utc_to_millis(rec.timestamp))))
    }

    /// Persist an ingested blob into `blobs` and register an un-uploaded queue row in
    /// `peer_blob_sync` (preserving any existing `uploaded_at` receipt when re-ingesting an
    /// already-active identical content-addressed blob).
    pub async fn persist_ingested_blob(
        &self,
        peer: &str,
        record: &IngestedBlobRecord,
        bytes: &[u8],
    ) -> ClientResult<()> {
        let already_active = self.storage.has_active_blob(&record.key).await?;
        self.storage
            .set_blob(SetBlob {
                key: record.key.clone(),
                data: bytes.to_vec(),
                mime: record.mime_type.clone(),
            })
            .await?;
        let preserve_uploaded = already_active
            && self
                .storage
                .get_blob_uploaded_at(peer, &record.key)
                .await?
                .is_some();
        if !preserve_uploaded {
            self.storage
                .set_blob_uploaded_at(peer, &record.key, None)
                .await?;
        }
        Ok(())
    }

    pub async fn get_blob(&self, key: &str) -> ClientResult<Option<BlobRecord>> {
        Ok(self.storage.get_blob(key).await?)
    }

    pub async fn pending_blob_uploads(&self, peer: &str) -> ClientResult<Vec<PendingBlobUpload>> {
        Ok(self.storage.list_pending_blob_uploads(peer).await?)
    }

    pub async fn mark_blob_uploaded(
        &self,
        peer: &str,
        blob_key: &str,
        uploaded_at_ms: i64,
    ) -> ClientResult<()> {
        self.storage
            .set_blob_uploaded_at(peer, blob_key, Some(millis_to_naive_utc(uploaded_at_ms)))
            .await?;
        Ok(())
    }

    pub async fn checkpoint(&self) -> ClientResult<()> {
        self.storage.checkpoint().await?;
        Ok(())
    }

    pub async fn close(&self) {
        self.storage.close().await;
    }
}

#[cfg(test)]
mod tests {
    use affine_store::share_ingest::{
        ShareIngestRequest, SharePayloadKind, ingest_share_item_into_sqlite,
    };

    use super::*;
    use crate::{
        blob_ingest::{PickedMediaInput, prepare_ingested_blob},
        session::{MAX_UNVERIFIED_REMOTE_BYTES, MAX_UNVERIFIED_REMOTE_DOCS},
    };

    #[tokio::test]
    async fn persist_ingested_blob_heals_equal_len_corruption_and_tracks_soft_delete_upload_state()
    {
        let store = SqliteWorkspaceStore::open_in_memory("ws-blob-reg")
            .await
            .unwrap();
        let good_bytes = b"correct-blob-payload-bytes".to_vec();
        let input = PickedMediaInput {
            filename: "photo.bin".into(),
            mime_type: "application/octet-stream".into(),
            bytes: good_bytes.clone(),
            dimensions: None,
            caption: String::new(),
        };
        let record = prepare_ingested_blob(&input, 1_000).unwrap();

        // Seed corrupted equal-length bytes under the same key and mark already uploaded.
        store
            .storage()
            .set_blob(SetBlob {
                key: record.key.clone(),
                data: vec![0u8; good_bytes.len()],
                mime: record.mime_type.clone(),
            })
            .await
            .unwrap();
        store
            .mark_blob_uploaded("cloud", &record.key, 1_500)
            .await
            .unwrap();

        // Re-ingesting while active must overwrite the corrupted bytes AND keep uploaded_at.
        store
            .persist_ingested_blob("cloud", &record, &good_bytes)
            .await
            .unwrap();
        assert_eq!(
            store.get_blob(&record.key).await.unwrap().unwrap().data,
            good_bytes
        );
        assert!(
            store
                .pending_blob_uploads("cloud")
                .await
                .unwrap()
                .is_empty(),
            "active re-ingest must preserve uploaded_at receipt"
        );

        // Soft-deleting then re-ingesting must clear uploaded_at so the revived blob uploads again.
        store
            .storage()
            .delete_blob(&record.key, false, 2_000)
            .await
            .unwrap();
        store
            .persist_ingested_blob("cloud", &record, &good_bytes)
            .await
            .unwrap();
        let pending = store.pending_blob_uploads("cloud").await.unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].key, record.key);
        store.close().await;
    }

    #[tokio::test]
    async fn broadcast_for_doc_of_another_writer_persists_and_unknown_doc_broadcasts_stay_bounded()
    {
        let dir = std::env::temp_dir().join(format!(
            "affine-client-second-writer-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let store_a = SqliteWorkspaceStore::open(&dir, "workspace", "local", "ws-writers")
            .await
            .unwrap();
        let mut session = store_a
            .load_workspace_session(
                "u-1",
                21,
                HostKind::Native,
                "",
                "https://app.affine.pro",
                1_000,
            )
            .await
            .unwrap();

        // A Share Extension commits page `P` to the same SQLite file after the session opened.
        let db_path = resolve_workspace_db_path(&dir, "workspace", "local", "ws-writers").unwrap();
        let share = ShareIngestRequest {
            share_id: "share-p".into(),
            import_attempt_id: "attempt-p".into(),
            doc_id: "P".into(),
            kind: SharePayloadKind::Text,
            title: "Shared".into(),
            text_or_url: "v1".into(),
            secondary_text: String::new(),
            tag_ids: Vec::new(),
            collection_id: None,
            attachments: Vec::new(),
            client_id: 31,
            now_ms: 2_000,
        };
        ingest_share_item_into_sqlite(&db_path, "ws-writers", &share, &[])
            .await
            .unwrap();

        // Passive broadcasts for documents that SQLite does not have stay bounded, for many small
        // updates (document limit) and for large updates (byte limit).
        for (payload_len, base_ms) in [(16usize, 10_000i64), (20_000, 20_000)] {
            let payload = vec![0xab_u8; payload_len];
            for i in 0..1_000usize {
                let doc_id = format!("unknown-doc-{}", i % 200);
                session
                    .apply_remote_update_bytes(&doc_id, &payload, base_ms + i as i64)
                    .unwrap();
            }
            assert!(
                session.unhydrated_pending_delta_doc_count() <= MAX_UNVERIFIED_REMOTE_DOCS,
                "payload {payload_len}"
            );
            assert!(
                session.unhydrated_pending_delta_bytes() <= MAX_UNVERIFIED_REMOTE_BYTES,
                "payload {payload_len}"
            );
        }

        // A peer appends `v2` to `P`, and the session gets the broadcast without opening `P`.
        let mut peer = store_a.load_doc_session("P", 41).await.unwrap().unwrap();
        let sv = peer.encode_state_vector_v1().unwrap();
        peer.insert_text("share-attempt-p-page", "prop:title", 0, "v2", 30_000)
            .unwrap();
        let delta = peer.encode_diff_v1(&sv).unwrap();
        session
            .apply_remote_update_bytes("P", &delta, 30_000)
            .unwrap();
        assert!(!session.is_doc_loaded("P"));

        store_a
            .flush_session_mutations(&mut session, None, 31_000)
            .await
            .unwrap();
        assert_eq!(session.unhydrated_pending_delta_doc_count(), 0);
        assert_eq!(session.unhydrated_pending_delta_bytes(), 0);
        for i in 0..200 {
            let doc_id = format!("unknown-doc-{i}");
            assert!(
                store_a
                    .storage()
                    .get_doc_clock(&doc_id)
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        store_a.close().await;

        let store_c = SqliteWorkspaceStore::open(&dir, "workspace", "local", "ws-writers")
            .await
            .unwrap();
        let page = store_c.load_doc_session("P", 51).await.unwrap().unwrap();
        let snapshot = format!("{:?}", page.read_page_snapshot().unwrap());
        assert!(snapshot.contains("v1"), "{snapshot}");
        assert!(snapshot.contains("v2Shared"), "{snapshot}");
        store_c.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
