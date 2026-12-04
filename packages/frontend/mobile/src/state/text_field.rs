//! UTF-16 editing of the single-line text fields of the shell: the `Search` query and the
//! `WorkspaceDrawer` filter share one platform input handler and one set of edit rules.

use std::ops::Range;

use super::{MobileAppState, MobileRoute, MobileSheet};

/// Where a caret key moves the caret of a text field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CaretMove {
    /// One character back (`Left` in a left-to-right field).
    Back,
    /// One character forward.
    Forward,
    Start,
    End,
    /// Select the whole text.
    All,
}

/// Mutable view of one text field: its text, UTF-16 selection, and IME preedit range.
pub(crate) struct TextFieldMut<'a> {
    pub text: &'a mut String,
    pub selection: &'a mut Range<usize>,
    /// The active end of the selection is its start, and the anchor its end.
    pub reversed: &'a mut bool,
    pub preedit: &'a mut Option<Range<usize>>,
    /// Distance from the start edge of the field to its first character.
    pub text_inset: f32,
}

impl TextFieldMut<'_> {
    fn clamp(&self, range: Range<usize>) -> Range<usize> {
        let total = self.text.encode_utf16().count();
        let start = range.start.min(total);
        start..range.end.min(total).max(start)
    }

    fn bytes(&self, range: &Range<usize>) -> Range<usize> {
        utf16_to_byte(self.text, range.start)..utf16_to_byte(self.text, range.end)
    }

    /// The text of `range`, and `range` clamped to the text.
    pub fn text_for_range(&self, range: Range<usize>) -> (String, Range<usize>) {
        let range = self.clamp(range);
        (self.text[self.bytes(&range)].to_string(), range)
    }

    pub fn selected_range(&self) -> Range<usize> {
        self.clamp(self.selection.clone())
    }

    pub fn len_utf16(&self) -> usize {
        self.text.encode_utf16().count()
    }

    /// Select `range` with the active end at its end, clamped to the text and widened to whole
    /// characters.
    pub fn select(&mut self, range: Range<usize>) {
        self.select_from(range.start, range.end);
    }

    /// Select from `anchor` to the active end `head`, clamped and widened as [`Self::select`].
    fn select_from(&mut self, anchor: usize, head: usize) {
        let range = self.clamp(anchor.min(head)..anchor.max(head));
        let start = self.text[..utf16_to_byte(self.text, range.start)]
            .encode_utf16()
            .count();
        let end = self.text[..utf16_to_byte(self.text, range.end)]
            .encode_utf16()
            .count();
        *self.selection = start..end;
        *self.reversed = head < anchor;
        *self.preedit = None;
    }

    /// Move the caret, or with `extend` move the active end of the selection and keep its
    /// anchor, so the selection shrinks back over the anchor and grows on its other side.
    pub fn move_caret(&mut self, to: CaretMove, extend: bool) {
        let selected = self.selected_range();
        let end = self.len_utf16();
        let step = |offset: usize, back: bool| {
            let byte = utf16_to_byte(self.text, offset);
            let ch = if back {
                self.text[..byte].chars().next_back()
            } else {
                self.text[byte..].chars().next()
            };
            let width = ch.map_or(0, char::len_utf16);
            if back {
                offset.saturating_sub(width)
            } else {
                offset + width
            }
        };
        let (anchor, head) = if *self.reversed {
            (selected.end, selected.start)
        } else {
            (selected.start, selected.end)
        };
        let (anchor, head) = match (to, extend) {
            (CaretMove::All, _) => (0, end),
            (CaretMove::Back, true) => (anchor, step(head, true)),
            (CaretMove::Forward, true) => (anchor, step(head, false)),
            (CaretMove::Start, true) => (anchor, 0),
            (CaretMove::End, true) => (anchor, end),
            (CaretMove::Back, false) if !selected.is_empty() => (selected.start, selected.start),
            (CaretMove::Forward, false) if !selected.is_empty() => (selected.end, selected.end),
            (CaretMove::Back, false) => {
                let at = step(selected.start, true);
                (at, at)
            }
            (CaretMove::Forward, false) => {
                let at = step(selected.end, false);
                (at, at)
            }
            (CaretMove::Start, false) => (0, 0),
            (CaretMove::End, false) => (end, end),
        };
        self.select_from(anchor, head);
    }

    /// Commit `new_text` over `range`, else over the preedit, else over the selection.
    pub fn replace(&mut self, range: Option<Range<usize>>, new_text: &str) {
        let target = range
            .or_else(|| self.preedit.take())
            .unwrap_or_else(|| self.selection.clone());
        let target = self.clamp(target);
        let bytes = self.bytes(&target);
        self.text.replace_range(bytes, new_text);
        let caret = target.start + new_text.encode_utf16().count();
        *self.selection = caret..caret;
        *self.reversed = false;
        *self.preedit = None;
    }

    /// Show the composition `new_text` over `range`, else over the preedit, else over the
    /// selection, and select `new_selected` inside it.
    pub fn replace_and_mark(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected: Option<Range<usize>>,
    ) {
        let target = range
            .or_else(|| self.preedit.clone())
            .unwrap_or_else(|| self.selection.clone());
        let target = self.clamp(target);
        let bytes = self.bytes(&target);
        self.text.replace_range(bytes, new_text);
        let start = target.start;
        let end = start + new_text.encode_utf16().count();
        *self.preedit = (end > start).then_some(start..end);
        *self.selection = new_selected.map_or(end..end, |r| (start + r.start)..(start + r.end));
        *self.reversed = false;
    }

    /// Delete the selection, else the character before (`backward`) or after the caret.
    pub fn delete(&mut self, backward: bool) {
        *self.preedit = None;
        let selected = self.selected_range();
        let (bytes, caret) = if !selected.is_empty() {
            (self.bytes(&selected), selected.start)
        } else if backward {
            let end = utf16_to_byte(self.text, selected.start);
            let Some((start, _)) = self.text[..end].char_indices().next_back() else {
                return;
            };
            (start..end, self.text[..start].encode_utf16().count())
        } else {
            let start = utf16_to_byte(self.text, selected.start);
            let Some(ch) = self.text[start..].chars().next() else {
                return;
            };
            (
                start..start + ch.len_utf8(),
                self.text[..start].encode_utf16().count(),
            )
        };
        self.text.replace_range(bytes, "");
        *self.selection = caret..caret;
        *self.reversed = false;
    }
}

