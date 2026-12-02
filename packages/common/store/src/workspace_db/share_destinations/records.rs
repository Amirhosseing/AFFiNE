use std::collections::BTreeSet;

use y_octo::{Any, DocSession, SessionReadValue, SessionValue, TypeTarget, YTypeKind};

use super::{WorkspaceCollection, WorkspaceTag, array_values, as_string, field, y_error};
use crate::error::StoreResult;

pub(super) fn object<const N: usize>(entries: [(&str, Any); N]) -> Any {
    Any::Object(Box::new(
        entries
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
    ))
}

pub(super) fn tag_record(tag: &WorkspaceTag, now_ms: i64) -> SessionValue {
    shared_record(
        [
            ("id", Any::String(tag.id.clone())),
            ("value", Any::String(tag.name.clone())),
            ("color", Any::String(tag.color.clone())),
            ("createDate", Any::Float64((now_ms as f64).into())),
            ("updateDate", Any::Float64((now_ms as f64).into())),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect(),
    )
}

pub(super) fn collection_record(collection: &WorkspaceCollection) -> SessionValue {
    let filters = collection
        .filters
        .iter()
        .map(|filter| {
            let mut fields = y_octo::AHashMap::from_iter([
                ("type".into(), Any::String(filter.kind.clone())),
                ("key".into(), Any::String(filter.key.clone())),
                ("method".into(), Any::String(filter.method.clone())),
            ]);
            if let Some(value) = &filter.value {
                fields.insert("value".into(), Any::String(value.clone()));
            }
            Any::Object(Box::new(fields))
        })
        .collect();
    SessionValue::Any(object([
        ("id", Any::String(collection.id.clone())),
        ("name", Any::String(collection.name.clone())),
        ("rules", object([("filters", Any::Array(filters))])),
        (
            "allowList",
            Any::Array(
                collection
                    .allow_list
                    .iter()
                    .cloned()
                    .map(Any::String)
                    .collect(),
            ),
        ),
    ]))
}

pub(super) struct MergedCollection<'a> {
    pub(super) winner: &'a SessionReadValue,
    pub(super) update_date: Option<i64>,
    pub(super) allow_list: Vec<String>,
}

pub(super) fn merge_collection<'a>(
    root: &DocSession<()>,
    items: impl IntoIterator<Item = &'a SessionReadValue>,
) -> Option<MergedCollection<'a>> {
    let mut items = items.into_iter();
    let first = items.next()?;
    let mut merged = MergedCollection {
        winner: first,
        update_date: None,
        allow_list: Vec::new(),
    };
    let mut seen = BTreeSet::new();
    for item in std::iter::once(first).chain(items) {
        let date = match field(root, item, "updateDate") {
            Some(SessionReadValue::Any(Any::Integer(n))) => Some(i64::from(n)),
            Some(SessionReadValue::Any(Any::BigInt64(n))) => Some(n),
            Some(SessionReadValue::Any(Any::Float64(n))) => Some(n.0 as i64),
            Some(SessionReadValue::Any(Any::Float32(n))) => Some(n.0 as i64),
            _ => None,
        };
        // For equal dates, keep the first entry in the shared array order.
        if date > merged.update_date {
            merged.winner = item;
            merged.update_date = date;
        }
        if let Some(values) = field(root, item, "allowList")
            .and_then(|value| array_values(root, value).ok().flatten())
        {
            merged.allow_list.extend(
                values
                    .into_iter()
                    .filter_map(as_string)
                    .filter(|id| seen.insert(id.clone())),
            );
        }
    }
    Some(merged)
}

