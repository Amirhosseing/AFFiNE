//! End-to-end tests of Kanban order and `+ Add Group`, the toolbar `Search`
//! across Table, Kanban, and Calendar, and the Table footer `Calculate` statistics.

use std::collections::BTreeSet;

use blocksuite_editor::block_flow::FlowRect;

use blocksuite_editor::database::{
    self, DatabaseAuthoringHitKind, DatabaseViewAction, compute_stat,
};
use blocksuite_playground_doc::{
    read::{BlockContent, DatabaseData},
    schema::DatabaseCellSpec,
    session::{DatabaseRowGroupUpdate, PageDocSession},
};
use ui::{CursorStyle, Modifiers};

use super::{
    tests_dnd_motion::{mouse_down, mouse_move, mouse_up},
    tests_view_controls::Fixture,
};
use crate::PlaygroundTheme;

fn lane_keys(f: &Fixture) -> Vec<String> {
    let db = f.db.clone();
    f.update(|v, _, _| {
        v.flow
            .database_authoring_hits(&db)
            .iter()
            .filter_map(|hit| match &hit.kind {
                DatabaseAuthoringHitKind::KanbanLaneDropTarget { bucket_key, .. } => {
                    Some(bucket_key.clone())
                }
                _ => None,
            })
            .collect()
    })
}

fn group_order(db: &DatabaseData) -> Vec<String> {
    let view = db
        .views
        .iter()
        .find(|v| v.id == "v-kanban")
        .expect("kanban view");
    view.group_properties
        .iter()
        .map(|gp| gp.key.clone())
        .collect()
}

fn option_names(db: &DatabaseData) -> Vec<String> {
    let column = db.columns.iter().find(|c| c.id == "col-status").unwrap();
    column
        .select_options()
        .into_iter()
        .map(|o| o.value)
        .collect()
}

/// Rows the active view shows, read from the title cells, cards, or calendar events it lays out.
fn shown_rows(f: &Fixture) -> BTreeSet<String> {
    let db = f.db.clone();
    f.update(|v, _, _| {
        v.flow
            .database_authoring_hits(&db)
            .iter()
            .filter_map(|h| match &h.kind {
                DatabaseAuthoringHitKind::EditCell {
                    row_id, col_type, ..
                } if col_type == "title" => Some(row_id.clone()),
                DatabaseAuthoringHitKind::KanbanCardDragRegion { row_id, .. }
                | DatabaseAuthoringHitKind::CalendarDragEventStart { row_id, .. } => {
                    Some(row_id.clone())
                }
                _ => None,
            })
            .collect()
    })
}

/// `compute_stat` without the `LRI … PDI` isolate around formatted numbers.
fn stat(calc: &str, db: &DatabaseData, col: &str) -> Option<String> {
    compute_stat(calc, db, col, &db.rows).map(|s| {
        s.trim_matches(|c| c == '\u{2066}' || c == '\u{2069}')
            .to_string()
    })
}

fn rows(ids: &[&str]) -> BTreeSet<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

#[test]
fn add_group_creates_a_lane_with_reopen_and_undo() {
    let f = Fixture::open(PlaygroundTheme::Light);
    f.switch_view("v-kanban");
    assert_eq!(
        lane_keys(&f),
        ["Ungroups", "opt-todo", "opt-doing", "opt-done"]
    );

    let db = f.db.clone();
    f.update(|v, _, cx| {
        let max_x = v
            .flow_layout()
            .unwrap()
            .block(&db)
            .unwrap()
            .body
            .code_scroll
            .unwrap()
            .max_x;
        v.scroll_database_x(&db, max_x, cx);
    });
    f.view_action(DatabaseViewAction::OpenAddGroup);
    f.type_text("QA Review");
    f.key("enter", Modifiers::default());
    assert_eq!(
        option_names(&f.db()),
        ["Todo", "Doing", "Done", "QA Review"]
    );
    assert_eq!(lane_keys(&f).len(), 5);
    assert_eq!(
        option_names(&f.reopened_db()).last().map(String::as_str),
        Some("QA Review")
    );
    f.undo();
    assert_eq!(option_names(&f.db()), ["Todo", "Doing", "Done"]);
    assert_eq!(lane_keys(&f).len(), 4);
}

