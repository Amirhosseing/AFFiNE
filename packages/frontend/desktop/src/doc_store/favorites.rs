//! Favorites of the active workspace: documents, folders, collections, and tags in the
//! `userdata$<uid>$favorite` table, ordered by fractional index.
//!
//! With a connected session, each command writes to the session first, and the store loads
//! the favorite table of the session into its own directory.

use affine_client::{ClientResult, WorkspaceSession};
use affine_store::{
    StoreResult,
    workspace_db::{
        FavoriteKind, FavoritePosition, FavoriteRef, TableDocId, UserdataTableName, WorkspaceDb,
    },
};

use super::{DesktopDocStore, views::DocViews};

const TABLE: TableDocId = TableDocId::Userdata(UserdataTableName::Favorite);

impl DesktopDocStore {
    /// Whether `target` is a favorite of the active workspace.
    pub fn is_favorite(&self, target: &FavoriteRef) -> bool {
        match target.kind {
            FavoriteKind::Doc => self
                .docs
                .get(&target.id)
                .is_some_and(|entry| entry.meta.is_favorite),
            _ => self
                .directory
                .db()
                .favorites()
                .iter()
                .any(|record| &record.target == target),
        }
    }

    /// Add `target` to the top of the favorites or remove it, like `0.27.5`
    /// `FavoriteList.toggle`. Returns whether it is a favorite afterwards.
    pub fn toggle_favorite_target(&mut self, target: &FavoriteRef) -> bool {
        let favorite = self.is_favorite(target);
        let written = if favorite {
            self.write_favorites(
                |db| db.remove_favorite(target),
                |session, now| session.remove_favorite(target, now),
            )
        } else {
            self.write_favorites(
                |db| db.place_favorite(target, FavoritePosition::First),
                |session, now| session.place_favorite(target, FavoritePosition::First, now),
            )
        };
        favorite != written
    }

    /// Toggle the favorite of a document. Returns whether it is a favorite afterwards.
    pub fn toggle_favorite(&mut self, doc_id: &str) -> bool {
        if !self.docs.contains_key(doc_id) {
            return false;
        }
        self.toggle_favorite_target(&FavoriteRef::new(FavoriteKind::Doc, doc_id))
    }

    /// Add `source` to the favorites next to the favorite at `position`, or move it there
    /// when it is a favorite already. The order of the Organize tree stays as it is.
    pub fn place_favorite(&mut self, source: &FavoriteRef, position: FavoritePosition<'_>) -> bool {
        self.can_place_favorite(source, position)
            && self.write_favorites(
                |db| db.place_favorite(source, position),
                |session, now| session.place_favorite(source, position, now),
            )
    }

    /// Whether [`Self::place_favorite`] can drop `source` at `position`.
    pub(crate) fn can_place_favorite(
        &self,
        source: &FavoriteRef,
        position: FavoritePosition<'_>,
    ) -> bool {
        let (FavoritePosition::Before(anchor) | FavoritePosition::After(anchor)) = position else {
            return false;
        };
        !self.is_readonly_sqlite() && anchor != source && self.is_favorite(anchor)
    }

    /// Run one favorite write on the connected session, or on the store directory without
    /// one, then project the favorites into the document flags. Returns whether it changed
    /// the favorites.
    fn write_favorites(
        &mut self,
        local: impl FnOnce(&mut WorkspaceDb) -> StoreResult<Option<Vec<u8>>>,
        connected: impl FnOnce(&mut WorkspaceSession, i64) -> ClientResult<bool>,
    ) -> bool {
        if self.is_readonly_sqlite() {
            return false;
        }
        let now = self.writer_now();
        let changed = match self.with_session(now, |session| {
            let changed = connected(session, now)?;
            Ok((changed, session_favorite_table(session)))
        }) {
            Some(Ok((changed, table))) => {
                if let Some(bytes) = table {
                    let _ = self.directory.db_mut().load_table_doc(TABLE, &bytes);
                }
                changed
            }
            Some(Err(_)) => false,
            None => {
                let db = self.directory.db_mut();
                let written = matches!(local(db), Ok(Some(_)));
                let _ = db.drain_pending_updates();
                written
            }
        };
        if changed {
            self.project_favorites();
        }
        changed
    }

    /// Load the favorite table of the connected session into the store directory.
    pub(super) fn load_connected_favorites(&mut self) {
        let now = self.writer_now();
        if let Some(Ok(Some(bytes))) =
            self.with_session(now, |session| Ok(session_favorite_table(session)))
            && self
                .directory
                .db_mut()
                .load_table_doc(TABLE, &bytes)
                .is_ok()
        {
            self.project_favorites();
        }
    }

    /// Set the favorite flag of each document from the favorite table.
    pub(crate) fn project_favorites(&mut self) {
        let favorites: std::collections::HashSet<String> = self
            .directory
            .db()
            .favorites()
            .into_iter()
            .filter(|record| record.target.kind == FavoriteKind::Doc)
            .map(|record| record.target.id)
            .collect();
        for entry in self.docs.values_mut() {
            entry.meta.is_favorite = favorites.contains(&entry.meta.id);
        }
        self.touch_meta();
    }
}

fn session_favorite_table(session: &WorkspaceSession) -> Option<Vec<u8>> {
    let dir = session.directory().lock_directory();
    dir.db()
        .table_doc(TABLE)
        .and_then(|table| table.encode_update_v1().ok())
}

impl DocViews {
    /// The favorites that the sidebar shows, in order: documents outside the trash, and
    /// folders, collections, and tags that exist.
    pub(super) fn visible_favorites(
        store: &DesktopDocStore,
        folders: &super::SidebarFolderTree,
        tags: &[super::views::VisibleTag],
    ) -> Vec<FavoriteRef> {
        store
            .directory
            .db()
            .favorites()
            .into_iter()
            .map(|record| record.target)
            .filter(|target| match target.kind {
                FavoriteKind::Doc => store
                    .docs
                    .get(&target.id)
                    .is_some_and(|entry| !entry.meta.trashed),
                FavoriteKind::Folder => folders.name(&target.id).is_some(),
                FavoriteKind::Collection => store.collections.iter().any(|c| c.id == target.id),
                FavoriteKind::Tag => tags.iter().any(|tag| tag.definition.id == target.id),
            })
            .collect()
    }
}
