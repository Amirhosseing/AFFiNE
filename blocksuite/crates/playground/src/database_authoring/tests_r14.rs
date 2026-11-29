//! R14 deep pre-merge regression suite (Part 1: Kanban live ink, `@reference` chip geometry,
//! Kanban non-select typed `seed_value`, and cross-lane card drag).

use blocksuite_editor::database::DatabaseAuthoringHitKind;
use blocksuite_playground_doc::{
    read::{BlockContent, DatabaseGroupBy},
    schema::BlockSpec,
};
use serde_json::json;
use ui::{
    EntityInputHandler, KeyDownEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, point, px,
};
use y_octo::{Any, TextAttributes, TextDeltaOp, TextInsert};

use crate::{HOME_PAGE_ID, PlaygroundOptions, PlaygroundTheme};

use super::tests_inline_and_popovers::{open_authoring_window, seed_authoring_doc};

pub(super) fn undo_key_event(redo: bool) -> KeyDownEvent {
    let mut modifiers = if cfg!(target_os = "macos") {
        Modifiers {
            platform: true,
            ..Default::default()
        }
    } else {
        Modifiers {
            control: true,
            ..Default::default()
        }
    };
    modifiers.shift = redo;
    KeyDownEvent {
        keystroke: Keystroke {
            modifiers,
            key: "z".into(),
            key_char: None,
        },
        is_held: false,
        prefer_character_input: false,
    }
}

pub(super) fn linked_page_attrs(page_id: &str) -> TextAttributes {
    let ref_any: Any = serde_json::from_value(json!({
        "type": "LinkedPage",
        "pageId": page_id,
    }))
    .unwrap();
    let mut attrs = TextAttributes::new();
    attrs.insert("reference".into(), ref_any);
    attrs
}

#[test]
fn r14_p0_2_kanban_rich_text_property_active_edit_paints_live_text_and_rich_hit() {
    let (state, db_id) = seed_authoring_doc(false);
    let (platform, app, win, headless) = open_authoring_window(
        1280,
        760,
        PlaygroundOptions {
            theme: PlaygroundTheme::Light,
            ..Default::default()
        },
        state,
    );
    let tick = || {
        platform.run_until_parked();
        headless.request_frame();
        platform.run_until_parked();
    };

    app.update(|cx| {
        win.update(cx, |v, _, cx| {
            v.set_database_active_view(&db_id, "v-kanban", cx);
        })
        .unwrap();
    });
    tick();

    let click_pt = app.update(|cx| {
        win.update(cx, |v, w, _| {
            let layout = v.flow_layout().unwrap();
            let b = layout.block(&db_id).unwrap().rect();
            let gx = v
                .current_page_geometry(f32::from(w.viewport_size().width))
                .column_x;
            let hit = v
                .flow
                .database_authoring_hits(&db_id)
                .iter()
                .find(|h| {
                    matches!(
                        &h.kind,
                        DatabaseAuthoringHitKind::EditCell {
                            row_id,
                            column_id,
                            ..
                        } if row_id == "row-1" && column_id == "col-note"
                    )
                })
                .expect("kanban col-note EditCell hit");
            point(
                px(gx + b.x + hit.rect.x + 12.0),
                px(crate::TOPBAR_HEIGHT - v.scroll_y + b.y + hit.rect.y + hit.rect.h * 0.5),
            )
        })
        .unwrap()
    });

    app.update(|cx| {
        win.update(cx, |v, w, cx| {
            v.page_mouse_down(
                &MouseDownEvent {
                    position: click_pt,
                    button: MouseButton::Left,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                },
                w,
                cx,
            );
            v.root_mouse_up(
                &MouseUpEvent {
                    position: click_pt,
                    button: MouseButton::Left,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                },
                w,
                cx,
            );
            v.replace_text_in_range(None, " live", w, cx);
        })
        .unwrap();
    });
    tick();

    let (has_rich, dark_ink_pixels) = app.update(|cx| {
        win.update(cx, |v, w, _| {
            let (active_rect, _) = v
                .flow
                .database_active_cell_rect(&db_id)
                .expect("active kanban cell rect");
            let has_rich = v.flow.database_active_cell_rich(&db_id).is_some();
            let layout = v.flow_layout().unwrap();
            let b = layout.block(&db_id).unwrap().rect();
            let gx = v
                .current_page_geometry(f32::from(w.viewport_size().width))
                .column_x;
            let sx0 = (gx + b.x + active_rect.x + 2.0).round().max(0.0) as u32;
            let sy0 = (crate::TOPBAR_HEIGHT - v.scroll_y + b.y + active_rect.y + 2.0)
                .round()
                .max(0.0) as u32;
            let sx1 = (sx0 + active_rect.w.round() as u32).min(1279);
            let sy1 = (sy0 + active_rect.h.round() as u32).min(759);
            let img = w.render_to_image().expect("headless image");
            if let Ok(dir) = std::env::var("AFFINE_DB_EVIDENCE_DIR") {
                let p = std::path::Path::new(&dir);
                let _ = std::fs::create_dir_all(p);
                let _ = img.save(p.join("r14-after-kanban-richtext-edit.png"));
            }
            let mut dark = 0_usize;
            for py in sy0..sy1 {
                for px_x in sx0..sx1 {
                    let p = img.get_pixel(px_x, py);
                    if p[0] < 120 && p[1] < 120 && p[2] < 120 {
                        dark += 1;
                    }
                }
            }
            (has_rich, dark)
        })
        .unwrap()
    });
    assert!(
        has_rich,
        "Kanban active rich-text property must expose laid-out TableCellHit"
    );
    assert!(
        dark_ink_pixels > 25,
        "Kanban active rich-text property must paint visible text ink (got {dark_ink_pixels})"
    );
}

