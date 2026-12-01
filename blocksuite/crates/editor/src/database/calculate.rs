//! Table footer statistics (`0.27.5` `table/stats`): per-column `Calculate` cells below the rows
//! of the table and of each group, their result formatting, and the statistic menu.

use blocksuite_playground_doc::read::{DatabaseCellValue, DatabaseData, DatabaseRow};

use crate::{
    block_flow::{FlowRect, InlineAlign, InlineStyle},
    theme::{FONT_SANS, TYPOGRAPHY},
};

use super::{
    DatabaseAuthoringHit, DatabaseAuthoringHitKind, DatabasePopoverAnchor, DatabaseViewAction,
    column_ops::ResolvedTableCol,
    format_number_cell,
    render::{DatabasePrim, DbRenderCtx},
};

/// Height of one footer statistic row.
pub(super) const CALC_ROW_HEIGHT: f32 = 32.0;
const MENU_ITEM_H: f32 = 30.0;

/// Footer statistics as `(statCalcType, menu label, cell label, numeric columns only)`.
pub const STAT_CALC_TYPES: &[(&str, &str, &str, bool)] = &[
    ("none", "None", "", false),
    ("count-all", "Count all", "Count", false),
    ("count-values", "Count values", "Values", false),
    ("count-empty", "Count empty", "Empty", false),
    ("percent-empty", "Percent empty", "Empty", false),
    ("percent-not-empty", "Percent not empty", "Not empty", false),
    ("sum", "Sum", "Sum", true),
    ("avg", "Average", "Average", true),
    ("min", "Min", "Min", true),
    ("max", "Max", "Max", true),
];

/// Menu label of the statistic `calc`, or `None` for an unknown `statCalcType`.
pub fn stat_calc_label(calc: &str) -> Option<&'static str> {
    STAT_CALC_TYPES
        .iter()
        .find(|(id, ..)| *id == calc)
        .map(|(_, label, ..)| *label)
}

fn is_numeric_type(col_type: &str) -> bool {
    matches!(col_type, "number" | "progress")
}

/// `(is_empty, value_count, number)` of one cell.
fn cell_stat(
    data: &DatabaseData,
    column_id: &str,
    col_type: &str,
    row: &DatabaseRow,
) -> (bool, usize, Option<f64>) {
    let present = |empty: bool| (empty, usize::from(!empty), None);
    match col_type {
        "title" => present(row.title.plain.trim().is_empty()),
        "created-time" => present(row.created_at.is_none()),
        _ => match data.cells.get(&(row.row_id.clone(), column_id.to_string())) {
            None | Some(DatabaseCellValue::Null) => present(true),
            Some(DatabaseCellValue::MultiSelect(items)) => (items.is_empty(), items.len(), None),
            Some(DatabaseCellValue::Bool(checked)) => present(!checked),
            Some(DatabaseCellValue::Json(v)) => present(v.is_null()),
            Some(value) if is_numeric_type(col_type) => {
                let number = value.as_f64();
                (number.is_none(), usize::from(number.is_some()), number)
            }
            Some(DatabaseCellValue::RichText(rt)) => present(rt.plain.trim().is_empty()),
            Some(DatabaseCellValue::Text(s)) => present(s.trim().is_empty()),
            Some(_) => present(false),
        },
    }
}

