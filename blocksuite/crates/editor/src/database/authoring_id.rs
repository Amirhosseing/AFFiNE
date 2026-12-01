use blocksuite_playground_doc::{read::DatabaseData, session::PageDocSession};

/// Generate a collision-free identifier scoped to `page.client_id()` and verified against all
/// existing column, option, view, and row identifiers in `data` (plus page blocks for `"row"`).
pub(super) fn fresh_database_id(
    page: &PageDocSession,
    data: &DatabaseData,
    prefix: &str,
) -> String {
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    for col in &data.columns {
        used.insert(col.id.clone());
        if let Some(opts) = col.data.get("options").and_then(|v| v.as_array()) {
            for opt in opts {
                if let Some(id) = opt.get("id").and_then(|v| v.as_str()) {
                    used.insert(id.to_string());
                }
            }
        }
    }
    for view in &data.views {
        used.insert(view.id.clone());
    }
    for row in &data.rows {
        used.insert(row.row_id.clone());
    }
    let snap = if prefix == "row" {
        page.read_page_snapshot().ok()
    } else {
        None
    };
    let client_id = page.client_id();
    let mut seq = page.revision().saturating_add(1);
    loop {
        let candidate = format!("{prefix}-{client_id:x}-{seq:x}");
        let exists_in_page = snap.as_ref().is_some_and(|s| s.block(&candidate).is_some());
        if !used.contains(&candidate) && !exists_in_page {
            return candidate;
        }
        seq = seq.wrapping_add(1);
    }
}
