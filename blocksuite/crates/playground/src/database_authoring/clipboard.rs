use blocksuite_editor::{
    clipboard::{decode_html_snapshot, encode_html_snapshot, table_area_html, write_text_and_html},
    database::{self, TableClipboardCell},
};
use ui::{ClipboardEntry, ClipboardItem, Context};

use serde::{Deserialize, Serialize};
use serde_json::Value;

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
                let (plain, html) = TableClipboard::encode(rows);
                write_text_and_html(plain, html, cx);
            }
        } else if let Some(item) = cx.read_from_clipboard() {
            self.paste_database_cells(block_id, &item, cx);
        } else {
            // The Web clipboard reads only in a `paste` event, which brings the
            // item to `paste_into_focused_database_cell`.
            return false;
        }
        true
    }

    /// Paste into the focused Table cell of the active database. Return false
    /// when no Table cell has the focus.
    pub(crate) fn paste_into_focused_database_cell(
        &mut self,
        item: &ClipboardItem,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(block_id) = self.active_database_authoring_block() else {
            return false;
        };
        if self.database_input.is_some()
            || !self.database_navigation_ready(&block_id)
            || self.database_focused_cell(&block_id).is_none()
            || !self
                .flow
                .database_state
                .state_for(&block_id)
                .selected_rows
                .is_empty()
        {
            return false;
        }
        self.paste_database_cells(&block_id, item, cx);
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

/// The `text/html` attribute that keeps the copied cells. A `Select` label
/// that contains a comma then stays one label. Text that another app wrote has
/// no such attribute and follows the BlockSuite `fromString` comma rule.
const TABLE_ATTR: &str = "data-affine-database-table";

#[derive(Deserialize, Serialize)]
struct TableClipboard {
    database_table: Vec<Vec<TableClipboardCell>>,
}

impl TableClipboard {
    /// Encode the cells as TSV `text/plain` and as an HTML table that keeps
    /// the cells in [`TABLE_ATTR`].
    fn encode(database_table: Vec<Vec<TableClipboardCell>>) -> (String, String) {
        let text = encode_tsv(&database_table);
        let plain: Vec<Vec<String>> = database_table
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| cell.plain_text().into_owned())
                    .collect()
            })
            .collect();
        let json = serde_json::to_string(&Self { database_table }).unwrap_or_default();
        let html = format!(
            "<div {TABLE_ATTR}=\"{}\">{}</div>",
            encode_html_snapshot(&json),
            table_area_html(&plain)
        );
        (text, html)
    }

    fn from_item(item: &ClipboardItem) -> Option<Vec<Vec<TableClipboardCell>>> {
        let text = item.text().or_else(|| {
            item.entries()
                .iter()
                .any(|entry| matches!(entry, ClipboardEntry::String(_)))
                .then(String::new)
        })?;
        let html = item
            .metadata()
            .and_then(|metadata| serde_json::from_str::<Value>(metadata).ok())
            .and_then(|metadata| Some(metadata.get("text/html")?.as_str()?.to_owned()));
        Some(
            html.and_then(|html| Self::from_html(&html, &text))
                .unwrap_or_else(|| decode_tsv(&text)),
        )
    }

    /// Read the cells from [`TABLE_ATTR`] when they still give `text`.
    fn from_html(html: &str, text: &str) -> Option<Vec<Vec<TableClipboardCell>>> {
        let (_, after) = html.split_once(&format!("{TABLE_ATTR}=\""))?;
        let (encoded, _) = after.split_once('"')?;
        let Self { database_table } = serde_json::from_str(&decode_html_snapshot(encoded)?).ok()?;
        let width = database_table.first().map(Vec::len)?;
        (width > 0
            && database_table.iter().all(|row| row.len() == width)
            && encode_tsv(&database_table) == text)
            .then_some(database_table)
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
    use serde_json::json;
    use ui::ClipboardItem;

    fn html_item(text: &str, html: &str) -> ClipboardItem {
        ClipboardItem::new_string_with_json_metadata(text.into(), json!({ "text/html": html }))
    }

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
            let (encoded, html) = TableClipboard::encode(rows);
            assert_eq!(encoded, text);
            let item = html_item(&text, &html);
            assert_eq!(plain(&TableClipboard::from_item(&item).unwrap()), input);
            assert_eq!(
                plain(&TableClipboard::from_item(&html_item("New text", &html)).unwrap()),
                [["New text"]]
            );
        }
    }

    #[test]
    fn html_cells_keep_comma_labels_and_other_html_follows_the_text() {
        let label = TableClipboardCell::Options {
            ids: vec!["o1".into()],
            labels: vec!["Sales, APAC".into()],
            source: None,
        };
        let (text, html) = TableClipboard::encode(vec![vec![label]]);
        assert_eq!(text, "Sales, APAC");
        let corrupt = html.replacen(
            "data-affine-database-table=\"",
            "data-affine-database-table=\"!",
            1,
        );
        // (item, expected cells: `Options` labels or `Text`)
        for (item, expected) in [
            (html_item(&text, &html), Ok(vec!["Sales, APAC"])),
            (ClipboardItem::new_string(text.clone()), Err("Sales, APAC")),
            (html_item(&text, "<p>Sales, APAC</p>"), Err("Sales, APAC")),
            (html_item(&text, &corrupt), Err("Sales, APAC")),
            (html_item("Sales", &html), Err("Sales")),
        ] {
            let rows = TableClipboard::from_item(&item).unwrap();
            let actual = match &rows[..] {
                [row] => match &row[..] {
                    [TableClipboardCell::Options { labels, .. }] => {
                        Ok(labels.iter().map(String::as_str).collect())
                    }
                    [TableClipboardCell::Text(text)] => Err(text.as_str()),
                    _ => panic!("one cell"),
                },
                _ => panic!("one row"),
            };
            assert_eq!(actual, expected);
        }
    }
}
