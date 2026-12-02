//! Project the workspace root's tag and collection definitions into the desktop store.

use std::collections::BTreeMap;

use affine_client::domain::CollectionRule;
use affine_store::workspace_db::{
    CollectionFilter, NavigationEdit, WorkspaceCollection, WorkspaceRootDoc, WorkspaceTag,
};
use blocksuite_playground_doc::try_random_client_id;

use super::{DesktopCollection, DesktopDocStore};

#[derive(Default)]
pub(super) struct NavigationProjection {
    pub tags: Option<BTreeMap<String, String>>,
    has_collections: bool,
}

struct NavigationSnapshot {
    tags: Option<Vec<WorkspaceTag>>,
    collections: Option<Vec<WorkspaceCollection>>,
}

impl NavigationSnapshot {
    fn read(root: &WorkspaceRootDoc) -> Self {
        Self {
            tags: root.navigation_tags().ok().flatten(),
            collections: root.navigation_collections().ok().flatten(),
        }
    }
}

impl DesktopDocStore {
    pub(crate) fn load_navigation(&mut self) {
        self.project_navigation(NavigationSnapshot::read(self.directory.db().root()));
    }

    pub(super) fn load_connected_navigation(&mut self) {
        let now = self.writer_now();
        if let Some(Ok(snapshot)) = self.with_session(now, |session| {
            let dir = session.directory().lock_directory();
            Ok(NavigationSnapshot::read(dir.db().root()))
        }) && self.project_navigation(snapshot)
        {
            self.touch_meta();
        }
    }

    fn project_navigation(&mut self, snapshot: NavigationSnapshot) -> bool {
        let changed = snapshot.tags.is_some() || snapshot.collections.is_some();
        let workspace = self.active_workspace().id.clone();
        let projection = self.derived.navigation.entry(workspace).or_default();
        if let Some(tags) = snapshot.tags {
            self.tag_colors = tags
                .iter()
                .map(|tag| (tag.id.clone(), tag_rgb(&tag.color)))
                .collect();
            projection.tags = Some(tags.into_iter().map(|tag| (tag.id, tag.name)).collect());
        }
        if let Some(collections) = snapshot.collections {
            self.collections = collections.into_iter().map(project_collection).collect();
            projection.has_collections = true;
        }
        changed
    }

    pub(crate) fn tag_label(&self, id: &str) -> String {
        self.views()
            .tag_labels
            .get(id)
            .map_or_else(|| id.to_owned(), Clone::clone)
    }

    pub(crate) fn create_tag(&mut self, name: &str) -> bool {
        let Ok(id) = try_random_client_id() else {
            return false;
        };
        self.edit_navigation(NavigationEdit::CreateTag(WorkspaceTag {
            id: format!("tag-{id:x}"),
            name: name.to_owned(),
            color: "var(--affine-palette-line-blue)".to_owned(),
        }))
    }

    pub(crate) fn rename_tag(&mut self, id: &str, name: &str) -> bool {
        self.edit_navigation(NavigationEdit::RenameTag {
            id: id.into(),
            name: name.into(),
        })
    }

    pub(crate) fn delete_tag(&mut self, id: &str) -> bool {
        self.edit_navigation(NavigationEdit::DeleteTag(id.to_owned()))
    }

    pub(crate) fn create_collection(&mut self, name: &str) -> bool {
        let Ok(id) = try_random_client_id() else {
            return false;
        };
        self.edit_navigation(NavigationEdit::CreateCollection(WorkspaceCollection {
            id: format!("col-{id:x}"),
            name: name.to_owned(),
            allow_list: Vec::new(),
            filters: Vec::new(),
        }))
    }

    pub(crate) fn rename_collection(&mut self, id: &str, name: &str) -> bool {
        self.edit_navigation(NavigationEdit::RenameCollection {
            id: id.into(),
            name: name.into(),
        })
    }

    pub(crate) fn delete_collection(&mut self, id: &str) -> bool {
        self.edit_navigation(NavigationEdit::DeleteCollection(id.to_owned()))
    }

