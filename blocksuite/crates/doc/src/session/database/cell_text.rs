//! Live incremental `Y.Text` splicing and relative-position tracking for `affine:database`
//! `title` and `rich-text` cells.

use y_octo::{
    Any, RelativePosition, SessionReadValue, SessionValue, TextDeltaOp, TextInsert, TypeIdentity,
    TypePath, TypeTarget,
};

use crate::DocResult;

use super::{PageCommit, PageDocSession, database_row_exists, write_cell_in_tx};

enum ResolvedDbCellText {
    LiveText(TypeIdentity),
    PlainString(String),
    Empty,
}

impl PageDocSession {
    fn resolve_database_cell_text(
        &self,
        block_id: &str,
        row_id: &str,
        column_id: &str,
        is_title: bool,
    ) -> DocResult<Option<ResolvedDbCellText>> {
        if !database_row_exists(self, block_id, row_id) {
            return Ok(None);
        }
        if is_title {
            let row_target = TypeTarget::Path(TypePath::root("blocks").key(row_id));
            return Ok(Some(
                match self.inner().get_map_value(&row_target, "prop:text")? {
                    Some(SessionReadValue::Text(id)) => ResolvedDbCellText::LiveText(id),
                    Some(SessionReadValue::Any(Any::String(s))) => {
                        ResolvedDbCellText::PlainString(s)
                    }
                    _ => ResolvedDbCellText::Empty,
                },
            ));
        }

        let db_target = TypeTarget::Path(TypePath::root("blocks").key(block_id));
        let decode_cell_any = |cell_any: &Any| -> ResolvedDbCellText {
            match cell_any {
                Any::String(s) => ResolvedDbCellText::PlainString(s.clone()),
                Any::Object(cell_obj) => match cell_obj.get("value") {
                    Some(Any::String(s)) => ResolvedDbCellText::PlainString(s.clone()),
                    Some(Any::Object(val_obj)) => {
                        if let Some(Any::Array(delta)) = val_obj.get("delta") {
                            let mut out = String::new();
                            for op in delta {
                                if let Any::Object(op_obj) = op
                                    && let Some(Any::String(ins)) = op_obj.get("insert")
                                {
                                    out.push_str(ins);
                                }
                            }
                            ResolvedDbCellText::PlainString(out)
                        } else {
                            ResolvedDbCellText::Empty
                        }
                    }
                    _ => ResolvedDbCellText::Empty,
                },
                _ => ResolvedDbCellText::Empty,
            }
        };
        let lookup_row_obj = |row_obj: &y_octo::AHashMap<String, Any>| -> ResolvedDbCellText {
            if let Some(entry) = row_obj.get(column_id) {
                return decode_cell_any(entry);
            }
            for entry in row_obj.values() {
                if let Any::Object(cell_obj) = entry
                    && let Some(Any::String(cid)) = cell_obj.get("columnId")
                    && cid == column_id
                {
                    return decode_cell_any(entry);
                }
            }
            ResolvedDbCellText::Empty
        };

        let resolved = match self.inner().get_map_value(&db_target, "prop:cells")? {
            Some(SessionReadValue::Map(cells_map_id)) => {
                let cells_target = TypeTarget::Identity(cells_map_id);
                match self.inner().get_map_value(&cells_target, row_id)? {
                    Some(SessionReadValue::Map(row_map_id)) => {
                        let row_target = TypeTarget::Identity(row_map_id);
                        match self.inner().get_map_value(&row_target, column_id)? {
                            Some(SessionReadValue::Map(cell_map_id)) => {
                                let cell_target = TypeTarget::Identity(cell_map_id);
                                match self.inner().get_map_value(&cell_target, "value")? {
                                    Some(SessionReadValue::Text(id)) => {
                                        ResolvedDbCellText::LiveText(id)
                                    }
                                    Some(SessionReadValue::Any(any)) => decode_cell_any(&any),
                                    _ => ResolvedDbCellText::Empty,
                                }
                            }
                            Some(SessionReadValue::Any(any)) => decode_cell_any(&any),
                            _ => ResolvedDbCellText::Empty,
                        }
                    }
                    Some(SessionReadValue::Any(Any::Object(row_obj))) => lookup_row_obj(&row_obj),
                    _ => ResolvedDbCellText::Empty,
                }
            }
            Some(SessionReadValue::Any(Any::Object(cells_obj))) => match cells_obj.get(row_id) {
                Some(Any::Object(row_obj)) => lookup_row_obj(row_obj),
                _ => ResolvedDbCellText::Empty,
            },
            _ => ResolvedDbCellText::Empty,
        };
        Ok(Some(resolved))
    }

