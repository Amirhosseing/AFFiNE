//! CRDT authoring primitives for `affine:database` (`sys:version = 3`), aligned with
//! BlockSuite `0.27.5` `native2Y` schema and Yjs V1 encoding.

mod cell_text;
mod coerce;
mod columns;
mod select_options;
mod views;

pub(crate) use cell_text::parse_legacy_delta_any;

use y_octo::{AHashMap, Any, SessionReadValue, SessionValue, TypePath, TypeTarget};

use crate::{
    DocError, DocResult,
    read::BlockContent,
    schema::{BlockSpec, DatabaseCellSpec, ParagraphType},
};

use super::{PageCommit, PageDocSession};

pub(super) fn any_to_session_value(any: Any) -> SessionValue {
    if let Some(ops) = parse_legacy_delta_any(&any) {
        return SessionValue::Text(ops);
    }
    match any {
        Any::Object(obj) => SessionValue::Map(
            obj.into_iter()
                .map(|(k, v)| (k, any_to_session_value(v)))
                .collect(),
        ),
        Any::Array(items) => {
            SessionValue::Array(items.into_iter().map(any_to_session_value).collect())
        }
        scalar => SessionValue::Any(scalar),
    }
}

pub(super) fn effective_any_entry_column_id<'a>(phys_key: &'a str, entry: &'a Any) -> &'a str {
    if let Any::Object(cell_obj) = entry
        && let Some(Any::String(s)) = cell_obj.get("columnId")
        && !s.is_empty()
    {
        return s.as_str();
    }
    phys_key
}

/// Effective logical `columnId` of a cell entry stored under `phys_key` in a `Y.Map` row,
/// matching `SnapshotReader::decode_database_cell_entry` 1:1.
pub(super) fn effective_row_entry_column_id(
    page: &PageDocSession,
    phys_key: &str,
    entry: &SessionReadValue,
) -> DocResult<String> {
    match entry {
        SessionReadValue::Map(cell_map_id) => {
            let ct = TypeTarget::Identity(cell_map_id.clone());
            if let Some(SessionReadValue::Any(Any::String(s))) =
                page.inner().get_map_value(&ct, "columnId")?
                && !s.is_empty()
            {
                return Ok(s);
            }
            Ok(phys_key.to_string())
        }
        SessionReadValue::Any(any) => Ok(effective_any_entry_column_id(phys_key, any).to_string()),
        _ => Ok(phys_key.to_string()),
    }
}

/// Locate all physical entries `(phys_key, entry)` inside a shared `Y.Map` row whose effective
/// logical column id equals `column_id` (in `read_map` order, so `.last()` matches `SnapshotReader`).
pub(super) fn find_row_map_column_entries(
    page: &PageDocSession,
    row_target: &TypeTarget,
    column_id: &str,
) -> DocResult<Vec<(String, SessionReadValue)>> {
    let mut matches = Vec::new();
    for (phys_key, val) in page.inner().read_map(row_target)? {
        if effective_row_entry_column_id(page, &phys_key, &val)? == column_id {
            matches.push((phys_key, val));
        }
    }
    Ok(matches)
}