fn trim_decimals(value: f64) -> String {
    let raw = format!("{value:.2}");
    raw.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Compute the footer statistic `calc` of `column_id` over `rows`. Returns `None` for `none`,
/// an unknown statistic, or a numeric statistic on a column that holds no numbers.
pub fn compute_stat(
    calc: &str,
    data: &DatabaseData,
    column_id: &str,
    rows: &[DatabaseRow],
) -> Option<String> {
    // `none` (the default of every column) shows nothing: skip the pass over the rows.
    if calc == "none" {
        return None;
    }
    let column = data.columns.iter().find(|c| c.id == column_id);
    let col_type = column.map_or("title", |c| c.column_type.as_str());
    let stats: Vec<(bool, usize, Option<f64>)> = rows
        .iter()
        .map(|row| cell_stat(data, column_id, col_type, row))
        .collect();
    let total = stats.len();
    let empty = stats.iter().filter(|s| s.0).count();
    let percent = |part: usize| {
        let ratio = if total == 0 {
            0.0
        } else {
            part as f64 * 100.0 / total as f64
        };
        format!("{}%", trim_decimals(ratio))
    };
    let numbers: Vec<f64> = stats.iter().filter_map(|s| s.2).collect();
    let numeric = |value: f64| match col_type {
        "progress" => format!("{}%", trim_decimals(value)),
        _ => format_number_cell(value, column.map_or(&serde_json::Value::Null, |c| &c.data)),
    };
    let fold = |init: f64, f: fn(f64, f64) -> f64| {
        (!numbers.is_empty()).then(|| numbers.iter().copied().fold(init, f))
    };
    match calc {
        "count-all" => Some(total.to_string()),
        "count-values" => Some(stats.iter().map(|s| s.1).sum::<usize>().to_string()),
        "count-empty" => Some(empty.to_string()),
        "percent-empty" => Some(percent(empty)),
        "percent-not-empty" => Some(percent(total - empty)),
        "sum" if is_numeric_type(col_type) => Some(numeric(numbers.iter().sum())),
        "avg" if is_numeric_type(col_type) => (!numbers.is_empty())
            .then(|| numeric(numbers.iter().sum::<f64>() / numbers.len() as f64)),
        "min" if is_numeric_type(col_type) => fold(f64::INFINITY, f64::min).map(numeric),
        "max" if is_numeric_type(col_type) => fold(f64::NEG_INFINITY, f64::max).map(numeric),
        _ => None,
    }
}

fn stat_calc_of<'a>(ctx: &'a DbRenderCtx<'_>, column_id: &str) -> &'a str {
    ctx.view
        .columns
        .iter()
        .find(|c| c.id == column_id)
        .and_then(|c| c.stat_calc_type.as_deref())
        .unwrap_or("none")
}

/// Paint one footer statistic row for `rows` (the whole table or one group `group_key`) at `y`
/// and return its height.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_calc_footer(
    ctx: &DbRenderCtx<'_>,
    cols: &[ResolvedTableCol<'_>],
    ordered_col_indices: &[usize],
    rows: &[DatabaseRow],
    group_key: &str,
    start_x: f32,
    y: f32,
    prims: &mut Vec<DatabasePrim>,
    authoring_hits: &mut Vec<DatabaseAuthoringHit>,
    popover_anchor: &mut Option<DatabasePopoverAnchor>,
) -> f32 {
    let open = ctx.ui_state.authoring.calc_menu.as_ref();
    let mut x = start_x;
    for &c_idx in ordered_col_indices {
        let col = &cols[c_idx];
        let rect = FlowRect::new(x, y, col.width, CALC_ROW_HEIGHT);
        x += col.width;
        let calc = stat_calc_of(ctx, &col.id);
        let is_open = open.is_some_and(|(c, g)| *c == col.id && g == group_key);
        if is_open {
            prims.push(DatabasePrim::Quad {
                rect,
                fill: Some(ctx.palette.hover),
                border: None,
                radius: 0.0,
                dashed: false,
            });
            *popover_anchor = Some(DatabasePopoverAnchor {
                rect,
                scrolls_x: true,
            });
        }
        let inner_w = (rect.w - 16.0).max(1.0);
        let label = STAT_CALC_TYPES
            .iter()
            .find(|(id, ..)| *id == calc)
            .map_or("", |(_, _, label, _)| *label);
        match compute_stat(calc, ctx.data, &col.id, rows) {
            Some(value) => {
                let value_style = InlineStyle::new(
                    FONT_SANS,
                    TYPOGRAPHY.font_xs_px + 1.0,
                    500.0,
                    ctx.palette.text_primary,
                );
                let (_, value_layout) =
                    ctx.truncate_text(&value, value_style, inner_w, CALC_ROW_HEIGHT);
                let value_w = value_layout.content_width().ceil();
                let value_x = rect.right() - 8.0 - value_w;
                prims.push(DatabasePrim::Text {
                    x: value_x,
                    y,
                    layout: value_layout,
                    clip: Some(FlowRect::new(rect.x + 8.0, y, inner_w, CALC_ROW_HEIGHT)),
                });
                let label_w = (value_x - rect.x - 14.0).max(0.0);
                if label_w > 12.0 {
                    prims.push(ctx.single_line_clipped(
                        &label.to_uppercase(),
                        InlineStyle::new(
                            FONT_SANS,
                            TYPOGRAPHY.font_xs_px - 1.0,
                            500.0,
                            ctx.palette.text_secondary,
                        ),
                        rect.x + 8.0,
                        y,
                        label_w,
                        CALC_ROW_HEIGHT,
                        InlineAlign::Right,
                    ));
                }
            }
            None if !ctx.mobile_readonly => prims.push(ctx.single_line_clipped(
                "Calculate",
                InlineStyle::new(
                    FONT_SANS,
                    TYPOGRAPHY.font_xs_px,
                    400.0,
                    ctx.palette.placeholder,
                ),
                rect.x + 8.0,
                y,
                inner_w,
                CALC_ROW_HEIGHT,
                InlineAlign::Right,
            )),
            None => {}
        }
        if !ctx.mobile_readonly {
            authoring_hits.push(DatabaseAuthoringHit {
                rect,
                kind: DatabaseAuthoringHitKind::View(DatabaseViewAction::OpenCalcMenu {
                    column_id: col.id.clone(),
                    group_key: group_key.to_string(),
                }),
                scrolls_x: true,
            });
        }
    }
    prims.push(DbRenderCtx::hairline(
        FlowRect::new(start_x, y + CALC_ROW_HEIGHT - 1.0, x - start_x, 1.0),
        ctx.inside_border(),
    ));
    CALC_ROW_HEIGHT
}

/// Statistics offered for the column of an open `Calculate` menu.
fn menu_items(ctx: &DbRenderCtx<'_>, column_id: &str) -> Vec<(&'static str, &'static str)> {
    let col_type = ctx
        .data
        .columns
        .iter()
        .find(|c| c.id == column_id)
        .map_or("title", |c| c.column_type.as_str());
    STAT_CALC_TYPES
        .iter()
        .filter(|(.., numeric)| !numeric || is_numeric_type(col_type))
        .map(|(id, label, ..)| (*id, *label))
        .collect()
}

pub(super) fn measure_calc_menu(ctx: &DbRenderCtx<'_>, column_id: &str) -> (f32, f32) {
    (
        200.0,
        menu_items(ctx, column_id).len() as f32 * MENU_ITEM_H + 8.0,
    )
}

/// Paint the open `Calculate` menu of `column_id` at `rect` (screen space).
pub(super) fn render_calc_menu_at(
    ctx: &DbRenderCtx<'_>,
    column_id: &str,
    rect: FlowRect,
    prims: &mut Vec<DatabasePrim>,
    hits: &mut Vec<DatabaseAuthoringHit>,
) {
    prims.push(DatabasePrim::Quad {
        rect,
        fill: Some(ctx.palette.panel),
        border: Some(ctx.palette.border),
        radius: 8.0,
        dashed: false,
    });
    let current = stat_calc_of(ctx, column_id);
    for (idx, (id, label)) in menu_items(ctx, column_id).into_iter().enumerate() {
        let item = FlowRect::new(
            rect.x + 4.0,
            rect.y + 4.0 + idx as f32 * MENU_ITEM_H,
            rect.w - 8.0,
            MENU_ITEM_H,
        );
        let selected = id == current;
        if selected {
            prims.push(DatabasePrim::Quad {
                rect: item,
                fill: Some(ctx.palette.hover),
                border: None,
                radius: 4.0,
                dashed: false,
            });
        }
        let ink = if selected {
            ctx.palette.brand
        } else {
            ctx.palette.text_primary
        };
        let style = InlineStyle::new(FONT_SANS, TYPOGRAPHY.font_xs_px + 1.0, 400.0, ink);
        prims.push(ctx.single_line_clipped(
            label,
            style.clone(),
            item.x + 8.0,
            item.y,
            item.w - 36.0,
            MENU_ITEM_H,
            InlineAlign::Left,
        ));
        if selected {
            prims.push(ctx.single_line_clipped(
                "✓",
                style,
                item.right() - 24.0,
                item.y,
                16.0,
                MENU_ITEM_H,
                InlineAlign::Center,
            ));
        }
        hits.push(DatabaseAuthoringHit {
            rect: item,
            kind: DatabaseAuthoringHitKind::View(DatabaseViewAction::SetCalc {
                column_id: column_id.to_string(),
                calc: id.to_string(),
            }),
            scrolls_x: false,
        });
    }
}

#[cfg(test)]
mod tests {
    use blocksuite_playground_doc::read::{DatabaseColumn, RichText};

    use super::*;

    #[test]
    fn compute_stat_covers_every_statistic_for_number_text_and_multi_select_columns() {
        let column = |id: &str, ty: &str| DatabaseColumn {
            id: id.to_string(),
            name: id.to_string(),
            column_type: ty.to_string(),
            data: serde_json::json!({}),
        };
        let row = |id: &str, title: &str| DatabaseRow {
            row_id: id.to_string(),
            title: RichText {
                plain: title.to_string(),
                delta: Vec::new(),
            },
            created_at: None,
        };
        let mut data = DatabaseData {
            columns: vec![
                column("n", "number"),
                column("t", "rich-text"),
                column("m", "multi-select"),
            ],
            rows: vec![
                row("r1", "A"),
                row("r2", ""),
                row("r3", "C"),
                row("r4", "D"),
            ],
            ..Default::default()
        };
        for (r, n, t, m) in [
            ("r1", Some(1.5), "x", vec!["a", "b"]),
            ("r2", Some(4.0), "", vec![]),
            ("r3", None, "y", vec!["c"]),
            ("r4", Some(-2.0), "z", vec![]),
        ] {
            if let Some(n) = n {
                data.cells
                    .insert((r.into(), "n".into()), DatabaseCellValue::Number(n));
            }
            data.cells
                .insert((r.into(), "t".into()), DatabaseCellValue::Text(t.into()));
            data.cells.insert(
                (r.into(), "m".into()),
                DatabaseCellValue::MultiSelect(m.into_iter().map(String::from).collect()),
            );
        }
        let rows = data.rows.clone();
        // (statistic, column, expected)
        let cases = [
            ("none", "n", None),
            ("count-all", "n", Some("4")),
            ("count-values", "n", Some("3")),
            ("count-empty", "n", Some("1")),
            ("percent-empty", "n", Some("25%")),
            ("percent-not-empty", "n", Some("75%")),
            ("sum", "n", Some("3.5")),
            ("avg", "n", Some("1.1667")),
            ("min", "n", Some("-2")),
            ("max", "n", Some("4")),
            ("count-values", "t", Some("3")),
            ("percent-not-empty", "t", Some("75%")),
            ("sum", "t", None),
            ("count-values", "m", Some("3")),
            ("count-empty", "m", Some("2")),
            ("count-empty", "title", Some("1")),
        ];
        for (calc, col, expected) in cases {
            let got = compute_stat(calc, &data, col, &rows).map(|s| {
                s.trim_start_matches('\u{2066}')
                    .trim_end_matches('\u{2069}')
                    .to_string()
            });
            assert_eq!(got.as_deref(), expected, "{calc} on {col}");
        }
        assert_eq!(
            compute_stat("percent-empty", &data, "n", &[]).as_deref(),
            Some("0%")
        );
    }
}
