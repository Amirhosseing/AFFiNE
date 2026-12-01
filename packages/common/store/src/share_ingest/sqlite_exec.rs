//! Atomic `BEGIN IMMEDIATE ... COMMIT` SQLite share-ingestion transaction.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use blocksuite_playground_doc::{
    read::{BlockNode, PageSnapshot},
    schema::BlockSpec,
    session::PageDocSession,
};
use serde::{Deserialize, Serialize};
use sqlx::{
    Connection, Row, SqliteConnection,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous},
};

use super::{
    JsShareReceiptState, SHARE_IMPORT_RECEIPT_PROPERTY_ID, ShareIngestAttachmentSpec,
    ShareIngestOutcome, ShareIngestRequest, author_blocks::author_share_blocks_idempotent,
    effective_attempt_id, parse_js_share_receipt, reconcile_share_titles,
    serialize_js_share_receipt, validate_share_request,
};
use crate::{
    error::{StoreError, StoreResult},
    sqlite::millis_to_naive_utc,
    workspace_db::{PageIdSource, WorkspaceDbTableName, WorkspaceRootDoc, YjsTableDoc},
};

const BUSY_TIMEOUT_MS: u64 = 5_000;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShareReceiptEntry {
    doc_id: String,
    committed_at: i64,
    /// Import attempt of the share. Receipt files written before this field have none.
    #[serde(default)]
    attempt_id: String,
}

fn receipts_sidecar_path(db_path: &Path) -> PathBuf {
    let mut os = db_path.as_os_str().to_os_string();
    os.push(".share-receipts.json");
    PathBuf::from(os)
}

fn load_share_receipts(sidecar_path: &Path) -> StoreResult<BTreeMap<String, ShareReceiptEntry>> {
    if !sidecar_path.is_file() {
        return Ok(BTreeMap::new());
    }
    let bytes = std::fs::read(sidecar_path)
        .map_err(|e| StoreError::InvalidProtocol(format!("reading share receipts sidecar: {e}")))?;
    if bytes.is_empty() {
        return Ok(BTreeMap::new());
    }
    serde_json::from_slice(&bytes)
        .map_err(|e| StoreError::InvalidProtocol(format!("parsing share receipts sidecar: {e}")))
}

static SIDECAR_TMP_NONCE: AtomicU64 = AtomicU64::new(0);

fn save_share_receipts_atomic(
    sidecar_path: &Path,
    receipts: &BTreeMap<String, ShareReceiptEntry>,
) -> StoreResult<()> {
    let payload = serde_json::to_vec(receipts)?;
    let nonce = SIDECAR_TMP_NONCE.fetch_add(1, Ordering::Relaxed);
    let mut tmp_os = sidecar_path.as_os_str().to_os_string();
    tmp_os.push(format!(".{}.{nonce}.tmp", std::process::id()));
    let tmp_path = PathBuf::from(tmp_os);
    let write_res = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp_path)?;
        file.write_all(&payload)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(StoreError::InvalidProtocol(format!(
            "writing share receipts sidecar temp: {err}"
        )));
    }
    std::fs::rename(&tmp_path, sidecar_path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        StoreError::InvalidProtocol(format!("renaming share receipts sidecar: {e}"))
    })
}

fn pick_yjs_client_id(requested: u64) -> u64 {
    let masked = (requested & u64::from(u32::MAX)) as u32;
    if masked != 0 {
        return u64::from(masked);
    }
    let rnd = (blocksuite_playground_doc::random_client_id() & u64::from(u32::MAX)) as u32;
    u64::from(if rnd == 0 { 1 } else { rnd })
}

