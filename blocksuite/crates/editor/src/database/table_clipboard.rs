use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

use blocksuite_playground_doc::{
    DocResult,
    read::{DatabaseCellValue, DatabaseData, DatabaseSelectOption},
    schema::DatabaseCellSpec,
    session::PageDocSession,
};

use serde::{Deserialize, Serialize};

use super::{
    DatabaseFlowState, DatabaseUiState, ParsedCellInput, is_editable_column_type, parse_cell_draft,
    resolve_initial_cell_draft,
    table_selection::{RowSlot, focused_position, grid_position, table_grid},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum TableClipboardCell {
    Text(String),
    Options {
        ids: Vec<String>,
        labels: Vec<String>,
    },
}

impl TableClipboardCell {
    pub fn plain_text(&self) -> Cow<'_, str> {
        match self {
            Self::Text(value) => Cow::Borrowed(value),
            Self::Options { labels, .. } => Cow::Owned(labels.join(",")),
        }
    }
}

static EMPTY_CELL: TableClipboardCell = TableClipboardCell::Text(String::new());

fn selected_axes(
    ui: &DatabaseUiState,
    rows: &[RowSlot],
    columns: &[(String, String)],
) -> Option<(Vec<usize>, Vec<usize>)> {
    if let Some(range) = &ui.cell_range {
        let row_indices = rows
            .iter()
            .enumerate()
            .filter_map(|(i, (group, row))| range.contains_row(group.as_deref(), row).then_some(i))
            .collect();
        let column_indices = columns
            .iter()
            .enumerate()
            .filter_map(|(i, (id, _))| range.columns.contains(id).then_some(i))
            .collect();
        return Some((row_indices, column_indices));
    }
    let (row, col) = grid_position(rows, columns, &focused_position(ui)?)?;
    Some((vec![row], vec![col]))
}

