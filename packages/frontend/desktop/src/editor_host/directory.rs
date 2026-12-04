//! Workspace catalog and editor-originated creation requests shared by the mounted panes.

use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    rc::Rc,
    sync::Arc,
};

use affine_store::{directory::DocMode, workspace_db::derive_page_id_for_op};
use blocksuite_editor::directory::{
    DirectoryError, DocQueryPage, DocQueryRequest, EditorDocId, EditorDocMode, EditorDocPreview,
    EditorDocSummary, InMemoryDocDirectory, WorkspaceDocDirectory,
};
use blocksuite_playground_doc::{read::PageSnapshot, try_random_client_id};

use crate::doc_store::DesktopDocStore;

struct CreateRequest {
    intent: String,
    doc: EditorDocSummary,
    update_v1: Option<Vec<u8>>,
}

#[derive(Default)]
struct Catalog {
    docs: InMemoryDocDirectory,
    meta_revision: Option<u64>,
    readonly: bool,
    now_ms: i64,
    pending: VecDeque<CreateRequest>,
    intents: HashMap<String, (EditorDocId, bool)>,
    /// The snapshot of each loaded document with the document revision it was read at.
    snapshots: HashMap<EditorDocId, (u64, Arc<PageSnapshot>)>,
}

#[derive(Clone)]
pub(super) struct DesktopDirectory {
    workspace_id: String,
    catalog: Rc<RefCell<Catalog>>,
}

impl DesktopDirectory {
    pub(super) fn new(workspace_id: String) -> Self {
        Self {
            workspace_id,
            catalog: Rc::default(),
        }
    }

    pub(super) fn refresh(&self, store: &DesktopDocStore) {
        let mut catalog = self.catalog.borrow_mut();
        catalog.readonly = store.is_readonly_sqlite();
        let revision = store.derived.meta_rev;
        if catalog.meta_revision == Some(revision) {
            return;
        }
        let mut docs = InMemoryDocDirectory::new();
        let mut previous = std::mem::take(&mut catalog.snapshots);
        let visible_docs = store.visible_docs();
        for meta in &visible_docs {
            let id = EditorDocId::new(&meta.id);
            docs.upsert(EditorDocSummary {
                id: id.clone(),
                title: meta.title.clone(),
                mode: match meta.default_mode {
                    DocMode::Page => EditorDocMode::Page,
                    DocMode::Edgeless => EditorDocMode::Edgeless,
                },
                updated_at_ms: meta.updated_at_ms,
            });
            docs.upsert_preview(
                id.clone(),
                EditorDocPreview {
                    title: meta.title.clone(),
                    snippet: meta.summary.clone(),
                    updated_at_ms: meta.updated_at_ms,
                    revision,
                },
            );
            // Synced cards show the content of every loaded document.
            if let Some(entry) = store.get_doc(&meta.id).filter(|entry| entry.is_hydrated()) {
                let snapshot = match previous.remove(&id) {
                    Some((read_at, snapshot)) if read_at == entry.revision => snapshot,
                    _ => Arc::new(entry.snapshot.clone()),
                };
                docs.upsert_snapshot(id.clone(), snapshot.clone());
                catalog.snapshots.insert(id, (entry.revision, snapshot));
            }
        }
        for request in &catalog.pending {
            docs.upsert(request.doc.clone());
            if let Some(seed) = &request.update_v1 {
                // The store has no such document yet: keep the content that the editor seeded.
                let _ = docs.seed_created_doc(&request.doc.id, seed.clone());
            }
        }
        catalog.now_ms = catalog
            .now_ms
            .max(visible_docs.first().map_or(0, |meta| meta.updated_at_ms));
        catalog.docs = docs;
        catalog.meta_revision = Some(revision);
    }

    /// The directory port runs inside the editor update. Commit its requests when that
    /// update returns to the shell, before the source reference joins the writer queue.
    pub(super) fn commit_creates(&self, store: &mut DesktopDocStore) -> bool {
        let mut catalog = self.catalog.borrow_mut();
        if catalog.pending.is_empty() {
            return false;
        }
        let mut changed = false;
        for _ in 0..catalog.pending.len() {
            let Some(request) = catalog.pending.pop_front() else {
                break;
            };
            let mode = match request.doc.mode {
                EditorDocMode::Page => DocMode::Page,
                EditorDocMode::Edgeless => DocMode::Edgeless,
            };
            let now_ms = request.doc.updated_at_ms.max(store.writer_now());
            let id =
                store.create_linked_doc(request.doc.title.clone(), mode, now_ms, &request.intent);
            if id.is_empty() {
                catalog.pending.push_back(request);
                continue;
            }
            debug_assert_eq!(id, request.doc.id.as_str());
            changed = true;
            if let Some(seed) = &request.update_v1 {
                seed_store_doc(store, &id, seed);
            }
        }
        changed
    }

