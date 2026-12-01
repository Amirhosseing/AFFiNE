//! Calendar view authoring helpers for `affine:database`:
//! create a new row pre-populated with a day cell's local midnight timestamp, and reschedule
//! single-day or multi-day events across days while preserving duration.

use blocksuite_playground_doc::{
    DocResult,
    read::{DatabaseCellValue, DatabaseData, DatabaseView},
    schema::DatabaseCellSpec,
    session::PageDocSession,
};

use crate::block_flow::{FlowRect, FormFactor, civil_from_days};

use super::{
    CalendarEntry, DatabaseAuthoringHit, DatabaseAuthoringHitKind, DatabaseUiState,
    local_day_index,
    render::{DatabasePrim, DbRenderCtx},
    resolve_rich_text_plain,
};

pub(super) fn collect_calendar_entries(
    ctx: &DbRenderCtx<'_>,
    start_col_id: &str,
    end_col_id: Option<&str>,
) -> Vec<CalendarEntry> {
    ctx.rows
        .iter()
        .filter_map(|row| {
            let start_at = ctx
                .data
                .cells
                .get(&(row.row_id.clone(), start_col_id.to_string()))
                .and_then(DatabaseCellValue::as_i64)?;
            let end_at = end_col_id.and_then(|eid| {
                ctx.data
                    .cells
                    .get(&(row.row_id.clone(), eid.to_string()))
                    .and_then(DatabaseCellValue::as_i64)
                    .filter(|&e| e >= start_at)
            });
            let color = ctx
                .data
                .columns
                .iter()
                .find(|c| c.column_type == "select")
                .and_then(|c| {
                    let val = ctx
                        .data
                        .cells
                        .get(&(row.row_id.clone(), c.id.clone()))
                        .and_then(DatabaseCellValue::as_str)?;
                    c.select_options()
                        .into_iter()
                        .find(|o| o.id == val || o.value == val)
                        .map(|o| o.color)
                });
            let resolved_title = resolve_rich_text_plain(&row.title, ctx.page_titles);
            Some(CalendarEntry {
                id: format!("database:{}", row.row_id),
                row_id: row.row_id.clone(),
                title: if resolved_title.trim().is_empty() {
                    "Untitled".to_string()
                } else {
                    resolved_title
                },
                color,
                start_at_ms: start_at,
                end_at_ms: end_at,
                badges: Vec::new(),
            })
        })
        .collect()
}

/// Single authoritative resolver for a Calendar view's displayed `(year, month 1..=12)`,
/// shared by `render_calendar_view`, `layout_database_block`, and `PlaygroundView`.
pub fn resolve_calendar_display_month(
    view: &DatabaseView,
    data: &DatabaseData,
    ordered_rows: &[blocksuite_playground_doc::read::DatabaseRow],
    ui_state: &DatabaseUiState,
    form_factor: FormFactor,
    now_ms: i64,
    offset_at_ms: &dyn Fn(i64) -> i32,
) -> (i32, u32) {
    if let Some(month) = ui_state.calendar_month {
        return month;
    }
    let today_day = local_day_index(now_ms, offset_at_ms);
    let (today_y, today_m, _) = civil_from_days(today_day);
    if form_factor == FormFactor::Phone {
        return (today_y as i32, today_m);
    }
    let (start_col_id, _) = resolve_calendar_date_columns(view, data);
    if let Some(col_id) = start_col_id
        && let Some(first_ts) = ordered_rows.iter().find_map(|row| {
            data.cells
                .get(&(row.row_id.clone(), col_id.to_string()))
                .and_then(DatabaseCellValue::as_i64)
        })
    {
        let d = local_day_index(first_ts, offset_at_ms);
        let (ey, em, _) = civil_from_days(d);
        return (ey as i32, em);
    }
    (today_y as i32, today_m)
}