pub async fn ingest_share_item_into_sqlite(
    db_path: &Path,
    workspace_id: &str,
    req: &ShareIngestRequest,
    blob_bytes: &[u8],
) -> StoreResult<ShareIngestOutcome> {
    let attachment_slices = validate_share_request(req, blob_bytes)?;
    let sidecar_path = receipts_sidecar_path(db_path);
    let opts = SqliteConnectOptions::new()
        .filename(db_path)
        .foreign_keys(true)
        .synchronous(SqliteSynchronous::Full)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS));
    let mut conn = SqliteConnection::connect_with(&opts).await?;

    sqlx::query("BEGIN IMMEDIATE;").execute(&mut conn).await?;

    let tx_res = run_locked_share_ingest_tx(
        &mut conn,
        &sidecar_path,
        workspace_id,
        req,
        &attachment_slices,
    )
    .await;

    match tx_res {
        Ok((outcome, updated_receipts)) => {
            // The sidecar is written under the write lock, so concurrent writers keep each
            // other's entries. A receipt counts only when its document rows exist, so a crash
            // between this write and `COMMIT` leaves a stale receipt that readers ignore.
            if let Some((receipts, _)) = &updated_receipts
                && let Err(err) = save_share_receipts_atomic(&sidecar_path, receipts)
            {
                let _ = sqlx::query("ROLLBACK;").execute(&mut conn).await;
                let _ = conn.close().await;
                return Err(err);
            }
            if let Err(err) = sqlx::query("COMMIT;").execute(&mut conn).await {
                if let Some((_, previous)) = &updated_receipts {
                    let _ = save_share_receipts_atomic(&sidecar_path, previous);
                }
                let _ = sqlx::query("ROLLBACK;").execute(&mut conn).await;
                let _ = conn.close().await;
                return Err(err.into());
            }
            let _ = conn.close().await;
            Ok(outcome)
        }
        Err(err) => {
            let _ = sqlx::query("ROLLBACK;").execute(&mut conn).await;
            let _ = conn.close().await;
            Err(err)
        }
    }
}

type ShareReceipts = BTreeMap<String, ShareReceiptEntry>;

/// Returns `true` when `doc_id` has committed `updates` or `snapshots` rows.
async fn doc_has_committed_rows(conn: &mut SqliteConnection, doc_id: &str) -> StoreResult<bool> {
    let row = sqlx::query(
        "SELECT EXISTS(SELECT 1 FROM updates WHERE doc_id = ?1 \
         UNION ALL SELECT 1 FROM snapshots WHERE doc_id = ?1) AS found;",
    )
    .bind(doc_id)
    .fetch_one(&mut *conn)
    .await?;
    Ok(row.try_get::<bool, _>("found")?)
}

/// Returns `true` when the import of `entry` committed in SQLite: `db$docProperties` holds a
/// `committed` `affine:share-import-receipt-v1` of its import attempt for its document. Rows
/// that the document already held before the import never count. An entry of an older receipt
/// file has no attempt, so committed document rows witness it.
async fn share_receipt_committed(
    conn: &mut SqliteConnection,
    entry: &ShareReceiptEntry,
) -> StoreResult<bool> {
    if entry.attempt_id.is_empty() {
        return doc_has_committed_rows(conn, &entry.doc_id).await;
    }
    let doc_props_id = WorkspaceDbTableName::DocProperties.local_doc_id();
    let (snap, updates) = read_doc_updates(conn, &doc_props_id).await?;
    let mut table = YjsTableDoc::new(
        &doc_props_id,
        WorkspaceDbTableName::DocProperties.primary_key_field(),
        WorkspaceDbTableName::DocProperties.known_fields(),
        1,
    );
    for bin in snap.iter().chain(&updates) {
        table.apply_update_v1(bin)?;
    }
    Ok(table.get_raw_row(&entry.doc_id).is_some_and(|row| {
        row.get(SHARE_IMPORT_RECEIPT_PROPERTY_ID)
            .and_then(|value| value.as_str())
            .and_then(parse_js_share_receipt)
            .is_some_and(|(attempt, state)| {
                attempt == entry.attempt_id && state == JsShareReceiptState::Committed
            })
    }))
}