/// Single authoritative `prop:cells -> row_id -> column_id -> value` lookup across both live
/// `Y.Map` hierarchies and legacy `Any::Object` envelopes (with zero mutation).
pub(super) fn read_raw_database_cell_value(
    page: &PageDocSession,
    block_id: &str,
    row_id: &str,
    column_id: &str,
) -> DocResult<Option<SessionReadValue>> {
    let extract_cell_obj = |cell_any: Any| -> Option<SessionReadValue> {
        match cell_any {
            Any::Object(mut cell_obj) => match cell_obj.remove("value") {
                Some(v) => Some(SessionReadValue::Any(v)),
                None => Some(SessionReadValue::Any(Any::Object(cell_obj))),
            },
            other => Some(SessionReadValue::Any(other)),
        }
    };
    let extract_from_row_obj = |mut row_obj: AHashMap<String, Any>| -> Option<SessionReadValue> {
        if let Some(entry) = row_obj.get(column_id)
            && effective_any_entry_column_id(column_id, entry) == column_id
        {
            return row_obj.remove(column_id).and_then(extract_cell_obj);
        }
        let alt_key = row_obj
            .iter()
            .filter(|(k, entry)| effective_any_entry_column_id(k, entry) == column_id)
            .map(|(k, _)| k.clone())
            .last()?;
        row_obj.remove(&alt_key).and_then(extract_cell_obj)
    };

    let db_target = TypeTarget::Path(TypePath::root("blocks").key(block_id));
    match page.inner().get_map_value(&db_target, "prop:cells")? {
        Some(SessionReadValue::Map(cells_id)) => {
            let cells_target = TypeTarget::Identity(cells_id);
            match page.inner().get_map_value(&cells_target, row_id)? {
                Some(SessionReadValue::Map(row_map_id)) => {
                    let row_target = TypeTarget::Identity(row_map_id);
                    let Some((_, cell_entry)) =
                        find_row_map_column_entries(page, &row_target, column_id)?.pop()
                    else {
                        return Ok(None);
                    };
                    match cell_entry {
                        SessionReadValue::Map(cell_map_id) => {
                            let cell_target = TypeTarget::Identity(cell_map_id);
                            Ok(page.inner().get_map_value(&cell_target, "value")?)
                        }
                        SessionReadValue::Any(any) => Ok(extract_cell_obj(any)),
                        other => Ok(Some(other)),
                    }
                }
                Some(SessionReadValue::Any(Any::Object(row_obj))) => {
                    Ok(extract_from_row_obj(*row_obj))
                }
                _ => Ok(None),
            }
        }
        Some(SessionReadValue::Any(Any::Object(mut cells_obj))) => match cells_obj.remove(row_id) {
            Some(Any::Object(row_obj)) => Ok(extract_from_row_obj(*row_obj)),
            _ => Ok(None),
        },
        _ => Ok(None),
    }
}

fn new_cell_map(column_id: &str, value: SessionValue) -> SessionValue {
    SessionValue::Map(vec![
        (
            "columnId".to_string(),
            SessionValue::Any(Any::String(column_id.to_string())),
        ),
        ("value".to_string(), value),
    ])
}

fn upgrade_cell_object_to_map(
    mut cell_obj: AHashMap<String, Any>,
    column_id: &str,
    value: SessionValue,
) -> SessionValue {
    cell_obj.remove("value");
    let has_col_id = cell_obj.contains_key("columnId");
    let mut entries: Vec<(String, SessionValue)> = cell_obj
        .into_iter()
        .map(|(k, v)| (k, any_to_session_value(v)))
        .collect();
    if !has_col_id {
        entries.push((
            "columnId".to_string(),
            SessionValue::Any(Any::String(column_id.to_string())),
        ));
    }
    entries.push(("value".to_string(), value));
    SessionValue::Map(entries)
}

fn fold_updates_into_row_object(
    mut row_obj: AHashMap<String, Any>,
    cell_updates: Vec<(String, SessionValue)>,
) -> SessionValue {
    let mut updated_entries: Vec<(String, SessionValue)> = Vec::with_capacity(cell_updates.len());
    for (col_id, val) in cell_updates {
        let matched_keys: Vec<String> = row_obj
            .iter()
            .filter(|(k, v)| effective_any_entry_column_id(k, v) == col_id)
            .map(|(k, _)| k.clone())
            .collect();
        let mut removed = None;
        for k in matched_keys {
            if let Some(v) = row_obj.remove(&k)
                && (removed.is_none() || k == col_id)
            {
                removed = Some(v);
            }
        }
        let cell_map = match removed {
            Some(Any::Object(cell_obj)) => upgrade_cell_object_to_map(*cell_obj, &col_id, val),
            _ => new_cell_map(&col_id, val),
        };
        updated_entries.push((col_id, cell_map));
    }
    let mut entries: Vec<(String, SessionValue)> = row_obj
        .into_iter()
        .map(|(k, v)| (k, any_to_session_value(v)))
        .collect();
    entries.extend(updated_entries);
    SessionValue::Map(entries)
}