    pub(super) fn has_pending_creates(&self) -> bool {
        !self.catalog.borrow().pending.is_empty()
    }
}

impl WorkspaceDocDirectory for DesktopDirectory {
    fn query_linked_docs(&self, req: &DocQueryRequest) -> Result<DocQueryPage, DirectoryError> {
        self.catalog.borrow().docs.query_linked_docs(req)
    }

    fn rename_doc_title(
        &mut self,
        id: &EditorDocId,
        title: &str,
    ) -> Result<EditorDocSummary, DirectoryError> {
        // The editor applies this title to Y.Text and the shell projects that edit.
        self.catalog.borrow_mut().docs.rename_doc_title(id, title)
    }

    fn create_linked_doc(
        &mut self,
        title: &str,
        mode: EditorDocMode,
        intent_id: Option<&str>,
    ) -> Result<EditorDocSummary, DirectoryError> {
        let mut catalog = self.catalog.borrow_mut();
        if catalog.readonly {
            return Err(DirectoryError::Other("Workspace is read-only.".into()));
        }
        let intent = match intent_id.filter(|id| !id.is_empty()) {
            Some(id) => id.to_owned(),
            None => try_random_client_id()
                .map(|id| format!("linked-{id}"))
                .map_err(|err| DirectoryError::Other(err.to_string()))?,
        };
        if let Some((id, _)) = catalog.intents.get(&intent) {
            return catalog
                .docs
                .get(id)
                .cloned()
                .ok_or_else(|| DirectoryError::NotFound(id.clone()));
        }
        let id = EditorDocId::new(derive_page_id_for_op(&self.workspace_id, &intent));
        if let Some(doc) = catalog.docs.get(&id).cloned() {
            catalog.intents.insert(intent, (id, false));
            return Ok(doc);
        }
        catalog.now_ms = catalog.now_ms.saturating_add(1);
        let doc = EditorDocSummary {
            id: id.clone(),
            title: title.to_owned(),
            mode,
            updated_at_ms: catalog.now_ms.max(1),
        };
        catalog.intents.insert(intent.clone(), (id, false));
        catalog.docs.upsert(doc.clone());
        catalog.pending.push_back(CreateRequest {
            intent,
            doc: doc.clone(),
            update_v1: None,
        });
        Ok(doc)
    }

    fn seed_created_doc(
        &mut self,
        id: &EditorDocId,
        update_v1: Vec<u8>,
    ) -> Result<(), DirectoryError> {
        let mut catalog = self.catalog.borrow_mut();
        let request = catalog
            .pending
            .iter_mut()
            .find(|request| request.doc.id == *id)
            .ok_or_else(|| DirectoryError::NotFound(id.clone()))?;
        request.update_v1 = Some(update_v1.clone());
        // Cards that embed the new document show its content before the store has it.
        catalog.docs.seed_created_doc(id, update_v1)
    }

    fn has_create_intent(&self, intent_id: &str) -> bool {
        self.catalog.borrow().intents.contains_key(intent_id)
    }

    fn is_create_intent_linked(&self, intent_id: &str) -> bool {
        self.catalog
            .borrow()
            .intents
            .get(intent_id)
            .is_some_and(|(_, linked)| *linked)
    }

    fn mark_create_intent_linked(&mut self, intent_id: &str) {
        if let Some((_, linked)) = self.catalog.borrow_mut().intents.get_mut(intent_id) {
            *linked = true;
        }
    }

    fn mark_doc_root_registered(&mut self, _id: &EditorDocId) {}

    fn doc_preview(&self, id: &EditorDocId) -> Option<EditorDocPreview> {
        self.catalog.borrow().docs.doc_preview(id)
    }

    fn doc_snapshot(
        &self,
        id: &EditorDocId,
    ) -> Option<std::sync::Arc<blocksuite_playground_doc::read::PageSnapshot>> {
        self.catalog.borrow().docs.doc_snapshot(id)
    }
}

/// Replace the initial blocks that the store wrote for the new document `id` with the blocks of
/// `seed`, and queue the change for the connected session like an editor edit.
fn seed_store_doc(store: &mut DesktopDocStore, id: &str, seed: &[u8]) {
    let diff = store.get_doc(id).and_then(|entry| {
        let client_id = try_random_client_id().ok()?;
        entry.session.replace_blocks_update_v1(seed, client_id).ok()
    });
    if let Some(diff) = diff {
        store.apply_remote_doc_update(id, &diff);
    }
}

