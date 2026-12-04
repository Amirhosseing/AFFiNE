use blocksuite_editor::database::{self, TableClipboardCell};
use ui::{ClipboardEntry, ClipboardItem, Context};

use serde::{Deserialize, Serialize};

use crate::PlaygroundView;

impl PlaygroundView {
    pub(super) fn database_clipboard_key(
        &mut self,
        block_id: &str,
        key: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(data) = self.database_data(block_id) else {
            return false;
        };
        let expected = self.flow.database_state.state_for(block_id);
        if !expected.selected_rows.is_empty() {
            return false;
        }
        if key == "c" {
            let Some(page) = self.page() else {
                return false;
            };
            let offset = self.utc_offset_resolver();
            if let Some(rows) = database::copy_table_cells(
                page.guid(),
                &self.flow.database_state,
                block_id,
                data,
                &self.page_titles,
                &offset,
            ) {
                cx.write_to_clipboard(TableClipboard::new_item(rows));
            }
        } else if let Some(item) = cx.read_from_clipboard() {
            self.paste_database_cells(block_id, &item, cx);
        } else {
            let read = cx.read_from_clipboard_async();
            let page_id = self.page_id.clone();
            let block_id = block_id.to_string();
            cx.spawn(async move |view, cx| {
                if let Ok(Some(item)) = read.await {
                    let _ = view.update(cx, |view, cx| {
                        if view.page_id == page_id
                            && view.database_input.is_none()
                            && view.active_database_authoring_block().as_deref() == Some(&block_id)
                            && view.flow.database_state.state_for(&block_id) == expected
                        {
                            view.paste_database_cells(&block_id, &item, cx);
                        }
                    });
                }
            })
            .detach();
        }
        true
    }

    fn paste_database_cells(
        &mut self,
        block_id: &str,
        item: &ClipboardItem,
        cx: &mut Context<Self>,
    ) {
        if self.is_database_write_readonly() {
            return;
        }
        let Some(rows) = TableClipboard::from_item(item) else {
            return;
        };
        let snap = self.snapshot.clone();
        let Some(data) = snap
            .as_deref()
            .and_then(|snap| super::snapshot_database(snap, block_id))
        else {
            return;
        };
        let before = self
            .page()
            .and_then(|page| page.encode_state_vector_v1().ok());
        let now_ms = self.now_ms(cx) as u64;
        let offset = self.utc_offset_resolver();
        let changed = self
            .page_id
            .as_deref()
            .and_then(|id| self.state.workspace.page_mut(id))
            .is_some_and(|page| {
                database::paste_table_cells(
                    page,
                    &self.flow.database_state,
                    block_id,
                    data,
                    &self.page_titles,
                    &offset,
                    &rows,
                    now_ms,
                )
                .unwrap_or_default()
            });
        if changed {
            self.sync_after_database_mutation(before, cx);
        }
    }
}

#[derive(Deserialize, Serialize)]
struct TableClipboard {
    database_table: Vec<Vec<TableClipboardCell>>,
}

impl TableClipboard {
    fn new_item(database_table: Vec<Vec<TableClipboardCell>>) -> ClipboardItem {
        ClipboardItem::new_string_with_json_metadata(
            encode_tsv(&database_table),
            Self { database_table },
        )
    }

    fn from_item(item: &ClipboardItem) -> Option<Vec<Vec<TableClipboardCell>>> {
        let text = item.text().or_else(|| {
            item.entries()
                .iter()
                .any(|entry| matches!(entry, ClipboardEntry::String(_)))
                .then(String::new)
        })?;
        if let Some(metadata) = item.metadata()
            && let Ok(Self { database_table }) = serde_json::from_str(metadata)
            && let Some(width) = database_table.first().map(Vec::len)
            && width > 0
            && database_table.iter().all(|row| row.len() == width)
            && encode_tsv(&database_table) == text
        {
            return Some(database_table);
        }
        Some(decode_tsv(&text))
    }
}