#[test]
fn kanban_header_drag_keeps_saved_order_and_merges_peer_card_sort() {
    let f = Fixture::open_with_kanban_groups(
        PlaygroundTheme::Light,
        Some(serde_json::json!([
            { "key": "opt-todo" },
            { "key": "opt-doing", "hide": false, "manuallyCardSort": ["r4", "r5"] },
            { "key": "opt-done" },
            { "key": "Ungroups" }
        ])),
    );
    f.switch_view("v-kanban");
    let expected_lanes = ["opt-todo", "opt-doing", "opt-done", "Ungroups"];

    let doing_cards = |data: &DatabaseData| {
        data.views
            .iter()
            .find(|view| view.id == "v-kanban")
            .unwrap()
            .group_properties
            .iter()
            .find(|lane| lane.key == "opt-doing")
            .unwrap()
            .manually_card_sort
            .clone()
    };
    let db = &f.db;
    let rendered_doing_cards = || {
        f.update(|v, _, _| {
            let mut cards: Vec<_> = v
                .flow
                .database_authoring_hits(db)
                .iter()
                .filter_map(|hit| match &hit.kind {
                    DatabaseAuthoringHitKind::KanbanCardDragRegion {
                        row_id,
                        origin_bucket_key,
                        ..
                    } if origin_bucket_key == "opt-doing" => Some((hit.rect.y, row_id.clone())),
                    _ => None,
                })
                .collect();
            cards.sort_by(|a, b| a.0.total_cmp(&b.0));
            cards
                .into_iter()
                .map(|(_, row_id)| row_id)
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(lane_keys(&f), expected_lanes);
    assert_eq!(group_order(&f.db()), expected_lanes);
    assert_eq!(doing_cards(&f.db()), ["r4", "r5"]);
    assert_eq!(rendered_doing_cards(), ["r4", "r5"]);

    let encode_local = || f.update(|v, _, _| v.page().unwrap().encode_update_v1().unwrap());
    let initial_update = encode_local();
    let mut peer = PageDocSession::new("board-peer", 72_311).unwrap();
    peer.apply_remote_update_v1(&initial_update).unwrap();

    let header_point = |key: &str| {
        let lane = f.hit_rect(|kind| {
            matches!(kind, DatabaseAuthoringHitKind::KanbanLaneDropTarget { bucket_key, .. } if bucket_key == key)
        });
        f.update(|v, w, _| {
            let point = FlowRect::new(lane.x + 40.0, lane.y + 14.0, 1.0, 1.0);
            let screen = v.database_local_rect_to_screen(db, point, true, w).unwrap();
            assert!(screen.x >= 0.0 && screen.x < f32::from(w.viewport_size().width));
            (screen.x, screen.y)
        })
    };
    let (start_x, y) = header_point("opt-doing");
    let (end_x, _) = header_point("opt-todo");
    assert!(start_x - end_x > 100.0);

    let assert_no_preview = || {
        f.update(|v, w, _| {
            assert!(v.database_drag.is_none());
            for id in [
                "overlay.kanban_lane_drag_placeholder",
                "overlay.kanban_lane_drop_indicator",
                "overlay.kanban_lane_drag_ghost",
            ] {
                assert!(!w.frame_snapshot().elements.contains_key(id), "{id}");
            }
        });
    };
    mouse_move(&f.hw, start_x, y, false);
    f.tick();
    f.update(|v, _, _| {
        assert_eq!(v.database_hover.block_id.as_deref(), Some(db.as_str()));
        assert_eq!(v.database_hover.cursor, Some(CursorStyle::Arrow));
    });
    mouse_down(&f.hw, start_x, y);
    f.tick();
    for step in 1..=6 {
        let x = start_x + (end_x - start_x) * step as f32 / 6.0;
        mouse_move(&f.hw, x, y, true);
        f.tick();
        assert_no_preview();
    }
    assert!(
        encode_local() == initial_update,
        "the pointer move wrote to the document"
    );

    let sorted = ["r5".to_string(), "r4".to_string()];
    peer.move_database_grouped_card(
        db,
        "v-kanban",
        "r5",
        &expected_lanes.map(String::from),
        Some("opt-doing"),
        "opt-doing",
        &["r4".to_string(), "r5".to_string()],
        &sorted,
        DatabaseRowGroupUpdate::None,
        78_122,
    )
    .unwrap()
    .unwrap();

    mouse_up(&f.hw, end_x, y);
    f.tick();
    assert_no_preview();
    assert!(
        encode_local() == initial_update,
        "the pointer release wrote to the document"
    );

    let to_local = f.update(|v, _, _| {
        peer.encode_diff_v1(&v.page().unwrap().encode_state_vector_v1().unwrap())
            .unwrap()
    });
    let to_peer = f.update(|v, _, _| {
        v.page()
            .unwrap()
            .encode_diff_v1(&peer.encode_state_vector_v1().unwrap())
            .unwrap()
    });
    peer.apply_remote_update_v1(&to_peer).unwrap();
    f.update(|v, _, cx| {
        v.page_mut()
            .unwrap()
            .apply_remote_update_v1(&to_local)
            .unwrap();
        v.refresh_document();
        cx.notify();
    });

    assert_eq!(lane_keys(&f), expected_lanes);
    assert_eq!(rendered_doing_cards(), sorted);
    let read_db = |page: &PageDocSession| {
        let snapshot = page.read_page_snapshot().unwrap();
        let BlockContent::Database(data) = &snapshot.block(db).unwrap().content else {
            panic!("expected a database");
        };
        data.clone()
    };
    let mut reopened_peer = PageDocSession::new("board-reopen", 72_312).unwrap();
    reopened_peer
        .apply_remote_update_v1(&peer.encode_update_v1().unwrap())
        .unwrap();
    for (name, data) in [
        ("local", f.db()),
        ("peer", read_db(&peer)),
        ("reopened local", f.reopened_db()),
        ("reopened peer", read_db(&reopened_peer)),
    ] {
        assert_eq!(group_order(&data), expected_lanes, "{name}");
        assert_eq!(doing_cards(&data), sorted, "{name}");
    }
}

#[test]
fn search_filters_table_kanban_and_calendar_rows_and_calculate_persists_and_recomputes() {
    let f = Fixture::open(PlaygroundTheme::Light);
    let all = rows(&["r1", "r2", "r3", "r4", "r5"]);
    assert_eq!(shown_rows(&f), all);
    let v1 = |f: &Fixture| f.update(|v, _, _| v.page().unwrap().encode_update_v1().unwrap());
    let before = v1(&f);

    // 1. Table: titles match case-insensitively, option labels match, `Escape` clears.
    f.view_action(DatabaseViewAction::ToggleSearch);
    f.type_text("CARD T");
    assert_eq!(shown_rows(&f), rows(&["r2", "r3"]));
    f.key("escape", Modifiers::default());
    assert_eq!(shown_rows(&f), all);
    f.view_action(DatabaseViewAction::ToggleSearch);
    f.type_text("doing");
    assert_eq!(shown_rows(&f), rows(&["r4", "r5"]));
    f.key("enter", Modifiers::default());
    assert_eq!(
        shown_rows(&f),
        rows(&["r4", "r5"]),
        "`Enter` keeps the search"
    );

    // 2. Kanban and Calendar filter their cards and events the same way.
    for (view, query, expected) in [
        ("v-kanban", "five", rows(&["r5"])),
        ("v-cal", "one", rows(&["r1"])),
    ] {
        f.switch_view(view);
        assert_eq!(
            shown_rows(&f),
            all,
            "{view}: a view switch clears the search"
        );
        f.view_action(DatabaseViewAction::ToggleSearch);
        f.type_text(query);
        assert_eq!(shown_rows(&f), expected, "{view}");
        f.view_action(DatabaseViewAction::ClearSearch);
        assert_eq!(shown_rows(&f), all, "{view}");
    }
    assert_eq!(v1(&f), before, "search writes nothing");

    // 3. Footer statistics persist per column, recompute on edits, and undo in one step.
    f.switch_view("v-table");
    let calc = |db: &DatabaseData, col: &str| {
        let view = db.views.iter().find(|v| v.id == "v-table").unwrap();
        view.columns
            .iter()
            .find(|c| c.id == col)
            .and_then(|c| c.stat_calc_type.clone())
    };
    // (column, statistic, shown value)
    for (col, calc_id, shown) in [
        ("col-est", "sum", "17.5"),
        ("col-est", "avg", "4.375"),
        ("title", "count-values", "5"),
        ("col-start", "percent-not-empty", "100%"),
    ] {
        f.view_action(DatabaseViewAction::OpenCalcMenu {
            column_id: col.into(),
            group_key: String::new(),
        });
        f.view_action(DatabaseViewAction::SetCalc {
            column_id: col.into(),
            calc: calc_id.into(),
        });
        let db = f.db();
        assert_eq!(calc(&db, col).as_deref(), Some(calc_id), "{col}");
        assert_eq!(stat(calc_id, &db, col).as_deref(), Some(shown), "{col}");
    }
    let reopened = f.reopened_db();
    assert_eq!(calc(&reopened, "col-est").as_deref(), Some("avg"));
    assert_eq!(
        calc(&reopened, "col-start").as_deref(),
        Some("percent-not-empty")
    );
    let db_id = f.db.clone();
    f.update(|v, _, cx| {
        let page = v.page_mut().unwrap();
        page.set_database_cell_value(&db_id, "r3", "col-est", DatabaseCellSpec::Number(10.0), 9)
            .unwrap();
        page.stop_capturing().unwrap();
        v.refresh_document();
        cx.notify();
    });
    let db = f.db();
    assert_eq!(stat("avg", &db, "col-est").as_deref(), Some("5.5"));
    f.undo();
    f.undo();
    assert_eq!(calc(&f.db(), "col-start"), None, "one undo per statistic");
    assert_eq!(calc(&f.db(), "title").as_deref(), Some("count-values"));
    assert!(
        database::STAT_CALC_TYPES
            .iter()
            .any(|(id, ..)| *id == "percent-not-empty")
    );
}

#[test]
fn one_day_event_in_a_calendar_with_an_end_column_stretches_from_its_right_edge() {
    use super::tests_dnd_motion::{build_db_doc, spawn_view};
    let (doc, db) = build_db_doc("calendar", false);
    let (platform, app, win, hw) = spawn_view(1280, 800, crate::PlaygroundMode::Page, doc);
    let tick = || {
        platform.run_until_parked();
        hw.request_frame();
        platform.run_until_parked();
    };
    tick();
    let is_r2 = |k: &DatabaseAuthoringHitKind| matches!(k, DatabaseAuthoringHitKind::CalendarDragEventStart { row_id, .. } if row_id == "r2");
    let (center, width, day_w, start_ms) = app
        .update(|cx| {
            win.update(cx, |v, w, _| {
                let rect = v
                    .flow
                    .database_authoring_hits(&db)
                    .iter()
                    .find(|h| is_r2(&h.kind))
                    .unwrap()
                    .rect;
                let center = v
                    .database_authoring_hit_screen_center(&db, w, is_r2)
                    .unwrap();
                let data = super::tests::read_db(v, &db);
                let start = data.cells[&("r2".to_string(), "col-start".to_string())]
                    .as_i64()
                    .unwrap();
                assert!(
                    !data
                        .cells
                        .contains_key(&("r2".to_string(), "col-end".to_string()))
                );
                let day_w = v
                    .flow
                    .database_authoring_hits(&db)
                    .iter()
                    .find_map(|h| match h.kind {
                        DatabaseAuthoringHitKind::CalendarDayDropTarget { .. } => Some(h.rect.w),
                        _ => None,
                    })
                    .unwrap();
                (center, rect.w, day_w, start)
            })
        })
        .unwrap();
    // The right edge of the one-day event is a resize handle.
    let edge = (center.0 + width * 0.5 - 2.0, center.1);
    mouse_move(&hw, edge.0, edge.1, false);
    tick();
    let hover_edge = app
        .update(|cx| {
            win.update(cx, |v, _, _| match &v.database_hover.target {
                Some(super::hover::DatabaseHoverTargetKind::CalendarEvent {
                    resize_edge, ..
                }) => *resize_edge,
                _ => None,
            })
        })
        .unwrap();
    assert_eq!(hover_edge, Some(true));
    // Dragging it two day cells to the right writes an end date two days later.
    mouse_down(&hw, edge.0, edge.1);
    tick();
    for step in 1..=4 {
        mouse_move(&hw, edge.0 + day_w * 2.0 * step as f32 / 4.0, edge.1, true);
        tick();
    }
    mouse_up(&hw, edge.0 + day_w * 2.0, edge.1);
    tick();
    let end = app
        .update(|cx| {
            win.update(cx, |v, _, _| {
                super::tests::read_db(v, &db)
                    .cells
                    .get(&("r2".to_string(), "col-end".to_string()))
                    .and_then(|c| c.as_i64())
            })
        })
        .unwrap();
    assert_eq!(end, Some(start_ms + 2 * 86_400_000));
}