/// Runs the share ingest under the held write lock. Returns the outcome and, when the sidecar
/// must change, the receipts to write and the receipts to restore if `COMMIT` fails.
async fn run_locked_share_ingest_tx(
    conn: &mut SqliteConnection,
    sidecar_path: &Path,
    workspace_id: &str,
    req: &ShareIngestRequest,
    attachment_slices: &[(&ShareIngestAttachmentSpec, &[u8], String)],
) -> StoreResult<(ShareIngestOutcome, Option<(ShareReceipts, ShareReceipts)>)> {
    // Re-read the sidecar under SQLite's `BEGIN IMMEDIATE` exclusive write lock so concurrent
    // writers (for example a Share Extension and the main app) serialize their read-modify-write.
    let mut receipts = load_share_receipts(sidecar_path)?;
    let mut migrated_legacy = false;

    // Migrate and drop any legacy `share_ingest_receipts` table inside the same write lock so
    // `<spaceId>.db` strictly conforms to the `0.27.5` `V2_IMPORT_SCHEMA_RULES` table whitelist.
    let legacy_exists = sqlx::query(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'share_ingest_receipts';",
    )
    .fetch_optional(&mut *conn)
    .await?
    .is_some();
    if legacy_exists {
        let rows = sqlx::query("SELECT share_id, doc_id, committed_at FROM share_ingest_receipts;")
            .fetch_all(&mut *conn)
            .await?;
        for row in rows {
            let sid: String = row.try_get("share_id")?;
            let did: String = row.try_get("doc_id")?;
            let committed_at: i64 = row.try_get("committed_at")?;
            receipts.entry(sid).or_insert(ShareReceiptEntry {
                doc_id: did,
                committed_at,
                attempt_id: String::new(),
            });
        }
        sqlx::query("DROP TABLE IF EXISTS share_ingest_receipts;")
            .execute(&mut *conn)
            .await?;
        migrated_legacy = !receipts.is_empty();
    }

    if let Some(existing) = receipts.get(&req.share_id).cloned() {
        if share_receipt_committed(conn, &existing).await? {
            return Ok((
                ShareIngestOutcome {
                    already_committed: true,
                    doc_id: existing.doc_id,
                    inserted_text: String::new(),
                    blob_keys: Vec::new(),
                },
                migrated_legacy.then(|| (receipts.clone(), receipts)),
            ));
        }
        // A receipt without its committed import is stale: its transaction never committed.
        receipts.remove(&req.share_id);
    }

    let outcome = run_share_ingest_tx(conn, workspace_id, req, attachment_slices).await?;
    let previous = receipts.clone();
    receipts.insert(
        req.share_id.clone(),
        ShareReceiptEntry {
            doc_id: outcome.doc_id.clone(),
            committed_at: req.now_ms,
            attempt_id: effective_attempt_id(req).to_string(),
        },
    );
    Ok((outcome, Some((receipts, previous))))
}

/// Returns `true` when `share_id` has a receipt in the sidecar receipt file whose import is
/// committed in SQLite (or a legacy `share_ingest_receipts` table on an unmigrated read-only DB).
pub async fn is_share_durably_committed(db_path: &Path, share_id: &str) -> StoreResult<bool> {
    let trimmed = share_id.trim();
    if trimmed.is_empty() || !db_path.is_file() {
        return Ok(false);
    }
    let sidecar = receipts_sidecar_path(db_path);
    let receipt = load_share_receipts(&sidecar)?.remove(trimmed);
    let opts = SqliteConnectOptions::new()
        .filename(db_path)
        .read_only(true)
        .busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS));
    let mut conn = SqliteConnection::connect_with(&opts).await?;
    if let Some(existing) = receipt {
        let committed = share_receipt_committed(&mut conn, &existing).await;
        let _ = conn.close().await;
        return committed;
    }
    let table_exists = sqlx::query(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'share_ingest_receipts';",
    )
    .fetch_optional(&mut conn)
    .await?
    .is_some();
    if !table_exists {
        let _ = conn.close().await;
        return Ok(false);
    }
    let found = sqlx::query("SELECT 1 FROM share_ingest_receipts WHERE share_id = $1;")
        .bind(trimmed)
        .fetch_optional(&mut conn)
        .await?
        .is_some();
    let _ = conn.close().await;
    Ok(found)
}

async fn read_doc_updates(
    conn: &mut SqliteConnection,
    doc_id: &str,
) -> StoreResult<(Option<Vec<u8>>, Vec<Vec<u8>>)> {
    let snap_row = sqlx::query("SELECT data FROM snapshots WHERE doc_id = $1;")
        .bind(doc_id)
        .fetch_optional(&mut *conn)
        .await?;
    let snap = match snap_row {
        Some(r) => {
            let bin: Vec<u8> = r.try_get("data")?;
            (!bin.is_empty() && bin != [0, 0]).then_some(bin)
        }
        None => None,
    };
    let rows = sqlx::query("SELECT data FROM updates WHERE doc_id = $1 ORDER BY created_at;")
        .bind(doc_id)
        .fetch_all(&mut *conn)
        .await?;
    let mut updates = Vec::with_capacity(rows.len());
    for r in rows {
        let bin: Vec<u8> = r.try_get("data")?;
        if !bin.is_empty() && bin != [0, 0] {
            updates.push(bin);
        }
    }
    Ok((snap, updates))
}

