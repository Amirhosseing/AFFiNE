//! Document creation, rename, favorite, trash, outline, and link index methods for
//! [`DesktopDocStore`].
//!
//! When the active workspace has a connected session, each command writes to that session
//! first and the store projects the session result.

use affine_client::{ClientError, EditorDocMode, LinkGraph};
use affine_store::{
    directory::{CreateDocId, CreateDocRequest, DocId, DocMode},
    workspace_db::derive_page_id_for_op,
};
use blocksuite_playground_doc::{
    read::BlockContent,
    refs::{DocRefEdge, OutboundRefKind},
    schema::{BlockSpec, ParagraphType},
    session::PageDocSession,
    try_random_client_id,
};

use super::{
    DesktopDocMeta, DesktopDocStore, DocHydrationState, LiveDocEntry, OutlineHeading,
    build_basic_doc_session, populate_note_and_surface_ids,
};

const NEW_DOC_SUMMARY: &str = "New document ready for collaborative Page and Edgeless editing.";

fn doc_edges(entry: &LiveDocEntry) -> Vec<DocRefEdge> {
    entry
        .meta
        .outgoing_refs
        .iter()
        .map(|target| DocRefEdge {
            source_doc_id: entry.meta.id.clone(),
            target_doc_id: target.clone(),
            source_block_id: entry.note_id.clone(),
            kind: OutboundRefKind::InlineMention,
        })
        .collect()
}

/// Give a store replica a fresh client ID when merged history reuses its current one.
pub(crate) fn adopt_client_if_required(page: &mut PageDocSession) {
    if page.inner().client_required()
        && let Ok(cid) = try_random_client_id()
    {
        page.inner_mut().set_client(cid);
    }
}

/// Merge `update` into a store replica. Returns `false` when the update does not apply.
pub(crate) fn merge_into_replica(page: &mut PageDocSession, update: &[u8]) -> bool {
    if page.apply_remote_update_v1(update).is_err() {
        return false;
    }
    adopt_client_if_required(page);
    true
}

impl DesktopDocStore {
    /// Create a new live document backed by both `WorkspaceDirectory` and `PageDocSession`.
    pub fn create_doc(
        &mut self,
        title: impl Into<String>,
        mode: DocMode,
        journal_date: Option<String>,
        now_ms: i64,
    ) -> String {
        self.create_doc_with_intent(title.into(), mode, journal_date, now_ms, None)
    }

    pub(crate) fn create_linked_doc(
        &mut self,
        title: String,
        mode: DocMode,
        now_ms: i64,
        intent_id: &str,
    ) -> String {
        self.create_doc_with_intent(title, mode, None, now_ms, Some(intent_id))
    }

