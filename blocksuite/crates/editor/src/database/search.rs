//! Toolbar `Search` (`0.27.5` `data-view` quick search): case-insensitive substring matching of
//! a row's displayed values, and the search field popover. The query is view state only.

use std::collections::BTreeMap;

use blocksuite_playground_doc::read::{DatabaseCellValue, DatabaseData, DatabaseRow};

use crate::{
    block_flow::{FlowRect, InlineAlign, InlineStyle},
    theme::{FONT_SANS, TYPOGRAPHY},
};

use super::{
    DatabaseAuthoringHit, DatabaseAuthoringHitKind, DatabaseViewAction, format_database_progress,
    format_number_cell,
    render::{DatabasePrim, DbRenderCtx},
    resolve_rich_text_plain,
};

const FIELD_H: f32 = 28.0;
const PAD: f32 = 8.0;

/// Whether `row` shows `query` (case-insensitive) in its title or in the displayed value of a
/// text, number, progress, select, or link cell. Numbers match as the column formats them. An empty query matches every row.
pub fn row_matches_search(
    data: &DatabaseData,
    row: &DatabaseRow,
    query: &str,
    page_titles: &BTreeMap<String, String>,
) -> bool {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return true;
    }
    let hit = |text: &str| text.to_lowercase().contains(&needle);
    if hit(&resolve_rich_text_plain(&row.title, page_titles)) {
        return true;
    }
    data.columns.iter().any(|col| {
        let Some(value) = data.cells.get(&(row.row_id.clone(), col.id.clone())) else {
            return false;
        };
        let options = col.select_options();
        let option_label = |id: &str| {
            options
                .iter()
                .find(|o| o.id == id)
                .is_some_and(|o| hit(&o.value))
        };
        match (col.column_type.as_str(), value) {
            ("select" | "multi-select", DatabaseCellValue::MultiSelect(ids)) => {
                ids.iter().any(|id| option_label(id))
            }
            ("select" | "multi-select", DatabaseCellValue::Text(id)) => option_label(id),
            ("number", v) => v
                .as_f64()
                .is_some_and(|n| hit(&format_number_cell(n, &col.data))),
            ("progress", v) => v
                .as_i64()
                .is_some_and(|n| hit(&format_database_progress(n).1)),
            ("checkbox" | "date" | "created-time", _) => false,
            (_, DatabaseCellValue::RichText(rt)) => hit(&resolve_rich_text_plain(rt, page_titles)),
            (_, DatabaseCellValue::Text(s)) => hit(s),
            _ => false,
        }
    })
}

pub(super) fn measure_search_panel() -> (f32, f32) {
    (260.0, FIELD_H + 2.0 * PAD)
}

/// Paint the open search field popover at `rect` (screen space). Returns the rect of its text
/// field.
pub(super) fn render_search_panel_at(
    ctx: &DbRenderCtx<'_>,
    rect: FlowRect,
    prims: &mut Vec<DatabasePrim>,
    hits: &mut Vec<DatabaseAuthoringHit>,
) -> FlowRect {
    prims.push(DatabasePrim::Quad {
        rect,
        fill: Some(ctx.palette.panel),
        border: Some(ctx.palette.border),
        radius: 8.0,
        dashed: false,
    });
    let clear_w = 24.0;
    let field = FlowRect::new(
        rect.x + PAD,
        rect.y + PAD,
        rect.w - 2.0 * PAD - clear_w - 4.0,
        FIELD_H,
    );
    prims.push(DatabasePrim::Quad {
        rect: field,
        fill: Some(ctx.palette.background),
        border: Some(ctx.palette.brand),
        radius: 4.0,
        dashed: false,
    });
    if ctx.ui_state.search_query.is_empty() {
        prims.push(ctx.single_line_clipped(
            "Search…",
            InlineStyle::new(
                FONT_SANS,
                TYPOGRAPHY.font_xs_px + 1.0,
                400.0,
                ctx.palette.placeholder,
            ),
            field.x + 8.0,
            field.y,
            field.w - 16.0,
            FIELD_H,
            InlineAlign::Left,
        ));
    }
    let clear = FlowRect::new(
        field.right() + 4.0,
        field.y + (FIELD_H - clear_w) * 0.5,
        clear_w,
        clear_w,
    );
    prims.push(ctx.single_line_clipped(
        "×",
        InlineStyle::new(FONT_SANS, TYPOGRAPHY.font_base_px, 400.0, ctx.palette.icon),
        clear.x,
        clear.y,
        clear.w,
        clear.h,
        InlineAlign::Center,
    ));
    hits.push(DatabaseAuthoringHit {
        rect: clear,
        kind: DatabaseAuthoringHitKind::View(DatabaseViewAction::ClearSearch),
        scrolls_x: false,
    });
    field
}

#[cfg(test)]
mod tests {
    use blocksuite_playground_doc::read::{DatabaseColumn, RichText};

    use super::*;

    #[test]
    fn row_matches_search_reads_titles_text_formatted_numbers_progress_and_option_labels_case_insensitively()
     {
        let column = |id: &str, ty: &str, data: serde_json::Value| DatabaseColumn {
            id: id.to_string(),
            name: id.to_string(),
            column_type: ty.to_string(),
            data,
        };
        let mut data = DatabaseData {
            columns: vec![
                column("t", "rich-text", serde_json::json!({})),
                column(
                    "n",
                    "number",
                    serde_json::json!({ "format": "numberWithCommas" }),
                ),
                column(
                    "s",
                    "select",
                    serde_json::json!({ "options": [{ "id": "o1", "value": "Done", "color": "x" }] }),
                ),
                column("c", "checkbox", serde_json::json!({})),
                column("d", "number", serde_json::json!({ "decimal": 2 })),
                column("p", "progress", serde_json::json!({})),
            ],
            ..Default::default()
        };
        let row = DatabaseRow {
            row_id: "r1".into(),
            title: RichText {
                plain: "Quarterly Plan".into(),
                delta: Vec::new(),
            },
            created_at: None,
        };
        data.cells.insert(
            ("r1".into(), "t".into()),
            DatabaseCellValue::Text("Budget review".into()),
        );
        data.cells.insert(
            ("r1".into(), "n".into()),
            DatabaseCellValue::Number(12345.0),
        );
        data.cells.insert(
            ("r1".into(), "s".into()),
            DatabaseCellValue::Text("o1".into()),
        );
        data.cells
            .insert(("r1".into(), "c".into()), DatabaseCellValue::Bool(true));
        data.cells
            .insert(("r1".into(), "d".into()), DatabaseCellValue::Number(1.5));
        data.cells
            .insert(("r1".into(), "p".into()), DatabaseCellValue::Integer(40));
        let titles = BTreeMap::new();
        for (query, expected) in [
            ("", true),
            ("  ", true),
            ("quarterly", true),
            ("PLAN", true),
            ("budget", true),
            ("12,345", true),
            ("done", true),
            ("1.50", true),
            ("40%", true),
            ("o1", false),
            ("true", false),
            ("missing", false),
        ] {
            assert_eq!(
                row_matches_search(&data, &row, query, &titles),
                expected,
                "{query:?}"
            );
        }
    }
}