/// Render the desktop writable Calendar day-cell `+` button (shown visually on active/selected/today
/// day cells rather than cluttering all 35 cells) and drop-target hit regions.
pub(super) fn render_calendar_day_controls(
    ctx: &DbRenderCtx<'_>,
    cell_rect: FlowRect,
    day_index: i64,
    show_plus: bool,
    prims: &mut Vec<DatabasePrim>,
    authoring_hits: &mut Vec<DatabaseAuthoringHit>,
) {
    if ctx.mobile_readonly {
        return;
    }
    let plus_x = if ctx.direction.is_rtl() {
        cell_rect.right() - 22.0
    } else {
        cell_rect.x + 4.0
    };
    let plus_rect = FlowRect::new(plus_x, cell_rect.y + 3.0, 18.0, 18.0);
    if show_plus {
        prims.push(DatabasePrim::Quad {
            rect: plus_rect,
            fill: Some(ctx.palette.brand.opacity(0.12)),
            border: None,
            radius: 4.0,
            dashed: false,
        });
        prims.push(DatabasePrim::Icon {
            rect: FlowRect::new(plus_rect.x + 3.0, plus_rect.y + 3.0, 12.0, 12.0),
            icon: crate::theme::IconPaint::from_def(&ui_tokens::icons::PLUS),
            color: ctx.palette.brand,
        });
        authoring_hits.push(DatabaseAuthoringHit {
            rect: plus_rect,
            kind: DatabaseAuthoringHitKind::CalendarAddRowOnDay { day_index },
            scrolls_x: false,
        });
    }
    authoring_hits.push(DatabaseAuthoringHit {
        rect: cell_rect,
        kind: DatabaseAuthoringHitKind::CalendarDayDropTarget { day_index },
        scrolls_x: false,
    });
}

/// Compute local midnight UTC epoch milliseconds for civil `day_index` using `offset_at_ms`.
pub fn day_index_to_local_midnight_ms(day_index: i64, offset_at_ms: &dyn Fn(i64) -> i32) -> i64 {
    local_wall_ms_to_utc_ms(day_index.saturating_mul(86_400_000), offset_at_ms)
}