async fn append_doc_update_and_clock(
    conn: &mut SqliteConnection,
    doc_id: &str,
    delta: &[u8],
    base_ts: chrono::NaiveDateTime,
) -> StoreResult<()> {
    if delta.is_empty() || delta == [0, 0] {
        return Ok(());
    }
    let existing_clock: Option<chrono::NaiveDateTime> =
        sqlx::query("SELECT timestamp FROM clocks WHERE doc_id = $1;")
            .bind(doc_id)
            .fetch_optional(&mut *conn)
            .await?
            .map(|row| row.try_get("timestamp"))
            .transpose()?;
    let effective_ts = match existing_clock {
        Some(clock_ts) if clock_ts >= base_ts => clock_ts + chrono::Duration::milliseconds(1),
        _ => base_ts,
    };

    sqlx::query("INSERT INTO updates (doc_id, data, created_at) VALUES ($1, $2, $3);")
        .bind(doc_id)
        .bind(delta)
        .bind(effective_ts)
        .execute(&mut *conn)
        .await?;

    sqlx::query(
        "INSERT INTO clocks (doc_id, timestamp) VALUES ($1, $2) \
         ON CONFLICT(doc_id) DO UPDATE SET timestamp = MAX(clocks.timestamp, excluded.timestamp);",
    )
    .bind(doc_id)
    .bind(effective_ts)
    .execute(&mut *conn)
    .await?;

    Ok(())
}

fn collect_existing_blocks(snap: &PageSnapshot) -> BTreeMap<String, (String, Option<String>)> {
    let mut map = BTreeMap::new();
    fn visit(
        node: &BlockNode,
        parent: Option<&str>,
        out: &mut BTreeMap<String, (String, Option<String>)>,
    ) {
        out.insert(
            node.id.clone(),
            (node.flavour.clone(), parent.map(str::to_string)),
        );
        for child in &node.children {
            visit(child, Some(&node.id), out);
        }
    }
    if let Some(ref root) = snap.root {
        visit(root, None, &mut map);
    }
    for det in &snap.detached {
        visit(det, None, &mut map);
    }
    map
}

pub(super) fn check_plan_block(
    existing: &BTreeMap<String, (String, Option<String>)>,
    block_id: &str,
    expected_flavour: &str,
    expected_parent: Option<&str>,
) -> StoreResult<bool> {
    let Some((flavour, parent)) = existing.get(block_id) else {
        return Ok(false);
    };
    if flavour != expected_flavour || parent.as_deref() != expected_parent {
        return Err(StoreError::InvalidProtocol(format!(
            "import-conflict: block {block_id:?} shape mismatch"
        )));
    }
    Ok(true)
}