/// Write cell values across one or more rows inside an active transaction, folding any legacy
/// `Any::Object` upgrades at `prop:cells`, `row_id`, or `column_id` into a single `map_set` so
/// `y-octo`'s `UndoManager` never mutates a newly inserted nested `Y.Map` twice in one tx.
pub(super) fn write_multi_row_cells_in_tx(
    page: &mut PageDocSession,
    block_id: &str,
    row_updates: Vec<(String, Vec<(String, SessionValue)>)>,
) -> DocResult<()> {
    if row_updates.is_empty() {
        return Ok(());
    }
    let db_path = TypePath::root("blocks").key(block_id);
    let db_target = TypeTarget::Path(db_path.clone());
    let cells_path = db_path.key("prop:cells");
    let cells_target = TypeTarget::Path(cells_path.clone());

    match page.inner().get_map_value(&db_target, "prop:cells")? {
        Some(SessionReadValue::Map(_)) => {
            for (row_id, cell_updates) in row_updates {
                if cell_updates.is_empty() {
                    continue;
                }
                let existing_row = page.inner().get_map_value(&cells_target, &row_id)?;
                match existing_row {
                    Some(SessionReadValue::Map(row_map_id)) => {
                        let row_path = cells_path.clone().key(&row_id);
                        let row_target = TypeTarget::Path(row_path.clone());
                        let row_id_target = TypeTarget::Identity(row_map_id);
                        for (col_id, val) in cell_updates {
                            let mut matched =
                                find_row_map_column_entries(page, &row_id_target, &col_id)?;
                            let chosen = matched.pop();
                            for (dup_key, _) in matched {
                                page.inner_mut().map_remove(&row_target, &dup_key)?;
                            }
                            match chosen {
                                Some((phys_key, SessionReadValue::Map(_))) => {
                                    let cell_target =
                                        TypeTarget::Path(row_path.clone().key(&phys_key));
                                    page.inner_mut().map_set(
                                        &cell_target,
                                        "columnId".to_string(),
                                        SessionValue::Any(Any::String(col_id)),
                                    )?;
                                    page.inner_mut().map_set(
                                        &cell_target,
                                        "value".to_string(),
                                        val,
                                    )?;
                                }
                                Some((phys_key, SessionReadValue::Any(Any::Object(cell_obj)))) => {
                                    if phys_key != col_id {
                                        page.inner_mut().map_remove(&row_target, &phys_key)?;
                                    }
                                    let upgraded =
                                        upgrade_cell_object_to_map(*cell_obj, &col_id, val);
                                    page.inner_mut().map_set(&row_target, col_id, upgraded)?;
                                }
                                Some((phys_key, _)) => {
                                    if phys_key != col_id {
                                        page.inner_mut().map_remove(&row_target, &phys_key)?;
                                    }
                                    let cell_val = new_cell_map(&col_id, val);
                                    page.inner_mut().map_set(&row_target, col_id, cell_val)?;
                                }
                                None => {
                                    let cell_val = new_cell_map(&col_id, val);
                                    page.inner_mut().map_set(&row_target, col_id, cell_val)?;
                                }
                            }
                        }
                    }
                    Some(SessionReadValue::Any(Any::Object(row_obj))) => {
                        let upgraded_row = fold_updates_into_row_object(*row_obj, cell_updates);
                        page.inner_mut()
                            .map_set(&cells_target, row_id, upgraded_row)?;
                    }
                    _ => {
                        let entries: Vec<(String, SessionValue)> = cell_updates
                            .into_iter()
                            .map(|(col_id, val)| {
                                let cell_val = new_cell_map(&col_id, val);
                                (col_id, cell_val)
                            })
                            .collect();
                        page.inner_mut().map_set(
                            &cells_target,
                            row_id,
                            SessionValue::Map(entries),
                        )?;
                    }
                }
            }
        }
        Some(SessionReadValue::Any(Any::Object(mut cells_obj))) => {
            let mut updated_rows: Vec<(String, SessionValue)> =
                Vec::with_capacity(row_updates.len());
            for (row_id, cell_updates) in row_updates {
                if cell_updates.is_empty() {
                    continue;
                }
                let row_map = match cells_obj.remove(&row_id) {
                    Some(Any::Object(row_obj)) => {
                        fold_updates_into_row_object(*row_obj, cell_updates)
                    }
                    _ => SessionValue::Map(
                        cell_updates
                            .into_iter()
                            .map(|(col_id, val)| {
                                let cell_val = new_cell_map(&col_id, val);
                                (col_id, cell_val)
                            })
                            .collect(),
                    ),
                };
                updated_rows.push((row_id, row_map));
            }
            let mut upgraded: Vec<(String, SessionValue)> = cells_obj
                .into_iter()
                .map(|(k, v)| (k, any_to_session_value(v)))
                .collect();
            upgraded.extend(updated_rows);
            page.inner_mut().map_set(
                &db_target,
                "prop:cells".to_string(),
                SessionValue::Map(upgraded),
            )?;
        }
        None => {
            let mut rows_vec: Vec<(String, SessionValue)> = Vec::with_capacity(row_updates.len());
            for (row_id, cell_updates) in row_updates {
                if cell_updates.is_empty() {
                    continue;
                }
                let entries: Vec<(String, SessionValue)> = cell_updates
                    .into_iter()
                    .map(|(col_id, val)| {
                        let cell_val = new_cell_map(&col_id, val);
                        (col_id, cell_val)
                    })
                    .collect();
                rows_vec.push((row_id, SessionValue::Map(entries)));
            }
            page.inner_mut().map_set(
                &db_target,
                "prop:cells".to_string(),
                SessionValue::Map(rows_vec),
            )?;
        }
        Some(_) => {
            return Err(DocError::InvalidState(
                "database prop:cells has unsupported scalar representation".into(),
            ));
        }
    }
    Ok(())
}

