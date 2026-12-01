//! Atomic flush of one workspace session's mutations in a single `BEGIN IMMEDIATE` transaction.

use std::collections::HashSet;

use chrono::NaiveDateTime;
use sqlx::Row;
use y_octo::{Doc, DocOptions, StateVector, encode_state_vector_from_update_v1};

use super::{
    SqliteDocStorage,
    doc::{LOCAL_DELETED_DOC_PEER, PENDING_REMOTE_DELETE_PEER, is_empty_update},
};
use crate::{error::StoreResult, workspace_db::PendingDocUpdate};

/// True when `doc` already holds every struct and every deletion of `update`.
fn doc_contains_update(doc: &mut Doc, encoded: &[u8], update: &[u8]) -> bool {
    let state = doc.get_state_vector();
    let structs_known = encode_state_vector_from_update_v1(update)
        .and_then(StateVector::decode_v1)
        .is_ok_and(|sv| sv.iter().all(|(client, clock)| state.get(client) >= *clock));
    structs_known
        && doc.apply_update_from_binary_v1(update).is_ok()
        && doc.encode_update_v1().is_ok_and(|after| after == encoded)
}

impl SqliteDocStorage {
    /// Atomically delete `deleted_doc_ids`, record durable remote-delete tombstones, clear
    /// server-acknowledged tombstones, persist `updates` (with optional per-update timestamps),
    /// and advance `peer_clocks.pushed_clock` inside one `BEGIN IMMEDIATE` SQLite transaction.
    /// Any update targeting a `doc_id` in `deleted_doc_ids` is filtered out so a deleted document
    /// can never be resurrected inside the same batch. Returns the number of committed update
    /// rows.
    ///
    /// `server_held_states` holds, for one peer, the encoded v1 state of each document that the
    /// peer holds in whole. `pushed_clock` advances over the oldest rows (snapshot and updates
    /// newer than the current `pushed_clock`) that this state contains, and stops at the first
    /// row with a change outside it, so the rows of another writer stay pending.
    #[allow(clippy::too_many_arguments)]
    pub async fn apply_session_mutations_atomic(
        &self,
        deleted_doc_ids: &[String],
        tombstone_remote_deletes: &[String],
        acked_remote_deletes: &[String],
        updates: &[PendingDocUpdate],
        update_timestamps: &[Option<i64>],
        create_for_peer: Option<&str>,
        server_held_states: Option<(&str, &[(String, Vec<u8>)])>,
        now_ms: i64,
    ) -> StoreResult<usize> {
        let deleted_set: HashSet<&str> = deleted_doc_ids.iter().map(String::as_str).collect();
        let non_empty: Vec<(&str, &[u8], i64)> = updates
            .iter()
            .enumerate()
            .filter(|(_, u)| {
                !is_empty_update(&u.update) && !deleted_set.contains(u.doc_id.as_str())
            })
            .map(|(i, u)| {
                let ts_ms = update_timestamps
                    .get(i)
                    .copied()
                    .flatten()
                    .unwrap_or(now_ms);
                (u.doc_id.as_str(), u.update.as_slice(), ts_ms)
            })
            .collect();
        let held: &[(String, Vec<u8>)] = server_held_states.map_or(&[], |(_, states)| states);
        if deleted_doc_ids.is_empty()
            && tombstone_remote_deletes.is_empty()
            && acked_remote_deletes.is_empty()
            && non_empty.is_empty()
            && held.is_empty()
        {
            return Ok(0);
        }
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        for doc_id in deleted_doc_ids {
            Self::delete_doc_on_tx(&mut tx, doc_id).await?;
            sqlx::query(
                "INSERT INTO peer_clocks (peer, doc_id, inventory_kind, lifecycle, lifecycle_changed_at) \
                 VALUES ($1, $2, 'tombstone', 'deleted', $3) \
                 ON CONFLICT(peer, doc_id) DO UPDATE SET inventory_kind = 'tombstone', \
                   lifecycle = 'deleted', lifecycle_changed_at = excluded.lifecycle_changed_at",
            )
            .bind(LOCAL_DELETED_DOC_PEER)
            .bind(doc_id)
            .bind(now_ms)
            .execute(&mut *tx)
            .await?;
        }
        for doc_id in tombstone_remote_deletes {
            sqlx::query(
                "INSERT INTO peer_clocks (peer, doc_id, inventory_kind, lifecycle, lifecycle_changed_at) \
                 VALUES ($1, $2, 'tombstone', 'deleted', $3) \
                 ON CONFLICT(peer, doc_id) DO UPDATE SET \
                   inventory_kind = 'tombstone', \
                   lifecycle = 'deleted', \
                   lifecycle_changed_at = excluded.lifecycle_changed_at",
            )
            .bind(PENDING_REMOTE_DELETE_PEER)
            .bind(doc_id)
            .bind(now_ms)
            .execute(&mut *tx)
            .await?;
        }
        for doc_id in acked_remote_deletes {
            if !tombstone_remote_deletes.iter().any(|d| d == doc_id) {
                sqlx::query("DELETE FROM peer_clocks WHERE peer = $1 AND doc_id = $2")
                    .bind(PENDING_REMOTE_DELETE_PEER)
                    .bind(doc_id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        let committed = Self::apply_updates_on_tx(&mut tx, &non_empty, create_for_peer).await?;
        if let Some((peer, states)) = server_held_states {
            for (doc_id, state) in states {
                if deleted_set.contains(doc_id.as_str()) {
                    continue;
                }
                let Some(pushed_ts) =
                    Self::server_held_clock_on_tx(&mut tx, peer, doc_id, state).await?
                else {
                    continue;
                };
                sqlx::query(
                    "INSERT INTO peer_clocks (peer, doc_id, pushed_clock) VALUES ($1, $2, $3) \
                     ON CONFLICT(peer, doc_id) DO UPDATE SET pushed_clock = CASE \
                       WHEN peer_clocks.pushed_clock IS NULL OR peer_clocks.pushed_clock < excluded.pushed_clock \
                       THEN excluded.pushed_clock ELSE peer_clocks.pushed_clock END",
                )
                .bind(peer)
                .bind(doc_id)
                .bind(pushed_ts)
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;
        Ok(committed.len())
    }

    /// Timestamp of the newest row in the oldest run of `doc_id` rows newer than the
    /// `pushed_clock` of `peer` whose changes `state_v1` contains, or `None` when the oldest such
    /// row holds a change outside `state_v1`.
    async fn server_held_clock_on_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        peer: &str,
        doc_id: &str,
        state_v1: &[u8],
    ) -> StoreResult<Option<NaiveDateTime>> {
        let rows = sqlx::query(
            "WITH pushed AS (SELECT COALESCE((SELECT pushed_clock FROM peer_clocks \
               WHERE peer = $1 AND doc_id = $2), 0) AS clock) \
             SELECT updated_at AS ts, data FROM snapshots, pushed \
               WHERE doc_id = $2 AND updated_at > pushed.clock \
             UNION ALL SELECT created_at AS ts, data FROM updates, pushed \
               WHERE doc_id = $2 AND created_at > pushed.clock \
             ORDER BY ts",
        )
        .bind(peer)
        .bind(doc_id)
        .fetch_all(&mut **tx)
        .await?;
        if rows.is_empty() {
            return Ok(None);
        }
        let mut doc = DocOptions::from_identity(1, doc_id.to_string()).build();
        if doc.apply_update_from_binary_v1(state_v1).is_err() {
            return Ok(None);
        }
        let Ok(encoded) = doc.encode_update_v1() else {
            return Ok(None);
        };
        let mut held = None;
        for row in &rows {
            let ts: NaiveDateTime = row.try_get("ts")?;
            let data: Vec<u8> = row.try_get("data")?;
            if !is_empty_update(&data) && !doc_contains_update(&mut doc, &encoded, &data) {
                break;
            }
            held = Some(ts);
        }
        Ok(held)
    }
}
