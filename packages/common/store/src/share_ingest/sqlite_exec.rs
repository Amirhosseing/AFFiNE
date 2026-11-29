//! Atomic `BEGIN IMMEDIATE ... COMMIT` SQLite share-ingestion transaction.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use blocksuite_playground_doc::{
    read::{BlockNode, PageSnapshot},
    schema::BlockSpec,
    session::PageDocSession,
};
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

    let opts = SqliteConnectOptions::new()
        .filename(db_path)
        .foreign_keys(true)
        .synchronous(SqliteSynchronous::Full)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS));
    let mut conn = SqliteConnection::connect_with(&opts).await?;

    sqlx::query(
        "CREATE TABLE IF NOT EXISTS share_ingest_receipts (\
         share_id TEXT PRIMARY KEY NOT NULL,\
         doc_id TEXT NOT NULL,\
         committed_at INTEGER NOT NULL\
         );",
    )
    .execute(&mut conn)
    .await?;

    sqlx::query("BEGIN IMMEDIATE;").execute(&mut conn).await?;

    let tx_res = run_share_ingest_tx(&mut conn, workspace_id, req, &attachment_slices).await;

    match tx_res {
        Ok(outcome) => {
            sqlx::query("COMMIT;").execute(&mut conn).await?;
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

/// Returns `true` when `share_id` has a committed receipt row in `share_ingest_receipts`.
pub async fn is_share_durably_committed(db_path: &Path, share_id: &str) -> StoreResult<bool> {
    let trimmed = share_id.trim();
    if trimmed.is_empty() || !db_path.is_file() {
        return Ok(false);
    }
    let opts = SqliteConnectOptions::new()
        .filename(db_path)
        .read_only(true)
        .busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS));
    let mut conn = SqliteConnection::connect_with(&opts).await?;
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
    if let Some(row) = sqlx::query("SELECT doc_id FROM share_ingest_receipts WHERE share_id = $1;")
        .bind(&req.share_id)
        .fetch_optional(&mut *conn)
        .await?
    {
        let existing_doc_id: String = row.try_get("doc_id")?;
        return Ok(ShareIngestOutcome {
            already_committed: true,
            doc_id: existing_doc_id,
            inserted_text: String::new(),
            blob_keys: Vec::new(),
        });
    }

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
            sqlx::query(
                "INSERT INTO share_ingest_receipts (share_id, doc_id, committed_at) VALUES ($1, $2, $3);",
            )
            .bind(&req.share_id)
            .bind(&req.doc_id)
            .bind(req.now_ms)
            .execute(&mut *conn)
            .await?;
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

    // 6. Write `affine:share-import-receipt-v1` (`committed`) in `db$docProperties` and
    //    `share_ingest_receipts` inside the same SQLite transaction.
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

    sqlx::query(
        "INSERT INTO share_ingest_receipts (share_id, doc_id, committed_at) VALUES ($1, $2, $3);",
    )
    .bind(&req.share_id)
    .bind(&req.doc_id)
    .bind(req.now_ms)
    .execute(&mut *conn)
    .await?;

    Ok(ShareIngestOutcome {
        already_committed: false,
        doc_id: req.doc_id.clone(),
        inserted_text,
        blob_keys,
    })
}
