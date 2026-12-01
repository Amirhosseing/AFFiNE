//! Journal binding, favorites, and folder placement in the `db$docProperties` and `db$folders`
//! workspace tables.

use serde_json::{Value, json};

use affine_store::{
    sync::PushDocIntent,
    workspace_db::{DocPropertiesRow, FolderRow, WorkspaceDbTableName},
};

use crate::{
    ClientError, ClientResult, doc_sync::driver::is_non_empty_update, session::WorkspaceSession,
};

impl WorkspaceSession {
    /// Pushes a local `db$*` table delta through the per-document sync coordinator and stamps
    /// the drained directory updates with its watermark for SQLite WAL persistence.
    fn push_db_table_update(
        &mut self,
        table: WorkspaceDbTableName,
        diff: Vec<u8>,
        now_ms: i64,
    ) -> ClientResult<()> {
        if is_non_empty_update(&diff) {
            let wm = self.push_local_doc_update(
                table.local_doc_id(),
                diff,
                PushDocIntent::Update,
                now_ms,
            )?;
            self.drain_directory_updates_stamped(wm);
        }
        Ok(())
    }

    /// Bind `doc_id` to a journal `date` in `db$docProperties` while preserving any existing
    /// properties on that row, and queue the table update for `SpaceSyncEngine` and SQLite WAL.
    pub fn set_doc_journal_date<'a>(
        &mut self,
        doc_id: &str,
        date: impl Into<Option<&'a str>>,
        now_ms: i64,
    ) -> ClientResult<()> {
        self.set_doc_property(doc_id, "journal", date.into().map(Value::from), now_ms)?;
        Ok(())
    }

    fn set_doc_property(
        &mut self,
        doc_id: &str,
        field: &str,
        value: Option<Value>,
        now_ms: i64,
    ) -> ClientResult<bool> {
        let table = WorkspaceDbTableName::DocProperties;
        let diff = {
            let mut dir = self.directory.lock_directory();
            let db = dir.db_mut();
            if db
                .db_table(table)
                .and_then(|t| t.get_raw_row(doc_id))
                .as_ref()
                .and_then(|row| row.get(field))
                == value.as_ref()
            {
                return Ok(false);
            }
            match db.patch_db_row_fields(table, doc_id, &[(field, value.clone())])? {
                Some(diff) => diff,
                None => match value {
                    Some(value) => db.upsert_db_row(
                        table,
                        &json!({"id": doc_id, "primaryMode": "page", (field): value}),
                    )?,
                    None => return Ok(false),
                },
            }
        };
        self.push_db_table_update(table, diff, now_ms)?;
        Ok(true)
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
        self.push_db_table_update(WorkspaceDbTableName::Folders, diff, now_ms)
    }

    /// Persist a document's favorite flag in `db$docProperties` (`custom_fields["favorite"]`)
    /// while preserving all existing properties on that row, and queue for sync/WAL.
    pub fn set_doc_favorite(
        &mut self,
        doc_id: &str,
        favorite: bool,
        now_ms: i64,
    ) -> ClientResult<bool> {
        self.set_doc_property(
            doc_id,
            "favorite",
            favorite.then_some(Value::Bool(true)),
            now_ms,
        )
    }

    /// Read whether `doc_id` is marked favorite in `db$docProperties`.
    pub fn is_doc_favorite(&self, doc_id: &str) -> bool {
        let dir = self.directory.lock_directory();
        dir.db()
            .db_table(WorkspaceDbTableName::DocProperties)
            .and_then(|table| table.get_row::<DocPropertiesRow>(doc_id).ok().flatten())
            .and_then(|row| row.custom_fields.get("favorite").and_then(|v| v.as_bool()))
            .unwrap_or(false)
    }

    /// Soft-delete a single row from `db$folders` and queue the table update for sync/WAL.
    pub fn soft_delete_folder_row(&mut self, row_id: &str, now_ms: i64) -> ClientResult<bool> {
        let diff = {
            let mut dir = self.directory.lock_directory();
            dir.db_mut()
                .soft_delete_db_row(WorkspaceDbTableName::Folders, row_id)
                .map_err(|e| ClientError::Store(e.to_string()))?
        };
        let Some(bytes) = diff else {
            return Ok(false);
        };
        self.push_db_table_update(WorkspaceDbTableName::Folders, bytes, now_ms)?;
        Ok(true)
    }

    /// Recursively soft-delete `folder_id` and every descendant folder and doc-placement row
    /// under it in `db$folders`, queueing all resulting CRDT deltas for sync and SQLite WAL.
    pub fn delete_folder_subtree(
        &mut self,
        folder_id: &str,
        now_ms: i64,
    ) -> ClientResult<Vec<String>> {
        let all_rows: Vec<FolderRow> = {
            let dir = self.directory.lock_directory();
            dir.db()
                .db_table(WorkspaceDbTableName::Folders)
                .and_then(|table| table.list_rows::<FolderRow>().ok())
                .unwrap_or_default()
        };
        let mut to_delete_folders = std::collections::BTreeSet::new();
        to_delete_folders.insert(folder_id.to_string());
        loop {
            let mut added = false;
            for row in &all_rows {
                if row.folder_type == "folder"
                    && row
                        .parent_id
                        .as_deref()
                        .is_some_and(|pid| to_delete_folders.contains(pid))
                    && to_delete_folders.insert(row.id.clone())
                {
                    added = true;
                }
            }
            if !added {
                break;
            }
        }
        let target_ids: Vec<String> = all_rows
            .iter()
            .filter(|row| {
                to_delete_folders.contains(&row.id)
                    || row
                        .parent_id
                        .as_deref()
                        .is_some_and(|pid| to_delete_folders.contains(pid))
            })
            .map(|row| row.id.clone())
            .collect();
        let mut deleted = Vec::with_capacity(target_ids.len());
        for row_id in target_ids {
            if self.soft_delete_folder_row(&row_id, now_ms)? {
                deleted.push(row_id);
            }
        }
        Ok(deleted)
    }
}
