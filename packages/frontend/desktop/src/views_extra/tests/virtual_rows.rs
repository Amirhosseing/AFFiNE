use affine_store::directory::DocMode;
use image::GenericImageView;
use ui::{MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, px};
use ui_tokens::ThemeMode;

use super::{
    DesktopAppState, DesktopRoute, DocRowKey, FALLBACK_TAG_RGB, RowGeometry, RowLayout, RowStyle,
    Shell,
};

const ROW_TIME: i64 = 1_900_000_000_000;

fn append_rows(state: &mut DesktopAppState, count: i64, start: i64, trashed: bool) -> Vec<String> {
    (0..count)
        .map(|i| {
            let time = start + i;
            let id = state.store.create_doc(
                format!("Document {i} with a long title for the test"),
                DocMode::Page,
                None,
                time,
            );
            if trashed {
                assert!(state.store.trash_doc(&id, time));
            }
            id
        })
        .collect()
}

#[test]
fn virtual_rows_keep_spacers_and_anchor_after_height_order_and_document_changes() {
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
    append_rows(&mut state, 8, ROW_TIME, false);
    let docs = state.store.visible_docs();
    let keys: Vec<_> = docs
        .into_iter()
        .map(|doc| DocRowKey::explorer(doc, &state.store.views()))
        .collect();
    let geometry = |width| RowGeometry {
        width: px(width),
        rem: px(16.0),
        scale: 1.0,
        text: ui::TextStyle::default(),
        style: RowStyle::List { selecting: false },
    };
    let mut layout = RowLayout::default();
    let viewport = 76.0;
    let measured = |_, _, row: &[DocRowKey]| {
        if row[0].id == keys[0].id {
            58.0
        } else if row[0].id == keys[1].id {
            82.0
        } else {
            38.0
        }
    };
    layout.configure(keys.clone(), geometry(700.0));
    assert!(layout.queue_wheel(-70.0, viewport));
    let window = layout.prepare_window(viewport, 0.0, measured);
    assert_eq!(window.visible_range.start, 1);
    assert_eq!(window.leading_spacer, 58.0);
    assert_eq!(layout.window(40.0, 0.0).visible_range, 1..2);

    let mut reordered = keys.clone();
    reordered.swap(1, 2);
    layout.configure(reordered.clone(), geometry(700.0));
    layout.prepare_window(viewport, 0.0, measured);
    assert_eq!(layout.window(40.0, 0.0).visible_range, 2..3);

    layout.configure(reordered.clone(), geometry(320.0));
    layout.prepare_window(
        viewport,
        0.0,
        |index, _, _| {
            if index == 2 { 96.0 } else { 38.0 }
        },
    );
    assert_eq!(layout.window(80.0, 0.0).visible_range, 2..3);
    assert_eq!(layout.window(85.0, 0.0).visible_range, 2..4);

    reordered.remove(2);
    layout.configure(reordered.clone(), geometry(320.0));
    let final_index = reordered.len() - 1;
    let after_removal = |index, _, _: &[DocRowKey]| match index {
        2 => 70.0,
        index if index == final_index => 80.0,
        _ => 38.0,
    };
    layout.prepare_window(viewport, 0.0, after_removal);
    assert_eq!(layout.window(69.0, 0.0).visible_range, 2..3);

    assert!(layout.queue_wheel(-1_000_000.0, viewport));
    let last = layout.prepare_window(viewport, 0.0, after_removal);
    assert_eq!(last.visible_range.end, reordered.len());
    assert_eq!(last.trailing_spacer, 0.0);
    assert_eq!(last.visible_range, final_index..reordered.len());
    let mounted_height = 80.0;
    assert_eq!(
        last.leading_spacer + mounted_height + last.trailing_spacer,
        last.total_height
    );
    assert_eq!(
        layout.prepare_window(viewport, 0.0, |_, _, _| panic!("row was already measured")),
        last
    );
}

#[test]
fn explorer_shift_click_and_row_menu_keep_the_document_identity() {
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
    let docs = append_rows(&mut state, 60, ROW_TIME, false);
    state.navigate_active_pane(DesktopRoute::AllDocs);
    let app = Shell::with_state(1280, state);
    let target = docs.last().unwrap();
    let row = format!("desktop.list.doc.{target}");
    let position = app.position(&row);
    let modifiers = ui::Modifiers {
        shift: true,
        ..Default::default()
    };
    app.window
        .dispatch_input(PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
            ..Default::default()
        }));
    app.window
        .dispatch_input(PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
        }));
    app.window.request_frame();
    assert!(app.contains("desktop.peek.modal"));
    app.click("desktop.peek.close");

    app.right_click(&row);
    assert!(app.contains("desktop.explorer.menu.trash"));
    app.scroll(850.0, 600.0, -100_000.0);
    assert!(!app.contains(&row));
    assert!(app.contains("desktop.list.doc.doc-sync"));
    app.click("desktop.explorer.menu.trash");
    app.update(|shell, _, _| {
        assert!(shell.state.store.get_doc(target).unwrap().meta.trashed);
        assert!(!shell.state.store.get_doc(&docs[0]).unwrap().meta.trashed);
    });
}

