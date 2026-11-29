//! `0.27.5` `ImportClipperService` destination metadata support (`meta.properties.tags.options`,
//! `meta.pages[doc].tags`, and `setting.collections[id].allowList`) for [`WorkspaceRootDoc`].

use std::collections::BTreeSet;

use y_octo::{Any, DocSession, SessionReadValue, SessionValue, TypePath, TypeTarget, YTypeKind};

use super::WorkspaceRootDoc;
use crate::error::{StoreError, StoreResult};

impl WorkspaceRootDoc {
    /// Return all defined tag IDs in `meta.properties.tags.options` (supporting both `Y.Map`/`Y.Array`
    /// written by BlockSuite proxies and plain `Any::Object`/`Any::Array` entries).
    pub fn defined_tag_ids(&self) -> StoreResult<BTreeSet<String>> {
        let mut out = BTreeSet::new();
        let meta_target = TypeTarget::Path(TypePath::root("meta"));
        let Ok(Some(props_val)) = self.root.get_map_value(&meta_target, "properties") else {
            return Ok(out);
        };
        match props_val {
            SessionReadValue::Map(props_id) => {
                let props_target = TypeTarget::Identity(props_id);
                let Ok(Some(tags_val)) = self.root.get_map_value(&props_target, "tags") else {
                    return Ok(out);
                };
                match tags_val {
                    SessionReadValue::Map(tags_id) => {
                        let tags_target = TypeTarget::Identity(tags_id);
                        let Ok(Some(opts_val)) = self.root.get_map_value(&tags_target, "options")
                        else {
                            return Ok(out);
                        };
                        collect_tag_ids_from_value(&self.root, &opts_val, &mut out)?;
                    }
                    SessionReadValue::Any(Any::Object(tags_obj)) => {
                        if let Some(opts_any) = tags_obj.get("options") {
                            collect_tag_ids_from_any(opts_any, &mut out);
                        }
                    }
                    _ => {}
                }
            }
            SessionReadValue::Any(Any::Object(props_obj)) => {
                if let Some(Any::Object(tags_obj)) = props_obj.get("tags")
                    && let Some(opts_any) = tags_obj.get("options")
                {
                    collect_tag_ids_from_any(opts_any, &mut out);
                }
            }
            _ => {}
        }
        Ok(out)
    }