async fn run_share_ingest_tx(
    conn: &mut SqliteConnection,
    workspace_id: &str,
    req: &ShareIngestRequest,
    attachment_slices: &[(&ShareIngestAttachmentSpec, &[u8], String)],
) -> StoreResult<ShareIngestOutcome> {
    let client_id = pick_yjs_client_id(req.client_id);
    let attempt_id = effective_attempt_id(req);
    let prefix = format!("share-{attempt_id}");

    // 1. Load `db$docProperties` to honor `0.27.5` `affine:share-import-receipt-v1`.
    let doc_props_id = WorkspaceDbTableName::DocProperties.local_doc_id();
    let (dp_snap, dp_updates) = read_doc_updates(conn, &doc_props_id).await?;
    let mut dp_table = YjsTableDoc::new(
        &doc_props_id,
        WorkspaceDbTableName::DocProperties.primary_key_field(),
        WorkspaceDbTableName::DocProperties.known_fields(),
        client_id,
    );
    if let Some(ref bin) = dp_snap {
        dp_table.apply_update_v1(bin)?;
    }
    for bin in &dp_updates {
        dp_table.apply_update_v1(bin)?;
    }

    let (doc_snap, doc_updates) = read_doc_updates(conn, &req.doc_id).await?;
    let doc_exists_on_disk = doc_snap.is_some() || !doc_updates.is_empty();

    let existing_js_receipt = dp_table
        .get_raw_row(&req.doc_id)
        .and_then(|row| row.get(SHARE_IMPORT_RECEIPT_PROPERTY_ID).cloned());
    if let Some(raw_val) = existing_js_receipt {
        let Some(raw_str) = raw_val.as_str() else {
            return Err(StoreError::InvalidProtocol(
                "import-conflict: malformed share import receipt".into(),
            ));
        };
        let Some((rec_attempt, rec_state)) = parse_js_share_receipt(raw_str) else {
            return Err(StoreError::InvalidProtocol(
                "import-conflict: invalid share import receipt JSON".into(),
            ));
        };
        if rec_attempt != attempt_id {
            return Err(StoreError::InvalidProtocol(
                "import-conflict: receipt attemptId mismatch".into(),
            ));
        }
        if rec_state == JsShareReceiptState::Committed {
            if !doc_exists_on_disk {
                return Err(StoreError::InvalidProtocol(
                    "import-conflict: committed receipt without document".into(),
                ));
            }
            return Ok(ShareIngestOutcome {
                already_committed: true,
                doc_id: req.doc_id.clone(),
                inserted_text: String::new(),
                blob_keys: Vec::new(),
            });
        }
    }

    // 2. Load workspace root doc early to validate `tag_ids` & `collection_id` before mutating.
    let mut root_opt = if !workspace_id.is_empty() && workspace_id != req.doc_id {
        let (root_snap, root_updates) = read_doc_updates(conn, workspace_id).await?;
        let mut root = WorkspaceRootDoc::new(workspace_id, client_id);
        if let Some(ref bin) = root_snap {
            root.apply_remote_update(bin)?;
        }
        for bin in &root_updates {
            root.apply_remote_update(bin)?;
        }
        let has_existing_page = root
            .get_page(&req.doc_id)
            .map_err(|e| StoreError::YOcto(e.to_string()))?
            .is_some();
        if !has_existing_page && !doc_exists_on_disk {
            let defined_tags = root.defined_tag_ids()?;
            for tag_id in req
                .tag_ids
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
            {
                if !defined_tags.contains(tag_id) {
                    return Err(StoreError::InvalidProtocol(format!(
                        "destination-not-found: missing tag {tag_id:?}"
                    )));
                }
            }
            if let Some(col_id) = req
                .collection_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && root.collection_allow_list(col_id)?.is_none()
            {
                return Err(StoreError::InvalidProtocol(format!(
                    "destination-not-found: missing collection {col_id:?}"
                )));
            }
        }
        Some(root)
    } else {
        None
    };

    // 3. Persist SHA-256 content-addressed blobs (`blobs`).
    let mut blob_keys = Vec::with_capacity(attachment_slices.len());
    for &(spec, data, ref content_key) in attachment_slices {
        sqlx::query(
            "INSERT INTO blobs (key, data, mime, size) VALUES ($1, $2, $3, $4) \
             ON CONFLICT(key) DO UPDATE SET data = $2, mime = $3, size = $4, deleted_at = NULL;",
        )
        .bind(content_key)
        .bind(data)
        .bind(&spec.mime_type)
        .bind(data.len() as i64)
        .execute(&mut *conn)
        .await?;
        blob_keys.push(content_key.clone());
    }

    // 4. Reconstruct `PageDocSession`, validate `hasValidSharePlan`, and author missing blocks.
    let mut session = PageDocSession::new(&req.doc_id, client_id)
        .map_err(|e| StoreError::YOcto(e.to_string()))?;
    if let Some(ref bin) = doc_snap {
        session
            .apply_remote_update_v1(bin)
            .map_err(|e| StoreError::InvalidBinary(e.to_string()))?;
    }
    for bin in &doc_updates {
        session
            .apply_remote_update_v1(bin)
            .map_err(|e| StoreError::InvalidBinary(e.to_string()))?;
    }
    let sv_before = if doc_exists_on_disk {
        session
            .encode_state_vector_v1()
            .map_err(|e| StoreError::YOcto(e.to_string()))?
    } else {
        Vec::new()
    };

    let page_block_id = format!("{prefix}-page");
    let surface_block_id = format!("{prefix}-surface");
    let note_block_id = format!("{prefix}-note");

    let (existing_blocks, current_page_title) = if doc_exists_on_disk {
        let snap = session
            .read_page_snapshot()
            .map_err(|e| StoreError::YOcto(e.to_string()))?;
        let map = collect_existing_blocks(&snap);
        for (bid, (flav, _)) in &map {
            if flav == "affine:page" && bid != &page_block_id {
                return Err(StoreError::InvalidProtocol(
                    "import-conflict: foreign affine:page block in target document".into(),
                ));
            }
            if flav == "affine:surface" && bid != &surface_block_id {
                return Err(StoreError::InvalidProtocol(
                    "import-conflict: foreign affine:surface block in target document".into(),
                ));
            }
        }
        (map, snap.title().to_string())
    } else {
        (BTreeMap::new(), String::new())
    };

    let root_existing_title = root_opt
        .as_ref()
        .and_then(|r| r.get_page(&req.doc_id).ok().flatten())
        .map(|p| p.title)
        .unwrap_or_default();
    let (next_root_title, next_page_title) =
        reconcile_share_titles(&root_existing_title, &current_page_title, &req.title);

    let mut ts = req.now_ms.max(0) as u64;
    let mut did_mutate_doc = false;
    if !check_plan_block(&existing_blocks, &page_block_id, "affine:page", None)? {
        session
            .add_block(
                &page_block_id,
                BlockSpec::Page {
                    title: next_page_title.clone(),
                },
                None,
                None,
                ts,
            )
            .map_err(|e| StoreError::YOcto(e.to_string()))?;
        did_mutate_doc = true;
    } else if next_page_title != current_page_title {
        let old_utf16 = current_page_title.encode_utf16().count() as u64;
        if old_utf16 > 0 {
            session
                .remove_text(&page_block_id, "prop:title", 0, old_utf16, ts)
                .map_err(|e| StoreError::YOcto(e.to_string()))?;
        }
        if !next_page_title.is_empty() {
            session
                .insert_text(&page_block_id, "prop:title", 0, &next_page_title, ts)
                .map_err(|e| StoreError::YOcto(e.to_string()))?;
        }
        did_mutate_doc = true;
    }
    ts = ts.saturating_add(1);

    if !check_plan_block(
        &existing_blocks,
        &surface_block_id,
        "affine:surface",
        Some(&page_block_id),
    )? {
        session
            .add_block(
                &surface_block_id,
                BlockSpec::Surface,
                Some(&page_block_id),
                None,
                ts,
            )
            .map_err(|e| StoreError::YOcto(e.to_string()))?;
        did_mutate_doc = true;
    }
    ts = ts.saturating_add(1);

    if !check_plan_block(
        &existing_blocks,
        &note_block_id,
        "affine:note",
        Some(&page_block_id),
    )? {
        session
            .add_block(
                &note_block_id,
                BlockSpec::Note {
                    xywh: Some("[0,0,800,600]".into()),
                },
                Some(&page_block_id),
                None,
                ts,
            )
            .map_err(|e| StoreError::YOcto(e.to_string()))?;
        did_mutate_doc = true;
    }
    ts = ts.saturating_add(1);

    let (inserted_text, leaf_mutated) = author_share_blocks_idempotent(
        &mut session,
        &existing_blocks,
        &note_block_id,
        &prefix,
        req,
        attachment_slices,
        ts,
    )?;
    did_mutate_doc |= leaf_mutated;

    let base_ts = millis_to_naive_utc(req.now_ms);
    if did_mutate_doc {
        let doc_delta = if doc_exists_on_disk {
            session
                .encode_diff_v1(&sv_before)
                .map_err(|e| StoreError::YOcto(e.to_string()))?
        } else {
            session
                .encode_update_v1()
                .map_err(|e| StoreError::YOcto(e.to_string()))?
        };
        append_doc_update_and_clock(conn, &req.doc_id, &doc_delta, base_ts).await?;
    }

    // 5. Register page, reconcile root title, and apply `tag_ids` + `collection_id` via
    //    incremental transaction commits (zero historical delete-set re-encoding).
    if let Some(ref mut root) = root_opt {
        if !root.is_meta_initialized()
            && let Some(init_delta) = root.initialize_meta()?
        {
            append_doc_update_and_clock(conn, workspace_id, &init_delta, base_ts).await?;
        }
        let created = root.create_page(
            PageIdSource::Explicit(&req.doc_id),
            &next_root_title,
            req.now_ms,
        )?;
        if let Some(create_delta) = created.update {
            append_doc_update_and_clock(conn, workspace_id, &create_delta, base_ts).await?;
        } else if next_root_title != root_existing_title
            && let Some(rename_delta) = root.rename_page(&req.doc_id, &next_root_title)?
        {
            append_doc_update_and_clock(conn, workspace_id, &rename_delta, base_ts).await?;
        }
        if let Some(dest_delta) = root.apply_share_destinations(
            &req.doc_id,
            &req.tag_ids,
            req.collection_id.as_deref(),
            false,
        )? {
            append_doc_update_and_clock(conn, workspace_id, &dest_delta, base_ts).await?;
        }
    }

    // 6. Write `affine:share-import-receipt-v1` (`committed`) in `db$docProperties` inside the
    //    same SQLite transaction (the sidecar receipt file is written under the same lock).
    let receipt_json = serialize_js_share_receipt(attempt_id, JsShareReceiptState::Committed);
    let dp_delta =
        if dp_table.get_raw_row(&req.doc_id).is_some() && !dp_table.is_soft_deleted(&req.doc_id)? {
            dp_table
                .patch_row_fields(
                    &req.doc_id,
                    &[(
                        SHARE_IMPORT_RECEIPT_PROPERTY_ID,
                        Some(serde_json::Value::String(receipt_json)),
                    )],
                )?
                .unwrap_or_default()
        } else {
            let mut row_obj = serde_json::Map::new();
            row_obj.insert("id".into(), serde_json::Value::String(req.doc_id.clone()));
            row_obj.insert(
                "primaryMode".into(),
                serde_json::Value::String("page".into()),
            );
            row_obj.insert(
                SHARE_IMPORT_RECEIPT_PROPERTY_ID.into(),
                serde_json::Value::String(receipt_json),
            );
            dp_table.upsert_row(&serde_json::Value::Object(row_obj))?
        };
    append_doc_update_and_clock(conn, &doc_props_id, &dp_delta, base_ts).await?;

    Ok(ShareIngestOutcome {
        already_committed: false,
        doc_id: req.doc_id.clone(),
        inserted_text,
        blob_keys,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{share_ingest::SharePayloadKind, sqlite::SqliteDocStorage};

    const V2_ALLOWED_TABLES: &[&str] = &[
        "meta",
        "snapshots",
        "updates",
        "clocks",
        "blobs",
        "peer_clocks",
        "peer_blob_sync",
        "idx_snapshots",
        "indexer_sync",
        "_sqlx_migrations",
    ];

    #[tokio::test]
    async fn share_ingest_keeps_sqlite_tables_strictly_within_v2_import_whitelist_and_is_idempotent()
     {
        let dir =
            std::env::temp_dir().join(format!("affine-share-whitelist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("ws-share.db");

        let storage = SqliteDocStorage::new(db_path.to_string_lossy().to_string());
        storage.connect().await.unwrap();
        storage.set_space_id("ws-share").await.unwrap();
        storage.close().await;

        let req = ShareIngestRequest {
            share_id: "share-event-1".into(),
            import_attempt_id: "attempt-1".into(),
            doc_id: "shared-doc-1".into(),
            kind: SharePayloadKind::Text,
            title: "Shared note".into(),
            text_or_url: "Captured from share sheet".into(),
            secondary_text: String::new(),
            tag_ids: Vec::new(),
            collection_id: None,
            attachments: Vec::new(),
            client_id: 42,
            now_ms: 10_000,
        };

        let first = ingest_share_item_into_sqlite(&db_path, "ws-share", &req, &[])
            .await
            .unwrap();
        assert!(!first.already_committed);
        assert_eq!(first.doc_id, "shared-doc-1");
        assert!(
            is_share_durably_committed(&db_path, "share-event-1")
                .await
                .unwrap()
        );

        let second = ingest_share_item_into_sqlite(&db_path, "ws-share", &req, &[])
            .await
            .unwrap();
        assert!(second.already_committed);
        assert_eq!(second.doc_id, "shared-doc-1");

        // Verify SQLite contains zero non-whitelisted tables (strict V2_IMPORT_SCHEMA_RULES check).
        let opts = SqliteConnectOptions::new()
            .filename(&db_path)
            .read_only(true);
        let mut conn = SqliteConnection::connect_with(&opts).await.unwrap();
        let rows = sqlx::query(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name;",
        )
        .fetch_all(&mut conn)
        .await
        .unwrap();
        let table_names: Vec<String> = rows
            .iter()
            .map(|r| r.try_get::<String, _>("name").unwrap())
            .collect();
        let _ = conn.close().await;

        assert!(
            !table_names.iter().any(|t| t == "share_ingest_receipts"),
            "share_ingest_receipts must not exist inside workspace SQLite DB: {table_names:?}"
        );
        for table in &table_names {
            assert!(
                V2_ALLOWED_TABLES.contains(&table.as_str()),
                "unexpected non-whitelisted SQLite table `{table}` in {table_names:?}"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn concurrent_share_ingests_preserve_both_sidecar_receipts() {
        let dir =
            std::env::temp_dir().join(format!("affine-share-concurrent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("ws-share-concurrent.db");

        let storage = SqliteDocStorage::new(db_path.to_string_lossy().to_string());
        storage.connect().await.unwrap();
        storage.set_space_id("ws-share-concurrent").await.unwrap();
        storage.close().await;

        let req_a = ShareIngestRequest {
            share_id: "share-concurrent-a".into(),
            import_attempt_id: "attempt-a".into(),
            doc_id: "shared-doc-a".into(),
            kind: SharePayloadKind::Text,
            title: "Concurrent A".into(),
            text_or_url: "Body A".into(),
            secondary_text: String::new(),
            tag_ids: Vec::new(),
            collection_id: None,
            attachments: Vec::new(),
            client_id: 101,
            now_ms: 20_000,
        };
        let req_b = ShareIngestRequest {
            share_id: "share-concurrent-b".into(),
            import_attempt_id: "attempt-b".into(),
            doc_id: "shared-doc-b".into(),
            kind: SharePayloadKind::Text,
            title: "Concurrent B".into(),
            text_or_url: "Body B".into(),
            secondary_text: String::new(),
            tag_ids: Vec::new(),
            collection_id: None,
            attachments: Vec::new(),
            client_id: 102,
            now_ms: 20_010,
        };

        let (res_a, res_b) = tokio::join!(
            ingest_share_item_into_sqlite(&db_path, "ws-share-concurrent", &req_a, &[]),
            ingest_share_item_into_sqlite(&db_path, "ws-share-concurrent", &req_b, &[]),
        );
        let out_a = res_a.expect("first concurrent share ingest must succeed");
        let out_b = res_b.expect("second concurrent share ingest must succeed");
        assert!(!out_a.already_committed);
        assert!(!out_b.already_committed);
        assert!(
            is_share_durably_committed(&db_path, "share-concurrent-a")
                .await
                .unwrap()
        );
        assert!(
            is_share_durably_committed(&db_path, "share-concurrent-b")
                .await
                .unwrap()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn stale_receipt_without_committed_import_is_not_committed_and_retry_imports() {
        // A crash after the sidecar write and before `COMMIT` leaves a receipt whose import never
        // committed, for a new document and for a document that already holds rows of an
        // interrupted import of the same attempt.
        for existing_rows in [false, true] {
            let dir = std::env::temp_dir().join(format!(
                "affine-share-stale-receipt-{existing_rows}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let db_path = dir.join("ws-share-stale.db");

            let storage = SqliteDocStorage::new(db_path.to_string_lossy().to_string());
            storage.connect().await.unwrap();
            storage.set_space_id("ws-share-stale").await.unwrap();
            if existing_rows {
                let mut page = PageDocSession::new("doc-k", 41).unwrap();
                page.add_block(
                    "share-attempt-stale-page",
                    BlockSpec::Page {
                        title: "Stale receipt".into(),
                    },
                    None,
                    None,
                    1,
                )
                .unwrap();
                storage
                    .push_update("doc-k", page.encode_update_v1().unwrap(), 10_000)
                    .await
                    .unwrap();
                let mut db = crate::workspace_db::WorkspaceDb::new("ws-share-stale", "local", 42);
                let mut row = serde_json::Map::new();
                row.insert("id".into(), "doc-k".into());
                row.insert(
                    SHARE_IMPORT_RECEIPT_PROPERTY_ID.into(),
                    serialize_js_share_receipt("attempt-stale", JsShareReceiptState::Preparing)
                        .into(),
                );
                let dp_bin = db
                    .upsert_db_row(WorkspaceDbTableName::DocProperties, &row)
                    .unwrap();
                storage
                    .push_update(
                        &WorkspaceDbTableName::DocProperties.local_doc_id(),
                        dp_bin,
                        10_001,
                    )
                    .await
                    .unwrap();
            }
            storage.close().await;

            let stale = BTreeMap::from([(
                "share-stale".to_string(),
                ShareReceiptEntry {
                    doc_id: "doc-k".into(),
                    committed_at: 1,
                    attempt_id: "attempt-stale".into(),
                },
            )]);
            save_share_receipts_atomic(&receipts_sidecar_path(&db_path), &stale).unwrap();
            assert!(
                !is_share_durably_committed(&db_path, "share-stale")
                    .await
                    .unwrap(),
                "existing_rows = {existing_rows}"
            );

            let req = ShareIngestRequest {
                share_id: "share-stale".into(),
                import_attempt_id: "attempt-stale".into(),
                doc_id: "doc-k".into(),
                kind: SharePayloadKind::Text,
                title: "Stale receipt".into(),
                text_or_url: "Body after crash".into(),
                secondary_text: String::new(),
                tag_ids: Vec::new(),
                collection_id: None,
                attachments: Vec::new(),
                client_id: 103,
                now_ms: 30_000,
            };
            let out = ingest_share_item_into_sqlite(&db_path, "ws-share-stale", &req, &[])
                .await
                .unwrap();
            assert!(!out.already_committed, "existing_rows = {existing_rows}");
            assert!(
                is_share_durably_committed(&db_path, "share-stale")
                    .await
                    .unwrap(),
                "existing_rows = {existing_rows}"
            );
            let storage = SqliteDocStorage::new(db_path.to_string_lossy().to_string());
            storage.connect().await.unwrap();
            let bin = storage.get_doc("doc-k").await.unwrap().unwrap().bin;
            storage.close().await;
            let mut verify = PageDocSession::new("doc-k", 43).unwrap();
            verify.apply_remote_update_v1(&bin).unwrap();
            assert!(
                format!("{:?}", verify.read_page_snapshot().unwrap()).contains("Body after crash"),
                "existing_rows = {existing_rows}"
            );

            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