#[test]
fn explorer_select_all_includes_every_document_in_the_collection() {
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
    let docs = append_rows(&mut state, 48, ROW_TIME, false);
    let selected: Vec<_> = docs.iter().step_by(2).cloned().collect();
    state
        .store
        .collections
        .push(crate::doc_store::DesktopCollection {
            id: "virtual-list-test".into(),
            name: "Selected test documents".into(),
            rules: vec![affine_client::domain::CollectionRule::IncludeDocIds(
                selected.clone(),
            )],
        });
    state.navigate_active_pane(DesktopRoute::Collection("virtual-list-test".into()));
    let app = Shell::with_state(1280, state);
    assert!(!app.contains(&format!("desktop.list.doc.{}", selected[0])));
    app.click("desktop.explorer.select");
    app.click("desktop.explorer.select_all");
    app.click("desktop.explorer.trash");
    app.update(|shell, _, _| {
        for (index, id) in docs.iter().enumerate() {
            assert_eq!(
                shell.state.store.get_doc(id).unwrap().meta.trashed,
                index.is_multiple_of(2)
            );
        }
    });
}

#[test]
fn trash_confirmation_keeps_its_document_after_the_row_leaves_the_window() {
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
    let mut target = append_rows(&mut state, 1, ROW_TIME, true);
    let target = target.pop().unwrap();
    let anchor = append_rows(&mut state, 1, ROW_TIME + 100, true)
        .pop()
        .unwrap();
    state.navigate_active_pane(DesktopRoute::Trash);
    let app = Shell::with_state(1280, state);
    app.click(&format!("desktop.trash.delete.{target}"));
    assert!(app.contains("desktop.trash.confirm"));
    app.update(|shell, _, cx| {
        append_rows(&mut shell.state, 48, ROW_TIME + 10, true);
        cx.notify();
    });
    app.window.request_frame();
    assert!(!app.contains(&format!("desktop.trash.row.{target}")));
    app.click("desktop.trash.confirm.delete");
    app.update(|shell, _, _| {
        assert!(shell.state.store.get_doc(&target).is_none());
        assert!(shell.state.store.get_doc(&anchor).unwrap().meta.trashed);
    });
}

#[test]
fn trash_rows_measure_wrapped_commands_at_narrow_width() {
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
    let id = append_rows(&mut state, 1, ROW_TIME, true).pop().unwrap();
    let row = format!("desktop.trash.row.{id}");
    state.navigate_active_pane(DesktopRoute::Trash);
    let wide = Shell::with_state(1280, state);
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
    let id = append_rows(&mut state, 1, ROW_TIME, true).pop().unwrap();
    state.navigate_active_pane(DesktopRoute::Trash);
    let narrow = Shell::with_state(380, state);
    assert!(narrow.bounds(&format!("desktop.trash.row.{id}")).height > wide.bounds(&row).height);
}

#[test]
fn explorer_grid_keeps_two_columns_and_reaches_an_odd_final_row() {
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
    let existing = state.store.visible_docs().len();
    let count = if existing.is_multiple_of(2) { 41 } else { 40 };
    let docs = append_rows(&mut state, count, ROW_TIME, false);
    let last = state.store.visible_docs().last().unwrap().id.clone();
    state.navigate_active_pane(DesktopRoute::AllDocs);
    let app = Shell::with_state(1280, state);
    app.click("desktop.explorer.grid");
    let left = app.bounds(&format!("desktop.list.doc.{}", docs[docs.len() - 1]));
    let right = app.bounds(&format!("desktop.list.doc.{}", docs[docs.len() - 2]));
    assert_eq!(left.y, right.y);
    assert_eq!(left.x + left.width + 12.0, right.x);
    app.scroll(850.0, 600.0, -100_000.0);
    assert!(!app.contains(&format!("desktop.list.doc.{}", docs[docs.len() - 1])));
    let final_row = app.bounds(&format!("desktop.list.doc.{last}"));
    assert_eq!(final_row.x, left.x);
    assert!(final_row.width < right.x + right.width - final_row.x);
    assert!(final_row.y + final_row.height < 800.0);
}

