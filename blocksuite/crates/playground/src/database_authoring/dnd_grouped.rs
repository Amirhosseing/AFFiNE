//! Grouped-view (`Kanban` & grouped `Table`) `manuallyCardSort` card/row commit and scalar drag
//! commit helpers (`ColumnResize`, `ProgressScrub`) for [`PlaygroundView`].

use blocksuite_editor::database;
use blocksuite_playground_doc::{
    read::{DatabaseData, DatabaseGroupBy, DatabaseGroupProperty, DatabaseRow, DatabaseViewMode},
    schema::DatabaseCellSpec,
    session::DatabaseRowGroupUpdate,
};
use ui::Context;

use crate::PlaygroundView;

impl PlaygroundView {
    pub(super) fn commit_grouped_database_row_move(
        &mut self,
        block_id: &str,
        row_id: &str,
        origin_bucket_key: &str,
        target_bucket_key: &str,
        target_before_row_id: Option<&str>,
        now_ms: u64,
    ) -> (Option<Vec<u8>>, bool) {
        let Some(db_data) = self.database_snapshot_data(block_id) else {
            return (None, false);
        };
        let Some((view_id, group_by, buckets)) = self.resolve_grouped_buckets(block_id, &db_data)
        else {
            return (None, false);
        };
        let ordered_group_keys: Vec<String> = buckets.iter().map(|b| b.key.clone()).collect();
        let current_target_row_ids: Vec<String> = buckets
            .iter()
            .find(|b| b.key == target_bucket_key)
            .map(|b| b.rows.iter().map(|r| r.row_id.clone()).collect())
            .unwrap_or_default();
        let next_target_row_ids: Vec<String> =
            if target_bucket_key == origin_bucket_key && target_before_row_id == Some(row_id) {
                current_target_row_ids.clone()
            } else {
                let mut rem: Vec<String> = current_target_row_ids
                    .iter()
                    .filter(|id| id.as_str() != row_id)
                    .cloned()
                    .collect();
                match target_before_row_id {
                    Some(tid) => {
                        if let Some(pos) = rem.iter().position(|id| id == tid) {
                            rem.insert(pos, row_id.to_string());
                        } else {
                            return (None, false);
                        }
                    }
                    None => rem.push(row_id.to_string()),
                }
                rem
            };
        let group_update = if target_bucket_key != origin_bucket_key {
            let is_multi_select = db_data
                .columns
                .iter()
                .find(|c| c.id == group_by.column_id)
                .is_some_and(|c| c.column_type == "multi-select");
            if is_multi_select {
                DatabaseRowGroupUpdate::MoveMultiSelect {
                    column_id: group_by.column_id.clone(),
                    remove: (origin_bucket_key != "Ungroups")
                        .then(|| origin_bucket_key.to_string()),
                    add: (target_bucket_key != "Ungroups").then(|| target_bucket_key.to_string()),
                }
            } else {
                let seed = if target_bucket_key == "Ungroups" {
                    Some(DatabaseCellSpec::Null)
                } else {
                    buckets
                        .iter()
                        .find(|b| b.key == target_bucket_key)
                        .and_then(|b| b.seed_value.clone())
                };
                match seed {
                    Some(value) => DatabaseRowGroupUpdate::SetCell {
                        column_id: group_by.column_id.clone(),
                        value,
                    },
                    None => DatabaseRowGroupUpdate::None,
                }
            }
        } else {
            DatabaseRowGroupUpdate::None
        };
        let before_sv = self.page().and_then(|p| p.encode_state_vector_v1().ok());
        let mutated = if let Ok(page) = self.page_mut() {
            let _ = page.stop_capturing();
            let ok = page
                .move_database_grouped_card(
                    block_id,
                    &view_id,
                    row_id,
                    &ordered_group_keys,
                    Some(origin_bucket_key),
                    target_bucket_key,
                    &current_target_row_ids,
                    &next_target_row_ids,
                    group_update,
                    now_ms,
                )
                .ok()
                .flatten()
                .is_some();
            let _ = page.stop_capturing();
            ok
        } else {
            false
        };
        (before_sv, mutated)
    }

