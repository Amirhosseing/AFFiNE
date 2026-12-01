//! Sort and GroupBy screen-space popover panel renderers for `affine:database`.

use blocksuite_playground_doc::read::{DatabaseColumn, DatabaseView, DatabaseViewMode};

use crate::{
    block_flow::{FlowRect, InlineAlign, InlineStyle},
    theme::{FONT_SANS, TYPOGRAPHY},
};

use super::{
    ActiveToolbarPanel, DatabaseAuthoringHit, DatabaseAuthoringHitKind, DatabasePrim, DbRenderCtx,
    parse_sort_rules,
};

pub(super) fn column_name_for<'a>(view_cols: &'a [DatabaseColumn], col_id: &'a str) -> &'a str {
    if col_id == "title" {
        return view_cols
            .iter()
            .find(|c| c.id == "title" || c.column_type == "title")
            .map_or("Title", |c| c.name.as_str());
    }
    view_cols
        .iter()
        .find(|c| c.id == col_id)
        .map_or(col_id, |c| c.name.as_str())
}

pub(super) fn toolbar_buttons<'a>(
    ctx: &DbRenderCtx<'a>,
    view: &DatabaseView,
    filter_count: usize,
    sort_count: usize,
) -> Vec<(ActiveToolbarPanel, String, bool, DatabaseAuthoringHitKind)> {
    let filter_label = if filter_count == 0 {
        "Filter".to_string()
    } else {
        format!("Filter ({filter_count})")
    };
    let sort_label = if sort_count == 0 {
        "Sort".to_string()
    } else {
        format!("Sort ({sort_count})")
    };
    let group_label = match &view.group_by {
        Some(gb) => format!(
            "Group: {}",
            column_name_for(&ctx.data.columns, &gb.column_id)
        ),
        None => "Group by".to_string(),
    };
    let mut out = vec![(
        ActiveToolbarPanel::Filter,
        filter_label,
        filter_count > 0,
        DatabaseAuthoringHitKind::ToolbarToggleFilter,
    )];
    if view.mode != DatabaseViewMode::Calendar {
        out.push((
            ActiveToolbarPanel::Sort,
            sort_label,
            sort_count > 0,
            DatabaseAuthoringHitKind::ToolbarToggleSort,
        ));
    }
    out.push((
        ActiveToolbarPanel::GroupBy,
        group_label,
        view.group_by.is_some(),
        DatabaseAuthoringHitKind::ToolbarToggleGroupBy,
    ));
    out
}

pub(super) fn render_sort_panel_at(
    ctx: &DbRenderCtx<'_>,
    view: &DatabaseView,
    panel_rect: FlowRect,
    prims: &mut Vec<DatabasePrim>,
    hits: &mut Vec<DatabaseAuthoringHit>,
) {
    let sort_rules = parse_sort_rules(view.sort.as_ref());
    prims.push(DatabasePrim::Quad {
        rect: panel_rect,
        fill: Some(ctx.palette.background),
        border: Some(ctx.palette.border),
        radius: 8.0,
        dashed: false,
    });
    let mut py = panel_rect.y + 8.0;
    prims.push(ctx.single_line_clipped(
        "Sort by column",
        InlineStyle::new(
            FONT_SANS,
            TYPOGRAPHY.font_xs_px,
            600.0,
            ctx.palette.text_secondary,
        ),
        panel_rect.x + 10.0,
        py,
        panel_rect.w - 20.0,
        18.0,
        InlineAlign::Left,
    ));
    py += 22.0;

    for col in ctx.data.columns.iter().take(8) {
        let active = sort_rules.iter().find(|r| r.column_id == col.id);
        let row_rect = FlowRect::new(panel_rect.x + 6.0, py, panel_rect.w - 12.0, 24.0);
        if active.is_some() {
            prims.push(DatabasePrim::Quad {
                rect: row_rect,
                fill: Some(ctx.palette.brand.opacity(0.1)),
                border: None,
                radius: 4.0,
                dashed: false,
            });
        }
        let suffix = match active {
            Some(r) if r.desc => " ↓",
            Some(_) => " ↑",
            None => "",
        };
        prims.push(ctx.single_line_clipped(
            &format!("{}{suffix}", col.name),
            InlineStyle::new(
                FONT_SANS,
                TYPOGRAPHY.font_xs_px,
                if active.is_some() { 600.0 } else { 400.0 },
                if active.is_some() {
                    ctx.palette.brand
                } else {
                    ctx.palette.text_primary
                },
            ),
            row_rect.x + 8.0,
            row_rect.y,
            row_rect.w - 16.0,
            row_rect.h,
            InlineAlign::Left,
        ));
        hits.push(DatabaseAuthoringHit {
            rect: row_rect,
            kind: DatabaseAuthoringHitKind::ToolbarAddOrFlipSort {
                column_id: col.id.clone(),
            },
            scrolls_x: false,
        });
        py += 26.0;
    }
}