    fn edit_navigation(&mut self, edit: NavigationEdit) -> bool {
        if self.is_readonly_sqlite() {
            return false;
        }
        self.persist_showcase_definitions(&edit);
        let updated = self.apply_navigation_edit(&edit);
        if updated {
            if let NavigationEdit::DeleteTag(id) = edit {
                for doc in self.docs.values_mut() {
                    doc.meta.tags.retain(|tag| tag != &id);
                }
            }
            self.touch_meta();
        }
        updated
    }
    fn apply_navigation_edit(&mut self, edit: &NavigationEdit) -> bool {
        let now = self.writer_now();
        let snapshot = match self.with_session(now, |session| {
            if !session.edit_workspace_navigation(edit, now)? {
                return Ok(None);
            }
            let dir = session.directory().lock_directory();
            Ok(Some(NavigationSnapshot::read(dir.db().root())))
        }) {
            Some(Ok(snapshot)) => snapshot,
            Some(Err(_)) => None,
            None => {
                let db = self.directory.db_mut();
                if !db
                    .edit_navigation(edit, now)
                    .is_ok_and(|update| update.is_some())
                {
                    return false;
                }
                Some(NavigationSnapshot::read(db.root()))
            }
        };
        if let Some(snapshot) = snapshot {
            self.project_navigation(snapshot);
            return true;
        }
        false
    }