    fn create_doc_with_intent(
        &mut self,
        title: String,
        mode: DocMode,
        journal_date: Option<String>,
        now_ms: i64,
        intent_id: Option<&str>,
    ) -> String {
        let intent_doc_id =
            intent_id.map(|intent| derive_page_id_for_op(&self.active_workspace().id, intent));
        if let Some(id) = &intent_doc_id
            && self.docs.contains_key(id)
        {
            return id.clone();
        }
        let Ok(client_id) = try_random_client_id() else {
            return String::new();
        };
        let editor_mode = match mode {
            DocMode::Page => EditorDocMode::Page,
            DocMode::Edgeless => EditorDocMode::Edgeless,
        };
        let created = self.with_session(now_ms, |session| {
            if let Some(id) = &intent_doc_id {
                let doc_id =
                    DocId::new(id.clone()).map_err(|err| ClientError::Store(err.to_string()))?;
                let exists = session.is_doc_loaded(id)
                    || session
                        .directory()
                        .lock_directory()
                        .get_doc(&doc_id)
                        .map_err(|err| ClientError::Store(err.to_string()))?
                        .is_some();
                if exists {
                    return Ok((id.clone(), None));
                }
            }
            let (summary, pending) =
                session.create_document(&title, editor_mode, intent_id, now_ms)?;
            session.enqueue_pending_persist_updates(pending);
            let id = summary.id.as_str().to_owned();
            if let Some(date) = journal_date.as_deref() {
                session.set_doc_journal_date(&id, date, now_ms)?;
            }
            let bytes = session
                .doc_update_v1(&id)
                .ok_or_else(|| ClientError::DocNotFound(id.clone()))?;
            Ok((id, Some(bytes)))
        });
        let (id, session, note_id, surface_id) = match created {
            Some(Ok((id, None))) => return id,
            Some(Ok((id, Some(bytes)))) => {
                let Ok(mut session) = PageDocSession::new(&id, client_id) else {
                    return String::new();
                };
                if !merge_into_replica(&mut session, &bytes) {
                    return String::new();
                }
                self.mark_writer_started(&id);
                (id, session, String::new(), String::new())
            }
            Some(Err(_)) => return String::new(),
            None => {
                let id = intent_doc_id.unwrap_or_else(|| {
                    self.next_seq += 1;
                    format!("doc-{}", self.next_seq)
                });
                let Some((session, note_id, surface_id)) =
                    build_basic_doc_session(&id, &title, now_ms as u64, client_id)
                else {
                    return String::new();
                };
                (id, session, note_id, surface_id)
            }
        };
        let Ok(typed_id) = DocId::new(id.clone()) else {
            return String::new();
        };
        let Ok(snapshot) = session.read_page_snapshot() else {
            return String::new();
        };
        if self
            .directory
            .create_doc(CreateDocRequest {
                id: CreateDocId::explicit(typed_id),
                title: title.clone(),
                mode,
                now_ms,
            })
            .is_err()
        {
            return String::new();
        }
        let revision = session.revision();
        let tags = if journal_date.is_some() {
            vec!["journal".into()]
        } else {
            Vec::new()
        };
        let mut entry = LiveDocEntry {
            meta: DesktopDocMeta {
                id: id.clone(),
                title,
                summary: NEW_DOC_SUMMARY.into(),
                default_mode: mode,
                tags,
                is_favorite: false,
                trashed: false,
                journal_date,
                updated_at_ms: now_ms,
                outgoing_refs: Vec::new(),
            },
            session,
            note_id,
            surface_id,
            snapshot,
            revision,
            hydration: DocHydrationState::Hydrated,
        };
        let snap = entry.snapshot.clone();
        populate_note_and_surface_ids(&mut entry, &snap);
        self.docs.insert(id.clone(), entry);
        self.index_doc_links(&id);
        self.touch_meta();
        id
    }

    /// Open or create the daily journal document for `date` (`YYYY-MM-DD`).
    pub fn open_or_create_journal(&mut self, date: &str, now_ms: i64) -> String {
        if let Some(existing) = self
            .docs
            .values()
            .find(|e| !e.meta.trashed && e.meta.journal_date.as_deref() == Some(date))
            .map(|e| e.meta.id.clone())
        {
            return existing;
        }
        self.create_doc(
            format!("Journal {date}"),
            DocMode::Page,
            Some(date.to_string()),
            now_ms,
        )
    }

    /// Append a live paragraph block to the shared `PageDocSession` (visible immediately in both
    /// Page and Edgeless panes viewing this `doc_id`!).
    pub fn append_paragraph(&mut self, doc_id: &str, text: &str, now_ms: i64) -> Option<String> {
        self.next_seq += 1;
        let block_id = format!("p-{}", self.next_seq);
        let entry = self.docs.get_mut(doc_id)?;
        let note_id = entry.note_id.clone();
        let before = entry.session.encode_state_vector_v1().ok()?;
        entry
            .session
            .add_block(
                &block_id,
                BlockSpec::Paragraph {
                    paragraph_type: ParagraphType::Text,
                    text: text.to_string(),
                },
                Some(&note_id),
                None,
                now_ms as u64,
            )
            .ok()?;
        entry.snapshot = entry.session.read_page_snapshot().ok()?;
        entry.revision = entry.session.revision();
        entry.meta.updated_at_ms = now_ms;
        entry.meta.summary = text.to_string();
        let delta = entry.session.encode_diff_v1(&before).ok()?;
        self.enqueue_doc_update(doc_id, delta);
        self.touch_meta();
        Some(block_id)
    }

