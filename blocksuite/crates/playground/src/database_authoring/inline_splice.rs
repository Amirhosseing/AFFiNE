//! Splicing the edits of the database inline input into the live `Y.Text` it edits.

use crate::PlaygroundView;

use super::inline::DatabaseInlineTarget;

impl PlaygroundView {
    /// Splice `(start, delete_len, insert)` UTF-16 units into the live `Y.Text` of
    /// [`DatabaseInlineTarget::live_text`]. Returns whether the document changed.
    pub(super) fn splice_database_input(
        &mut self,
        target: &DatabaseInlineTarget,
        (start, del, insert): (usize, usize, &str),
        now_ms: u64,
    ) -> bool {
        if let DatabaseInlineTarget::RecordBody {
            row_id, child_id, ..
        } = target
        {
            return self.splice_record_note(row_id, child_id, start, del, insert, now_ms);
        }
        let Some((block_id, row_id, column_id, is_title)) = target.live_text() else {
            return false;
        };
        self.page_mut().is_ok_and(|page| {
            let res = if is_title {
                page.splice_database_row_title(
                    block_id,
                    row_id,
                    start as u64,
                    del as u64,
                    insert,
                    now_ms,
                )
            } else {
                page.splice_database_cell_text(
                    block_id,
                    row_id,
                    column_id,
                    start as u64,
                    del as u64,
                    insert,
                    now_ms,
                )
            };
            res.ok().flatten().is_some()
        })
    }
}