pub(super) fn render_group_by_panel_at(
    ctx: &DbRenderCtx<'_>,
    view: &DatabaseView,
    panel_rect: FlowRect,
    prims: &mut Vec<DatabasePrim>,
    hits: &mut Vec<DatabaseAuthoringHit>,
) {
    let cur_gb = view.group_by.as_ref().map(|g| g.column_id.as_str());
    prims.push(DatabasePrim::Quad {
        rect: panel_rect,
        fill: Some(ctx.palette.background),
        border: Some(ctx.palette.border),
        radius: 8.0,
        dashed: false,
    });
    let mut py = panel_rect.y + 8.0;
    prims.push(ctx.single_line_clipped(
        "Group by",
        InlineStyle::new(
            FONT_SANS,
            TYPOGRAPHY.font_xs_px,
            600.0,
            ctx.palette.text_secondary,
        ),
        panel_rect.x + 10.0,
        py,
        panel_rect.w - 20.0,
        18.0,
        InlineAlign::Left,
    ));
    py += 22.0;

    let none_rect = FlowRect::new(panel_rect.x + 6.0, py, panel_rect.w - 12.0, 24.0);
    if cur_gb.is_none() {
        prims.push(DatabasePrim::Quad {
            rect: none_rect,
            fill: Some(ctx.palette.brand.opacity(0.1)),
            border: None,
            radius: 4.0,
            dashed: false,
        });
    }
    prims.push(ctx.single_line_clipped(
        "None",
        InlineStyle::new(
            FONT_SANS,
            TYPOGRAPHY.font_xs_px,
            if cur_gb.is_none() { 600.0 } else { 400.0 },
            if cur_gb.is_none() {
                ctx.palette.brand
            } else {
                ctx.palette.text_primary
            },
        ),
        none_rect.x + 8.0,
        none_rect.y,
        none_rect.w - 16.0,
        none_rect.h,
        InlineAlign::Left,
    ));
    hits.push(DatabaseAuthoringHit {
        rect: none_rect,
        kind: DatabaseAuthoringHitKind::ToolbarSetGroupBy { column_id: None },
        scrolls_x: false,
    });
    py += 26.0;

    for col in ctx.data.columns.iter().take(8) {
        let active = cur_gb == Some(col.id.as_str());
        let row_rect = FlowRect::new(panel_rect.x + 6.0, py, panel_rect.w - 12.0, 24.0);
        if active {
            prims.push(DatabasePrim::Quad {
                rect: row_rect,
                fill: Some(ctx.palette.brand.opacity(0.1)),
                border: None,
                radius: 4.0,
                dashed: false,
            });
        }
        prims.push(ctx.single_line_clipped(
            &col.name,
            InlineStyle::new(
                FONT_SANS,
                TYPOGRAPHY.font_xs_px,
                if active { 600.0 } else { 400.0 },
                if active {
                    ctx.palette.brand
                } else {
                    ctx.palette.text_primary
                },
            ),
            row_rect.x + 8.0,
            row_rect.y,
            row_rect.w - 16.0,
            row_rect.h,
            InlineAlign::Left,
        ));
        hits.push(DatabaseAuthoringHit {
            rect: row_rect,
            kind: DatabaseAuthoringHitKind::ToolbarSetGroupBy {
                column_id: Some(col.id.clone()),
            },
            scrolls_x: false,
        });
        py += 26.0;
    }
}