#[cfg(test)]
mod tests {
    #![cfg(not(target_family = "wasm"))]

    use std::sync::{Arc, Mutex};

    use affine_client::{HostKind, SqliteWorkspaceStore};
    use blocksuite_playground_doc::{
        read::BlockContent,
        schema::{BlockSpec, ParagraphType},
        session::PageDocSession,
    };

    use super::*;
    use crate::doc_store::{PendingUpdates, SessionWriter, merge_pending_updates};

    fn seed_update(doc_id: &str) -> Vec<u8> {
        let mut page = PageDocSession::new(doc_id, 31).unwrap();
        page.add_block(
            "seed-root",
            BlockSpec::Page {
                title: "Moved".into(),
            },
            None,
            None,
            0,
        )
        .unwrap();
        page.add_block(
            "seed-surface",
            BlockSpec::Surface,
            Some("seed-root"),
            None,
            1,
        )
        .unwrap();
        page.add_block(
            "seed-note",
            BlockSpec::Note { xywh: None },
            Some("seed-root"),
            None,
            2,
        )
        .unwrap();
        page.add_block(
            "seed-p",
            BlockSpec::Paragraph {
                paragraph_type: ParagraphType::Text,
                text: "Moved body".into(),
            },
            Some("seed-note"),
            None,
            3,
        )
        .unwrap();
        page.encode_update_v1().unwrap()
    }

    fn paragraphs(store: &DesktopDocStore, doc_id: &str) -> Vec<String> {
        let entry = store.get_doc(doc_id).unwrap();
        let root = entry.snapshot.root.as_ref().unwrap();
        assert_eq!(root.id, "seed-root");
        root.walk()
            .filter_map(|block| match &block.content {
                BlockContent::Paragraph { text, .. } => Some(text.plain.clone()),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn seeded_linked_doc_keeps_its_blocks_and_card_snapshot_across_refresh_and_sqlite_reopen()
    {
        let mut store = DesktopDocStore::seed_showcase("2026-12-04");
        let workspace = store.active_workspace().id.clone();
        let dir = std::env::temp_dir().join(format!("affine-seeded-doc-{}", std::process::id()));
        let sqlite = SqliteWorkspaceStore::open(&dir, "workspace", "local", &workspace)
            .await
            .unwrap();
        let session = Arc::new(Mutex::new(
            sqlite
                .load_workspace_session("user", 42, HostKind::Native, "", "", 1_000)
                .await
                .unwrap(),
        ));
        let pending = PendingUpdates::default();
        store.bind_writer(SessionWriter::new(
            workspace.clone(),
            session.clone(),
            pending.clone(),
            1_010,
        ));

        let mut directory = DesktopDirectory::new(workspace);
        directory.refresh(&store);
        let doc = directory
            .create_linked_doc("Moved", EditorDocMode::Page, None)
            .unwrap();
        let missing = EditorDocId::new("absent");
        assert_eq!(
            directory.seed_created_doc(&missing, Vec::new()),
            Err(DirectoryError::NotFound(missing))
        );
        directory
            .seed_created_doc(&doc.id, seed_update(doc.id.as_str()))
            .unwrap();
        let card_shows_seed = |directory: &DesktopDirectory| {
            directory
                .doc_snapshot(&doc.id)
                .is_some_and(|snapshot| snapshot.block("seed-p").is_some())
        };
        assert!(card_shows_seed(&directory));
        directory.catalog.borrow_mut().meta_revision = None;
        directory.refresh(&store);
        assert!(card_shows_seed(&directory));
        assert!(directory.commit_creates(&mut store));
        assert_eq!(paragraphs(&store, doc.id.as_str()), ["Moved body"]);
        directory.refresh(&store);
        assert!(card_shows_seed(&directory));

        store.unbind_writer();
        let mut session = Arc::into_inner(session).unwrap().into_inner().unwrap();
        merge_pending_updates(&pending, &mut session, 1_020).unwrap();
        assert!(
            sqlite
                .flush_session_mutations(&mut session, None, 1_030)
                .await
                .unwrap()
                > 0
        );
        let file = sqlite.storage().path().to_owned();
        sqlite.close().await;

        let (mut reopened, _) = crate::sqlite_loader::open_sqlite_workspace(file).unwrap();
        reopened.ensure_doc_hydrated(doc.id.as_str()).unwrap();
        assert_eq!(paragraphs(&reopened, doc.id.as_str()), ["Moved body"]);
        let cold = DesktopDirectory::new(reopened.active_workspace().id.clone());
        cold.refresh(&reopened);
        assert!(card_shows_seed(&cold));
        drop(reopened);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
