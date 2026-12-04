//! Document display properties stored in the workspace CRDT.

use affine_client::{ClientResult, WorkspaceSession};
use affine_store::{
    directory::DocMode,
    workspace_db::{DocCustomPropertyInfoRow, WorkspaceDb, WorkspaceDbTableName},
};
use serde_json::json;

use super::{DesktopDocMeta, DesktopDocStore, PageWidth};

const DOC_PROPERTIES: WorkspaceDbTableName = WorkspaceDbTableName::DocProperties;

impl DesktopDocStore {
    pub(crate) fn custom_property_rows(
        &mut self,
        doc_id: &str,
    ) -> Vec<(DocCustomPropertyInfoRow, String)> {
        let now = self.writer_now();
        match self.with_session(now, |session| {
            let directory = session.directory().lock_directory();
            Ok(WorkspaceSession::custom_property_rows(
                directory.db(),
                doc_id,
            ))
        }) {
            Some(result) => result.unwrap_or_default(),
            None => WorkspaceSession::custom_property_rows(self.directory.db(), doc_id),
        }
    }

    pub fn create_custom_property(
        &mut self,
        doc_id: &str,
        name: &str,
        kind: &str,
    ) -> Option<String> {
        if !self.can_edit_custom_properties(doc_id) {
            return None;
        }
        let now = self.writer_now();
        let id = match self.with_session(now, |session| {
            session.create_custom_property(name, kind, now)
        }) {
            Some(result) => result.ok().flatten(),
            None => {
                WorkspaceSession::create_custom_property_in(self.directory.db_mut(), name, kind)
                    .ok()
                    .flatten()
                    .map(|(id, _)| id)
            }
        };
        if id.is_some() {
            self.touch_meta();
        }
        id
    }

    pub(crate) fn edit_custom_property(
        &mut self,
        doc_id: &str,
        id: &str,
        name: Option<&str>,
        show: Option<&str>,
        delete: bool,
    ) -> bool {
        self.write_custom_property(
            doc_id,
            |session, now| session.edit_custom_property(id, name, show, delete, now),
            |db| WorkspaceSession::edit_custom_property_in(db, id, name, show, delete),
        )
    }

    pub fn set_custom_property_value(&mut self, doc_id: &str, id: &str, value: &str) -> bool {
        self.write_custom_property(
            doc_id,
            |session, now| session.set_custom_property_value(doc_id, id, value, now),
            |db| WorkspaceSession::set_custom_property_value_in(db, doc_id, id, value),
        )
    }

    fn write_custom_property(
        &mut self,
        doc_id: &str,
        connected: impl FnOnce(&mut WorkspaceSession, i64) -> ClientResult<bool>,
        local: impl FnOnce(&mut WorkspaceDb) -> ClientResult<Option<Vec<u8>>>,
    ) -> bool {
        if !self.can_edit_custom_properties(doc_id) {
            return false;
        }
        let now = self.writer_now();
        let changed = match self.with_session(now, |session| connected(session, now)) {
            Some(result) => result.unwrap_or(false),
            None => local(self.directory.db_mut()).ok().flatten().is_some(),
        };
        if changed {
            self.touch_meta();
        }
        changed
    }

    fn can_edit_custom_properties(&self, doc_id: &str) -> bool {
        !self.is_readonly_sqlite()
            && self
                .get_doc(doc_id)
                .is_some_and(|entry| !entry.meta.trashed)
    }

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

    #[test]
    fn custom_properties_preserve_js_values_and_tombstones_across_local_reopen() {
        const NOW: i64 = 1_764_301_000;
        const DOC: &str = "doc-arch";
        const CASES: [(&str, &str); 4] = [
            ("text", "状态"),
            ("number", "0.25"),
            ("checkbox", "false"),
            ("date", "2024-02-29"),
        ];
        let edit = |store: &mut DesktopDocStore| {
            let ids = CASES.map(|(kind, value)| {
                let id = store
                    .create_custom_property(DOC, kind, kind)
                    .expect("new property");
                assert!(store.set_custom_property_value(DOC, &id, value));
                assert!(!store.set_custom_property_value(DOC, &id, value));
                id
            });
            assert!(store.edit_custom_property(
                DOC,
                &ids[0],
                Some("Status"),
                Some("always-hide"),
                false
            ));
            assert!(!store.edit_custom_property(
                DOC,
                &ids[0],
                Some("Status"),
                Some("always-hide"),
                false
            ));
            assert!(store.edit_custom_property(DOC, &ids[3], None, None, true));
            assert!(!store.edit_custom_property(DOC, &ids[3], None, None, true));
            assert!(!store.set_custom_property_value(DOC, &ids[3], "2025-12-04"));
            ids
        };
        let verify = |store: &mut DesktopDocStore, ids: &[String; 4]| {
            let rows = store.custom_property_rows(DOC);
            assert_eq!(rows.len(), 4);
            for (((row, value), id), (kind, expected)) in rows.iter().zip(ids).zip(CASES) {
                assert_eq!(&row.id, id);
                assert_eq!(row.property_type, kind);
                assert_eq!(value, expected);
            }
            assert_eq!(rows[0].0.name.as_deref(), Some("Status"));
            assert_eq!(rows[0].0.show.as_deref(), Some("always-hide"));
            assert_eq!(rows[3].0.is_deleted, Some(true));
            assert_eq!(rows[3].0.additional_data, Some(json!({})));
            let values = store
                .directory
                .db()
                .db_table(DOC_PROPERTIES)
                .unwrap()
                .get_raw_row(DOC)
                .unwrap();
            for (id, (_, expected)) in ids.iter().zip(CASES) {
                assert_eq!(values.get(format!("custom:{id}")), Some(&json!(expected)));
                assert_eq!(values.get(id), None);
            }
        };

        let mut offline = DesktopDocStore::seed_showcase("2026-12-02");
        let ids = edit(&mut offline);
        verify(&mut offline, &ids);

        let storage = Rc::new(LocalUpdates::default());
        let open = || {
            DesktopAppState::open_local(&storage.0.borrow(), ThemeMode::Light, "2026-12-02", NOW)
                .expect("workspace")
        };
        let (state, sessions) = open();
        let (platform, app, handle, _) = open_test_shell(state, 1280, 800);
        let ids = app.update(|app| {
            handle
                .update(app, |shell, _, cx| {
                    shell.bind_local_workspaces(sessions, storage.clone(), NOW, cx);
                    let store = &mut shell.state.store;
                    let ids = edit(store);
                    let pending = |store: &mut DesktopDocStore| {
                        store
                            .with_session(NOW, |session| Ok(session.pending_persist_count()))
                            .unwrap()
                            .unwrap()
                    };
                    let count = pending(store);
                    assert!(!store.set_custom_property_value(DOC, &ids[0], CASES[0].1));
                    assert_eq!(pending(store), count);
                    shell.flush_persistence();
                    ids
                })
                .unwrap()
        });
        platform.run_until_parked();
        let (mut reopened, _) = open();
        verify(&mut reopened.store, &ids);
    }
}