#[test]
fn r14_p0_3_table_rich_cell_with_reference_chip_aligns_caret_and_hit_test() {
    let (mut state, db_id) = seed_authoring_doc(false);
    state
        .workspace
        .create_page("page-arch", "Architecture Specification v2", 1_773_000_010)
        .unwrap();
    {
        let sub = state.workspace.ensure_page("page-arch").unwrap();
        sub.add_block(
            "arch-root",
            BlockSpec::Page {
                title: "Architecture Specification v2".into(),
            },
            None,
            None,
            1,
        )
        .unwrap();
        let page = state.workspace.page_mut(HOME_PAGE_ID).unwrap();
        page.set_database_view_column_width(&db_id, "v-table", "col-note", 260.0, 19)
            .unwrap();
        page.set_database_cell_value(
            &db_id,
            "row-1",
            "col-note",
            blocksuite_playground_doc::schema::DatabaseCellSpec::RichText(String::new()),
            20,
        )
        .unwrap();
        let db_path = y_octo::TypePath::root("blocks")
            .key(&db_id)
            .key("prop:cells")
            .key("row-1")
            .key("col-note")
            .key("value");
        let target = y_octo::TypeTarget::Path(db_path);
        page.inner_mut()
            .text_apply_delta(
                &target,
                &[
                    TextDeltaOp::Insert {
                        insert: TextInsert::Text(" ".into()),
                        format: Some(linked_page_attrs("page-arch")),
                    },
                    TextDeltaOp::Insert {
                        insert: TextInsert::Text(" tail".into()),
                        format: None,
                    },
                ],
            )
            .unwrap();
        let _ = page.stop_capturing();
    }

    let (platform, app, win, headless) = open_authoring_window(
        1280,
        760,
        PlaygroundOptions {
            theme: PlaygroundTheme::Light,
            ..Default::default()
        },
        state,
    );
    let tick = || {
        platform.run_until_parked();
        headless.request_frame();
        platform.run_until_parked();
    };

    let cell_origin = app.update(|cx| {
        win.update(cx, |v, w, cx| {
            let layout = v.flow_layout().unwrap();
            let b = layout.block(&db_id).unwrap().rect();
            let gx = v
                .current_page_geometry(f32::from(w.viewport_size().width))
                .column_x;
            let hit = v
                .flow
                .database_authoring_hits(&db_id)
                .iter()
                .find(|h| {
                    matches!(
                        &h.kind,
                        DatabaseAuthoringHitKind::EditCell {
                            row_id,
                            column_id,
                            ..
                        } if row_id == "row-1" && column_id == "col-note"
                    )
                })
                .unwrap()
                .clone();
            let pt = point(
                px(gx + b.x + hit.rect.x + 8.0),
                px(crate::TOPBAR_HEIGHT - v.scroll_y + b.y + hit.rect.y + 16.0),
            );
            v.page_mouse_down(
                &MouseDownEvent {
                    position: pt,
                    button: MouseButton::Left,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                },
                w,
                cx,
            );
            (
                gx + b.x + hit.rect.x,
                crate::TOPBAR_HEIGHT - v.scroll_y + b.y + hit.rect.y,
            )
        })
        .unwrap()
    });
    tick();

    let (chip_mid_idx, caret_after_chip_x) = app.update(|cx| {
        win.update(cx, |v, w, cx| {
            v.set_selected_text_range(2..6, w, cx);
            let mid_pt = point(px(cell_origin.0 + 70.0), px(cell_origin.1 + 16.0));
            let mid_idx = v
                .character_index_for_point(mid_pt, w, cx)
                .expect("index inside chip");
            let bounds = v
                .database_authoring_input_bounds(6..6, w)
                .expect("caret bounds after '@ref tail'");
            if let Ok(dir) = std::env::var("AFFINE_DB_EVIDENCE_DIR")
                && let Ok(img) = w.render_to_image()
            {
                let p = std::path::Path::new(&dir);
                let _ = std::fs::create_dir_all(p);
                let _ = img.save(p.join("r14-after-table-ref-caret.png"));
            }
            (mid_idx, f32::from(bounds.origin.x))
        })
        .unwrap()
    });
    assert!(
        chip_mid_idx <= 1,
        "clicking middle of ~190px @reference chip must map to atomic chip boundary (got {chip_mid_idx})"
    );
    assert!(
        caret_after_chip_x > cell_origin.0 + 120.0,
        "caret after '@Architecture Specification v2 tail' must sit right of expanded chip (cell_x={}, caret_x={caret_after_chip_x})",
        cell_origin.0
    );
}