    /// Return the `allowList` document IDs of `collection_id` in `setting.collections`, or `None`
    /// if the collection does not exist.
    pub fn collection_allow_list(&self, collection_id: &str) -> StoreResult<Option<Vec<String>>> {
        let collections_target = TypeTarget::Path(TypePath::root("setting").key("collections"));
        let Ok(items) = self.root.read_array(&collections_target) else {
            return Ok(None);
        };
        for item in items {
            match item {
                SessionReadValue::Any(Any::Object(obj)) => {
                    if matches!(obj.get("id"), Some(Any::String(id)) if id == collection_id) {
                        let mut allow = Vec::new();
                        if let Some(Any::Array(arr)) = obj.get("allowList") {
                            for v in arr {
                                if let Any::String(s) = v {
                                    allow.push(s.clone());
                                }
                            }
                        }
                        return Ok(Some(allow));
                    }
                }
                SessionReadValue::Map(map_id) => {
                    let target = TypeTarget::Identity(map_id);
                    if matches!(
                        self.root
                            .get_map_value(&target, "id")
                            .map_err(|e| StoreError::YOcto(e.to_string()))?,
                        Some(SessionReadValue::Any(Any::String(ref id))) if id == collection_id
                    ) {
                        let mut allow = Vec::new();
                        if let Some(allow_val) = self
                            .root
                            .get_map_value(&target, "allowList")
                            .map_err(|e| StoreError::YOcto(e.to_string()))?
                        {
                            match allow_val {
                                SessionReadValue::Array(arr_id) => {
                                    for v in self
                                        .root
                                        .read_array(&TypeTarget::Identity(arr_id))
                                        .map_err(|e| StoreError::YOcto(e.to_string()))?
                                    {
                                        if let SessionReadValue::Any(Any::String(s)) = v {
                                            allow.push(s);
                                        }
                                    }
                                }
                                SessionReadValue::Any(Any::Array(arr)) => {
                                    for v in arr {
                                        if let Any::String(s) = v {
                                            allow.push(s);
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        return Ok(Some(allow));
                    }
                }
                _ => {}
            }
        }
        Ok(None)
    }

    /// Seed a tag definition into `meta.properties.tags.options` (matching `TagStore.createNewTag`
    /// in `0.27.5`) so share-destination tests and local workspaces can register tags cleanly.
    pub fn define_tag(
        &mut self,
        tag_id: &str,
        name: &str,
        color: &str,
        now_ms: i64,
    ) -> StoreResult<Option<Vec<u8>>> {
        if self.defined_tag_ids()?.contains(tag_id) {
            return Ok(None);
        }
        let meta_id = self
            .root
            .ensure_root("meta", YTypeKind::Map)
            .map_err(|e| StoreError::YOcto(e.to_string()))?;
        let meta_target = TypeTarget::from(meta_id);
        let existing_opts_arr = match self
            .root
            .get_map_value(&meta_target, "properties")
            .map_err(|e| StoreError::YOcto(e.to_string()))?
        {
            Some(SessionReadValue::Map(props_id)) => {
                let props_target = TypeTarget::Identity(props_id);
                match self
                    .root
                    .get_map_value(&props_target, "tags")
                    .map_err(|e| StoreError::YOcto(e.to_string()))?
                {
                    Some(SessionReadValue::Map(tags_id)) => {
                        let tags_target = TypeTarget::Identity(tags_id);
                        match self
                            .root
                            .get_map_value(&tags_target, "options")
                            .map_err(|e| StoreError::YOcto(e.to_string()))?
                        {
                            Some(SessionReadValue::Array(arr_id)) => {
                                Some(TypeTarget::Identity(arr_id))
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        };

        let tag_entry = SessionValue::Map(vec![
            ("id".into(), SessionValue::Any(Any::String(tag_id.into()))),
            ("value".into(), SessionValue::Any(Any::String(name.into()))),
            ("color".into(), SessionValue::Any(Any::String(color.into()))),
            (
                "createDate".into(),
                SessionValue::Any(Any::Float64((now_ms as f64).into())),
            ),
            (
                "updateDate".into(),
                SessionValue::Any(Any::Float64((now_ms as f64).into())),
            ),
        ]);

        self.with_tx(|root| {
            if let Some(arr_target) = existing_opts_arr {
                root.array_push(&arr_target, vec![tag_entry])
                    .map_err(|e| StoreError::YOcto(e.to_string()))?;
            } else {
                root.map_set(
                    &meta_target,
                    "properties".into(),
                    SessionValue::Map(vec![(
                        "tags".into(),
                        SessionValue::Map(vec![(
                            "options".into(),
                            SessionValue::Array(vec![tag_entry]),
                        )]),
                    )]),
                )
                .map_err(|e| StoreError::YOcto(e.to_string()))?;
            }
            Ok(())
        })
    }

    /// Seed a collection in `setting.collections` (matching `CollectionStore.createCollection`
    /// in `0.27.5`: `{ id, name, rules: { filters: [] }, allowList: [] }`).
    pub fn define_collection(
        &mut self,
        collection_id: &str,
        name: &str,
    ) -> StoreResult<Option<Vec<u8>>> {
        if self.collection_allow_list(collection_id)?.is_some() {
            return Ok(None);
        }
        let setting_id = self
            .root
            .ensure_root("setting", YTypeKind::Map)
            .map_err(|e| StoreError::YOcto(e.to_string()))?;
        let setting_target = TypeTarget::from(setting_id);
        let existing_arr = match self
            .root
            .get_map_value(&setting_target, "collections")
            .map_err(|e| StoreError::YOcto(e.to_string()))?
        {
            Some(SessionReadValue::Array(arr_id)) => Some(TypeTarget::Identity(arr_id)),
            _ => None,
        };
        let mut obj = y_octo::AHashMap::default();
        obj.insert("id".into(), Any::String(collection_id.into()));
        obj.insert("name".into(), Any::String(name.into()));
        let mut rules = y_octo::AHashMap::default();
        rules.insert("filters".into(), Any::Array(Vec::new()));
        obj.insert("rules".into(), Any::Object(Box::new(rules)));
        obj.insert("allowList".into(), Any::Array(Vec::new()));
        let entry = SessionValue::Any(Any::Object(Box::new(obj)));

        self.with_tx(|root| {
            if let Some(arr_target) = existing_arr {
                root.array_push(&arr_target, vec![entry])
                    .map_err(|e| StoreError::YOcto(e.to_string()))?;
            } else {
                root.map_set(
                    &setting_target,
                    "collections".into(),
                    SessionValue::Array(vec![entry]),
                )
                .map_err(|e| StoreError::YOcto(e.to_string()))?;
            }
            Ok(())
        })
    }

    /// Validate and apply `tag_ids` (`meta.pages[doc].tags`) and `collection_id`
    /// (`setting.collections[id].allowList`) atomically in a single transaction, matching
    /// `0.27.5` `ImportClipperService` (`import.ts:173-193, 339-355`).
    ///
    /// When `require_destinations_exist` is `true`, returns `Err(StoreError::InvalidProtocol)`
    /// without mutating the document if any requested tag ID or `collection_id` is absent.
    pub fn apply_share_destinations(
        &mut self,
        page_id: &str,
        tag_ids: &[String],
        collection_id: Option<&str>,
        require_destinations_exist: bool,
    ) -> StoreResult<Option<Vec<u8>>> {
        let dedup_tags: Vec<String> = {
            let mut seen = BTreeSet::new();
            tag_ids
                .iter()
                .map(|t| t.trim())
                .filter(|t| !t.is_empty() && seen.insert((*t).to_string()))
                .map(str::to_string)
                .collect()
        };
        let clean_col = collection_id.map(str::trim).filter(|c| !c.is_empty());
        if dedup_tags.is_empty() && clean_col.is_none() {
            return Ok(None);
        }

        let defined_tags = self.defined_tag_ids()?;
        if require_destinations_exist {
            for tag_id in &dedup_tags {
                if !defined_tags.contains(tag_id) {
                    return Err(StoreError::InvalidProtocol(format!(
                        "destination-not-found: missing tag {tag_id:?}"
                    )));
                }
            }
            if let Some(col_id) = clean_col
                && self.collection_allow_list(col_id)?.is_none()
            {
                return Err(StoreError::InvalidProtocol(format!(
                    "destination-not-found: missing collection {col_id:?}"
                )));
            }
        }

        let Some(page_target) = self.find_page_map_target(page_id)? else {
            return Err(StoreError::DocNotFound(page_id.to_string()));
        };
        let page_meta = self
            .get_page(page_id)?
            .ok_or_else(|| StoreError::DocNotFound(page_id.to_string()))?;
        let existing_page_tags: BTreeSet<String> = page_meta.tags.into_iter().collect();
        let tags_to_append: Vec<String> = dedup_tags
            .into_iter()
            .filter(|id| !existing_page_tags.contains(id) && defined_tags.contains(id))
            .collect();

        let existing_tags_arr = match self
            .root
            .get_map_value(&page_target, "tags")
            .map_err(|e| StoreError::YOcto(e.to_string()))?
        {
            Some(SessionReadValue::Array(arr_id)) => Some(TypeTarget::Identity(arr_id)),
            _ => None,
        };

        let col_mutation = if let Some(col_id) = clean_col {
            prepare_collection_allowlist_addition(&self.root, col_id, page_id)?
        } else {
            None
        };

        if tags_to_append.is_empty() && col_mutation.is_none() {
            return Ok(None);
        }

        self.with_tx(|root| {
            if !tags_to_append.is_empty() {
                let tag_vals: Vec<SessionValue> = tags_to_append
                    .into_iter()
                    .map(|s| SessionValue::Any(Any::String(s)))
                    .collect();
                if let Some(arr_target) = existing_tags_arr {
                    root.array_push(&arr_target, tag_vals)
                        .map_err(|e| StoreError::YOcto(e.to_string()))?;
                } else {
                    root.map_set(&page_target, "tags".into(), SessionValue::Array(tag_vals))
                        .map_err(|e| StoreError::YOcto(e.to_string()))?;
                }
            }
            if let Some(mutation) = col_mutation {
                apply_collection_mutation_in_tx(root, mutation)?;
            }
            Ok(())
        })
    }
}

enum CollectionMutation {
    ReplaceObject {
        collections_target: TypeTarget,
        index: u64,
        updated: Any,
    },
    AppendToMapArray {
        allow_target: TypeTarget,
        doc_id: String,
    },
    SetMapAllowList {
        map_target: TypeTarget,
        next_allow: Vec<String>,
    },
}

fn prepare_collection_allowlist_addition(
    root: &DocSession<()>,
    collection_id: &str,
    doc_id: &str,
) -> StoreResult<Option<CollectionMutation>> {
    let collections_target = TypeTarget::Path(TypePath::root("setting").key("collections"));
    let Ok(items) = root.read_array(&collections_target) else {
        return Ok(None);
    };
    for (idx, item) in items.into_iter().enumerate() {
        match item {
            SessionReadValue::Any(Any::Object(mut obj)) => {
                if matches!(obj.get("id"), Some(Any::String(id)) if id == collection_id) {
                    let mut allow_vec: Vec<Any> = match obj.remove("allowList") {
                        Some(Any::Array(arr)) => arr,
                        _ => Vec::new(),
                    };
                    if allow_vec
                        .iter()
                        .any(|v| matches!(v, Any::String(s) if s == doc_id))
                    {
                        return Ok(None);
                    }
                    allow_vec.push(Any::String(doc_id.to_string()));
                    obj.insert("allowList".into(), Any::Array(allow_vec));
                    return Ok(Some(CollectionMutation::ReplaceObject {
                        collections_target,
                        index: idx as u64,
                        updated: Any::Object(obj),
                    }));
                }
            }
            SessionReadValue::Map(map_id) => {
                let map_target = TypeTarget::Identity(map_id);
                if matches!(
                    root.get_map_value(&map_target, "id")
                        .map_err(|e| StoreError::YOcto(e.to_string()))?,
                    Some(SessionReadValue::Any(Any::String(ref id))) if id == collection_id
                ) {
                    match root
                        .get_map_value(&map_target, "allowList")
                        .map_err(|e| StoreError::YOcto(e.to_string()))?
                    {
                        Some(SessionReadValue::Array(arr_id)) => {
                            let allow_target = TypeTarget::Identity(arr_id);
                            let existing = root
                                .read_array(&allow_target)
                                .map_err(|e| StoreError::YOcto(e.to_string()))?;
                            if existing.iter().any(|v| {
                                matches!(v, SessionReadValue::Any(Any::String(s)) if s == doc_id)
                            }) {
                                return Ok(None);
                            }
                            return Ok(Some(CollectionMutation::AppendToMapArray {
                                allow_target,
                                doc_id: doc_id.to_string(),
                            }));
                        }
                        Some(SessionReadValue::Any(Any::Array(arr))) => {
                            let mut next: Vec<String> = arr
                                .into_iter()
                                .filter_map(|v| match v {
                                    Any::String(s) => Some(s),
                                    _ => None,
                                })
                                .collect();
                            if next.iter().any(|s| s == doc_id) {
                                return Ok(None);
                            }
                            next.push(doc_id.to_string());
                            return Ok(Some(CollectionMutation::SetMapAllowList {
                                map_target,
                                next_allow: next,
                            }));
                        }
                        _ => {
                            return Ok(Some(CollectionMutation::SetMapAllowList {
                                map_target,
                                next_allow: vec![doc_id.to_string()],
                            }));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(None)
}

fn apply_collection_mutation_in_tx(
    root: &mut DocSession<()>,
    mutation: CollectionMutation,
) -> StoreResult<()> {
    match mutation {
        CollectionMutation::ReplaceObject {
            collections_target,
            index,
            updated,
        } => {
            root.array_remove(&collections_target, index, 1)
                .map_err(|e| StoreError::YOcto(e.to_string()))?;
            root.array_insert(&collections_target, index, vec![SessionValue::Any(updated)])
                .map_err(|e| StoreError::YOcto(e.to_string()))?;
        }
        CollectionMutation::AppendToMapArray {
            allow_target,
            doc_id,
        } => {
            root.array_push(&allow_target, vec![SessionValue::Any(Any::String(doc_id))])
                .map_err(|e| StoreError::YOcto(e.to_string()))?;
        }
        CollectionMutation::SetMapAllowList {
            map_target,
            next_allow,
        } => {
            let vals: Vec<Any> = next_allow.into_iter().map(Any::String).collect();
            root.map_set(
                &map_target,
                "allowList".into(),
                SessionValue::Any(Any::Array(vals)),
            )
            .map_err(|e| StoreError::YOcto(e.to_string()))?;
        }
    }
    Ok(())
}

fn collect_tag_ids_from_value(
    root: &DocSession<()>,
    val: &SessionReadValue,
    out: &mut BTreeSet<String>,
) -> StoreResult<()> {
    match val {
        SessionReadValue::Array(arr_id) => {
            for item in root
                .read_array(&TypeTarget::Identity(arr_id.clone()))
                .map_err(|e| StoreError::YOcto(e.to_string()))?
            {
                match item {
                    SessionReadValue::Map(map_id) => {
                        if let Some(SessionReadValue::Any(Any::String(id))) = root
                            .get_map_value(&TypeTarget::Identity(map_id), "id")
                            .map_err(|e| StoreError::YOcto(e.to_string()))?
                        {
                            out.insert(id);
                        }
                    }
                    SessionReadValue::Any(Any::Object(obj)) => {
                        if let Some(Any::String(id)) = obj.get("id") {
                            out.insert(id.clone());
                        }
                    }
                    _ => {}
                }
            }
        }
        SessionReadValue::Any(any) => collect_tag_ids_from_any(any, out),
        _ => {}
    }
    Ok(())
}

fn collect_tag_ids_from_any(any: &Any, out: &mut BTreeSet<String>) {
    if let Any::Array(items) = any {
        for item in items {
            if let Any::Object(obj) = item
                && let Some(Any::String(id)) = obj.get("id")
            {
                out.insert(id.clone());
            }
        }
    }
}
