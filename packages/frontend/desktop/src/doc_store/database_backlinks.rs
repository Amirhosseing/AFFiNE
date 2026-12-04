//! Rows of `affine:database` blocks in other documents that link to a document, and edits of
//! their cells.

use std::{cmp::Ordering, collections::BTreeSet};

use affine_store::workspace_db::{WorkspaceDb, WorkspaceDbTableName};
use blocksuite_editor::database::TAG_COLOR_PALETTE;
use blocksuite_playground_doc::{
    read::{BlockContent, DatabaseCellValue, DatabaseColumn, DatabaseData},
    schema::DatabaseCellSpec,
    try_random_client_id,
};
use serde_json::Value as JsonValue;

use super::{DesktopDocStore, navigation::resolve_tag_color};

/// Column types that the database backlink panel shows, as in `0.27.5` `DatabaseRendererTypes`.
pub(crate) const DATABASE_BACKLINK_CELL_TYPES: [&str; 8] = [
    "rich-text",
    "checkbox",
    "date",
    "number",
    "link",
    "progress",
    "select",
    "multi-select",
];

/// Search limit of `0.27.5` `DocsSearchService::watchDatabasesTo`.
const DATABASE_BACKLINK_LIMIT: usize = 100;

/// One row of an `affine:database` block in another document that links to a document.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DatabaseBacklink {
    pub(crate) doc_id: String,
    pub(crate) doc_title: String,
    pub(crate) database_id: String,
    pub(crate) database_name: String,
    pub(crate) row_id: String,
    /// Supported columns of the row, sorted by name.
    pub(crate) cells: Vec<(DatabaseColumn, DatabaseCellValue)>,
}

/// A value written to one database backlink cell.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DatabaseCellEdit {
    /// Replace the plain text of a `rich-text` cell. Only the changed range is spliced, so
    /// marks and references outside it stay.
    RichText(String),
    /// Add or remove one option of a `multi-select` cell.
    ToggleOption(String),
    /// Replace the cell value.
    Value(DatabaseCellSpec),
    /// Add an option named `value` to the column and select it in the cell, as `0.27.5`
    /// `TagsInlineEditor` does when its query matches no option.
    CreateOption(String),
    /// Rename or recolor an option of the column.
    UpdateOption {
        id: String,
        value: String,
        color: String,
    },
    /// Remove an option from the column and from every cell that holds it.
    DeleteOption(String),
}

fn locale_order(a: &str, b: &str) -> Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

/// The RGB color of a `select` option color (`var(--affine-tag-*)` or `#rrggbb`).
pub(crate) fn select_option_rgb(color: &str, theme: ui_tokens::ThemeMode) -> u32 {
    resolve_tag_color(color, crate::theme_tokens_for(theme))
}

impl DesktopDocStore {
    /// Rows of `affine:database` blocks in other documents that link to `doc_id`, as
    /// `0.27.5` `DocDatabaseBacklinksService` finds them: a row block whose own text or embed
    /// references the document, with or without a `?` or `#` part after the document ID.
    /// Trashed and template documents and rows without a shown column are left out.
    pub(crate) fn database_backlinks(&mut self, doc_id: &str) -> Vec<DatabaseBacklink> {
        let mut found = Vec::new();
        for entry in self.docs.values() {
            if entry.meta.trashed || entry.meta.id == doc_id {
                continue;
            }
            let rows: BTreeSet<&str> = self
                .link_graph
                .outbound_edges(&entry.meta.id)
                .iter()
                .filter(|edge| edge.target_doc_id.split(['?', '#']).next() == Some(doc_id))
                .map(|edge| edge.source_block_id.as_str())
                .collect();
            if rows.is_empty() {
                continue;
            }
            let nodes = entry.snapshot.root.iter().chain(&entry.snapshot.detached);
            for node in nodes.flat_map(|root| root.walk()) {
                let BlockContent::Database(data) = &node.content else {
                    continue;
                };
                for row in node
                    .children
                    .iter()
                    .filter(|row| rows.contains(row.id.as_str()))
                {
                    let mut cells: Vec<_> = data
                        .columns
                        .iter()
                        .filter(|column| {
                            DATABASE_BACKLINK_CELL_TYPES.contains(&column.column_type.as_str())
                        })
                        .map(|column| {
                            let value = data
                                .cells
                                .get(&(row.id.clone(), column.id.clone()))
                                .cloned()
                                .unwrap_or(DatabaseCellValue::Null);
                            (column.clone(), value)
                        })
                        .collect();
                    if cells.is_empty() {
                        continue;
                    }
                    cells.sort_by(|(a, _), (b, _)| locale_order(&a.name, &b.name));
                    found.push(DatabaseBacklink {
                        doc_id: entry.meta.id.clone(),
                        doc_title: entry.meta.title.clone(),
                        database_id: node.id.clone(),
                        database_name: data.title.plain.clone(),
                        row_id: row.id.clone(),
                        cells,
                    });
                }
            }
        }
        let parents: BTreeSet<String> = found.iter().map(|row| row.doc_id.clone()).collect();
        let templates: BTreeSet<String> = parents
            .into_iter()
            .filter(|doc| self.is_template_doc(doc))
            .collect();
        found.retain(|row| !templates.contains(&row.doc_id));
        found.sort_by(|a, b| {
            locale_order(&a.database_name, &b.database_name)
                .then_with(|| a.doc_id.cmp(&b.doc_id))
                .then_with(|| a.row_id.cmp(&b.row_id))
        });
        found.truncate(DATABASE_BACKLINK_LIMIT);
        found
    }