pub fn copy_table_cells(
    state: &DatabaseFlowState,
    block_id: &str,
    data: &DatabaseData,
    titles: &BTreeMap<String, String>,
    offset: &dyn Fn(i64) -> i32,
) -> Option<Vec<Vec<TableClipboardCell>>> {
    let (rows, columns) = table_grid(state, block_id, data, titles, offset)?;
    let (selected_rows, selected_cols) =
        selected_axes(&state.state_for(block_id), &rows, &columns)?;
    let by_id: BTreeMap<_, _> = data.rows.iter().map(|r| (r.row_id.as_str(), r)).collect();
    Some(
        selected_rows
            .into_iter()
            .filter_map(|r| {
                let row = by_id.get(rows[r].1.as_str())?;
                Some(
                    selected_cols
                        .iter()
                        .map(|&c| {
                            let (id, ty) = &columns[c];
                            let value = data.cells.get(&(row.row_id.clone(), id.clone()));
                            match ty.as_str() {
                                "checkbox" => TableClipboardCell::Text(match value {
                                    Some(DatabaseCellValue::Bool(value)) => value.to_string(),
                                    _ => String::new(),
                                }),
                                "select" | "multi-select" => {
                                    let options = data
                                        .columns
                                        .iter()
                                        .find(|column| column.id == *id)
                                        .map(|column| column.select_options())
                                        .unwrap_or_default();
                                    let ids = match value {
                                        Some(DatabaseCellValue::MultiSelect(ids)) => ids.clone(),
                                        Some(DatabaseCellValue::Text(id)) => vec![id.clone()],
                                        _ => Vec::new(),
                                    };
                                    let labels = ids
                                        .iter()
                                        .map(|id| {
                                            options
                                                .iter()
                                                .find(|option| option.id == *id)
                                                .map_or_else(String::new, |option| {
                                                    option.value.clone()
                                                })
                                        })
                                        .collect();
                                    TableClipboardCell::Options { ids, labels }
                                }
                                _ => TableClipboardCell::Text(resolve_initial_cell_draft(
                                    data, row, id, ty, offset,
                                )),
                            }
                        })
                        .collect(),
                )
            })
            .collect(),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn paste_table_cells(
    page: &mut PageDocSession,
    state: &DatabaseFlowState,
    block_id: &str,
    data: &DatabaseData,
    titles: &BTreeMap<String, String>,
    offset: &dyn Fn(i64) -> i32,
    input: &[Vec<TableClipboardCell>],
    now_ms: u64,
) -> DocResult<bool> {
    let Some((rows, columns)) = table_grid(state, block_id, data, titles, offset) else {
        return Ok(false);
    };
    let Some((selected_rows, selected_cols)) =
        selected_axes(&state.state_for(block_id), &rows, &columns)
    else {
        return Ok(false);
    };
    let source_width = input.first().map_or(0, Vec::len);
    if source_width == 0 || selected_rows.is_empty() || selected_cols.is_empty() {
        return Ok(false);
    }
    let (target_rows, target_cols) = if selected_rows.len() == 1 && selected_cols.len() == 1 {
        let row = selected_rows[0];
        let col = selected_cols[0];
        (
            (row..rows.len()).take(input.len()).collect(),
            (col..columns.len()).take(source_width).collect(),
        )
    } else {
        (selected_rows, selected_cols)
    };
    let cells = target_rows.iter().enumerate().flat_map(|(i, &r)| {
        let row = &rows[r].1;
        let source = &input[i % input.len()];
        let columns = &columns;
        target_cols.iter().enumerate().map(move |(j, &c)| {
            let (column, ty) = &columns[c];
            let value = Some(source.get(j % source_width).unwrap_or(&EMPTY_CELL));
            (row.as_str(), column.as_str(), ty.as_str(), value)
        })
    });
    write_cells(page, block_id, data, cells, offset, now_ms)
}

pub(super) fn clear_table_cells(
    page: &mut PageDocSession,
    state: &DatabaseFlowState,
    block_id: &str,
    data: &DatabaseData,
    titles: &BTreeMap<String, String>,
    offset: &dyn Fn(i64) -> i32,
    now_ms: u64,
) -> DocResult<bool> {
    let Some((rows, columns)) = table_grid(state, block_id, data, titles, offset) else {
        return Ok(false);
    };
    let Some((selected_rows, selected_cols)) =
        selected_axes(&state.state_for(block_id), &rows, &columns)
    else {
        return Ok(false);
    };
    let cells = selected_rows.iter().flat_map(|&r| {
        let row = &rows[r].1;
        selected_cols.iter().map(|&c| {
            let (column, ty) = &columns[c];
            (row.as_str(), column.as_str(), ty.as_str(), None)
        })
    });
    write_cells(page, block_id, data, cells, offset, now_ms)
}

fn write_cells<'a>(
    page: &mut PageDocSession,
    block_id: &str,
    data: &DatabaseData,
    cells: impl Iterator<Item = (&'a str, &'a str, &'a str, Option<&'a TableClipboardCell>)>,
    offset: &dyn Fn(i64) -> i32,
    now_ms: u64,
) -> DocResult<bool> {
    let mut seen = BTreeSet::new();
    let changes: Vec<_> = cells
        .filter_map(|(row, column, ty, cell)| {
            if !is_editable_column_type(ty) || !seen.insert((row, column)) {
                return None;
            }
            let value = cell.map(TableClipboardCell::plain_text).unwrap_or_default();
            let option_ids = match cell {
                Some(TableClipboardCell::Options { ids, labels }) if !ids.is_empty() => {
                    Some((ids, labels))
                }
                _ => None,
            };
            let parsed = if ty == "title" {
                let old = &data
                    .rows
                    .iter()
                    .find(|item| item.row_id == row)?
                    .title
                    .plain;
                if old == value.as_ref() {
                    return None;
                }
                ParsedCellInput::RowTitle(value.to_string())
            } else if value.is_empty()
                && (option_ids.is_none() || !matches!(ty, "select" | "multi-select"))
            {
                let spec = match ty {
                    "rich-text" if cell.is_some() => {
                        if data
                            .cells
                            .get(&(row.to_string(), column.to_string()))
                            .and_then(DatabaseCellValue::as_str)
                            == Some("")
                        {
                            return None;
                        }
                        DatabaseCellSpec::RichText(String::new())
                    }
                    ty => {
                        let old = data.cells.get(&(row.to_string(), column.to_string()))?;
                        if matches!(old, DatabaseCellValue::Null) {
                            return None;
                        }
                        if ty == "multi-select" {
                            DatabaseCellSpec::MultiSelect(Vec::new())
                        } else {
                            DatabaseCellSpec::Null
                        }
                    }
                };
                ParsedCellInput::Cell(spec)
            } else {
                let spec = match ty {
                    "checkbox" => DatabaseCellSpec::Bool(value.parse().ok()?),
                    "select" | "multi-select" => {
                        let options = data
                            .columns
                            .iter()
                            .find(|col| col.id == column)?
                            .select_options();
                        let ids = match option_ids {
                            Some((ids, labels)) => match_copied_options(ids, labels, &options),
                            None => decode_options(&value, &options, ty == "multi-select")?,
                        };
                        if ids.is_empty() {
                            return None;
                        }
                        if ty == "select" {
                            DatabaseCellSpec::Text(ids.into_iter().next()?)
                        } else {
                            DatabaseCellSpec::MultiSelect(ids)
                        }
                    }
                    _ => match parse_cell_draft(ty, &value, offset).ok()? {
                        ParsedCellInput::Cell(spec) => spec,
                        ParsedCellInput::RowTitle(_) => return None,
                    },
                };
                ParsedCellInput::Cell(spec)
            };
            Some((row, column, parsed))
        })
        .collect();
    if changes.is_empty() {
        return Ok(false);
    }
    page.structural_edit(now_ms, move |page| {
        for (row, column, value) in changes {
            match value {
                ParsedCellInput::RowTitle(title) => {
                    page.set_database_row_title(block_id, row, &title, now_ms)?;
                }
                ParsedCellInput::Cell(spec) => {
                    page.set_database_cell_value(block_id, row, column, spec, now_ms)?;
                }
            }
        }
        Ok(())
    })
    .map(|commit| commit.is_some())
}

fn match_copied_options(
    ids: &[String],
    labels: &[String],
    options: &[DatabaseSelectOption],
) -> Vec<String> {
    let mut matched = Vec::new();
    for (id, label) in ids.iter().zip(labels) {
        if let Some(option) = options
            .iter()
            .find(|option| option.id == *id)
            .or_else(|| options.iter().find(|option| option.value == *label))
            && !matched.contains(&option.id)
        {
            matched.push(option.id.clone());
        }
    }
    matched
}

fn decode_options(
    value: &str,
    options: &[DatabaseSelectOption],
    multiple: bool,
) -> Option<Vec<String>> {
    let lookup = |name: &str| {
        options
            .iter()
            .find(|option| option.value == name)
            .or_else(|| options.iter().find(|option| option.id == name))
    };
    if let Some(option) = lookup(value) {
        return Some(vec![option.id.clone()]);
    }
    if !multiple {
        return None;
    }
    let mut remaining = value.trim();
    let mut ids = Vec::new();
    while !remaining.is_empty() {
        let (matched, rest) = remaining
            .match_indices(',')
            .map(|(end, _)| (&remaining[..end], &remaining[end + 1..]))
            .chain(std::iter::once((remaining, "")))
            .filter_map(|(name, rest)| lookup(name.trim_end()).map(|option| (option, rest)))
            .next_back()?;
        ids.push(matched.id.clone());
        remaining = rest.trim_start();
    }
    Some(ids)
}
