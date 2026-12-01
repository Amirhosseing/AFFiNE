//! SQLite lazy hydration and editor update intake for [`DesktopDocStore`].

use super::{
    DesktopDocStore, DocHydrationState, mutations::merge_into_replica,
    populate_note_and_surface_ids,
};
use blocksuite_playground_doc::read::BlockContent;

impl DesktopDocStore {
    /// Returns `true` when this store is backed by an opened read-only SQLite `.affine` file.
    pub fn is_readonly_sqlite(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            self.sqlite_backing.is_some()
        }
        #[cfg(target_family = "wasm")]
        {
            false
        }
    }

    /// Open a real `.affine` / `<spaceId>.db` SQLite workspace in place with lazy hydration.
    #[cfg(not(target_family = "wasm"))]
    pub fn open_sqlite_file(
        path: impl AsRef<std::path::Path>,
    ) -> anyhow::Result<(Self, crate::sqlite_loader::SqliteLoadStats)> {
        crate::sqlite_loader::open_sqlite_workspace(path)
    }

    /// Lazily hydrate one document's CRDT state from its SQLite backing store if not yet loaded.
    ///
    /// Distinguishes confirmed local documents from uncached remote documents: when SQLite has no
    /// row for `doc_id`, marks the entry as [`DocHydrationState::DocumentLoading`] and returns
    /// `Err` so callers never render an unhydrated remote document as an editable blank page.
    pub fn ensure_doc_hydrated(&mut self, doc_id: &str) -> Result<bool, String> {
        let Some(entry) = self.docs.get(doc_id) else {
            return Ok(false);
        };
        if entry.is_hydrated() {
            return Ok(true);
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(backing) = self.sqlite_backing.clone() {
            let maybe_bytes = backing
                .load_doc_update(doc_id)
                .map_err(|e| format!("failed to read SQLite doc `{doc_id}`: {e}"))?;
            let Some(entry) = self.docs.get_mut(doc_id) else {
                return Ok(false);
            };
            let Some(bytes) = maybe_bytes else {
                entry.hydration = DocHydrationState::DocumentLoading;
                return Err(format!(
                    "DocumentLoading: `{doc_id}` has no local SQLite data"
                ));
            };
            if !bytes.is_empty() && bytes.as_slice() != [0, 0] {
                entry
                    .session
                    .apply_remote_update_v1(&bytes)
                    .map_err(|e| format!("failed to apply CRDT update for `{doc_id}`: {e}"))?;
                super::mutations::adopt_client_if_required(&mut entry.session);
            }
            let snap = entry
                .session
                .read_page_snapshot()
                .map_err(|e| format!("failed to read page snapshot for `{doc_id}`: {e}"))?;
            populate_note_and_surface_ids(entry, &snap);
            let summary_filled = entry.meta.summary.is_empty();
            if summary_filled {
                entry.meta.summary = crate::sqlite_loader::extract_snapshot_summary(&snap);
            }
            entry.snapshot = snap;
            entry.revision = entry.session.revision();
            entry.hydration = DocHydrationState::Hydrated;
            if summary_filled {
                self.touch_meta();
            }
            return Ok(true);
        }
        if let Some(entry) = self.docs.get_mut(doc_id) {
            entry.hydration = DocHydrationState::Hydrated;
            return Ok(true);
        }
        Ok(false)
    }

    /// Apply a Yjs V1 update originated by a mounted `Entity<PlaygroundView>` into the shared doc
    /// and queue it for the connected session.
    pub fn apply_remote_doc_update(&mut self, doc_id: &str, update: &[u8]) -> bool {
        if update.is_empty() {
            return false;
        }
        let Some(entry) = self.docs.get_mut(doc_id) else {
            return false;
        };
        if !merge_into_replica(&mut entry.session, update) {
            return false;
        }
        let mut title_changed = false;
        if let Ok(snap) = entry.session.read_page_snapshot() {
            populate_note_and_surface_ids(entry, &snap);
            if let Some(root) = &snap.root
                && let BlockContent::Page { title } = &root.content
                && !title.plain.trim().is_empty()
                && entry.meta.title != title.plain
            {
                entry.meta.title = title.plain.clone();
                title_changed = true;
            }
            entry.snapshot = snap;
        }
        entry.revision = entry.session.revision();
        entry.hydration = DocHydrationState::Hydrated;
        self.enqueue_doc_update(doc_id, update.to_vec());
        if title_changed {
            self.touch_meta();
        } else {
            self.env_rev += 1;
        }
        true
    }
}
