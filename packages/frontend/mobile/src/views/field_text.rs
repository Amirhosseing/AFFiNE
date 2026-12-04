//! Text line of a single-line field (`Search` query, `WorkspaceDrawer` filter): the placeholder,
//! the IME composition underline, and while focused the caret at the active end of the
//! selection with the selected text highlighted.

use std::ops::Range;

use ui::{Direction, InteractiveElement, IntoElement, ParentElement, Styled, div, px};

use super::{MobileFlexExt, MobilePalette, row_dir, utf16_to_byte};

/// What one field line shows.
pub(super) struct FieldText<'a> {
    /// Snapshot ID of the field; the caret records `<id>.caret`.
    pub id: &'static str,
    pub text: &'a str,
    pub selection: Range<usize>,
    pub reversed: bool,
    pub preedit: Option<Range<usize>>,
    pub placeholder: &'static str,
    pub focused: bool,
    pub text_size: f32,
}

pub(super) fn field_text(field: FieldText<'_>, palette: MobilePalette, dir: Direction) -> ui::Div {
    let caret_id = format!("{}.caret", field.id);
    let caret = || {
        div()
            .id(caret_id.clone())
            .snapshot(caret_id.clone(), Some(field.id))
            .w(px(2.0))
            .h(px(18.0))
            .flex_shrink(0.0)
            .rounded(px(1.0))
            .bg(palette.accent)
            .into_any_element()
    };
    let text = field.text;
    let run = |range: Range<usize>| {
        div()
            .flex_shrink(0.0)
            .text_size(px(field.text_size))
            .text_color(palette.text_primary)
            .child(text[range].to_string())
    };
    let mut line = row_dir(dir).flex_1().min_w(px(0.0)).overflow_hidden();
    if text.is_empty() {
        if field.focused {
            line = line.child(caret());
        }
        return line.child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .overflow_hidden()
                .text_size(px(field.text_size))
                .text_color(palette.text_muted)
                .align_start_for(dir)
                .child(field.placeholder),
        );
    }
    let total = text.encode_utf16().count();
    let bytes = |r: &Range<usize>| {
        let start = utf16_to_byte(text, r.start.min(total));
        start..utf16_to_byte(text, r.end.min(total)).max(start)
    };
    let len = text.len();
    // `(byte range, underline, highlight)` of each run, and the run the caret precedes.
    let (runs, caret_before) = match &field.preedit {
        Some(pre) => {
            let marked = bytes(pre);
            let runs = [
                (0..marked.start, false, false),
                (marked.clone(), true, false),
                (marked.end..len, false, false),
            ];
            (runs, None)
        }
        None if field.focused => {
            let selected = bytes(&field.selection);
            let runs = [
                (0..selected.start, false, false),
                (selected.clone(), false, true),
                (selected.end..len, false, false),
            ];
            (runs, Some(if field.reversed { 1 } else { 2 }))
        }
        None => (
            [
                (0..len, false, false),
                (len..len, false, false),
                (len..len, false, false),
            ],
            None,
        ),
    };
    for (idx, (range, underline, highlight)) in runs.into_iter().enumerate() {
        if caret_before == Some(idx) {
            line = line.child(caret());
        }
        if range.is_empty() {
            continue;
        }
        let mut el = run(range);
        if underline {
            el = el.border_b_1().border_color(palette.accent);
        }
        if highlight {
            el = el.bg(palette.accent_soft);
        }
        line = line.child(el);
    }
    line
}