    /// Whether the workspace properties mark `doc_id` as a template.
    fn is_template_doc(&mut self, doc_id: &str) -> bool {
        let read = |db: &WorkspaceDb| {
            db.db_table(WorkspaceDbTableName::DocProperties)
                .and_then(|table| table.get_raw_row(doc_id))
                .and_then(|row| row.get("isTemplate").and_then(JsonValue::as_bool))
                == Some(true)
        };
        let now = self.writer_now();
        match self.with_session(now, |session| {
            Ok(read(session.directory().lock_directory().db()))
        }) {
            Some(result) => result.unwrap_or(false),
            None => read(self.directory.db()),
        }
    }

    /// Write one cell of a database backlink row in its document as one undo step.
    pub(crate) fn edit_database_backlink_cell(
        &mut self,
        row: &DatabaseBacklink,
        column_id: &str,
        edit: DatabaseCellEdit,
        now_ms: i64,
    ) -> bool {
        if self.is_readonly_sqlite() {
            return false;
        }
        let Some(entry) = self
            .docs
            .get_mut(&row.doc_id)
            .filter(|entry| !entry.meta.trashed)
        else {
            return false;
        };
        let Ok(before) = entry.session.encode_state_vector_v1() else {
            return false;
        };
        let (database, row_id, now) =
            (row.database_id.as_str(), row.row_id.as_str(), now_ms as u64);
        let session = &mut entry.session;
        let written = match edit {
            DatabaseCellEdit::RichText(text) => {
                let current = match entry.snapshot.block(database).map(|node| &node.content) {
                    Some(BlockContent::Database(data)) => data
                        .cells
                        .get(&(row_id.to_owned(), column_id.to_owned()))
                        .and_then(DatabaseCellValue::as_str),
                    _ => None,
                };
                let (start, delete, insert) = utf16_splice(current.unwrap_or_default(), &text);
                // Close the typing step of the document so the cell edit undoes on its own.
                let _ = session.stop_capturing();
                let written = session.splice_database_cell_text(
                    database, row_id, column_id, start, delete, &insert, now,
                );
                let _ = session.stop_capturing();
                written
            }
            DatabaseCellEdit::ToggleOption(option) => session
                .toggle_database_multi_select_option(database, row_id, column_id, &option, now),
            DatabaseCellEdit::Value(value) => {
                session.set_database_cell_value(database, row_id, column_id, value, now)
            }
            DatabaseCellEdit::CreateOption(value) => {
                let column = match entry.snapshot.block(database).map(|node| &node.content) {
                    Some(BlockContent::Database(data)) => column_of(data, column_id),
                    _ => None,
                };
                let (Some(column), Ok(seed)) = (column, try_random_client_id()) else {
                    return false;
                };
                let id = format!("opt-{seed:x}");
                let color =
                    TAG_COLOR_PALETTE[column.select_options().len() % TAG_COLOR_PALETTE.len()];
                if column.column_type == "multi-select" {
                    session.upsert_database_select_option_and_add_multi(
                        database, column_id, &id, &value, color, row_id, now,
                    )
                } else {
                    session.upsert_database_select_option_and_set_cell(
                        database,
                        column_id,
                        &id,
                        &value,
                        color,
                        row_id,
                        DatabaseCellSpec::Text(id.clone()),
                        now,
                    )
                }
            }
            DatabaseCellEdit::UpdateOption { id, value, color } => {
                session.upsert_database_select_option(database, column_id, &id, &value, &color, now)
            }
            DatabaseCellEdit::DeleteOption(id) => {
                session.delete_database_select_option(database, column_id, &id, now)
            }
        };
        if !matches!(written, Ok(Some(_))) {
            return false;
        }
        let Ok(snapshot) = entry.session.read_page_snapshot() else {
            return false;
        };
        entry.snapshot = snapshot;
        entry.revision = entry.session.revision();
        entry.meta.updated_at_ms = now_ms;
        let delta = entry.session.encode_diff_v1(&before).ok();
        let doc_id = row.doc_id.clone();
        self.index_doc_links(&doc_id);
        if let Some(delta) = delta {
            self.enqueue_doc_update(&doc_id, delta);
        }
        self.touch_meta();
        true
    }
}

fn column_of<'a>(data: &'a DatabaseData, column_id: &str) -> Option<&'a DatabaseColumn> {
    data.columns.iter().find(|column| column.id == column_id)
}

/// The UTF-16 `(start, delete, insert)` splice that turns `old` into `new`.
fn utf16_splice(old: &str, new: &str) -> (u64, u64, String) {
    let old: Vec<char> = old.chars().collect();
    let new: Vec<char> = new.chars().collect();
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let utf16 = |chars: &[char]| chars.iter().map(|c| c.len_utf16() as u64).sum::<u64>();
    (
        utf16(&old[..prefix]),
        utf16(&old[prefix..old.len() - suffix]),
        new[prefix..new.len() - suffix].iter().collect(),
    )
}
