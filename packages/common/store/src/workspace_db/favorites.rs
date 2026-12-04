//! Typed access to the `userdata$<uid>$favorite` table, matching `0.27.5` `FavoriteStore` and
//! `FavoriteList` (`packages/frontend/core/src/modules/favorite/`).
//!
//! Each row has the key `<type>:<id>` and a fractional `index`. Adding a favorite creates the
//! row, reordering patches `index`, and removing soft-deletes the row.

use blocksuite_playground_doc::fractional_index::{generate_key_between, generate_n_keys_between};
use serde_json::Value as JsonValue;

use super::{
    DocPropertiesRow, FavoriteRow, UserdataTableName, WorkspaceDb, WorkspaceDbTableName,
    YjsTableDoc,
};
use crate::error::{StoreError, StoreResult};

const TABLE: UserdataTableName = UserdataTableName::Favorite;

/// The entity types that `0.27.5` `FavoriteSupportType` accepts.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum FavoriteKind {
    Doc,
    Folder,
    Collection,
    Tag,
}

impl FavoriteKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Doc => "doc",
            Self::Folder => "folder",
            Self::Collection => "collection",
            Self::Tag => "tag",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "doc" => Some(Self::Doc),
            "folder" => Some(Self::Folder),
            "collection" => Some(Self::Collection),
            "tag" => Some(Self::Tag),
            _ => None,
        }
    }
}

/// A favorite entity: its type and its ID.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct FavoriteRef {
    pub kind: FavoriteKind,
    pub id: String,
}

impl FavoriteRef {
    pub fn new(kind: FavoriteKind, id: impl Into<String>) -> Self {
        Self {
            kind,
            id: id.into(),
        }
    }

    /// The row key `<type>:<id>`.
    pub fn key(&self) -> String {
        format!("{}:{}", self.kind.as_str(), self.id)
    }

    /// Parse a row key, preserving colons inside the entity ID.
    pub fn parse_key(key: &str) -> Option<Self> {
        let (kind, id) = key.split_once(':')?;
        let kind = FavoriteKind::parse(kind)?;
        (!id.is_empty()).then(|| Self::new(kind, id))
    }
}

/// A live favorite row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FavoriteRecord {
    pub target: FavoriteRef,
    pub index: String,
}

