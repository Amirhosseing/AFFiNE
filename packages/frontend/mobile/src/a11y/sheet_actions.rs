//! Semantic accessibility actions on the nodes of the open modal bottom sheet.

use affine_client::{BreadcrumbAction, ContextState, LocationChoice, Origin};

use crate::state::{MobileAppState, MobileRoute, MobileSheet};

pub(super) fn perform_sheet_a11y_action(
    state: &mut MobileAppState,
    node_id: &str,
    now_ms: f64,
) -> bool {
    match node_id {
        "app.sheet.dialog" => return true,
        "mobile.sheet.done_btn" => {
            if state.active_sheet == MobileSheet::ConfirmDeleteDoc {
                return false;
            }
            state.close_sheet(now_ms);
            return true;
        }
        _ => {}
    }

    match state.active_sheet {
        MobileSheet::WorkspaceSelector => {
            let Some(ws_id) = node_id.strip_prefix("mobile.sheet.ws.") else {
                return false;
            };
            let Some(idx) = state
                .workspace_store
                .iter()
                .position(|w| w.summary.id == ws_id)
            else {
                return false;
            };
            state.select_workspace(idx, now_ms);
            true
        }
        MobileSheet::LocationAndTrail => {
            if node_id == "mobile.sheet.use_trail_btn" {
                let cur_seq = state
                    .active_workspace()
                    .history
                    .current()
                    .map(|e| e.seq)
                    .unwrap_or(0);
                state.pick_location(cur_seq, Some(LocationChoice::UseTrail), now_ms);
                return true;
            }
            if let Some(rest) = node_id.strip_prefix("mobile.sheet.trail.") {
                let Ok(idx) = rest.parse::<usize>() else {
                    return false;
                };
                let derivation = state.derive_breadcrumb();
                let trail = if derivation.can_return_to_trail {
                    &derivation.recoverable_trail
                } else {
                    &derivation.trail
                };
                let Some(step) = trail.get(idx) else {
                    return false;
                };
                let is_cur = step.is_current;
                let seq = step.seq;
                if !is_cur {
                    state.click_breadcrumb(
                        &BreadcrumbAction::NavigateHistoryAnchor { anchor_seq: seq },
                        now_ms,
                    );
                }
                state.close_sheet(now_ms);
                return true;
            }
            if let Some(rest) = node_id.strip_prefix("mobile.sheet.loc.") {
                let Ok(idx) = rest.parse::<usize>() else {
                    return false;
                };
                let cur_seq = state
                    .active_workspace()
                    .history
                    .current()
                    .map(|e| e.seq)
                    .unwrap_or(0);
                let derivation = state.derive_breadcrumb();
                let Some(opt) = derivation.current_doc_locations.get(idx) else {
                    return false;
                };
                state.pick_location(
                    cur_seq,
                    Some(LocationChoice::Location(opt.location.clone())),
                    now_ms,
                );
                return true;
            }
            if let Some(rest) = node_id.strip_prefix("mobile.sheet.owner_loc.") {
                let Ok(idx) = rest.parse::<usize>() else {
                    return false;
                };
                let derivation = state.derive_breadcrumb();
                let ContextState::MultiLocation {
                    owner_seq, options, ..
                } = derivation.context
                else {
                    return false;
                };
                let Some(opt) = options.get(idx) else {
                    return false;
                };
                state.pick_location(
                    owner_seq,
                    Some(LocationChoice::Location(opt.location.clone())),
                    now_ms,
                );
                return true;
            }
            false
        }
        MobileSheet::Backlinks => {
            let Some(rest) = node_id.strip_prefix("mobile.sheet.backlink.") else {
                return false;
            };
            let Ok(idx) = rest.parse::<usize>() else {
                return false;
            };
            let doc_id = match &state.route {
                MobileRoute::Page(id) => id.clone(),
                _ => return false,
            };
            let bl = state.backlinks_for(&doc_id);
            let Some(item) = bl.items.get(idx) else {
                return false;
            };
            let src_id = item.source_doc_id.clone();
            let block_id = item.source_block_id.clone();
            state.close_sheet(now_ms);
            state.open_doc(
                &src_id,
                Origin::Backlink {
                    source_doc_id: doc_id,
                    block_id: Some(block_id),
                },
            );
            true
        }
        MobileSheet::DocActions => {
            let ws_id = state.active_workspace_id().to_string();
            let doc_id = match &state.route {
                MobileRoute::Page(id) => id.clone(),
                _ => return false,
            };
            match node_id {
                "mobile.sheet.doc_action.favorite" => {
                    let ok = state.toggle_favorite_scoped(&ws_id, &doc_id);
                    state.close_sheet(now_ms);
                    ok
                }
                "mobile.sheet.doc_action.location_trail" => {
                    state.open_sheet_from(
                        MobileSheet::LocationAndTrail,
                        Some("mobile.page.more_btn"),
                        now_ms,
                    );
                    true
                }
                "mobile.sheet.doc_action.trash" => {
                    state.move_doc_to_trash_scoped(&ws_id, &doc_id, now_ms)
                }
                _ => false,
            }
        }
        MobileSheet::ConfirmDeleteDoc => {
            if let Some(rest) = node_id.strip_prefix("app.sheet.delete_cancel.") {
                let Some((ws_id, doc_id)) = crate::decode_scoped_doc_target(rest) else {
                    return false;
                };
                if state
                    .pending_delete_target
                    .as_ref()
                    .is_some_and(|(w, d)| w == ws_id && d == doc_id)
                {
                    state.close_sheet(now_ms);
                    return true;
                }
                return false;
            }
            if let Some(rest) = node_id.strip_prefix("app.sheet.delete_confirm.") {
                let Some((ws_id, doc_id)) = crate::decode_scoped_doc_target(rest) else {
                    return false;
                };
                if state
                    .pending_delete_target
                    .as_ref()
                    .is_some_and(|(w, d)| w == ws_id && d == doc_id)
                {
                    return state.delete_doc_permanently_scoped(ws_id, doc_id, now_ms);
                }
                return false;
            }
            false
        }
        MobileSheet::WorkspaceDrawer => match node_id {
            "mobile.drawer.close_btn" => {
                state.close_sheet(now_ms);
                true
            }
            "mobile.drawer.switch_ws_btn" => {
                state.open_sheet_from(
                    MobileSheet::WorkspaceSelector,
                    Some("mobile.drawer.switch_ws_btn"),
                    now_ms,
                );
                true
            }
            "mobile.drawer.new_doc_btn" => {
                state.close_sheet(now_ms);
                state.create_doc(None, now_ms);
                true
            }
            _ => {
                let doc_id = node_id
                    .strip_prefix("mobile.drawer.fav.")
                    .or_else(|| node_id.strip_prefix("mobile.drawer.recent."))
                    .or_else(|| node_id.strip_prefix("mobile.drawer.doc."));
                let Some(doc_id) = doc_id else {
                    return false;
                };
                if state.doc_by_id(doc_id).is_none() {
                    return false;
                }
                state.open_document(doc_id, now_ms);
                true
            }
        },
        MobileSheet::None => false,
    }
}
