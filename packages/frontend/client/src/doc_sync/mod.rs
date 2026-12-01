//! Single per-document sync state machine (`DocSyncCoordinator` / `DocSyncEntry`) aligned with
//! Web `DocSyncPeer` and `CloudDocStorage` invalidation coalescing.
//!
//! Compiles on both native targets and `wasm32-unknown-unknown` with zero system wall-clock calls.

pub(crate) mod driver;

use std::collections::{BTreeMap, VecDeque};

/// Coalescing window for `space:broadcast-doc-invalidation` matching Web `CloudDocStorage` (50 ms).
pub const INVALIDATION_COALESCE_WINDOW_MS: i64 = 50;

/// Maximum number of broadcast updates staged per document while `LoadingRemote` is in flight.
pub const MAX_LOADING_STAGED_DELTAS: usize = 64;

/// Maximum total broadcast bytes staged per document while `LoadingRemote` is in flight.
pub const MAX_LOADING_STAGED_BYTES: usize = 1024 * 1024;

/// Lifecycle phase of a single managed document relative to the remote sync server.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum DocSyncPhase {
    /// Local or known document that has not completed initial handshake in this connection.
    #[default]
    Idle,
    /// Document is absent locally and waiting for a full baseline from `space:load-doc`.
    /// Broadcast updates arriving before `DocLoaded` are staged here and never written to SQLite
    /// until the complete baseline arrives.
    LoadingRemote { staged_deltas: Vec<Vec<u8>> },
    /// Initial pull/push handshake has completed in the current connection.
    Synced,
    /// Server returned `DOC_NOT_FOUND` and the document does not exist locally.
    MissingOnServer,
    /// Permanently deleted locally; `space:delete-doc` is replayed until server-acknowledged and
    /// its durable SQLite tombstone is cleared in an atomic flush.
    PendingRemoteDelete {
        in_flight: bool,
        acked: bool,
        tombstone_cleared: bool,
    },
}

/// Unified sync state for one document (workspace root, `db$*` table, or subdocument).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DocSyncEntry {
    pub phase: DocSyncPhase,
    /// True while a `space:load-doc` request (or its preceding `space:join-batch`) is in flight.
    pub load_in_flight: bool,
    /// Highest server timestamp observed for this document (`serverDocTimestamps` in Web).
    pub remote_ts: Option<i64>,
    /// True when local writes exist that have not yet been acknowledged by the server.
    pub needs_push: bool,
    /// True after cold-start recovery until initial `load-doc` reconciliation completes.
    pub needs_reconcile_push: bool,
    /// True once the server has confirmed this document's baseline in this session.
    pub remote_baseline_known: bool,
    /// FIFO queue of the sequence numbers of push requests in flight in `SpaceSyncEngine`.
    pub in_flight_pushes: VecDeque<u64>,
    /// Highest local clock watermark assigned to writes on this document in this session.
    pub last_local_clock_ms: Option<i64>,
    /// True once the server holds the whole in-memory state of this document. The next flush
    /// advances `peer_clocks.pushed_clock` over the SQLite rows that this state contains.
    pub server_has_state: bool,
    /// Sequence number of the cold-start reconciliation push that must be server-acknowledged
    /// before `server_has_state` may be set.
    pub reconcile_barrier_seq: Option<u64>,
    /// Set when `DocTimestampsLoaded` reports a newer server timestamp while a load is already in
    /// flight, triggering a follow-up reload once the in-flight load finishes.
    pub stale_reload_needed: bool,
}