#[test]
fn variable_rows_keep_pixel_scroll_independent_of_wheel_step_size() {
    fn setup(style: RowStyle, width: u32) -> Shell {
        let trash = style == RowStyle::Trash;
        let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
        let ids = append_rows(&mut state, 96, ROW_TIME, trash);
        if !trash {
            for (index, id) in ids.iter().enumerate() {
                let tag_count = if matches!(style, RowStyle::Grid { .. }) {
                    5 + index % 2
                } else {
                    8 + index % 5
                };
                let tags = (0..tag_count)
                    .map(|tag| format!("project-label-{tag}"))
                    .collect();
                state.store.docs.get_mut(id).unwrap().meta.tags = tags;
            }
            state.store.touch_meta();
        }
        state.navigate_active_pane(if trash {
            DesktopRoute::Trash
        } else {
            DesktopRoute::AllDocs
        });
        let shell = Shell::with_state(width, state);
        if matches!(style, RowStyle::Grid { .. }) {
            shell.click("desktop.explorer.grid");
        }
        shell
    }

    fn first_visible(shell: &Shell, prefix: &str) -> (String, f32, f32) {
        shell.update(|_, window, _| {
            let snapshot = window.frame_snapshot();
            let (id, row) = snapshot
                .elements
                .iter()
                .filter(|(id, row)| {
                    id.starts_with(prefix)
                        && row.bounds.y + row.bounds.height > row.content_mask.y
                        && row.bounds.y < row.content_mask.y + row.content_mask.height
                })
                .min_by(|(_, a), (_, b)| {
                    a.bounds
                        .y
                        .total_cmp(&b.bounds.y)
                        .then(a.bounds.x.total_cmp(&b.bounds.x))
                })
                .expect("visible document row");
            (id.clone(), row.bounds.y, row.bounds.height)
        })
    }

    for (style, width, prefix, minimum, distance) in [
        (RowStyle::Trash, 380, "desktop.trash.row.", 38.0, 2_100_i32),
        (
            RowStyle::Grid { selecting: false },
            380,
            "desktop.list.doc.",
            148.0,
            2_100,
        ),
        (
            RowStyle::List { selecting: false },
            640,
            "desktop.list.doc.",
            38.0,
            5_000,
        ),
    ] {
        let single = setup(style, width);
        let stepped = setup(style, width);
        let start = first_visible(&single, prefix);
        assert!(start.2 > minimum, "{prefix}: {start:?}");
        let x = width as f32 * 0.75;
        single.scroll(x, 410.0, -distance as f32);
        for step in 0..15 {
            let delta = (step + 1) * distance / 15 - step * distance / 15;
            stepped.scroll(x, 410.0, -delta as f32);
        }
        let landing = first_visible(&single, prefix);
        assert_ne!(landing.0, start.0, "{prefix}");
        assert_eq!(landing, first_visible(&stepped, prefix), "{prefix}");

        single.scroll(x, 410.0, distance as f32);
        assert_eq!(first_visible(&single, prefix), start, "{prefix}");
    }
}

#[test]
fn explorer_list_and_grid_draw_unhydrated_peer_tags_in_the_inspector_fallback_color() {
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
    let views = state.store.views();
    let known = views.tag("architecture").unwrap();
    let known = known.color(crate::theme_tokens_for(ThemeMode::Light));
    assert!(views.tag("peer-new").is_none());
    assert!(!state.store.tag_colors.contains_key("peer-new"));
    let doc = state.store.docs.get_mut("doc-sync").unwrap();
    doc.meta.tags = vec!["architecture".into(), "peer-new".into()];
    state.store.touch_meta();
    state.navigate_active_pane(DesktopRoute::AllDocs);
    let app = Shell::with_state(1280, state);
    for grid in [false, true] {
        if grid {
            app.click("desktop.explorer.grid");
        }
        let area = app.bounds("desktop.list.doc.doc-sync");
        let frame = app.update(|_, window, _| window.render_to_image().unwrap());
        let (x, y) = (area.x as u32, area.y as u32);
        let row = frame.view(x, y, area.width as u32, area.height as u32);
        for rgb in [known, FALLBACK_TAG_RGB] {
            let [_, r, g, b] = rgb.to_be_bytes();
            let dot = row.pixels().any(|(_, _, pixel)| pixel.0[..3] == [r, g, b]);
            assert!(dot, "grid {grid}: no tag dot of #{rgb:06x}");
        }
    }
}

#[test]
fn explorer_row_key_invalidates_when_attached_tag_is_renamed() {
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-03");
    let before = DocRowKey::explorer(
        &state.store.get_doc("doc-arch").unwrap().meta,
        &state.store.views(),
    );
    assert!(
        state
            .store
            .rename_tag("architecture", "Longer Design System Label")
    );
    let after = DocRowKey::explorer(
        &state.store.get_doc("doc-arch").unwrap().meta,
        &state.store.views(),
    );
    assert!(before != after);
}