    /// Rename a document across both `WorkspaceDirectory` and its live `PageDocSession`.
    ///
    /// Mutates the real root block's `prop:title` `Y.Text` in place via `set_block_title_text`
    /// so concurrent character-level CRDT edits are preserved and non-`"root"` NanoIDs work.
    /// With a connected session, the session renames the document and its page, and the store
    /// merges the renamed page.
    pub fn rename_doc(&mut self, doc_id: &str, new_title: &str, now_ms: i64) -> bool {
        if self.ensure_doc_hydrated(doc_id).is_err() || !self.docs.contains_key(doc_id) {
            return false;
        }
        let Ok(id) = DocId::new(doc_id) else {
            return false;
        };
        let renamed_page = match self.with_session(now_ms, |s| {
            s.rename_document(doc_id, new_title, now_ms)?;
            Ok(s.doc_update_v1(doc_id))
        }) {
            Some(Ok(page)) => page,
            Some(Err(_)) => return false,
            None => None,
        };
        if self.directory.db().root().is_meta_initialized()
            && self.directory.rename_doc(&id, new_title).is_err()
        {
            return false;
        }
        let Some(entry) = self.docs.get_mut(doc_id) else {
            return false;
        };
        entry.meta.title = new_title.to_string();
        entry.meta.updated_at_ms = now_ms;
        let mut delta = None;
        if let Some(bytes) = renamed_page {
            merge_into_replica(&mut entry.session, &bytes);
        } else if let Some(root_id) = entry.snapshot.root.as_ref().map(|r| r.id.clone())
            && let Ok(before) = entry.session.encode_state_vector_v1()
            && entry
                .session
                .set_block_title_text(&root_id, new_title, now_ms as u64)
                .is_ok()
        {
            delta = entry.session.encode_diff_v1(&before).ok();
        }
        if let Ok(snap) = entry.session.read_page_snapshot() {
            populate_note_and_surface_ids(entry, &snap);
            entry.snapshot = snap;
            entry.revision = entry.session.revision();
        }
        if let Some(delta) = delta {
            self.enqueue_doc_update(doc_id, delta);
        }
        self.touch_meta();
        true
    }

    pub fn toggle_favorite(&mut self, doc_id: &str) -> bool {
        let Some(next) = self.docs.get(doc_id).map(|e| !e.meta.is_favorite) else {
            return false;
        };
        let now = self.writer_now();
        if let Some(Err(_)) = self.with_session(now, |s| s.set_doc_favorite(doc_id, next, now)) {
            return !next;
        }
        if let Some(entry) = self.docs.get_mut(doc_id) {
            entry.meta.is_favorite = next;
        }
        self.touch_meta();
        next
    }

    /// Soft-delete a document into Trash.
    pub fn trash_doc(&mut self, doc_id: &str, now_ms: i64) -> bool {
        self.set_trashed(doc_id, true, now_ms)
    }

    /// Restore a soft-deleted document from Trash.
    pub fn restore_doc(&mut self, doc_id: &str, now_ms: i64) -> bool {
        self.set_trashed(doc_id, false, now_ms)
    }

    fn set_trashed(&mut self, doc_id: &str, trashed: bool, now_ms: i64) -> bool {
        if self.docs.get(doc_id).map(|e| e.meta.trashed) != Some(!trashed) {
            return false;
        }
        let Ok(id) = DocId::new(doc_id) else {
            return false;
        };
        let written = self.with_session(now_ms, |s| {
            if trashed {
                s.trash_document(doc_id, now_ms)
            } else {
                s.restore_document(doc_id, now_ms)
            }
        });
        if let Some(Err(_)) = written {
            return false;
        }
        if self.directory.db().root().is_meta_initialized() {
            let local = if trashed {
                self.directory.trash_doc(&id, now_ms)
            } else {
                self.directory.restore_doc(&id)
            };
            if local.is_err() {
                return false;
            }
        }
        let Some(entry) = self.docs.get_mut(doc_id) else {
            return false;
        };
        entry.meta.trashed = trashed;
        entry.meta.updated_at_ms = now_ms;
        self.touch_meta();
        true
    }

