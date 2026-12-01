use blocksuite_playground_doc::read::{DatabaseView, DatabaseViewMode};

pub(super) fn tab_label_for(view: &DatabaseView) -> &str {
    if view.name.is_empty() {
        match view.mode {
            DatabaseViewMode::Table => "Table View",
            DatabaseViewMode::Kanban => "Kanban View",
            DatabaseViewMode::Calendar => "Calendar View",
            DatabaseViewMode::Unknown(ref s) => s.as_str(),
        }
    } else {
        view.name.as_str()
    }
}

/// Partition desktop view tabs into `(visible_indices, overflow_indices)` within `avail_w`,
/// guaranteeing that `active_idx` always stays visible in natural order rather than hiding behind
/// an inactive index-0 tab.
pub(super) fn partition_desktop_view_tabs(
    tab_widths: &[f32],
    active_idx: usize,
    avail_w: f32,
    tab_gap: f32,
) -> (Vec<usize>, Vec<usize>) {
    if tab_widths.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let total_w: f32 =
        tab_widths.iter().sum::<f32>() + tab_widths.len().saturating_sub(1) as f32 * tab_gap;
    if total_w <= avail_w + 0.5 {
        return ((0..tab_widths.len()).collect(), Vec::new());
    }
    let active_idx = active_idx.min(tab_widths.len() - 1);
    let more_reserve = 68.0_f32 + tab_gap;
    let limit = (avail_w - more_reserve).max(tab_widths[active_idx]);
    let mut visible = Vec::with_capacity(tab_widths.len());
    let mut overflow = Vec::new();
    let mut used = tab_widths[active_idx];
    for (idx, &w) in tab_widths.iter().enumerate() {
        if idx == active_idx {
            visible.push(idx);
            continue;
        }
        let step = w + tab_gap;
        if used + step <= limit + 0.5 {
            used += step;
            visible.push(idx);
        } else {
            overflow.push(idx);
        }
    }
    (visible, overflow)
}