impl DocSyncEntry {
    pub fn unacked_pushes(&self) -> u32 {
        self.in_flight_pushes.len() as u32
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct InvalidationRepairState {
    scheduled_at_ms: Option<i64>,
    in_flight: bool,
    pending: bool,
}

/// Orthogonal per-document sync coordinator for [`crate::WorkspaceSession`].
#[derive(Clone, Debug, Default)]
pub struct DocSyncCoordinator {
    entries: BTreeMap<String, DocSyncEntry>,
    invalidation: InvalidationRepairState,
    next_push_seq: u64,
}

impl DocSyncCoordinator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn entry(&self, doc_id: &str) -> Option<&DocSyncEntry> {
        self.entries.get(doc_id)
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn entry_mut(&mut self, doc_id: &str) -> &mut DocSyncEntry {
        self.entries.entry(doc_id.to_string()).or_default()
    }

    pub fn is_loading(&self, doc_id: &str) -> bool {
        self.entries
            .get(doc_id)
            .is_some_and(|e| matches!(e.phase, DocSyncPhase::LoadingRemote { .. }))
    }

    pub fn is_load_in_flight(&self, doc_id: &str) -> bool {
        self.entries.get(doc_id).is_some_and(|e| e.load_in_flight)
    }

    pub fn is_missing_on_server(&self, doc_id: &str) -> bool {
        self.entries
            .get(doc_id)
            .is_some_and(|e| e.phase == DocSyncPhase::MissingOnServer)
    }

    pub fn is_permanently_deleted(&self, doc_id: &str) -> bool {
        self.entries
            .get(doc_id)
            .is_some_and(|e| matches!(e.phase, DocSyncPhase::PendingRemoteDelete { .. }))
    }

    pub fn is_synced(&self, doc_id: &str) -> bool {
        self.entries
            .get(doc_id)
            .is_some_and(|e| e.phase == DocSyncPhase::Synced)
    }

    pub fn has_pending_push(&self, doc_id: &str) -> bool {
        self.entries.get(doc_id).is_some_and(|e| e.needs_push)
    }

    pub fn needs_reconcile_push(&self, doc_id: &str) -> bool {
        self.entries
            .get(doc_id)
            .is_some_and(|e| e.needs_reconcile_push)
    }

    /// Allocate a monotonically advancing local clock watermark for `doc_id`, matching SQLite's
    /// `+1 ms` tie-breaking rule on equal timestamps.
    pub fn next_local_clock_ms(&mut self, doc_id: &str, now_ms: i64) -> i64 {
        let entry = self.entry_mut(doc_id);
        let next = match entry.last_local_clock_ms {
            Some(prev) if prev >= now_ms => prev.saturating_add(1),
            _ => now_ms,
        };
        entry.last_local_clock_ms = Some(next);
        next
    }

    pub fn pending_push_doc_ids(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|(_, e)| {
                e.needs_push && !matches!(e.phase, DocSyncPhase::PendingRemoteDelete { .. })
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Count documents with persisted local changes (`needs_push`) that are not already queued
    /// in `SpaceSyncEngine::offline_queue`.
    pub fn unqueued_pending_push_count(&self) -> usize {
        self.entries
            .values()
            .filter(|e| {
                e.needs_push
                    && e.in_flight_pushes.is_empty()
                    && !matches!(e.phase, DocSyncPhase::PendingRemoteDelete { .. })
            })
            .count()
    }

    /// Seed durable permanent-delete tombstones loaded from SQLite `peer_clocks`.
    pub fn seed_persisted_delete_tombstones(&mut self, doc_ids: Vec<String>) {
        for id in doc_ids {
            let entry = self.entry_mut(&id);
            entry.phase = DocSyncPhase::PendingRemoteDelete {
                in_flight: false,
                acked: false,
                tombstone_cleared: false,
            };
            entry.load_in_flight = false;
            entry.needs_push = false;
            entry.needs_reconcile_push = false;
            entry.reconcile_barrier_seq = None;
            entry.stale_reload_needed = false;
            entry.in_flight_pushes.clear();
            entry.server_has_state = false;
        }
    }

    /// Seed already server-acknowledged local delete tombstones (`__deleted_doc__`) so stale
    /// `op_id` replays or late writes remain blocked across reopen without re-sending deletes.
    pub fn seed_acked_local_delete_tombstones(&mut self, doc_ids: Vec<String>) {
        for id in doc_ids {
            let entry = self.entry_mut(&id);
            if matches!(entry.phase, DocSyncPhase::PendingRemoteDelete { .. }) {
                continue;
            }
            entry.phase = DocSyncPhase::PendingRemoteDelete {
                in_flight: false,
                acked: true,
                tombstone_cleared: true,
            };
            entry.load_in_flight = false;
            entry.needs_push = false;
            entry.needs_reconcile_push = false;
            entry.reconcile_barrier_seq = None;
            entry.stale_reload_needed = false;
            entry.in_flight_pushes.clear();
            entry.server_has_state = false;
        }
    }

    /// Seed locally modified documents recovered from SQLite (`clocks.timestamp > pushed_clock`).
    pub fn seed_unpushed_docs(&mut self, doc_clocks: Vec<(String, i64)>) {
        for (id, clock_ms) in doc_clocks {
            let entry = self.entry_mut(&id);
            if matches!(entry.phase, DocSyncPhase::PendingRemoteDelete { .. }) {
                continue;
            }
            entry.needs_push = true;
            entry.needs_reconcile_push = true;
            entry.reconcile_barrier_seq = None;
            entry.server_has_state = false;
            entry.last_local_clock_ms = Some(
                entry
                    .last_local_clock_ms
                    .map_or(clock_ms, |prev| prev.max(clock_ms)),
            );
        }
    }

    fn queue_push(&mut self, doc_id: &str) -> u64 {
        let seq = self.next_push_seq;
        self.next_push_seq = seq.saturating_add(1);
        let entry = self.entry_mut(doc_id);
        entry.in_flight_pushes.push_back(seq);
        entry.server_has_state = false;
        seq
    }

    /// Record a pushed local mutation on `doc_id`.
    pub fn mark_local_write(&mut self, doc_id: &str) {
        let entry = self.entry_mut(doc_id);
        if matches!(entry.phase, DocSyncPhase::MissingOnServer) {
            entry.phase = DocSyncPhase::Idle;
        }
        entry.needs_push = true;
        self.queue_push(doc_id);
    }

    /// Begin remote loading for an absent local document if not already loading or confirmed
    /// missing. Returns `true` when the entry is in `LoadingRemote` and ready to dispatch a
    /// `space:load-doc` (i.e. `!load_in_flight`).
    pub fn begin_remote_load(&mut self, doc_id: &str) -> Result<bool, ()> {
        let entry = self.entry_mut(doc_id);
        if entry.phase == DocSyncPhase::MissingOnServer {
            return Err(());
        }
        if !matches!(entry.phase, DocSyncPhase::LoadingRemote { .. }) {
            entry.phase = DocSyncPhase::LoadingRemote {
                staged_deltas: Vec::new(),
            };
        }
        Ok(!entry.load_in_flight)
    }

    pub fn mark_load_in_flight(&mut self, doc_id: &str) {
        self.entry_mut(doc_id).load_in_flight = true;
    }

    pub fn mark_stale_reload_needed(&mut self, doc_id: &str) {
        if let Some(entry) = self.entries.get_mut(doc_id) {
            entry.stale_reload_needed = true;
        }
    }

    pub fn take_stale_reload_needed(&mut self, doc_id: &str) -> bool {
        self.entries
            .get_mut(doc_id)
            .is_some_and(|e| std::mem::replace(&mut e.stale_reload_needed, false))
    }

    pub fn on_load_request_failed(&mut self, doc_id: &str) {
        if let Some(entry) = self.entries.get_mut(doc_id) {
            entry.load_in_flight = false;
            entry.stale_reload_needed = false;
            if let DocSyncPhase::LoadingRemote { staged_deltas } = &mut entry.phase {
                staged_deltas.clear();
            }
        }
    }

    pub fn record_remote_timestamp(&mut self, doc_id: &str, timestamp: i64) {
        if let Some(entry) = self.entries.get_mut(doc_id) {
            entry.remote_ts = Some(
                entry
                    .remote_ts
                    .map_or(timestamp, |prev| prev.max(timestamp)),
            );
        }
    }

    /// If `doc_id` is actively loading a remote baseline (`LoadingRemote` with `load_in_flight`),
    /// stage `delta` within bounded limits or mark `stale_reload_needed` once the bound is
    /// reached so a follow-up incremental `space:load-doc` reconciles any missed broadcast.
    pub fn stage_remote_delta_if_loading(&mut self, doc_id: &str, delta: &[u8]) -> bool {
        let Some(entry) = self.entries.get_mut(doc_id) else {
            return false;
        };
        let DocSyncPhase::LoadingRemote { staged_deltas } = &mut entry.phase else {
            return false;
        };
        if !entry.load_in_flight {
            staged_deltas.clear();
            return false;
        }
        let current_bytes: usize = staged_deltas.iter().map(Vec::len).sum();
        if staged_deltas.len() < MAX_LOADING_STAGED_DELTAS
            && current_bytes.saturating_add(delta.len()) <= MAX_LOADING_STAGED_BYTES
        {
            staged_deltas.push(delta.to_vec());
        } else {
            entry.stale_reload_needed = true;
        }
        true
    }

    /// Mark `doc_id` dirty for reconciliation after a remote broadcast update failed to apply:
    /// clears `server_has_state` and reverts `Synced` back to `Idle` so a follow-up incremental
    /// `space:load-doc` reconciles the missing state.
    pub fn on_remote_apply_failed(&mut self, doc_id: &str) {
        let entry = self.entry_mut(doc_id);
        entry.server_has_state = false;
        if entry.phase == DocSyncPhase::Synced {
            entry.phase = DocSyncPhase::Idle;
        }
    }

    /// Transition `doc_id` on `SpaceSyncEvent::DocLoaded`, returning any staged broadcast deltas
    /// accumulated while `LoadingRemote`.
    pub fn on_doc_loaded(&mut self, doc_id: &str, timestamp: i64) -> Vec<Vec<u8>> {
        let entry = self.entry_mut(doc_id);
        entry.load_in_flight = false;
        entry.remote_baseline_known = true;
        entry.remote_ts = Some(
            entry
                .remote_ts
                .map_or(timestamp, |prev| prev.max(timestamp)),
        );
        let prev_phase = std::mem::replace(&mut entry.phase, DocSyncPhase::Synced);
        match prev_phase {
            DocSyncPhase::LoadingRemote { staged_deltas } => staged_deltas,
            DocSyncPhase::PendingRemoteDelete { .. } => {
                entry.phase = prev_phase;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// Revert `Synced` back to `Idle` when a `LoadingRemote` request returned an empty `missing`
    /// payload and therefore hydrated no local baseline.
    pub fn on_empty_remote_load(&mut self, doc_id: &str) {
        if let Some(entry) = self.entries.get_mut(doc_id)
            && entry.phase == DocSyncPhase::Synced
        {
            entry.phase = DocSyncPhase::Idle;
            entry.remote_baseline_known = false;
        }
    }

    /// Handle `SpaceSyncEvent::DocNotFound`. When `exists_locally` is true and the document has
    /// unpushed local changes, return `true` so the caller uploads the full local state with
    /// `PushDocIntent::Create`. When the document has no unpushed local changes (deleted on
    /// another device), mark it `MissingOnServer` without re-uploading.
    pub fn on_doc_not_found(&mut self, doc_id: &str, exists_locally: bool) -> bool {
        let entry = self.entry_mut(doc_id);
        entry.load_in_flight = false;
        entry.stale_reload_needed = false;
        if matches!(entry.phase, DocSyncPhase::PendingRemoteDelete { .. }) {
            return false;
        }
        if !exists_locally {
            entry.phase = DocSyncPhase::MissingOnServer;
            entry.needs_reconcile_push = false;
            return false;
        }
        let has_local_unpushed =
            entry.needs_push || entry.needs_reconcile_push || !entry.in_flight_pushes.is_empty();
        if !has_local_unpushed {
            entry.phase = DocSyncPhase::MissingOnServer;
            return false;
        }
        entry.phase = DocSyncPhase::Synced;
        let should_create = entry.needs_reconcile_push
            || (!entry.remote_baseline_known && entry.in_flight_pushes.is_empty());
        entry.needs_reconcile_push = false;
        if should_create {
            entry.remote_baseline_known = true;
        }
        should_create
    }

    /// Handle `SpaceSyncEvent::DocUpdatePushed`. Pops one in-flight push. When no push is left in
    /// flight, cold-start reconciliation is complete (including the `reconcile_barrier_seq`
    /// barrier), and the document is not pending deletion, the server holds the in-memory state.
    pub fn on_doc_update_pushed(&mut self, doc_id: &str, timestamp: i64) {
        let entry = self.entry_mut(doc_id);
        entry.remote_ts = Some(
            entry
                .remote_ts
                .map_or(timestamp, |prev| prev.max(timestamp)),
        );
        entry.remote_baseline_known = true;
        let popped = entry.in_flight_pushes.pop_front();
        if matches!(entry.phase, DocSyncPhase::PendingRemoteDelete { .. })
            || entry.needs_reconcile_push
        {
            return;
        }
        if let Some(barrier) = entry.reconcile_barrier_seq {
            if popped.is_none_or(|seq| seq < barrier) {
                return;
            }
            entry.reconcile_barrier_seq = None;
        }
        if entry.in_flight_pushes.is_empty() {
            entry.needs_push = false;
            entry.server_has_state = true;
        }
    }

    /// Record a dispatched cold-start reconciliation diff or `Create` push. The push resends
    /// existing local state, so it never advances `last_local_clock_ms`. Clears
    /// `needs_reconcile_push` and holds `reconcile_barrier_seq` until this push is acknowledged.
    pub fn record_reconcile_push_dispatched(&mut self, doc_id: &str) {
        let seq = self.queue_push(doc_id);
        let entry = self.entry_mut(doc_id);
        entry.needs_reconcile_push = false;
        entry.reconcile_barrier_seq = Some(seq);
    }

    /// Clear `needs_reconcile_push` and `reconcile_barrier_seq` (for example when a server
    /// returns an unusable empty state vector and reconciliation cannot be performed).
    pub fn clear_reconcile_push(&mut self, doc_id: &str) {
        if let Some(entry) = self.entries.get_mut(doc_id) {
            entry.needs_reconcile_push = false;
            entry.reconcile_barrier_seq = None;
        }
    }

    /// Mark that a remote update or clean `DocLoaded` was applied while local has no unpushed
    /// diff, so the server holds the in-memory state.
    pub fn mark_synced_with_remote_if_clean(&mut self, doc_id: &str) {
        let entry = self.entry_mut(doc_id);
        if !entry.needs_push
            && !entry.needs_reconcile_push
            && entry.reconcile_barrier_seq.is_none()
            && entry.in_flight_pushes.is_empty()
            && !matches!(entry.phase, DocSyncPhase::PendingRemoteDelete { .. })
        {
            entry.server_has_state = true;
        }
    }

    /// Clear `needs_push`, `needs_reconcile_push`, and `reconcile_barrier_seq` when a
    /// bidirectional `DocLoaded(state)` check confirms the server already contains all local edits.
    pub fn mark_push_clean_after_load(&mut self, doc_id: &str) {
        let entry = self.entry_mut(doc_id);
        if matches!(entry.phase, DocSyncPhase::PendingRemoteDelete { .. }) {
            return;
        }
        entry.needs_reconcile_push = false;
        entry.reconcile_barrier_seq = None;
        if entry.in_flight_pushes.is_empty() {
            entry.needs_push = false;
            entry.server_has_state = true;
        }
    }

    /// True when `doc_id` has no local change that the server or the next flush still has to
    /// record.
    pub fn is_settled(&self, doc_id: &str) -> bool {
        self.entries.get(doc_id).is_none_or(|e| {
            !e.needs_push
                && !e.needs_reconcile_push
                && e.reconcile_barrier_seq.is_none()
                && e.in_flight_pushes.is_empty()
                && !e.server_has_state
        })
    }

    pub fn mark_permanently_deleted(&mut self, doc_id: &str) {
        let entry = self.entry_mut(doc_id);
        entry.phase = DocSyncPhase::PendingRemoteDelete {
            in_flight: false,
            acked: false,
            tombstone_cleared: false,
        };
        entry.load_in_flight = false;
        entry.needs_push = false;
        entry.needs_reconcile_push = false;
        entry.reconcile_barrier_seq = None;
        entry.stale_reload_needed = false;
        entry.in_flight_pushes.clear();
        entry.server_has_state = false;
    }

    /// Clear in-flight load and push state for one document whose permission was revoked while
    /// the workspace connection remains healthy for other documents.
    pub fn on_doc_permission_revoked(&mut self, doc_id: &str) {
        if let Some(entry) = self.entries.get_mut(doc_id) {
            entry.load_in_flight = false;
            entry.stale_reload_needed = false;
            entry.in_flight_pushes.clear();
            entry.needs_push = false;
            entry.needs_reconcile_push = false;
            entry.reconcile_barrier_seq = None;
            if matches!(entry.phase, DocSyncPhase::LoadingRemote { .. }) {
                entry.phase = DocSyncPhase::Idle;
            }
            if let DocSyncPhase::PendingRemoteDelete { in_flight, .. } = &mut entry.phase {
                *in_flight = false;
            }
        }
    }

    pub fn mark_delete_in_flight(&mut self, doc_id: &str) {
        if let Some(entry) = self.entries.get_mut(doc_id)
            && let DocSyncPhase::PendingRemoteDelete { in_flight, .. } = &mut entry.phase
        {
            *in_flight = true;
        }
    }

    pub fn mark_delete_acked(&mut self, doc_id: &str) {
        if let Some(entry) = self.entries.get_mut(doc_id)
            && let DocSyncPhase::PendingRemoteDelete {
                in_flight, acked, ..
            } = &mut entry.phase
        {
            *in_flight = false;
            *acked = true;
        }
    }

    pub fn mark_delete_failed(&mut self, doc_id: &str) {
        if let Some(entry) = self.entries.get_mut(doc_id)
            && let DocSyncPhase::PendingRemoteDelete { in_flight, .. } = &mut entry.phase
        {
            *in_flight = false;
        }
    }

    pub fn pending_delete_doc_ids_to_dispatch(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter_map(|(id, e)| match e.phase {
                DocSyncPhase::PendingRemoteDelete {
                    in_flight: false,
                    acked: false,
                    ..
                } => Some(id.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn loading_doc_ids_to_dispatch(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter_map(|(id, e)| {
                if matches!(e.phase, DocSyncPhase::LoadingRemote { .. }) && !e.load_in_flight {
                    Some(id.clone())
                } else {
                    None
                }
            })
            .collect()
    }

    pub fn drain_acked_deletes_for_flush(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        for (id, entry) in &mut self.entries {
            if let DocSyncPhase::PendingRemoteDelete {
                acked: true,
                tombstone_cleared,
                ..
            } = &mut entry.phase
                && !*tombstone_cleared
            {
                *tombstone_cleared = true;
                out.push(id.clone());
            }
        }
        out
    }

    pub fn restore_acked_deletes_after_failed_flush(&mut self, doc_ids: Vec<String>) {
        for id in doc_ids {
            if let Some(entry) = self.entries.get_mut(&id)
                && let DocSyncPhase::PendingRemoteDelete {
                    acked: true,
                    tombstone_cleared,
                    ..
                } = &mut entry.phase
            {
                *tombstone_cleared = false;
            }
        }
    }

    /// Take the documents whose whole in-memory state the server holds and that have no local
    /// change in flight, for the next flush to advance `peer_clocks.pushed_clock`.
    pub fn drain_server_held_docs(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        for (id, entry) in &mut self.entries {
            if entry.server_has_state
                && !entry.needs_push
                && !entry.needs_reconcile_push
                && entry.reconcile_barrier_seq.is_none()
                && entry.in_flight_pushes.is_empty()
                && !matches!(entry.phase, DocSyncPhase::PendingRemoteDelete { .. })
            {
                entry.server_has_state = false;
                out.push(id.clone());
            }
        }
        out
    }

    pub fn restore_server_held_docs(&mut self, doc_ids: Vec<String>) {
        for id in doc_ids {
            if let Some(entry) = self.entries.get_mut(&id)
                && entry.in_flight_pushes.is_empty()
                && !matches!(entry.phase, DocSyncPhase::PendingRemoteDelete { .. })
            {
                entry.server_has_state = true;
            }
        }
    }

    /// Record a `space:broadcast-doc-invalidation` signal and schedule a coalesced 50 ms repair
    /// window if no repair is currently scheduled or in flight.
    pub fn on_doc_invalidated(&mut self, now_ms: i64) {
        self.invalidation.pending = true;
        self.schedule_invalidation_repair(now_ms);
    }

    fn schedule_invalidation_repair(&mut self, now_ms: i64) {
        if self.invalidation.scheduled_at_ms.is_some() || self.invalidation.in_flight {
            return;
        }
        self.invalidation.scheduled_at_ms =
            Some(now_ms.saturating_add(INVALIDATION_COALESCE_WINDOW_MS));
    }

    /// Check if the 50 ms invalidation window has elapsed and no repair is in flight.
    pub fn take_due_invalidation_repair(&mut self, now_ms: i64) -> bool {
        if self.invalidation.in_flight {
            return false;
        }
        if self
            .invalidation
            .scheduled_at_ms
            .is_some_and(|at| now_ms >= at)
        {
            self.invalidation.scheduled_at_ms = None;
            self.invalidation.pending = false;
            return true;
        }
        false
    }

    pub fn on_invalidation_repair_started(&mut self) {
        self.invalidation.in_flight = true;
    }

    /// Process `SpaceSyncEvent::DocTimestampsLoaded`, returning document IDs whose server
    /// timestamp strictly exceeds the last known `remote_ts`, without creating entries for
    /// unmanaged documents.
    pub fn on_doc_timestamps_loaded(
        &mut self,
        timestamps: &BTreeMap<String, i64>,
        now_ms: i64,
        mut is_managed: impl FnMut(&str) -> bool,
    ) -> Vec<String> {
        self.invalidation.in_flight = false;
        let mut advanced = Vec::new();
        for (doc_id, &server_ts) in timestamps {
            let entry = if let Some(existing) = self.entries.get_mut(doc_id.as_str()) {
                existing
            } else if is_managed(doc_id) {
                self.entries.entry(doc_id.clone()).or_default()
            } else {
                continue;
            };
            if entry.remote_ts.is_some_and(|prev| prev >= server_ts) {
                continue;
            }
            entry.remote_ts = Some(server_ts);
            advanced.push(doc_id.clone());
        }
        if self.invalidation.pending {
            self.schedule_invalidation_repair(now_ms);
        }
        advanced
    }

    pub fn on_load_timestamps_failed(&mut self, now_ms: i64) {
        self.invalidation.in_flight = false;
        if self.invalidation.pending {
            self.schedule_invalidation_repair(now_ms);
        }
    }

    /// Reset transient in-flight flags when the transport disconnects or pauses.
    pub fn on_disconnected(&mut self) {
        self.invalidation.in_flight = false;
        self.invalidation.scheduled_at_ms = None;
        for entry in self.entries.values_mut() {
            entry.load_in_flight = false;
            entry.stale_reload_needed = false;
            match &mut entry.phase {
                DocSyncPhase::Synced => {
                    entry.phase = DocSyncPhase::Idle;
                }
                DocSyncPhase::LoadingRemote { staged_deltas } => {
                    staged_deltas.clear();
                }
                DocSyncPhase::PendingRemoteDelete { in_flight, .. } => {
                    *in_flight = false;
                }
                _ => {}
            }
        }
    }
}