fn encode_tsv(rows: &[Vec<TableClipboardCell>]) -> String {
    let mut text = String::new();
    for (r, row) in rows.iter().enumerate() {
        if r > 0 {
            text.push('\n');
        }
        for (c, cell) in row.iter().enumerate() {
            if c > 0 {
                text.push('\t');
            }
            let cell = cell.plain_text();
            if (row.len() == 1 && cell.is_empty()) || cell.contains(['\t', '\n', '\r', '"']) {
                text.push('"');
                text.push_str(&cell.replace('"', "\"\""));
                text.push('"');
            } else {
                text.push_str(&cell);
            }
        }
    }
    text
}

fn decode_tsv(text: &str) -> Vec<Vec<TableClipboardCell>> {
    let mut chars = text.chars().peekable();
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut at_start = true;
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted => {
                if chars.next_if_eq(&'"').is_some() {
                    cell.push('"');
                } else {
                    quoted = false;
                }
            }
            '"' if at_start => quoted = true,
            '\t' | '\n' | '\r' if !quoted => {
                row.push(TableClipboardCell::Text(std::mem::take(&mut cell)));
                at_start = true;
                if ch != '\t' {
                    if ch == '\r' {
                        chars.next_if_eq(&'\n');
                    }
                    rows.push(std::mem::take(&mut row));
                }
                continue;
            }
            _ => cell.push(ch),
        }
        at_start = false;
    }
    if !at_start || !row.is_empty() || rows.is_empty() {
        row.push(TableClipboardCell::Text(cell));
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::{TableClipboard, TableClipboardCell, decode_tsv, encode_tsv};
    use ui::ClipboardItem;

    fn plain(rows: &[Vec<TableClipboardCell>]) -> Vec<Vec<String>> {
        rows.iter()
            .map(|row| {
                row.iter()
                    .map(|cell| cell.plain_text().into_owned())
                    .collect()
            })
            .collect()
    }

    #[test]
    fn tsv_and_clipboard_metadata_preserve_empty_fields() {
        for (text, expected) in [
            ("", vec![vec![""]]),
            ("A\n\n", vec![vec!["A"], vec![""]]),
            ("a\tb\r\n\tc\r\n", vec![vec!["a", "b"], vec!["", "c"]]),
            (
                "\"Tab\tvalue\"\t\"Line\nbreak\"\t\"Quote \"\"value\"\"\"",
                vec![vec!["Tab\tvalue", "Line\nbreak", "Quote \"value\""]],
            ),
        ] {
            assert_eq!(plain(&decode_tsv(text)), expected);
        }

        for (input, expected_text) in [
            (vec![vec!["Ready"]], "Ready"),
            (vec![vec![""]], "\"\""),
            (vec![vec!["A"], vec![""]], "A\n\"\""),
            (vec![vec![""], vec!["B"]], "\"\"\nB"),
            (vec![vec!["A"], vec![""], vec![""]], "A\n\"\"\n\"\""),
            (vec![vec![""], vec![""]], "\"\"\n\"\""),
            (vec![vec!["", ""], vec!["", ""]], "\t\n\t"),
            (vec![vec!["A", ""], vec!["", ""]], "A\t\n\t"),
            (vec![vec!["A", "B"], vec!["C", "D"]], "A\tB\nC\tD"),
        ] {
            let rows: Vec<_> = input
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|text| TableClipboardCell::Text((*text).to_string()))
                        .collect()
                })
                .collect();
            let text = encode_tsv(&rows);
            assert_eq!(text, expected_text);
            let plain_item = ClipboardItem::new_string(text.clone());
            assert_eq!(
                plain(&TableClipboard::from_item(&plain_item).unwrap()),
                input
            );
            let item = TableClipboard::new_item(rows);
            assert_eq!(item.text().unwrap_or_default(), text);
            assert_eq!(plain(&TableClipboard::from_item(&item).unwrap()), input);

            let stale = ClipboardItem::new_string_with_json_metadata(
                "New text".into(),
                serde_json::from_str::<serde_json::Value>(item.metadata().unwrap()).unwrap(),
            );
            assert_eq!(
                plain(&TableClipboard::from_item(&stale).unwrap()),
                [["New text"]]
            );
        }
    }
}