impl MobileAppState {
    /// The field that typed text goes to: the drawer filter while the drawer is open, else the
    /// query of the `Search` route.
    pub(crate) fn active_text_field(&mut self) -> Option<TextFieldMut<'_>> {
        if self.active_sheet == MobileSheet::WorkspaceDrawer {
            return Some(TextFieldMut {
                text: &mut self.drawer_filter,
                selection: &mut self.drawer_filter_selection,
                reversed: &mut self.drawer_filter_reversed,
                preedit: &mut self.drawer_filter_preedit,
                text_inset: 35.0,
            });
        }
        (self.route == MobileRoute::Search).then(|| TextFieldMut {
            text: &mut self.search_query,
            selection: &mut self.search_selection,
            reversed: &mut self.search_reversed,
            preedit: &mut self.search_preedit,
            text_inset: 36.0,
        })
    }
}

/// Convert a UTF-16 offset to a UTF-8 boundary. Round up inside a surrogate pair.
pub(crate) fn utf16_to_byte(text: &str, utf16_offset: usize) -> usize {
    let mut units = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        if units >= utf16_offset {
            return byte_idx;
        }
        units += ch.len_utf16();
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field<'a>(
        text: &'a mut String,
        selection: &'a mut Range<usize>,
        reversed: &'a mut bool,
        preedit: &'a mut Option<Range<usize>>,
    ) -> TextFieldMut<'a> {
        TextFieldMut {
            text,
            selection,
            reversed,
            preedit,
            text_inset: 0.0,
        }
    }

    #[test]
    fn utf16_offsets_round_up_inside_surrogate_pairs() {
        for (text, offsets) in [
            ("A😀B", &[0, 1, 5, 5, 6, 6][..]),
            ("😀", &[0, 4, 4, 4][..]),
            ("é中", &[0, 2, 5, 5][..]),
            ("", &[0, 0][..]),
        ] {
            for (offset, &expected) in offsets.iter().enumerate() {
                assert_eq!(
                    utf16_to_byte(text, offset),
                    expected,
                    "{text:?} at {offset}"
                );
            }
        }
    }

    #[test]
    fn edits_compose_commit_delete_and_move_the_caret_from_its_anchor_by_utf16_ranges() {
        enum Edit {
            Mark(&'static str),
            Commit(&'static str),
            Delete(bool),
            Select(Range<usize>),
            Move(CaretMove, bool),
        }
        let cases: [(&str, &[Edit], &str, Range<usize>, Option<Range<usize>>); 13] = [
            (
                "Sync",
                &[
                    Edit::Select(2..2),
                    Edit::Move(CaretMove::Back, true),
                    Edit::Move(CaretMove::Forward, true),
                    Edit::Commit("X"),
                ],
                "SyXnc",
                3..3,
                None,
            ),
            (
                "",
                &[Edit::Mark("s"), Edit::Mark("sh"), Edit::Commit("书")],
                "书",
                1..1,
                None,
            ),
            ("A😀", &[Edit::Delete(true)], "A", 1..1, None),
            (
                "A😀B",
                &[Edit::Select(1..1), Edit::Delete(false)],
                "AB",
                1..1,
                None,
            ),
            (
                "abc",
                &[Edit::Select(0..2), Edit::Delete(true)],
                "c",
                0..0,
                None,
            ),
            ("x", &[Edit::Mark("中文")], "x中文", 3..3, Some(1..3)),
            (
                "Syc",
                &[Edit::Move(CaretMove::Back, false), Edit::Commit("n")],
                "Sync",
                3..3,
                None,
            ),
            (
                "A😀B",
                &[
                    Edit::Move(CaretMove::Back, false),
                    Edit::Move(CaretMove::Back, true),
                ],
                "A😀B",
                1..3,
                None,
            ),
            (
                "abc",
                &[
                    Edit::Move(CaretMove::Start, false),
                    Edit::Move(CaretMove::Forward, false),
                    Edit::Move(CaretMove::End, true),
                    Edit::Commit("Z"),
                ],
                "aZ",
                2..2,
                None,
            ),
            (
                "abc",
                &[
                    Edit::Select(2..2),
                    Edit::Move(CaretMove::Back, true),
                    Edit::Move(CaretMove::Forward, true),
                    Edit::Commit("X"),
                ],
                "abXc",
                3..3,
                None,
            ),
            (
                "abcd",
                &[
                    Edit::Select(2..2),
                    Edit::Move(CaretMove::Forward, true),
                    Edit::Move(CaretMove::Back, true),
                    Edit::Move(CaretMove::Back, true),
                    Edit::Move(CaretMove::Back, true),
                    Edit::Delete(true),
                ],
                "cd",
                0..0,
                None,
            ),
            (
                "abc",
                &[Edit::Move(CaretMove::All, false), Edit::Commit("x")],
                "x",
                1..1,
                None,
            ),
            (
                "abc",
                &[
                    Edit::Move(CaretMove::All, false),
                    Edit::Move(CaretMove::Back, false),
                    Edit::Move(CaretMove::Forward, false),
                ],
                "abc",
                1..1,
                None,
            ),
        ];
        for (initial, edits, text, selection, preedit) in cases {
            let mut t = initial.to_string();
            let end = t.encode_utf16().count();
            let (mut sel, mut rev, mut pre) = (end..end, false, None);
            let mut f = field(&mut t, &mut sel, &mut rev, &mut pre);
            for edit in edits {
                match edit {
                    Edit::Mark(s) => f.replace_and_mark(None, s, None),
                    Edit::Commit(s) => f.replace(None, s),
                    Edit::Delete(backward) => f.delete(*backward),
                    Edit::Select(r) => *f.selection = r.clone(),
                    Edit::Move(to, extend) => f.move_caret(*to, *extend),
                }
            }
            assert_eq!(
                (f.text.as_str(), f.selection.clone(), f.preedit.clone()),
                (text, selection, preedit),
                "{initial:?}"
            );
        }
    }
}
