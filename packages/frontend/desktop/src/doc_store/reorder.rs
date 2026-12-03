//! Sidebar order changes.

use std::collections::HashMap;

use affine_client::organize::{FolderDrop, plan_folder_drop};

use super::DesktopDocStore;

impl DesktopDocStore {
    pub(crate) fn can_drop_folder_row(&self, id: &str, drop: FolderDrop<'_>) -> bool {
        !self.is_readonly_sqlite() && plan_folder_drop(&self.folder_rows, id, drop).is_some()
    }

    pub(crate) fn drop_folder_row(&mut self, id: &str, drop: FolderDrop<'_>) -> bool {
        if self.is_readonly_sqlite() {
            return false;
        }
        let now = self.writer_now();
        let changed = match self.with_session(now, |session| session.move_folder_row(id, drop, now))
        {
            Some(Ok(rows)) => rows,
            Some(Err(_)) => return false,
            None => plan_folder_drop(&self.folder_rows, id, drop),
        };
        let Some(changed) = changed else {
            return false;
        };
        if !changed.is_empty() {
            let mut by_id: HashMap<_, _> = changed
                .into_iter()
                .map(|row| (row.id.clone(), row))
                .collect();
            for row in &mut self.folder_rows {
                if let Some(patch) = by_id.remove(&row.id) {
                    *row = patch;
                }
            }
            self.folder_rows.extend(by_id.into_values());
            self.folders_changed();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use affine_client::{HostKind, SqliteWorkspaceStore};

    use super::*;
    use crate::doc_store::SessionWriter;

    #[tokio::test]
    async fn organize_reopens_sqlite_with_new_parent_and_order_and_rejects_readonly_drops() {
        let mut store = DesktopDocStore::seed_showcase("2026-12-02");
        store.folder_rows.clear();
        let workspace = store.active_workspace().id.clone();
        let dir = std::env::temp_dir().join(format!("affine-organize-{}", std::process::id()));
        let sqlite = SqliteWorkspaceStore::open(&dir, "workspace", "local", &workspace)
            .await
            .unwrap();
        let session = Arc::new(Mutex::new(
            sqlite
                .load_workspace_session("user", 42, HostKind::Native, "", "", 1_000)
                .await
                .unwrap(),
        ));
        store.bind_writer(SessionWriter::new(
            workspace,
            session.clone(),
            Default::default(),
            1_010,
        ));
        let alpha = store.create_folder("Alpha", None);
        let beta = store.create_folder("Beta", None);
        let child = store.create_folder("Child", Some(alpha.clone()));
        let existing = store.create_folder("Existing", Some(beta.clone()));
        assert!(store.drop_folder_row(&child, FolderDrop::Inside(&beta)));
        assert!(store.drop_folder_row(&child, FolderDrop::Before(&existing)));

        store.unbind_writer();
        let mut session = Arc::into_inner(session).unwrap().into_inner().unwrap();
        assert!(
            sqlite
                .flush_session_mutations(&mut session, None, 1_020)
                .await
                .unwrap()
                > 0
        );
        let file = sqlite.storage().path().to_owned();
        sqlite.close().await;

        let (mut reopened, _) = crate::sqlite_loader::open_sqlite_workspace(file).unwrap();
        let moved = reopened
            .folder_rows
            .iter()
            .find(|row| row.id == child)
            .unwrap();
        let anchor = reopened
            .folder_rows
            .iter()
            .find(|row| row.id == existing)
            .unwrap();
        assert_eq!(moved.parent_id.as_deref(), Some(beta.as_str()));
        assert!(moved.index < anchor.index);
        let before = reopened.folder_rows.clone();
        assert!(!reopened.can_drop_folder_row(&child, FolderDrop::Root));
        assert!(!reopened.drop_folder_row(&child, FolderDrop::Root));
        assert_eq!(reopened.folder_rows, before);
        drop(reopened);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