pub(super) fn write_row_cells_in_tx(
    page: &mut PageDocSession,
    block_id: &str,
    row_id: &str,
    cell_updates: Vec<(String, SessionValue)>,
) -> DocResult<()> {
    write_multi_row_cells_in_tx(page, block_id, vec![(row_id.to_string(), cell_updates)])
}

pub(super) fn write_cell_in_tx(
    page: &mut PageDocSession,
    block_id: &str,
    row_id: &str,
    column_id: &str,
    value: SessionValue,
) -> DocResult<()> {
    write_row_cells_in_tx(page, block_id, row_id, vec![(column_id.to_string(), value)])
}

pub(super) fn database_row_exists(page: &PageDocSession, block_id: &str, row_id: &str) -> bool {
    let children_target =
        TypeTarget::Path(TypePath::root("blocks").key(block_id).key("sys:children"));
    page.inner()
        .read_array(&children_target)
        .ok()
        .is_some_and(|items| {
            items
                .iter()
                .any(|item| matches!(item, SessionReadValue::Any(Any::String(id)) if id == row_id))
        })
}

pub(super) fn ensure_database_block_exists(page: &PageDocSession, block_id: &str) -> DocResult<()> {
    let db_target = TypeTarget::Path(TypePath::root("blocks").key(block_id));
    let children_val = page
        .inner()
        .get_map_value(&db_target, "sys:children")
        .map_err(|_| DocError::BlockNotFound(block_id.to_string()))?;
    if !matches!(children_val, Some(SessionReadValue::Array(_))) {
        return Err(DocError::BlockNotFound(block_id.to_string()));
    }
    Ok(())
}

impl PageDocSession {
    /// Toggle or set a boolean (`checkbox`) cell inside an `affine:database` block as one
    /// tracked undo step, preserving sibling columns and any unknown extension keys.
    pub fn set_database_cell_bool(
        &mut self,
        block_id: &str,
        row_id: &str,
        column_id: &str,
        checked: bool,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        self.set_database_cell_value(
            block_id,
            row_id,
            column_id,
            DatabaseCellSpec::Bool(checked),
            now_ms,
        )
    }

    /// Set any typed cell value (`rich-text`, `select`, `multi-select`, `number`, `progress`,
    /// `date`, `checkbox`, `link`, or `Null`) inside an `affine:database` block as one tracked
    /// undo step, preserving sibling columns and unknown extension keys.
    pub fn set_database_cell_value(
        &mut self,
        block_id: &str,
        row_id: &str,
        column_id: &str,
        value: DatabaseCellSpec,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        if !database_row_exists(self, block_id, row_id) {
            return Ok(None);
        }
        let block_id = block_id.to_string();
        let row_id = row_id.to_string();
        let column_id = column_id.to_string();
        self.structural_edit(now_ms, move |page| {
            write_cell_in_tx(
                page,
                &block_id,
                &row_id,
                &column_id,
                value.into_session_value(),
            )
        })
    }