    /// Permanently delete a trashed document from the workspace.
    pub fn permanently_delete_doc(&mut self, doc_id: &str) -> bool {
        if !self.docs.get(doc_id).is_some_and(|e| e.meta.trashed) {
            return false;
        }
        let Ok(id) = DocId::new(doc_id) else {
            return false;
        };
        let now = self.writer_now();
        if let Some(Err(_)) = self.with_session(now, |s| s.delete_document_permanently(doc_id, now))
        {
            return false;
        }
        if self.directory.db().root().is_meta_initialized()
            && self.directory.delete_doc(&id).is_err()
        {
            return false;
        }
        self.docs.remove(doc_id);
        self.link_graph.remove_doc(doc_id);
        self.folder_rows
            .retain(|r| !(r.folder_type == "doc" && r.data == doc_id));
        self.folders_changed();
        true
    }

    /// Extract H1-H6 outline headings from a live document snapshot.
    pub fn outline_headings(&self, doc_id: &str) -> Vec<OutlineHeading> {
        let Some(entry) = self.docs.get(doc_id) else {
            return Vec::new();
        };
        let Some(root) = &entry.snapshot.root else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for node in root.walk() {
            if let BlockContent::Paragraph { kind, text, .. } = &node.content {
                let level = match kind {
                    ParagraphType::H1 => 1,
                    ParagraphType::H2 => 2,
                    ParagraphType::H3 => 3,
                    ParagraphType::H4 => 4,
                    ParagraphType::H5 => 5,
                    ParagraphType::H6 => 6,
                    _ => continue,
                };
                out.push(OutlineHeading {
                    block_id: node.id.clone(),
                    level,
                    text: text.plain.clone(),
                });
            }
        }
        out
    }

    /// Return backlinks pointing to `doc_id`.
    pub fn backlinks_for(&self, doc_id: &str) -> Vec<&DesktopDocMeta> {
        self.docs
            .values()
            .filter(|e| !e.meta.trashed && e.meta.outgoing_refs.iter().any(|r| r == doc_id))
            .map(|e| &e.meta)
            .collect()
    }

    /// Replace the outbound link edges of one document.
    pub(crate) fn index_doc_links(&mut self, doc_id: &str) {
        match self.docs.get(doc_id) {
            Some(entry) => self
                .link_graph
                .replace_edges(doc_id, doc_edges(entry), entry.revision),
            None => self.link_graph.remove_doc(doc_id),
        }
        self.derived.count_link_update();
    }

    /// Index every document link and resolve the folder forest after a bulk load.
    pub(crate) fn reindex_all(&mut self) {
        self.load_navigation();
        self.link_graph = LinkGraph::default();
        for entry in self.docs.values() {
            self.link_graph
                .replace_edges(&entry.meta.id, doc_edges(entry), entry.revision);
            self.derived.count_link_update();
        }
        self.folders_changed();
    }

    pub(crate) fn register_seeded(
        &mut self,
        meta: DesktopDocMeta,
        session: PageDocSession,
        note_id: String,
        surface_id: String,
    ) {
        let Ok(doc_id) = DocId::new(meta.id.clone()) else {
            return;
        };
        let Ok(snapshot) = session.read_page_snapshot() else {
            return;
        };
        let _ = self.directory.create_doc(CreateDocRequest {
            id: CreateDocId::explicit(doc_id.clone()),
            title: meta.title.clone(),
            mode: meta.default_mode,
            now_ms: meta.updated_at_ms,
        });
        if meta.trashed {
            let _ = self.directory.trash_doc(&doc_id, meta.updated_at_ms);
        }
        let revision = session.revision();
        self.docs.insert(
            meta.id.clone(),
            LiveDocEntry {
                meta,
                session,
                note_id,
                surface_id,
                snapshot,
                revision,
                hydration: DocHydrationState::Hydrated,
            },
        );
        self.touch_meta();
    }
}