impl MergedCollection<'_> {
    pub(super) fn into_value(
        self,
        root: &DocSession<()>,
        rename: Option<(&str, i64)>,
    ) -> StoreResult<SessionValue> {
        let Any::Object(mut fields) =
            plain_value(root, self.winner.clone(), Any::DEFAULT_MAX_DEPTH)?
        else {
            return Err(y_error("collection is not an object"));
        };
        fields.insert(
            "allowList".into(),
            Any::Array(self.allow_list.into_iter().map(Any::String).collect()),
        );
        if let Some((name, date)) = rename {
            fields.insert("name".into(), Any::String(name.into()));
            fields.insert("updateDate".into(), Any::Float64((date as f64).into()));
        }
        Ok(SessionValue::Any(Any::Object(fields)))
    }
}

fn plain_value(root: &DocSession<()>, value: SessionReadValue, depth: usize) -> StoreResult<Any> {
    let Some(depth) = depth.checked_sub(1) else {
        return Err(y_error("collection exceeds the object depth limit"));
    };
    match value {
        SessionReadValue::Any(value) => Ok(value),
        SessionReadValue::Map(id) => root
            .read_map(&TypeTarget::Identity(id))
            .map_err(y_error)?
            .into_iter()
            .map(|(key, value)| plain_value(root, value, depth).map(|value| (key, value)))
            .collect::<StoreResult<_>>()
            .map(|fields| Any::Object(Box::new(fields))),
        SessionReadValue::Array(id) => root
            .read_array(&TypeTarget::Identity(id))
            .map_err(y_error)?
            .into_iter()
            .map(|value| plain_value(root, value, depth))
            .collect::<StoreResult<_>>()
            .map(Any::Array),
        _ => Err(y_error("unsupported value in collection")),
    }
}

pub(super) enum ListEdit<'a> {
    Insert(SessionValue),
    RenameTag(&'a str, i64),
    Replace(SessionValue),
    Remove,
}

pub(super) fn edit_list(
    root: &mut DocSession<()>,
    name: &str,
    path: &[&str],
    list: Option<SessionReadValue>,
    items: &[SessionReadValue],
    matches: &[(usize, &SessionReadValue)],
    edit: ListEdit<'_>,
) -> StoreResult<()> {
    if let Some(SessionReadValue::Array(id)) = list {
        return edit_shared_list(root, &TypeTarget::Identity(id), matches, edit);
    }

    let mut plain: Vec<_> = items
        .iter()
        .filter_map(|v| {
            if let SessionReadValue::Any(value) = v {
                Some(value.clone())
            } else {
                None
            }
        })
        .collect();
    match edit {
        ListEdit::Insert(_) => {}
        ListEdit::RenameTag(label, now) => {
            if let Some((index, _)) = matches.first()
                && let Some(Any::Object(item)) = plain.get_mut(*index)
            {
                item.insert("value".into(), Any::String(label.into()));
                item.insert("updateDate".into(), Any::Float64((now as f64).into()));
            }
        }
        ListEdit::Replace(_) | ListEdit::Remove => {
            for (index, _) in matches.iter().rev() {
                plain.remove(*index);
            }
        }
    }
    let mut items: Vec<_> = if name == "setting" {
        plain.into_iter().map(SessionValue::Any).collect()
    } else {
        plain.into_iter().map(lift_record).collect()
    };
    match edit {
        ListEdit::Insert(item) => items.push(item),
        ListEdit::Replace(item) => {
            if let Some((index, _)) = matches.first() {
                items.insert(*index, item);
            }
        }
        _ => {}
    }
    write_list(root, name, path, items)
}