/// Convert local wall-clock epoch milliseconds (`day_index * 86_400_000 + time of day`) to a UTC
/// timestamp under `offset_at_ms`. A wall time that a spring-forward gap skips moves forward by
/// the gap, and a wall time that a fall-back overlap repeats resolves to its first occurrence.
pub(super) fn local_wall_ms_to_utc_ms(local_ms: i64, offset_at_ms: &dyn Fn(i64) -> i32) -> i64 {
    let with_offset_at = |utc_ms: i64| {
        local_ms.saturating_sub(i64::from(offset_at_ms(utc_ms)).saturating_mul(60_000))
    };
    let before = with_offset_at(local_ms.saturating_sub(86_400_000));
    let after = with_offset_at(local_ms.saturating_add(86_400_000));
    match (
        with_offset_at(before) == before,
        with_offset_at(after) == after,
    ) {
        (true, true) => before.min(after),
        (true, false) => before,
        (false, true) => after,
        (false, false) => before.max(after),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_calendar_event_chip(
    ctx: &DbRenderCtx<'_>,
    rect: FlowRect,
    entry: &super::CalendarEntry,
    chip_tint_alpha: f32,
    radius: f32,
    draw_stripe: bool,
    text_pad_x: f32,
    drag_start_day: Option<i64>,
    hide_active_chip: &mut Option<(&str, Option<i64>)>,
    prims: &mut Vec<DatabasePrim>,
    hits: &mut Vec<super::DatabaseHitTarget>,
    authoring_hits: &mut Vec<DatabaseAuthoringHit>,
) {
    let accent = entry.color.as_deref().map_or(ctx.palette.brand, |c| {
        super::resolve_tag_accent(c, ctx.theme)
    });
    prims.push(DatabasePrim::Quad {
        rect,
        fill: Some(accent.opacity(chip_tint_alpha)),
        border: None,
        radius,
        dashed: false,
    });
    if draw_stripe {
        let bar_x = if ctx.direction.is_rtl() {
            rect.right() - 3.0
        } else {
            rect.x
        };
        prims.push(DatabasePrim::Quad {
            rect: FlowRect::new(bar_x, rect.y + 2.0, 3.0, rect.h - 4.0),
            fill: Some(accent),
            border: None,
            radius: 1.5,
            dashed: false,
        });
    }
    let align = if ctx.direction.is_rtl() {
        crate::block_flow::InlineAlign::Right
    } else {
        crate::block_flow::InlineAlign::Left
    };
    let should_hide_title = hide_active_chip.is_some_and(|(active_row, active_day)| {
        active_row == entry.row_id
            && drag_start_day.is_some()
            && active_day.is_none_or(|d| Some(d) == drag_start_day)
    });
    if should_hide_title {
        *hide_active_chip = None;
    } else {
        prims.push(ctx.single_line_clipped(
            &entry.title,
            crate::block_flow::InlineStyle::new(
                crate::theme::FONT_SANS,
                crate::theme::TYPOGRAPHY.font_xs_px,
                500.0,
                ctx.palette.text_primary,
            ),
            rect.x + text_pad_x,
            rect.y,
            (rect.w - text_pad_x - 4.0).max(1.0),
            rect.h,
            align,
        ));
    }
    if ctx.mobile_readonly {
        hits.push(super::DatabaseHitTarget {
            rect,
            kind: super::DatabaseHitKind::OpenRecord {
                row_id: entry.row_id.clone(),
            },
            scrolls_x: false,
        });
    } else if let Some(day_index) = drag_start_day {
        authoring_hits.push(DatabaseAuthoringHit {
            rect,
            kind: DatabaseAuthoringHitKind::CalendarDragEventStart {
                row_id: entry.row_id.clone(),
                day_index,
            },
            scrolls_x: false,
        });
    }
}

/// Resolve `(start_column_id, end_column_id)` for a Calendar view.
pub fn resolve_calendar_date_columns<'a>(
    view: &'a DatabaseView,
    data: &'a DatabaseData,
) -> (Option<&'a str>, Option<&'a str>) {
    let start_col = view
        .date
        .as_ref()
        .and_then(|d| d.start_column_id.as_deref())
        .filter(|id| {
            data.columns
                .iter()
                .any(|c| c.id == *id && c.column_type == "date")
        });
    let end_col = view
        .date
        .as_ref()
        .and_then(|d| d.end_column_id.as_deref())
        .filter(|id| {
            data.columns
                .iter()
                .any(|c| c.id == *id && c.column_type == "date")
        });
    (start_col, end_col)
}

/// Create a new database row on Calendar `day_index` with its mapped `start_column_id`
/// pre-populated to that day's local midnight timestamp in one tracked undo step.
#[allow(clippy::too_many_arguments)]
pub fn create_calendar_row_on_day(
    page: &mut PageDocSession,
    block_id: &str,
    view: &DatabaseView,
    data: &DatabaseData,
    row_id: &str,
    title: &str,
    day_index: i64,
    offset_at_ms: &dyn Fn(i64) -> i32,
    now_ms: u64,
) -> DocResult<bool> {
    let (Some(start_col), _) = resolve_calendar_date_columns(view, data) else {
        return Ok(false);
    };
    let ts_ms = day_index_to_local_midnight_ms(day_index, offset_at_ms);
    let commit = page.add_database_row_capturing_with_cells(
        block_id,
        row_id,
        title,
        vec![(start_col.to_string(), DatabaseCellSpec::Integer(ts_ms))],
        now_ms,
    )?;
    Ok(commit.is_some())
}

/// Reschedule a Calendar row to `target_day_index`, preserving any multi-day `end_column_id`
/// duration in one tracked undo step.
#[allow(clippy::too_many_arguments)]
pub fn reschedule_calendar_row_to_day(
    page: &mut PageDocSession,
    block_id: &str,
    view: &DatabaseView,
    data: &DatabaseData,
    row_id: &str,
    target_day_index: i64,
    offset_at_ms: &dyn Fn(i64) -> i32,
    now_ms: u64,
) -> DocResult<bool> {
    let (Some(start_col), end_col) = resolve_calendar_date_columns(view, data) else {
        return Ok(false);
    };
    let old_start_ms = data
        .cells
        .get(&(row_id.to_string(), start_col.to_string()))
        .and_then(DatabaseCellValue::as_i64);
    let new_start_ms = day_index_to_local_midnight_ms(target_day_index, offset_at_ms);
    let new_end_ms = end_col.and_then(|eid| {
        let old_end = data
            .cells
            .get(&(row_id.to_string(), eid.to_string()))
            .and_then(DatabaseCellValue::as_i64)?;
        let old_start = old_start_ms?;
        let old_start_day = local_day_index(old_start, offset_at_ms);
        let old_end_day = local_day_index(old_end, offset_at_ms);
        let span_days = (old_end_day - old_start_day).max(0);
        Some(day_index_to_local_midnight_ms(
            target_day_index + span_days,
            offset_at_ms,
        ))
    });
    let commit = page.reschedule_database_calendar_row(
        block_id,
        row_id,
        start_col,
        end_col,
        new_start_ms,
        new_end_ms,
        now_ms,
    )?;
    Ok(commit.is_some())
}

const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Format Calendar toolbar month title matching `calendar/pc/view.ts` (`month: 'long', year: 'numeric'`).
pub(crate) fn format_calendar_month_title(year: i32, month: u32) -> String {
    let idx = month.saturating_sub(1).min(11) as usize;
    format!("{} {year}", MONTH_NAMES[idx])
}

#[cfg(test)]
mod tests {
    use super::{
        day_index_to_local_midnight_ms, format_calendar_month_title, local_day_index,
        local_wall_ms_to_utc_ms,
    };

    #[test]
    fn day_index_to_local_midnight_preserves_day_across_sydney_dst_transitions() {
        // Australia/Sydney 2026-2027: AEDT (+660) from 2026-10-03T16:00Z until 2027-04-03T16:00Z,
        // AEST (+600) outside that window.
        let sydney = |utc_ms: i64| {
            if (1_791_043_200_000..1_806_768_000_000).contains(&utc_ms) {
                660
            } else {
                600
            }
        };
        let hour = 3_600_000_i64;
        // (civil day index, expected local midnight UTC ms)
        // 20729 = 2026-10-03 (AEST), 20730 = 2026-10-04 (spring-forward day), 20731 = 2026-10-05 (AEDT),
        // 20912 = 2027-04-04 (fall-back day).
        let cases = [
            (20_729_i64, 20_729 * 86_400_000 - 10 * hour),
            (20_730_i64, 20_730 * 86_400_000 - 10 * hour),
            (20_731_i64, 20_731 * 86_400_000 - 11 * hour),
            (20_912_i64, 20_912 * 86_400_000 - 11 * hour),
        ];
        for (day, want_utc) in cases {
            let utc = day_index_to_local_midnight_ms(day, &sydney);
            assert_eq!(utc, want_utc, "day={day}");
            assert_eq!(
                local_day_index(utc, &sydney),
                day,
                "local midnight must round-trip to civil day {day}"
            );
        }
    }

    #[test]
    fn local_wall_time_resolves_new_york_dst_gap_forward_and_overlap_to_first_occurrence() {
        // America/New_York 2026: EDT (-240) from 2026-03-08T07:00Z until 2026-11-01T06:00Z.
        let ny = |utc_ms: i64| {
            if (1_772_953_200_000..1_793_512_800_000).contains(&utc_ms) {
                -240
            } else {
                -300
            }
        };
        let hour = 3_600_000_i64;
        let (mar8, nov1) = (20_520 * 86_400_000_i64, 20_758 * 86_400_000_i64);
        // (local wall time, expected UTC)
        let cases = [
            (mar8 + hour, mar8 + 6 * hour), // 01:00 EST before the gap
            (mar8 + 2 * hour + hour / 2, mar8 + 7 * hour + hour / 2), // 02:30 skipped -> 03:30 EDT
            (mar8 + 9 * hour + hour / 2, mar8 + 13 * hour + hour / 2), // 09:30 EDT
            (nov1 + hour + hour / 2, nov1 + 5 * hour + hour / 2), // 01:30 repeated -> first (EDT)
            (nov1 + 9 * hour + hour / 2, nov1 + 14 * hour + hour / 2), // 09:30 EST
        ];
        for (local, want) in cases {
            assert_eq!(local_wall_ms_to_utc_ms(local, &ny), want, "local={local}");
        }
    }

    #[test]
    fn calendar_month_title_uses_natural_english_month_names() {
        for (year, month, expected) in [
            (2026, 1, "January 2026"),
            (2026, 3, "March 2026"),
            (2026, 9, "September 2026"),
            (2026, 12, "December 2026"),
        ] {
            assert_eq!(format_calendar_month_title(year, month), expected);
        }
    }
}