    /// Incrementally splice a UTF-16 range directly on a database row's `prop:text` `Y.Text`,
    /// preserving all untouched formatting marks (bold, italic, color, links, `@reference`
    /// embeds). Returns `Ok(None)` with zero CRDT writes on a no-op or missing row.
    #[allow(clippy::too_many_arguments)]
    pub fn splice_database_row_title(
        &mut self,
        block_id: &str,
        row_id: &str,
        utf16_start: u64,
        utf16_delete_len: u64,
        insert: &str,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        let Some(resolved) = self.resolve_database_cell_text(block_id, row_id, "", true)? else {
            return Ok(None);
        };
        if let ResolvedDbCellText::LiveText(identity) = resolved {
            return self.splice_live_text(
                &TypeTarget::Identity(identity),
                utf16_start,
                utf16_delete_len,
                insert,
                now_ms,
            );
        }
        let old = match resolved {
            ResolvedDbCellText::PlainString(s) => s,
            ResolvedDbCellText::Empty => String::new(),
            ResolvedDbCellText::LiveText(_) => unreachable!(),
        };
        let Some(delta) = splice_plain_to_delta(&old, utf16_start, utf16_delete_len, insert) else {
            return Ok(None);
        };
        let row_id = row_id.to_string();
        self.structural_edit(now_ms, move |page| {
            let row_target = TypeTarget::Path(TypePath::root("blocks").key(&row_id));
            page.inner_mut().map_set(
                &row_target,
                "prop:text".to_string(),
                SessionValue::Text(delta),
            )?;
            Ok(())
        })
    }

    /// Incrementally splice a UTF-16 range directly on a database `rich-text` cell's `Y.Text`,
    /// preserving all untouched formatting marks and `@reference` embeds. Returns `Ok(None)` with
    /// zero CRDT writes on a no-op or missing row.
    #[allow(clippy::too_many_arguments)]
    pub fn splice_database_cell_text(
        &mut self,
        block_id: &str,
        row_id: &str,
        column_id: &str,
        utf16_start: u64,
        utf16_delete_len: u64,
        insert: &str,
        now_ms: u64,
    ) -> DocResult<PageCommit> {
        let Some(resolved) = self.resolve_database_cell_text(block_id, row_id, column_id, false)?
        else {
            return Ok(None);
        };
        if let ResolvedDbCellText::LiveText(identity) = resolved {
            return self.splice_live_text(
                &TypeTarget::Identity(identity),
                utf16_start,
                utf16_delete_len,
                insert,
                now_ms,
            );
        }
        let old = match resolved {
            ResolvedDbCellText::PlainString(s) => s,
            ResolvedDbCellText::Empty => String::new(),
            ResolvedDbCellText::LiveText(_) => unreachable!(),
        };
        let Some(delta) = splice_plain_to_delta(&old, utf16_start, utf16_delete_len, insert) else {
            return Ok(None);
        };
        let block_id = block_id.to_string();
        let row_id = row_id.to_string();
        let column_id = column_id.to_string();
        self.structural_edit(now_ms, move |page| {
            write_cell_in_tx(
                page,
                &block_id,
                &row_id,
                &column_id,
                SessionValue::Text(delta),
            )
        })
    }

    /// Encode a `RelativePosition` at UTF-16 `offset` on a live database `title` or `rich-text`
    /// cell's `Y.Text`.
    pub fn encode_database_cell_relative_position(
        &self,
        block_id: &str,
        row_id: &str,
        column_id: &str,
        is_title: bool,
        offset: u64,
    ) -> DocResult<Option<RelativePosition>> {
        let Some(ResolvedDbCellText::LiveText(identity)) =
            self.resolve_database_cell_text(block_id, row_id, column_id, is_title)?
        else {
            return Ok(None);
        };
        let target = TypeTarget::Identity(identity);
        let clamped = offset.min(self.inner().read_text_len(&target)?);
        Ok(Some(
            self.inner()
                .create_relative_position(&target, clamped, -1)?,
        ))
    }

    /// Resolve a `RelativePosition` back to a UTF-16 offset on a live database `title` or
    /// `rich-text` cell's `Y.Text`.
    pub fn resolve_database_cell_relative_position(
        &self,
        block_id: &str,
        row_id: &str,
        column_id: &str,
        is_title: bool,
        pos: &RelativePosition,
    ) -> DocResult<Option<u64>> {
        let Some(ResolvedDbCellText::LiveText(identity)) =
            self.resolve_database_cell_text(block_id, row_id, column_id, is_title)?
        else {
            return Ok(None);
        };
        let Some(abs) = self.inner().resolve_relative_position(pos, true) else {
            return Ok(None);
        };
        Ok((abs.r#type == identity).then_some(abs.index))
    }
}

fn splice_plain_to_delta(
    old: &str,
    utf16_start: u64,
    utf16_delete_len: u64,
    insert: &str,
) -> Option<Vec<TextDeltaOp>> {
    let mut u16_buf: Vec<u16> = old.encode_utf16().collect();
    let start = (utf16_start as usize).min(u16_buf.len());
    let del = (utf16_delete_len as usize).min(u16_buf.len() - start);
    if del == 0 && insert.is_empty() {
        return None;
    }
    u16_buf.splice(start..start + del, insert.encode_utf16());
    let upgraded = String::from_utf16_lossy(&u16_buf);
    if upgraded.is_empty() {
        Some(Vec::new())
    } else {
        Some(vec![TextDeltaOp::Insert {
            insert: TextInsert::Text(upgraded),
            format: None,
        }])
    }
}
