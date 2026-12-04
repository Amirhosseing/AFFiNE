use blocksuite_playground_doc::{read::BlockContent, session::split_delta};
use ui::{Context, KeyDownEvent, Window};
use y_octo::{Any, TextAttributes, TextDeltaOp, TextInsert};

use crate::PlaygroundView;

impl PlaygroundView {
    pub(super) fn table_cell_rich_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<()> {
        let cell = self.table_cell.as_ref()?;
        let selection = cell.input.selection.clone();
        if cell.area.is_some() || selection.is_empty() {
            return None;
        }
        let stroke = &event.keystroke;
        let modifiers = stroke.modifiers;
        let command = modifiers.secondary(cx);
        let block = cell.block_id.clone();
        let row = cell.row_id.clone();
        let column = cell.column_id.clone();
        let start = selection.start as u64;
        let len = selection.len() as u64;
        let mut delta = Vec::with_capacity(4);
        if start > 0 {
            delta.push(TextDeltaOp::Retain {
                retain: start,
                format: None,
            });
        }

        let wrapped = if command && !modifiers.alt {
            let mark = match (stroke.key.as_str(), modifiers.shift) {
                ("b", false) => "bold",
                ("i", false) => "italic",
                ("u", false) => "underline",
                ("s", true) => "strike",
                ("e", false) => "code",
                _ => return None,
            };
            if self.table_is_readonly() {
                return Some(());
            }
            let BlockContent::Table(table) = &self.page_snapshot()?.block(&block)?.content else {
                return None;
            };
            let text = &table.cells.get(&(row.clone(), column.clone()))?.text;
            let (_, tail) = split_delta(&text.delta, start).ok()?;
            let (selected, _) = split_delta(&tail, len).ok()?;
            let marked = selected.iter().all(|op| {
                matches!(
                    op,
                    TextDeltaOp::Insert { format: Some(format), .. }
                        if format.get(mark) == Some(&Any::True)
                )
            });
            let value = if marked { Any::Null } else { Any::True };
            delta.push(TextDeltaOp::Retain {
                retain: len,
                format: Some(TextAttributes::from([(mark.to_owned(), value)])),
            });
            false
        } else if !modifiers.platform && !modifiers.control && !self.table_is_readonly() {
            let open = stroke.key_char.as_deref().unwrap_or(&stroke.key);
            let close = match open {
                "(" => ")",
                "[" => "]",
                "{" => "}",
                "\"" | "'" | "`" => open,
                _ => return None,
            };
            delta.extend([
                TextDeltaOp::Insert {
                    insert: TextInsert::Text(open.into()),
                    format: None,
                },
                TextDeltaOp::Retain {
                    retain: len,
                    format: None,
                },
                TextDeltaOp::Insert {
                    insert: TextInsert::Text(close.into()),
                    format: None,
                },
            ]);
            true
        } else {
            return None;
        };

        let reversed = cell.input.reversed;
        let now = self.now_ms(cx) as u64;
        let result = self.page_mut().and_then(|page| {
            page.stop_capturing()?;
            let commit = page.apply_table_cell_text_delta(&block, &row, &column, &delta, now);
            page.stop_capturing()?;
            commit
        });
        match result {
            Ok(Some(commit)) => {
                self.did_table_cell_commit(&block, commit);
                self.sync_table_cell_from_snapshot();
                if wrapped {
                    self.table_cell_input(window, cx, |cell| {
                        cell.input.select(selection.start + 1..selection.end + 1);
                        cell.input.reversed = reversed;
                    });
                } else {
                    self.reset_caret_blink(cx);
                    cx.notify();
                }
            }
            Ok(None) => {}
            Err(error) => eprintln!("table cell edit: {error}"),
        }
        Some(())
    }
}
