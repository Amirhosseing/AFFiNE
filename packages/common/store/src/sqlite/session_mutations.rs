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
    /// newer than the current `pushed_clock`) that this state contains, and stops before the
    /// first timestamp with a row that has a change outside it, so the rows of another writer stay
    /// pending.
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
    /// `pushed_clock` of `peer` whose changes `state_v1` contains, or `None` when a row of the
    /// oldest timestamp holds a change outside `state_v1`. The run ends before the first timestamp
    /// with any row outside `state_v1`.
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
        // Rows that share one timestamp pass or fail together: `pushed_clock` can only hold whole
        // milliseconds, so it never moves past a row that `state_v1` does not contain.
        let mut held = None;
        let mut batch_ts = None;
        for row in &rows {
            let ts: NaiveDateTime = row.try_get("ts")?;
            let data: Vec<u8> = row.try_get("data")?;
            if batch_ts != Some(ts) {
                held = batch_ts;
                batch_ts = Some(ts);
            }
            if !is_empty_update(&data) && !doc_contains_update(&mut doc, &encoded, &data) {
                return Ok(held);
            }
        }
        Ok(batch_ts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sqlite::millis_to_naive_utc;

    /// Returns `(held, outside)`: the server holds `held`, and `outside` is a concurrent change
    /// of another writer that the server does not hold.
    fn held_and_outside_updates() -> (Vec<u8>, Vec<u8>) {
        let doc = DocOptions::from_identity(1, "doc-same-ms".into()).build();
        let mut text = doc.get_or_create_text("content").unwrap();
        text.insert(0, "held").unwrap();
        let other = DocOptions::from_identity(2, "doc-same-ms".into()).build();
        let mut other_text = other.get_or_create_text("content").unwrap();
        other_text.insert(0, "outside").unwrap();
        let outside = other.encode_update_v1().unwrap();
        (doc.encode_update_v1().unwrap(), outside)
    }

    #[tokio::test]
    async fn server_held_clock_never_passes_an_uncontained_row_of_the_same_millisecond() {
        let (held, outside) = held_and_outside_updates();
        let same_ms = millis_to_naive_utc(5_000);
        // Each case puts the contained row in one table and the uncontained row in the other, so
        // one of the two cases reads the contained row first whatever order SQLite returns.
        for (snapshot, update) in [(&held, &outside), (&outside, &held)] {
            let storage = SqliteDocStorage::new(":memory:");
            storage.connect().await.unwrap();
            sqlx::query(
                "INSERT INTO snapshots (doc_id, data, created_at, updated_at) \
                 VALUES ('doc-same-ms', $1, $2, $2)",
            )
            .bind(snapshot.as_slice())
            .bind(same_ms)
            .execute(&storage.pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO updates (doc_id, data, created_at) VALUES ('doc-same-ms', $1, $2)",
            )
            .bind(update.as_slice())
            .bind(same_ms)
            .execute(&storage.pool)
            .await
            .unwrap();

            let states = [("doc-same-ms".to_string(), held.clone())];
            storage
                .apply_session_mutations_atomic(
                    &[],
                    &[],
                    &[],
                    &[],
                    &[],
                    None,
                    Some(("server", &states)),
                    6_000,
                )
                .await
                .unwrap();
            assert!(
                storage
                    .get_peer_pushed_clock("server", "doc-same-ms")
                    .await
                    .unwrap()
                    .is_none(),
                "pushed_clock passed an uncontained row of the same millisecond"
            );
        }
    }
}