/// The position of a favorite relative to the list or to one favorite, as in `0.27.5`
/// `FavoriteList.indexAt`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FavoritePosition<'a> {
    First,
    Last,
    Before(&'a FavoriteRef),
    After(&'a FavoriteRef),
}

impl WorkspaceDb {
    /// Load the selected stored favorite document. If it belongs to another user, the first
    /// edit must write a complete snapshot under this user's document ID.
    pub fn load_favorite_table(&mut self, source_doc_id: &str, update: &[u8]) -> StoreResult<()> {
        self.load_userdata_table(TABLE, update)?;
        self.favorite_needs_snapshot = source_doc_id != TABLE.local_doc_id(self.user_id());
        Ok(())
    }

    /// Merge an update from the current user's favorite document and return a snapshot
    /// if this is the first write after loading a fallback document.
    pub fn merge_remote_favorites(&mut self, update: &[u8]) -> StoreResult<Option<Vec<u8>>> {
        self.load_userdata_table(TABLE, update)?;
        self.take_favorite_snapshot()
    }

    fn take_favorite_snapshot(&mut self) -> StoreResult<Option<Vec<u8>>> {
        if !self.favorite_needs_snapshot {
            return Ok(None);
        }
        let Some(table) = self.userdata_table(TABLE) else {
            return Ok(None);
        };
        let snapshot = table.encode_update_v1()?;
        self.favorite_needs_snapshot = false;
        Ok(Some(snapshot))
    }

    /// True when this database holds a `userdata$<uid>$favorite` table.
    pub fn has_favorite_table(&self) -> bool {
        self.userdata_table(TABLE).is_some()
    }

    /// The live favorites in display order: ascending `index`, then key.
    ///
    /// A workspace without a favorite table shows the documents that earlier native clients
    /// flagged with `favorite: true` in `db$docProperties`. The first favorite write copies
    /// them into the table.
    pub fn favorites(&self) -> Vec<FavoriteRecord> {
        let mut records = match self.userdata_table(TABLE) {
            Some(table) => table_records(table),
            None => self.legacy_favorites(),
        };
        records.sort_by(|a, b| a.index.cmp(&b.index).then_with(|| a.target.cmp(&b.target)));
        records
    }

    /// The index for a new or moved favorite at `position`. Equal neighbour indices get new
    /// indices first, so the returned `Vec` holds the reindexed favorites to write before it.
    pub fn favorite_index_at(
        &self,
        position: FavoritePosition<'_>,
    ) -> StoreResult<(String, Vec<FavoriteRecord>)> {
        let mut list = self.favorites();
        let target = match position {
            FavoritePosition::First => None,
            FavoritePosition::Last => Some(list.len()),
            FavoritePosition::Before(target) | FavoritePosition::After(target) => {
                let Some(at) = list.iter().position(|record| &record.target == target) else {
                    return Err(StoreError::InvalidProtocol(format!(
                        "favorite `{}` not found",
                        target.key()
                    )));
                };
                Some(if matches!(position, FavoritePosition::After(_)) {
                    at + 1
                } else {
                    at
                })
            }
        };
        let gap = target.unwrap_or(0);
        let lower = gap.checked_sub(1).and_then(|i| list.get(i));
        let upper = list.get(gap);
        let mut reindexed = Vec::new();
        if let (Some(lower), Some(upper)) = (lower, upper)
            && lower.index >= upper.index
        {
            let keys = generate_n_keys_between(None, None, list.len()).map_err(key_error)?;
            for (record, key) in list.iter_mut().zip(keys) {
                record.index = key;
            }
            reindexed = list.clone();
        }
        let lower = gap.checked_sub(1).and_then(|i| list.get(i));
        let upper = list.get(gap);
        let index = generate_key_between(
            lower.map(|r| r.index.as_str()),
            upper.map(|r| r.index.as_str()),
        )
        .map_err(key_error)?;
        Ok((index, reindexed))
    }

    /// Add `target` at `position`, or move it there when it is a favorite already. Returns the
    /// table update, or `None` when nothing changed.
    pub fn place_favorite(
        &mut self,
        target: &FavoriteRef,
        position: FavoritePosition<'_>,
    ) -> StoreResult<Option<Vec<u8>>> {
        if matches!(position, FavoritePosition::Before(t) | FavoritePosition::After(t) if t == target)
        {
            return Ok(None);
        }
        let (index, reindexed) = self.favorite_index_at(position)?;
        let exists = self.favorites().iter().any(|r| &r.target == target);
        self.write_favorites(|table| {
            for record in &reindexed {
                if &record.target != target {
                    table.patch_row_fields(
                        &record.target.key(),
                        &[("index", Some(record.index.clone().into()))],
                    )?;
                }
            }
            if exists {
                table.patch_row_fields(&target.key(), &[("index", Some(index.into()))])?;
            } else {
                table.upsert_row(&FavoriteRow {
                    key: target.key(),
                    index,
                })?;
            }
            Ok(())
        })
    }

    /// Soft-delete the favorite row of `target`. Returns `None` when it is no favorite.
    pub fn remove_favorite(&mut self, target: &FavoriteRef) -> StoreResult<Option<Vec<u8>>> {
        if !self.favorites().iter().any(|r| &r.target == target) {
            return Ok(None);
        }
        self.write_favorites(|table| table.soft_delete(&target.key()).map(drop))
    }

    /// Run `edit` on the favorite table and record one update for all its writes. A workspace
    /// without a favorite table first gets the favorites of `db$docProperties`.
    fn write_favorites(
        &mut self,
        edit: impl FnOnce(&mut YjsTableDoc) -> StoreResult<()>,
    ) -> StoreResult<Option<Vec<u8>>> {
        let legacy = (!self.has_favorite_table()).then(|| self.legacy_favorites());
        self.favorite_needs_snapshot |= legacy.is_some();
        let doc_id = TABLE.local_doc_id(self.user_id());
        let table = self.userdata_table_mut(TABLE);
        let before = table.encode_state_vector_v1()?;
        for record in legacy.into_iter().flatten() {
            table.upsert_row(&FavoriteRow {
                key: record.target.key(),
                index: record.index,
            })?;
        }
        edit(table)?;
        let diff = table.encode_diff_v1(&before)?;
        if diff.is_empty() || diff == [0, 0] {
            return Ok(None);
        }
        let update = self.take_favorite_snapshot()?.unwrap_or(diff);
        self.enqueue_pending_update(super::PendingDocUpdate {
            doc_id,
            update: update.clone(),
        });
        Ok(Some(update))
    }

    fn legacy_favorites(&self) -> Vec<FavoriteRecord> {
        let Some(table) = self.db_table(WorkspaceDbTableName::DocProperties) else {
            return Vec::new();
        };
        let ids: Vec<String> = table
            .list_rows::<DocPropertiesRow>()
            .unwrap_or_default()
            .into_iter()
            .filter(|row| row.custom_fields.get("favorite") == Some(&JsonValue::Bool(true)))
            .map(|row| row.id)
            .collect();
        let keys = generate_n_keys_between(None, None, ids.len()).unwrap_or_default();
        ids.into_iter()
            .zip(keys)
            .map(|(id, index)| FavoriteRecord {
                target: FavoriteRef::new(FavoriteKind::Doc, id),
                index,
            })
            .collect()
    }
}

fn table_records(table: &YjsTableDoc) -> Vec<FavoriteRecord> {
    table
        .list_rows::<FavoriteRow>()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|row| {
            Some(FavoriteRecord {
                target: FavoriteRef::parse_key(&row.key)?,
                index: row.index,
            })
        })
        .collect()
}