fn edit_shared_list(
    root: &mut DocSession<()>,
    target: &TypeTarget,
    matches: &[(usize, &SessionReadValue)],
    edit: ListEdit<'_>,
) -> StoreResult<()> {
    match edit {
        ListEdit::Insert(item) => {
            root.array_push(target, vec![item]).map_err(y_error)?;
        }
        ListEdit::RenameTag(label, now) => match matches.first() {
            Some((_, SessionReadValue::Map(id))) => {
                let map = TypeTarget::Identity(id.clone());
                root.map_set(
                    &map,
                    "value".into(),
                    SessionValue::Any(Any::String(label.into())),
                )
                .map_err(y_error)?;
                root.map_set(
                    &map,
                    "updateDate".into(),
                    SessionValue::Any(Any::Float64((now as f64).into())),
                )
                .map_err(y_error)?;
            }
            Some((index, SessionReadValue::Any(Any::Object(item)))) => {
                let mut next = item.clone();
                next.insert("value".into(), Any::String(label.into()));
                next.insert("updateDate".into(), Any::Float64((now as f64).into()));
                replace_legacy_record(root, target, *index as u64, *next)?;
            }
            _ => {}
        },
        ListEdit::Replace(_) | ListEdit::Remove => {
            for (index, _) in matches.iter().rev() {
                root.array_remove(target, *index as u64, 1)
                    .map_err(y_error)?;
            }
            if let ListEdit::Replace(item) = edit
                && let Some((index, _)) = matches.first()
            {
                root.array_insert(target, *index as u64, vec![item])
                    .map_err(y_error)?;
            }
        }
    }
    Ok(())
}

fn replace_legacy_record(
    root: &mut DocSession<()>,
    array: &TypeTarget,
    index: u64,
    fields: y_octo::AHashMap<String, Any>,
) -> StoreResult<()> {
    root.array_remove(array, index, 1).map_err(y_error)?;
    root.array_insert(array, index, vec![shared_record(fields)])
        .map(drop)
        .map_err(y_error)
}

fn lift_record(value: Any) -> SessionValue {
    match value {
        Any::Object(fields) => shared_record(*fields),
        value => SessionValue::Any(value),
    }
}

fn shared_record(fields: y_octo::AHashMap<String, Any>) -> SessionValue {
    let mut fields: Vec<_> = fields.into_iter().collect();
    fields.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
    SessionValue::Map(
        fields
            .into_iter()
            .map(|(key, value)| {
                let value = match (key.as_str(), value) {
                    ("allowList", Any::Array(values)) => {
                        SessionValue::Array(values.into_iter().map(SessionValue::Any).collect())
                    }
                    (_, value) => SessionValue::Any(value),
                };
                (key, value)
            })
            .collect(),
    )
}

fn write_list(
    root: &mut DocSession<()>,
    name: &str,
    path: &[&str],
    list: Vec<SessionValue>,
) -> StoreResult<()> {
    let map = TypeTarget::from(root.ensure_root(name, YTypeKind::Map).map_err(y_error)?);
    set_list(root, &map, path, list)
}

fn set_list(
    root: &mut DocSession<()>,
    map: &TypeTarget,
    path: &[&str],
    list: Vec<SessionValue>,
) -> StoreResult<()> {
    let Some((name, rest)) = path.split_first() else {
        return Ok(());
    };
    let value = if rest.is_empty() {
        SessionValue::Array(list)
    } else {
        match root.get_map_value(map, name).map_err(y_error)? {
            Some(SessionReadValue::Map(id)) => {
                return set_list(root, &TypeTarget::Identity(id), rest, list);
            }
            Some(SessionReadValue::Any(Any::Object(object))) => lift_list_path(*object, rest, list),
            _ => lift_list_path(Default::default(), rest, list),
        }
    };
    root.map_set(map, name.to_string(), value)
        .map(drop)
        .map_err(y_error)
}

fn lift_list_path(
    mut fields: y_octo::AHashMap<String, Any>,
    path: &[&str],
    list: Vec<SessionValue>,
) -> SessionValue {
    let Some((name, rest)) = path.split_first() else {
        return SessionValue::Array(list);
    };
    let child = match fields.remove(*name) {
        Some(Any::Object(child)) => *child,
        _ => Default::default(),
    };
    let mut values: Vec<_> = fields
        .into_iter()
        .map(|(key, value)| (key, SessionValue::Any(value)))
        .collect();
    values.push((name.to_string(), lift_list_path(child, rest, list)));
    values.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
    SessionValue::Map(values)
}