    /// Update the plain title text of one `affine:database` row block via minimal incremental
    /// `Y.Text` splice so untouched prefix/suffix marks and concurrent edits are preserved.
    pub fn set_database_row_title(
        &mut self,
        block_id: &str,
        row_id: &str,
        title: &str,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        if !database_row_exists(self, block_id, row_id) {
            return Ok(None);
        }
        let text_target = TypeTarget::Path(TypePath::root("blocks").key(row_id).key("prop:text"));
        let existing = self
            .inner()
            .read_text_string(&text_target)
            .unwrap_or_default();
        if existing == title {
            return Ok(None);
        }
        let old_chars: Vec<char> = existing.chars().collect();
        let new_chars: Vec<char> = title.chars().collect();
        let prefix = old_chars
            .iter()
            .zip(&new_chars)
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = old_chars[prefix..]
            .iter()
            .rev()
            .zip(new_chars[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let start_u16: u64 = old_chars[..prefix]
            .iter()
            .map(|c| c.len_utf16() as u64)
            .sum();
        let del_u16: u64 = old_chars[prefix..old_chars.len() - suffix]
            .iter()
            .map(|c| c.len_utf16() as u64)
            .sum();
        let ins: String = new_chars[prefix..new_chars.len() - suffix].iter().collect();
        self.splice_database_row_title(block_id, row_id, start_u16, del_u16, &ins, now_ms)
    }

    /// Append a new empty `affine:paragraph` row block under an `affine:database` block AND
    /// pre-initialize its shared `Y.Map` entry in `prop:cells[row_id]` (including empty shared
    /// `Y.Array` cells for `multi-select` columns) within the same tracked commit.
    pub fn add_database_row(
        &mut self,
        block_id: &str,
        row_id: &str,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        self.add_database_row_with_cells_inner(block_id, row_id, "", Vec::new(), now_ms, true)
    }

    /// Like [`Self::add_database_row`], but leaves the 500 ms undo capture window open after
    /// committing so immediate typing into the auto-focused cell merges into one Undo step.
    pub fn add_database_row_capturing(
        &mut self,
        block_id: &str,
        row_id: &str,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        self.add_database_row_with_cells_inner(block_id, row_id, "", Vec::new(), now_ms, false)
    }

    /// Append a new `affine:paragraph` row block with initial title and cell values under an
    /// `affine:database` block in one tracked undo step (used by Calendar day `+` creation and
    /// Kanban lane creation).
    pub fn add_database_row_with_cells(
        &mut self,
        block_id: &str,
        row_id: &str,
        title: &str,
        initial_cells: Vec<(String, DatabaseCellSpec)>,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        self.add_database_row_with_cells_inner(block_id, row_id, title, initial_cells, now_ms, true)
    }

    /// Like [`Self::add_database_row_with_cells`], leaving the 500 ms undo capture window open so
    /// immediate typing into the newly focused card title merges into a single Undo step.
    pub fn add_database_row_capturing_with_cells(
        &mut self,
        block_id: &str,
        row_id: &str,
        title: &str,
        initial_cells: Vec<(String, DatabaseCellSpec)>,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        self.add_database_row_with_cells_inner(
            block_id,
            row_id,
            title,
            initial_cells,
            now_ms,
            false,
        )
    }

    fn add_database_row_with_cells_inner(
        &mut self,
        block_id: &str,
        row_id: &str,
        title: &str,
        mut initial_cells: Vec<(String, DatabaseCellSpec)>,
        now_ms: u64,
        close_capture_after: bool,
    ) -> DocResult<PageCommit> {
        ensure_database_block_exists(self, block_id)?;
        let db_target = TypeTarget::Path(TypePath::root("blocks").key(block_id));
        let existing_cells = self.inner().get_map_value(&db_target, "prop:cells")?;
        if !matches!(
            existing_cells,
            None | Some(SessionReadValue::Map(_)) | Some(SessionReadValue::Any(Any::Object(_)))
        ) {
            return Err(DocError::InvalidState(
                "database prop:cells has unsupported scalar representation".into(),
            ));
        }
        if let Ok(snap) = self.read_page_snapshot()
            && let Some(BlockContent::Database(db)) = snap.block(block_id).map(|b| &b.content)
        {
            for col in &db.columns {
                if col.column_type == "multi-select"
                    && !initial_cells.iter().any(|(cid, _)| cid == &col.id)
                {
                    initial_cells.push((col.id.clone(), DatabaseCellSpec::MultiSelect(Vec::new())));
                }
            }
        }
        let block_id = block_id.to_string();
        let row_id = row_id.to_string();
        let title = title.to_string();
        let apply = move |page: &mut Self| -> DocResult<()> {
            let db_path = TypePath::root("blocks").key(&block_id);
            let db_map_target = TypeTarget::Path(db_path.clone());
            let cells_target = TypeTarget::Path(db_path.clone().key("prop:cells"));
            let row_entries: Vec<(String, SessionValue)> = initial_cells
                .into_iter()
                .map(|(col_id, spec)| {
                    let cell_val = new_cell_map(&col_id, spec.into_session_value());
                    (col_id, cell_val)
                })
                .collect();
            let current_cells = page.inner().get_map_value(&db_map_target, "prop:cells")?;
            match current_cells {
                Some(SessionReadValue::Map(_)) => {
                    page.inner_mut().map_set(
                        &cells_target,
                        row_id.clone(),
                        SessionValue::Map(row_entries),
                    )?;
                }
                Some(SessionReadValue::Any(Any::Object(cells_obj))) => {
                    let mut upgraded: Vec<(String, SessionValue)> = cells_obj
                        .into_iter()
                        .filter(|(r_id, _)| r_id != &row_id)
                        .map(|(r_id, r_val)| (r_id, any_to_session_value(r_val)))
                        .collect();
                    upgraded.push((row_id.clone(), SessionValue::Map(row_entries)));
                    page.inner_mut().map_set(
                        &db_map_target,
                        "prop:cells".to_string(),
                        SessionValue::Map(upgraded),
                    )?;
                }
                None => {
                    page.inner_mut().map_set(
                        &db_map_target,
                        "prop:cells".to_string(),
                        SessionValue::Map(vec![(row_id.clone(), SessionValue::Map(row_entries))]),
                    )?;
                }
                Some(_) => {
                    return Err(DocError::InvalidState(
                        "database prop:cells has unsupported scalar representation".into(),
                    ));
                }
            }
            let entries = BlockSpec::Paragraph {
                paragraph_type: ParagraphType::Text,
                text: title,
            }
            .into_yblock_entries(&row_id);
            let blocks_target = TypeTarget::Path(TypePath::root("blocks"));
            page.inner_mut()
                .map_set(&blocks_target, row_id.clone(), SessionValue::Map(entries))?;
            let children_target = TypeTarget::Path(db_path.key("sys:children"));
            page.inner_mut().array_push(
                &children_target,
                vec![SessionValue::Any(Any::String(row_id.clone()))],
            )?;
            Ok(())
        };
        self.structural_edit_with_capture(now_ms, close_capture_after, apply)
    }

    /// Reschedule a Calendar row by shifting its `start_column_id` (and preserving duration by
    /// shifting `end_column_id` when present) in one tracked undo step.
    #[allow(clippy::too_many_arguments)]
    pub fn reschedule_database_calendar_row(
        &mut self,
        block_id: &str,
        row_id: &str,
        start_col_id: &str,
        end_col_id: Option<&str>,
        new_start_ms: i64,
        new_end_ms: Option<i64>,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        if !database_row_exists(self, block_id, row_id) {
            return Ok(None);
        }
        let block_id = block_id.to_string();
        let row_id = row_id.to_string();
        let start_col_id = start_col_id.to_string();
        let end_col_id = end_col_id.map(str::to_string);
        self.structural_edit(now_ms, move |page| {
            let mut updates = vec![(
                start_col_id,
                DatabaseCellSpec::Integer(new_start_ms).into_session_value(),
            )];
            if let (Some(end_col), Some(end_ms)) = (end_col_id, new_end_ms) {
                updates.push((
                    end_col,
                    DatabaseCellSpec::Integer(end_ms).into_session_value(),
                ));
            }
            write_row_cells_in_tx(page, &block_id, &row_id, updates)
        })
    }
}