fn key_error(err: String) -> StoreError {
    StoreError::InvalidProtocol(format!("favorite index: {err}"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn r(kind: FavoriteKind, id: &str) -> FavoriteRef {
        FavoriteRef::new(kind, id)
    }

    fn order(db: &WorkspaceDb) -> Vec<String> {
        db.favorites().into_iter().map(|f| f.target.key()).collect()
    }

    #[test]
    fn favorite_keys_round_trip_entity_ids() {
        for (key, expected) in [
            ("doc:a", Some(r(FavoriteKind::Doc, "a"))),
            ("folder:f1", Some(r(FavoriteKind::Folder, "f1"))),
            ("collection:c", Some(r(FavoriteKind::Collection, "c"))),
            ("tag:t:extra", Some(r(FavoriteKind::Tag, "t:extra"))),
            ("doc:doc:home", Some(r(FavoriteKind::Doc, "doc:home"))),
            ("tag:", None),
            ("page:a", None),
            ("doc", None),
        ] {
            assert_eq!(FavoriteRef::parse_key(key), expected, "{key}");
            if let Some(target) = expected {
                assert_eq!(target.key(), key);
            }
        }
    }

    #[test]
    fn favorites_add_reorder_remove_and_reload_from_one_table_update_each() {
        let mut db = WorkspaceDb::new("ws", "__local__", 7);
        let (doc, folder, col, tag) = (
            r(FavoriteKind::Doc, "doc:home"),
            r(FavoriteKind::Folder, "f1"),
            r(FavoriteKind::Collection, "c1"),
            r(FavoriteKind::Tag, "t1"),
        );
        for target in [&doc, &folder, &col] {
            assert!(
                db.place_favorite(target, FavoritePosition::First)
                    .unwrap()
                    .is_some()
            );
        }
        assert!(
            db.place_favorite(&tag, FavoritePosition::Last)
                .unwrap()
                .is_some()
        );
        assert_eq!(
            order(&db),
            ["collection:c1", "folder:f1", "doc:doc:home", "tag:t1"]
        );

        assert!(
            db.place_favorite(&tag, FavoritePosition::Before(&folder))
                .unwrap()
                .is_some()
        );
        assert!(
            db.place_favorite(&col, FavoritePosition::After(&doc))
                .unwrap()
                .is_some()
        );
        assert_eq!(
            order(&db),
            ["tag:t1", "folder:f1", "doc:doc:home", "collection:c1"]
        );
        assert_eq!(
            db.place_favorite(&doc, FavoritePosition::Before(&doc))
                .unwrap(),
            None
        );

        assert!(db.remove_favorite(&folder).unwrap().is_some());
        assert_eq!(db.remove_favorite(&folder).unwrap(), None);
        let table = db.userdata_table(TABLE).unwrap();
        assert!(table.is_soft_deleted("folder:f1").unwrap());

        let pending = db.drain_pending_updates();
        assert_eq!(pending.len(), 7);
        assert!(
            pending
                .iter()
                .all(|u| u.doc_id == "userdata$__local__$favorite")
        );
        let mut reopened = WorkspaceDb::new("ws", "__local__", 8);
        for update in &pending {
            reopened.load_userdata_table(TABLE, &update.update).unwrap();
        }
        assert_eq!(
            order(&reopened),
            ["tag:t1", "doc:doc:home", "collection:c1"]
        );

        // Removing and adding again revives the row with a new index.
        assert!(
            reopened
                .place_favorite(&folder, FavoritePosition::First)
                .unwrap()
                .is_some()
        );
        assert_eq!(order(&reopened)[0], "folder:f1");
    }

    #[test]
    fn equal_neighbour_indices_reindex_the_list_before_a_drop_between_them() {
        let mut db = WorkspaceDb::new("ws", "u", 7);
        for id in ["a", "b", "c"] {
            db.upsert_userdata_row(
                TABLE,
                &FavoriteRow {
                    key: format!("doc:{id}"),
                    index: "a0".into(),
                },
            )
            .unwrap();
        }
        let moved = r(FavoriteKind::Doc, "c");
        let before = r(FavoriteKind::Doc, "b");
        assert!(
            db.place_favorite(&moved, FavoritePosition::Before(&before))
                .unwrap()
                .is_some()
        );
        assert_eq!(order(&db), ["doc:a", "doc:c", "doc:b"]);
        let indices: Vec<String> = db.favorites().into_iter().map(|f| f.index).collect();
        assert!(indices.windows(2).all(|w| w[0] < w[1]), "{indices:?}");
    }

    #[test]
    fn legacy_doc_property_flags_show_until_the_first_write_copies_them() {
        let mut db = WorkspaceDb::new("ws", "u", 7);
        for (id, favorite) in [("a", true), ("b", false), ("c", true)] {
            db.upsert_db_row(
                WorkspaceDbTableName::DocProperties,
                &json!({"id": id, "favorite": favorite}),
            )
            .unwrap();
        }
        assert!(!db.has_favorite_table());
        assert_eq!(order(&db), ["doc:a", "doc:c"]);

        let tag = r(FavoriteKind::Tag, "t");
        assert!(
            db.place_favorite(&tag, FavoritePosition::Last)
                .unwrap()
                .is_some()
        );
        assert!(db.has_favorite_table());
        assert_eq!(order(&db), ["doc:a", "doc:c", "tag:t"]);
        let update = db
            .drain_pending_updates()
            .into_iter()
            .find(|update| update.doc_id == TABLE.local_doc_id("u"))
            .unwrap();
        let mut cold = WorkspaceDb::new("ws", "u", 8);
        cold.load_favorite_table(&update.doc_id, &update.update)
            .unwrap();
        assert_eq!(order(&cold), ["doc:a", "doc:c", "tag:t"]);

        assert!(
            db.remove_favorite(&r(FavoriteKind::Doc, "a"))
                .unwrap()
                .is_some()
        );
        assert_eq!(order(&db), ["doc:c", "tag:t"]);
    }
}