#[test]
fn r14_p1_1_kanban_nonselect_seed_and_cross_lane_drag_work_in_single_undo_step() {
    let (mut state, db_id) = seed_authoring_doc(false);
    {
        let page = state.workspace.page_mut(HOME_PAGE_ID).unwrap();
        page.set_database_view_group_by(
            &db_id,
            "v-kanban",
            Some(DatabaseGroupBy {
                kind: "groupBy".into(),
                column_id: "col-extra-1".into(),
                name: "rich-text".into(),
                sort: None,
                hide_empty: None,
            }),
            25,
        )
        .unwrap();
        let _ = page.stop_capturing();
    }

    let (platform, app, win, headless) = open_authoring_window(
        1280,
        760,
        PlaygroundOptions {
            theme: PlaygroundTheme::Light,
            ..Default::default()
        },
        state,
    );
    let tick = || {
        platform.run_until_parked();
        headless.request_frame();
        platform.run_until_parked();
    };

    app.update(|cx| {
        win.update(cx, |v, _, cx| {
            v.set_database_active_view(&db_id, "v-kanban", cx);
        })
        .unwrap();
    });
    tick();

    app.update(|cx| {
        win.update(cx, |v, w, cx| {
            let layout = v.flow_layout().unwrap();
            let b = layout.block(&db_id).unwrap().rect();
            let gx = v
                .current_page_geometry(f32::from(w.viewport_size().width))
                .column_x;
            let add_hit = v
                .flow
                .database_authoring_hits(&db_id)
                .iter()
                .find(|h| {
                    matches!(
                        &h.kind,
                        DatabaseAuthoringHitKind::KanbanAddRowInGroup {
                            seed_value: Some(_),
                            ..
                        }
                    )
                })
                .expect("Alex lane + New record hit")
                .clone();
            let pt = point(
                px(gx + b.x + add_hit.rect.x + 20.0),
                px(crate::TOPBAR_HEIGHT - v.scroll_y + b.y + add_hit.rect.y + 12.0),
            );
            v.page_mouse_down(
                &MouseDownEvent {
                    position: pt,
                    button: MouseButton::Left,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                },
                w,
                cx,
            );
            v.root_mouse_up(
                &MouseUpEvent {
                    position: pt,
                    button: MouseButton::Left,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                },
                w,
                cx,
            );
            v.replace_text_in_range(None, "Sprint Card", w, cx);
        })
        .unwrap();
    });
    tick();

    let (row_count_after_add, new_owner_val, new_title) = app.update(|cx| {
        win.update(cx, |v, _, _| {
            let snap = v.snapshot.as_ref().unwrap();
            let BlockContent::Database(db) = &snap.block(&db_id).unwrap().content else {
                panic!("expected db");
            };
            let added = db.rows.iter().find(|r| r.row_id != "row-1").unwrap();
            let owner = db.cells[&(added.row_id.clone(), "col-extra-1".into())]
                .as_str()
                .unwrap()
                .to_string();
            (db.rows.len(), owner, added.title.plain.clone())
        })
        .unwrap()
    });
    assert_eq!(row_count_after_add, 2);
    assert_eq!(
        new_owner_val, "Alex",
        "Kanban non-select + New record must write group value 'Alex', never MurmurHash2 key"
    );
    assert_eq!(new_title, "Sprint Card");

    app.update(|cx| {
        win.update(cx, |v, w, cx| {
            v.editor_key_down(&undo_key_event(false), w, cx);
        })
        .unwrap();
    });
    tick();
    let rows_after_undo = app.update(|cx| {
        win.update(cx, |v, _, _| {
            let BlockContent::Database(db) =
                &v.snapshot.as_ref().unwrap().block(&db_id).unwrap().content
            else {
                panic!("expected db");
            };
            db.rows.len()
        })
        .unwrap()
    });
    assert_eq!(
        rows_after_undo, 1,
        "Kanban + New record + immediate title typing must undo in 1 step"
    );

    // Group Kanban by `col-status` (`opt-todo` / `opt-done`) and drag `row-1` across lanes.
    app.update(|cx| {
        win.update(cx, |v, _, cx| {
            let page = v.state.workspace.page_mut(HOME_PAGE_ID).unwrap();
            page.set_database_view_group_by(
                &db_id,
                "v-kanban",
                Some(DatabaseGroupBy {
                    kind: "groupBy".into(),
                    column_id: "col-status".into(),
                    name: "select".into(),
                    sort: None,
                    hide_empty: None,
                }),
                40,
            )
            .unwrap();
            let _ = page.stop_capturing();
            v.refresh_document();
            v.env_rev += 1;
            cx.notify();
        })
        .unwrap();
    });
    tick();

    let (drag_from, drag_to) = app.update(|cx| {
        win.update(cx, |v, w, _| {
            let layout = v.flow_layout().unwrap();
            let b = layout.block(&db_id).unwrap().rect();
            let gx = v
                .current_page_geometry(f32::from(w.viewport_size().width))
                .column_x;
            let hits = v.flow.database_authoring_hits(&db_id);
            let card = hits
                .iter()
                .find(|h| {
                    matches!(
                        &h.kind,
                        DatabaseAuthoringHitKind::KanbanCardDragRegion { row_id, .. }
                        if row_id == "row-1"
                    )
                })
                .expect("KanbanCardDragRegion");
            let done_lane = hits
                .iter()
                .find(|h| {
                    matches!(
                        &h.kind,
                        DatabaseAuthoringHitKind::KanbanLaneDropTarget { bucket_key, .. }
                        if bucket_key == "opt-done"
                    )
                })
                .expect("opt-done KanbanLaneDropTarget");
            (
                point(
                    px(gx + b.x + card.rect.x + 30.0),
                    px(crate::TOPBAR_HEIGHT - v.scroll_y + b.y + card.rect.y + 14.0),
                ),
                point(
                    px(gx + b.x + done_lane.rect.x + 80.0),
                    px(crate::TOPBAR_HEIGHT - v.scroll_y + b.y + done_lane.rect.y + 60.0),
                ),
            )
        })
        .unwrap()
    });

    app.update(|cx| {
        win.update(cx, |v, w, cx| {
            v.page_mouse_down(
                &MouseDownEvent {
                    position: drag_from,
                    button: MouseButton::Left,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                },
                w,
                cx,
            );
            v.root_mouse_move(
                &MouseMoveEvent {
                    position: drag_to,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::default(),
                },
                w,
                cx,
            );
            assert!(
                v.flow
                    .database_state
                    .state_for(&db_id)
                    .authoring
                    .kanban_drag
                    .is_some(),
                "moving >= 5px onto target Kanban lane must activate kanban_drag highlight"
            );
            v.root_mouse_up(
                &MouseUpEvent {
                    position: drag_to,
                    button: MouseButton::Left,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                },
                w,
                cx,
            );
        })
        .unwrap();
    });
    tick();

    let status_after_drag = app.update(|cx| {
        win.update(cx, |v, _, _| {
            let BlockContent::Database(db) =
                &v.snapshot.as_ref().unwrap().block(&db_id).unwrap().content
            else {
                panic!("expected db");
            };
            db.cells[&("row-1".into(), "col-status".into())]
                .as_str()
                .unwrap()
                .to_string()
        })
        .unwrap()
    });
    assert_eq!(status_after_drag, "opt-done");
}