    // Backups created before the demo definitions were stored still show the demo groups.
    // Record those groups before the first edit so that deleting or editing one retains the others.
    fn persist_showcase_definitions(&mut self, edit: &NavigationEdit) {
        if self.active_workspace().id != crate::showcase::SHOWCASE_WORKSPACE_ID {
            return;
        }
        let projection = self.derived.navigation.get(&self.active_workspace().id);
        let seeds: Vec<_> = match edit {
            NavigationEdit::CreateTag(_)
            | NavigationEdit::RenameTag { .. }
            | NavigationEdit::DeleteTag(_)
                if projection.is_none_or(|p| p.tags.is_none()) =>
            {
                self.tag_colors
                    .iter()
                    .map(|(id, rgb)| {
                        NavigationEdit::CreateTag(WorkspaceTag {
                            id: id.clone(),
                            name: id.clone(),
                            color: format!("#{rgb:06x}"),
                        })
                    })
                    .collect()
            }
            NavigationEdit::CreateCollection(_)
            | NavigationEdit::RenameCollection { .. }
            | NavigationEdit::DeleteCollection(_)
                if projection.is_none_or(|p| !p.has_collections) =>
            {
                self.collections
                    .iter()
                    .map(|collection| {
                        NavigationEdit::CreateCollection(store_collection(collection))
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        for seed in &seeds {
            self.apply_navigation_edit(seed);
        }
    }
}

fn tag_rgb(color: &str) -> u32 {
    if let Some(hex) = color.strip_prefix('#')
        && hex.len() == 6
        && let Ok(rgb) = u32::from_str_radix(hex, 16)
    {
        return rgb;
    }
    let Some(name) = color.strip_prefix("var(").and_then(|v| v.strip_suffix(')')) else {
        return 0x1e96eb;
    };
    ui_tokens::LIGHT_THEME.color(name).map_or(0x1e96eb, |rgba| {
        u32::from(rgba.r) << 16 | u32::from(rgba.g) << 8 | u32::from(rgba.b)
    })
}

fn project_collection(collection: WorkspaceCollection) -> DesktopCollection {
    let mut rules = Vec::new();
    for filter in collection.filters {
        let Some(value) = filter.value.as_deref() else {
            rules.clear();
            break;
        };
        match (
            filter.kind.as_str(),
            filter.key.as_str(),
            filter.method.as_str(),
        ) {
            ("system", "tags", "include-all") => {
                rules.extend(
                    value
                        .split(',')
                        .filter(|id| !id.is_empty())
                        .map(|id| CollectionRule::HasTag(id.to_owned())),
                );
            }
            ("system", "docPrimaryMode", "is") => {
                rules.push(CollectionRule::ModeIs(value.to_owned()))
            }
            ("system", "title", "match") => {
                rules.push(CollectionRule::TitleContains(value.to_owned()))
            }
            _ => {
                rules.clear();
                break;
            }
        }
    }
    if !collection.allow_list.is_empty() {
        rules.push(CollectionRule::IncludeDocIds(collection.allow_list));
    }
    DesktopCollection {
        id: collection.id,
        name: collection.name,
        rules,
    }
}

fn store_collection(collection: &DesktopCollection) -> WorkspaceCollection {
    let mut allow_list = Vec::new();
    let mut filters = Vec::new();
    for rule in &collection.rules {
        let (key, method, value) = match rule {
            CollectionRule::HasTag(tag) => ("tags", "include-all", tag),
            CollectionRule::ModeIs(mode) => ("docPrimaryMode", "is", mode),
            CollectionRule::TitleContains(title) => ("title", "match", title),
            CollectionRule::IncludeDocIds(ids) => {
                allow_list.extend(ids.iter().cloned());
                continue;
            }
        };
        filters.push(CollectionFilter {
            kind: "system".into(),
            key: key.into(),
            method: method.into(),
            value: Some(value.clone()),
        });
    }
    WorkspaceCollection {
        id: collection.id.clone(),
        name: collection.name.clone(),
        allow_list,
        filters,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::{cell::RefCell, rc::Rc};

    use ui::{AppContext, Application, HeadlessPlatform};
    use ui_tokens::ThemeMode;

    use super::*;
    use crate::{DesktopAppState, DesktopShellView, LocalDocStore, StoredWorkspaces};

    #[derive(Default)]
    pub(crate) struct LocalUpdates(pub(crate) RefCell<StoredWorkspaces>);

    impl LocalDocStore for LocalUpdates {
        fn push_update(&self, workspace: &str, doc: &str, update: Vec<u8>) {
            self.0
                .borrow_mut()
                .entry(workspace.into())
                .or_default()
                .entry(doc.into())
                .or_default()
                .push(update);
        }

        fn delete_doc(&self, workspace: &str, doc: &str) {
            if let Some(documents) = self.0.borrow_mut().get_mut(workspace) {
                documents.remove(doc);
            }
        }

        fn set_route(&self, _: &str, _: Option<&str>) {}
    }

    fn open_with_local_writes<T>(
        storage: &Rc<LocalUpdates>,
        edit: impl FnOnce(&mut DesktopDocStore) -> T,
    ) -> T {
        let (state, sessions) =
            DesktopAppState::open_local(&storage.0.borrow(), ThemeMode::Light, "2026-12-02", 123)
                .expect("open persisted workspace");
        let app = Application::with_platform(HeadlessPlatform::new(1, 1, 1.0)).run_embedded(|_| {});
        app.update(|cx| {
            let view = cx.new(|cx| DesktopShellView::new(state, cx));
            view.update(cx, |view, cx| {
                view.bind_local_workspaces(sessions, storage.clone(), 123, cx);
                let output = edit(&mut view.state_mut().store);
                view.save_local_workspaces();
                output
            })
        })
    }

    #[test]
    fn sidebar_tag_and_collection_crud_survives_cold_reopen() {
        let storage = Rc::new(LocalUpdates::default());
        let (tag, collection) = open_with_local_writes(&storage, |store| {
            assert!(store.create_tag("To review"));
            assert!(store.create_collection("Work to review"));
            let tag = store
                .views()
                .tag_labels
                .iter()
                .find(|(_, name)| name.as_str() == "To review")
                .expect("tag definition")
                .0
                .clone();
            let collection = store
                .collections
                .iter()
                .find(|c| c.name == "Work to review")
                .expect("collection definition")
                .id
                .clone();
            assert!(store.rename_tag(&tag, "Reviewed"));
            assert!(store.rename_collection(&collection, "Reviewed work"));
            (tag, collection)
        });
        open_with_local_writes(&storage, |store| {
            assert_eq!(store.tag_label(&tag), "Reviewed");
            assert!(store.tag_colors.contains_key(&tag));
            assert!(store.tag_colors.contains_key("architecture"));
            assert!(
                store
                    .collections
                    .iter()
                    .any(|c| c.id == collection && c.name == "Reviewed work")
            );
            assert!(store.collections.iter().any(|c| c.id == "col-rust-core"));
            assert!(
                store.docs.values().any(|doc| doc
                    .meta
                    .tags
                    .iter()
                    .any(|tag| tag == "architecture"))
            );
            assert!(store.delete_tag("architecture"));
            assert!(store.delete_tag(&tag));
            assert!(store.delete_collection(&collection));
        });
        open_with_local_writes(&storage, |store| {
            assert!(!store.tag_colors.contains_key(&tag));
            assert!(!store.tag_colors.contains_key("architecture"));
            assert!(
                store.docs.values().all(|doc| doc
                    .meta
                    .tags
                    .iter()
                    .all(|tag| tag != "architecture"))
            );
            assert!(!store.collections.iter().any(|c| c.id == collection));
            assert!(store.collections.iter().any(|c| c.id == "col-rust-core"));
        });
    }
}
