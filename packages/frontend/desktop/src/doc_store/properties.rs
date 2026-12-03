//! Document display properties stored in the workspace CRDT.

use affine_client::{ClientResult, WorkspaceSession};
use affine_store::{
    directory::DocMode,
    workspace_db::{WorkspaceDb, WorkspaceDbTableName},
};
use serde_json::json;

use super::{DesktopDocMeta, DesktopDocStore, PageWidth};

const DOC_PROPERTIES: WorkspaceDbTableName = WorkspaceDbTableName::DocProperties;

impl DesktopDocStore {
    pub fn effective_page_full_width(&self, doc_id: &str) -> bool {
        self.get_doc(doc_id)
            .and_then(|entry| entry.meta.page_width)
            .map_or(self.default_full_width, |width| width == PageWidth::Full)
    }

    pub fn set_doc_page_width(&mut self, doc_id: &str, width: PageWidth) -> bool {
        self.set_display_property(
            doc_id,
            "pageWidth",
            width.as_wire(),
            |meta| meta.page_width == Some(width),
            |meta| meta.page_width = Some(width),
            |session, now| session.set_doc_page_width(doc_id, width.as_wire(), now),
        )
    }

    pub fn set_doc_default_mode(&mut self, doc_id: &str, mode: DocMode) -> bool {
        self.set_display_property(
            doc_id,
            "primaryMode",
            mode.as_str(),
            |meta| meta.default_mode == mode,
            |meta| meta.default_mode = mode,
            |session, now| session.set_doc_primary_mode(doc_id, mode.as_str(), now),
        )
    }

    fn set_display_property(
        &mut self,
        doc_id: &str,
        field: &str,
        value: &str,
        unchanged: impl FnOnce(&DesktopDocMeta) -> bool,
        project: impl FnOnce(&mut DesktopDocMeta),
        write: impl FnOnce(&mut WorkspaceSession, i64) -> ClientResult<bool>,
    ) -> bool {
        let Some(entry) = self.get_doc(doc_id) else {
            return false;
        };
        if self.is_readonly_sqlite() || entry.meta.trashed || unchanged(&entry.meta) {
            return false;
        }
        let default_mode = entry.meta.default_mode;
        let now = self.writer_now();
        if let Some(result) = self.with_session(now, |session| write(session, now)) {
            if result.is_err() {
                return false;
            }
        } else if patch_local_property(self.directory.db_mut(), doc_id, field, value, default_mode)
            .is_err()
        {
            return false;
        }
        let Some(entry) = self.docs.get_mut(doc_id) else {
            return false;
        };
        project(&mut entry.meta);
        self.touch_meta();
        true
    }
}

fn patch_local_property(
    db: &mut WorkspaceDb,
    doc_id: &str,
    field: &str,
    value: &str,
    default_mode: DocMode,
) -> ClientResult<()> {
    let fields = [(field, Some(json!(value)))];
    if db
        .patch_db_row_fields(DOC_PROPERTIES, doc_id, &fields)?
        .is_none()
    {
        let mut row = json!({"id": doc_id, "primaryMode": default_mode.as_str()});
        row[field] = json!(value);
        db.upsert_db_row(DOC_PROPERTIES, &row)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use ui_tokens::ThemeMode;

    use super::*;
    use crate::{DesktopAppState, doc_store::LocalUpdates, editor_host::tests::open_test_shell};

    #[test]
    fn connected_display_properties_skip_repeat_writes_and_reopen_with_favorite() {
        const NOW: i64 = 1_764_301_000;
        const DOC: &str = "doc-arch";
        let storage = Rc::new(LocalUpdates::default());
        let open = || {
            DesktopAppState::open_local(&storage.0.borrow(), ThemeMode::Light, "2026-12-02", NOW)
                .expect("workspace")
        };
        let (state, sessions) = open();
        let (platform, app, handle, _) = open_test_shell(state, 1280, 800);
        let favorite = app.update(|app| {
            handle
                .update(app, |shell, _, cx| {
                    shell.bind_local_workspaces(sessions, storage.clone(), NOW, cx);
                    let store = &mut shell.state.store;
                    let favorite = !store.get_doc(DOC).unwrap().meta.is_favorite;
                    assert_eq!(store.toggle_favorite(DOC), favorite);
                    assert!(store.set_doc_page_width(DOC, PageWidth::Full));
                    assert!(store.set_doc_default_mode(DOC, DocMode::Edgeless));
                    let pending = |store: &mut DesktopDocStore| {
                        store
                            .with_session(NOW, |session| Ok(session.pending_persist_count()))
                            .unwrap()
                            .unwrap()
                    };
                    let count = pending(store);
                    assert!(!store.set_doc_page_width(DOC, PageWidth::Full));
                    assert!(!store.set_doc_default_mode(DOC, DocMode::Edgeless));
                    assert_eq!(pending(store), count);
                    shell.flush_persistence();
                    favorite
                })
                .unwrap()
        });
        platform.run_until_parked();
        let (loaded, _) = open();
        let meta = &loaded.store.get_doc(DOC).unwrap().meta;
        assert_eq!(meta.page_width, Some(PageWidth::Full));
        assert_eq!(meta.default_mode, DocMode::Edgeless);
        assert_eq!(meta.is_favorite, favorite);
    }
}
