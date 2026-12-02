//! Workspace catalog and editor-originated creation requests shared by the mounted panes.

use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    rc::Rc,
};

use affine_store::{directory::DocMode, workspace_db::derive_page_id_for_op};
use blocksuite_editor::directory::{
    DirectoryError, DocQueryPage, DocQueryRequest, EditorDocId, EditorDocMode, EditorDocPreview,
    EditorDocSummary, InMemoryDocDirectory, WorkspaceDocDirectory,
};
use blocksuite_playground_doc::try_random_client_id;

use crate::doc_store::DesktopDocStore;

struct CreateRequest {
    intent: String,
    doc: EditorDocSummary,
}

#[derive(Default)]
struct Catalog {
    docs: InMemoryDocDirectory,
    meta_revision: Option<u64>,
    readonly: bool,
    now_ms: i64,
    pending: VecDeque<CreateRequest>,
    intents: HashMap<String, (EditorDocId, bool)>,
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
        for meta in store.visible_docs() {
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
                id,
                EditorDocPreview {
                    title: meta.title.clone(),
                    snippet: meta.summary.clone(),
                    updated_at_ms: meta.updated_at_ms,
                    revision,
                },
            );
        }
        for request in &catalog.pending {
            docs.upsert(request.doc.clone());
        }
        catalog.now_ms = catalog.now_ms.max(
            store
                .visible_docs()
                .first()
                .map_or(0, |meta| meta.updated_at_ms),
        );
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
            } else {
                debug_assert_eq!(id, request.doc.id.as_str());
                changed = true;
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
        });
        Ok(doc)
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
}