    fn resolve_grouped_buckets(
        &self,
        block_id: &str,
        db_data: &DatabaseData,
    ) -> Option<(String, DatabaseGroupBy, Vec<database::DatabaseGroupBucket>)> {
        let ui_state = self.flow.database_state.state_for(block_id);
        let view = ui_state
            .active_view_id
            .as_deref()
            .and_then(|id| db_data.views.iter().find(|v| v.id == id))
            .or_else(|| db_data.views.first())?;
        let fallback_group = (view.mode == DatabaseViewMode::Kanban)
            .then(|| {
                db_data
                    .columns
                    .iter()
                    .find(|c| {
                        matches!(
                            c.column_type.as_str(),
                            "select" | "multi-select" | "checkbox"
                        )
                    })
                    .map(|c| DatabaseGroupBy {
                        kind: "groupBy".to_string(),
                        column_id: c.id.clone(),
                        name: c.column_type.clone(),
                        sort: None,
                        hide_empty: None,
                    })
            })
            .flatten();
        let group_by = view.group_by.clone().or(fallback_group)?;
        let filtered: Vec<DatabaseRow> = db_data
            .rows
            .iter()
            .filter(|row| {
                view.filter.as_ref().is_none_or(|f| {
                    database::eval_database_filter_with_titles(f, db_data, row, &self.page_titles)
                })
            })
            .cloned()
            .collect();
        let ordered = database::sort_database_rows_with_titles(
            &filtered,
            view.sort.as_ref(),
            db_data,
            &self.page_titles,
        );
        let has_sort = !database::parse_sort_rules(view.sort.as_ref()).is_empty();
        let sort_stripped: Vec<DatabaseGroupProperty>;
        let props = if has_sort {
            sort_stripped = view
                .group_properties
                .iter()
                .map(|gp| DatabaseGroupProperty {
                    key: gp.key.clone(),
                    hide: gp.hide,
                    manually_card_sort: Vec::new(),
                })
                .collect();
            sort_stripped.as_slice()
        } else {
            view.group_properties.as_slice()
        };
        let offset_at = self.utc_offset_resolver();
        let buckets = database::group_database_rows_with_titles(
            &ordered,
            &group_by,
            props,
            db_data,
            self.flow.database_state.clock_ms,
            &offset_at,
            &self.page_titles,
        );
        Some((view.id.clone(), group_by, buckets))
    }

    pub(super) fn commit_column_resize_drag(
        &mut self,
        block_id: String,
        column_id: String,
        now_ms: u64,
        cx: &mut Context<Self>,
    ) -> bool {
        let preview = self
            .flow
            .database_state
            .state_for(&block_id)
            .authoring
            .column_resize
            .map(|r| r.preview_width_px as f32);
        let Some(width_px) = preview else {
            return true;
        };
        let Some(db_data) = self.database_snapshot_data(&block_id) else {
            return true;
        };
        let before_sv = self.page().and_then(|p| p.encode_state_vector_v1().ok());
        let mutated = {
            let Some(page) = self
                .page_id
                .as_deref()
                .and_then(|id| self.state.workspace.page_mut(id))
            else {
                return true;
            };
            let _ = page.stop_capturing();
            let res = database::commit_column_resize(
                page,
                &mut self.flow.database_state,
                &block_id,
                &db_data,
                &column_id,
                width_px,
                now_ms,
            )
            .unwrap_or(false);
            let _ = page.stop_capturing();
            res
        };
        if mutated {
            self.sync_after_database_mutation(before_sv, cx);
        } else {
            self.env_rev += 1;
            cx.notify();
        }
        true
    }

    pub(super) fn commit_progress_scrub_drag(
        &mut self,
        block_id: String,
        now_ms: u64,
        cx: &mut Context<Self>,
    ) -> bool {
        let preview = self
            .flow
            .database_state
            .authoring_mut(&block_id)
            .progress_preview
            .take();
        if let Some(p) = preview {
            let before_sv = self.page().and_then(|pg| pg.encode_state_vector_v1().ok());
            let mutated = if let Ok(page) = self.page_mut() {
                let _ = page.stop_capturing();
                let ok = page
                    .set_database_cell_value(
                        &block_id,
                        &p.row_id,
                        &p.column_id,
                        DatabaseCellSpec::Integer(p.value),
                        now_ms,
                    )
                    .ok()
                    .flatten()
                    .is_some();
                let _ = page.stop_capturing();
                ok
            } else {
                false
            };
            if mutated {
                self.sync_after_database_mutation(before_sv, cx);
            } else {
                self.env_rev += 1;
                cx.notify();
            }
        }
        true
    }
}
