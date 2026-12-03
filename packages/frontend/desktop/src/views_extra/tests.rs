use affine_store::directory::DocMode;
use blocksuite_playground_doc::schema::{BlockSpec, ParagraphType};
use ui::{
    AnyWindowHandle, AppContext, Application, ApplicationHandle, Bounds, Context, HeadlessPlatform,
    HeadlessWindow, Keystroke, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput,
    Point, Window, WindowBounds, WindowHandle, WindowOptions, point, px, size,
};
use ui_tokens::ThemeMode;

use super::{
    UNHYDRATED_TAG_FALLBACK_RGB,
    outline_rail::HIDDEN_MAX_PANE_WIDTH,
    scroll::{DocRowKey, RowGeometry, RowLayout, RowStyle},
};
use crate::{DesktopAppState, DesktopRoute, DesktopShellView, register_desktop_fonts};

struct Shell {
    app: ApplicationHandle,
    handle: WindowHandle<DesktopShellView>,
    window: HeadlessWindow,
}

impl Shell {
    fn new(width: u32) -> Self {
        Self::with_state(
            width,
            DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02"),
        )
    }

    fn with_state(width: u32, state: DesktopAppState) -> Self {
        let platform = HeadlessPlatform::new(width, 800, 1.0);
        let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
        let handle = app.update(|cx| {
            register_desktop_fonts(cx).expect("desktop fonts");
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.0), px(0.0)),
                        size(px(width as f32), px(800.0)),
                    ))),
                    ..WindowOptions::default()
                },
                |_, cx| cx.new(|cx| DesktopShellView::new(state, cx)),
            )
            .expect("desktop window")
        });
        let window = platform
            .windows()
            .into_iter()
            .next()
            .expect("headless window");
        window.request_frame();
        Self {
            app,
            handle,
            window,
        }
    }

    fn update<T>(
        &self,
        f: impl FnOnce(&mut DesktopShellView, &mut Window, &mut Context<DesktopShellView>) -> T,
    ) -> T {
        self.app
            .update(|cx| self.handle.update(cx, f).expect("desktop view"))
    }

    fn position(&self, id: &str) -> Point<Pixels> {
        let b = self.bounds(id);
        point(px(b.x + b.width / 2.0), px(b.y + b.height / 2.0))
    }

    fn click(&self, id: &str) {
        self.window.simulate_click(self.position(id));
        self.window.request_frame();
    }

    fn right_click(&self, id: &str) {
        let position = self.position(id);
        self.window
            .dispatch_input(PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Right,
                position,
                click_count: 1,
                ..Default::default()
            }));
        self.window
            .dispatch_input(PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Right,
                position,
                click_count: 1,
                ..Default::default()
            }));
        self.window.request_frame();
    }

    fn scroll(&self, x: f32, y: f32, delta: f32) {
        self.window
            .dispatch_input(PlatformInput::Scroll(ui::ScrollEvent {
                position: point(px(x), px(y)),
                delta: ui::ScrollDelta::Pixels(point(px(0.0), px(delta))),
                modifiers: ui::Modifiers::default(),
                touch_phase: ui::TouchPhase::Moved,
                source: ui::ScrollSource::Pointer,
            }));
        self.window.request_frame();
    }

    fn hover(&self, id: &str) {
        self.window
            .dispatch_input(PlatformInput::MouseMove(ui::MouseMoveEvent {
                position: self.position(id),
                ..Default::default()
            }));
        self.window.request_frame();
    }

    fn bounds(&self, id: &str) -> ui::SnapshotRect {
        self.update(|_, window, _| window.frame_snapshot().elements[id].bounds)
    }

    fn key(&self, key: &'static str) {
        self.app.update(|cx| {
            AnyWindowHandle::from(self.handle)
                .update(cx, |_, window, cx| {
                    window.dispatch_keystroke(Keystroke::parse(key).expect("valid test key"), cx);
                })
                .expect("desktop window");
        });
        self.window.request_frame();
    }

    fn contains(&self, id: &str) -> bool {
        self.update(|_, window, _| window.frame_snapshot().elements.contains_key(id))
    }

    fn route(&self) -> DesktopRoute {
        self.update(|shell, _, _| shell.state.split.active().active_route().clone())
    }

    fn root_update(&self) -> Vec<u8> {
        self.update(|shell, _, _| {
            shell
                .state
                .store
                .directory
                .db()
                .root()
                .encode_update_v1()
                .unwrap()
        })
    }
}

#[test]
fn explorer_overview_links_return_from_collection_and_tag_details() {
    let app = Shell::new(1280);
    let scenarios = [
        (
            "desktop.explorer.nav.collections",
            [
                (DesktopRoute::Collection("col-rust-core".into()), "doc-sync"),
                (
                    DesktopRoute::Collection("col-whiteboards".into()),
                    "doc-board",
                ),
            ],
        ),
        (
            "desktop.explorer.nav.tags",
            [
                (DesktopRoute::Tag("architecture".into()), "doc-arch"),
                (DesktopRoute::Tag("design".into()), "doc-board"),
            ],
        ),
    ];
    for (nav, [first, second]) in scenarios {
        app.click("desktop.sidebar.all_docs");
        app.click(nav);
        assert_eq!(app.route(), DesktopRoute::AllDocs);
        app.click("desktop.explorer.group.0");
        assert_eq!(app.route(), first.0);
        assert!(app.contains(&format!("desktop.list.doc.{}", first.1)));

        app.click("desktop.explorer.nav.docs");
        assert_eq!(app.route(), DesktopRoute::AllDocs);
        assert!(app.contains("desktop.list.doc.doc-sync"));
        app.click(nav);
        assert_eq!(app.route(), DesktopRoute::AllDocs);
        assert!(!app.contains(&format!("desktop.list.doc.{}", first.1)));
        assert!(app.contains("desktop.explorer.group.0"));
        app.click("desktop.explorer.group.1");
        assert_eq!(app.route(), second.0);
        assert!(app.contains(&format!("desktop.list.doc.{}", second.1)));
        assert!(!app.contains(&format!("desktop.list.doc.{}", first.1)));

        app.click(nav);
        assert_eq!(app.route(), DesktopRoute::AllDocs);
        assert!(app.contains("desktop.explorer.group.1"));
    }
}

#[test]
fn trash_confirmation_blocks_shortcuts_and_escape_leaves_the_trash_unchanged() {
    let app = Shell::new(1280);
    app.scroll(120.0, 500.0, -1000.0);
    app.click("desktop.sidebar.trash");
    assert_eq!(app.route(), DesktopRoute::Trash);
    let id = app.update(|shell, _, _| shell.state.store.trashed_docs()[0].id.clone());
    let before = app.root_update();
    for button in [
        format!("desktop.trash.delete.{id}"),
        "desktop.trash.empty".into(),
    ] {
        app.click(&button);
        assert!(app.contains("desktop.trash.confirm"));
        for key in ["ctrl-k", "cmd-k", "ctrl-n", "enter"] {
            app.key(key);
            assert!(app.contains("desktop.trash.confirm"), "{key}");
            app.update(|shell, _, _| assert!(!shell.state.quick_search.open, "{key}"));
        }
        app.key("escape");
        assert!(!app.contains("desktop.trash.confirm"));
        assert_eq!(app.route(), DesktopRoute::Trash);
        assert_eq!(app.root_update(), before);
        assert!(app.contains(&format!("desktop.trash.row.{id}")));
    }
    app.key("ctrl-k");
    app.update(|shell, _, _| assert!(shell.state.quick_search.open));
}

#[test]
fn explorer_row_menu_offers_split_only_at_or_above_640_pixels() {
    for (width, split) in [(639, false), (640, true)] {
        let app = Shell::new(width);
        app.update(|shell, _, cx| {
            shell.state.navigate_active_pane(DesktopRoute::AllDocs);
            cx.notify();
        });
        app.window.request_frame();
        app.right_click("desktop.list.doc.doc-sync");
        assert!(app.contains("desktop.explorer.menu"));
        assert_eq!(app.contains("desktop.explorer.menu.split"), split);
    }
}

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
    let keys: Vec<_> = docs.into_iter().map(DocRowKey::explorer).collect();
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

fn outline_state(count: usize) -> (DesktopAppState, Vec<String>) {
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
    let ids = add_outline_headings(&mut state, "doc-arch", count);
    (state, ids)
}

/// Adds `count` H2 headings `outline-heading-<i>` to the document.
fn add_outline_headings(state: &mut DesktopAppState, doc: &str, count: usize) -> Vec<String> {
    let entry = state.store.docs.get_mut(doc).unwrap();
    let ids: Vec<String> = (0..count).map(|i| format!("outline-heading-{i}")).collect();
    entry
        .session
        .structural_edit(100, |page| {
            for (i, id) in ids.iter().enumerate() {
                page.add_block(
                    id,
                    BlockSpec::Paragraph {
                        paragraph_type: ParagraphType::H2,
                        text: format!("Section {i}"),
                    },
                    Some(&entry.note_id),
                    None,
                    101 + i as u64,
                )?;
            }
            Ok(())
        })
        .unwrap();
    entry.snapshot = entry.session.read_page_snapshot().unwrap();
    entry.revision = entry.session.revision();
    ids
}

#[test]
fn outline_rail_shows_only_above_640_pixel_panes_at_web_edge_insets() {
    for (width, visible) in [
        (HIDDEN_MAX_PANE_WIDTH as u32, false),
        (HIDDEN_MAX_PANE_WIDTH as u32 + 1, true),
        (1280, true),
    ] {
        let (state, _) = outline_state(4);
        let pane_id = state.split.active().id;
        let app = Shell::with_state(width, state);
        let rail = format!("desktop.outline.rail.{pane_id}");
        let panel = format!("desktop.outline.rail.panel.{pane_id}");
        let pane = app.bounds("desktop.pane.0");
        let pane_right = pane.x + pane.width;
        if width < 700 {
            assert_eq!(pane.width, width as f32, "pane fills the compact window");
        }
        assert_eq!(app.contains(&rail), visible, "rail at {width} px");
        if !visible {
            continue;
        }
        // `top: 204px; right: 22px` below the 52 px header of the pane.
        let rail_top = pane.y + 52.0 + 204.0;
        let ticks = app.bounds(&rail);
        assert_eq!(
            (ticks.x + ticks.width, ticks.y),
            (pane_right - 22.0, rail_top)
        );
        assert_eq!(ticks.width, 24.0);
        // The open panel is 200 px wide, moves 10 px away from the ticks, and keeps the
        // `max-height: calc(100% - 204px - 76px)` limit.
        app.hover(&rail);
        let open = app.bounds(&panel);
        assert_eq!((open.width, open.y), (200.0, rail_top));
        assert_eq!(open.x + open.width, pane_right - 32.0);
        assert!(open.y + open.height <= pane.y + pane.height - 76.0);
    }
}

#[test]
fn outline_rail_mounts_a_bounded_window_of_512_headings_while_it_scrolls_and_reveals() {
    const ROW: f32 = 24.0;
    const MAX_MOUNTED: usize = 24;
    let (state, ids) = outline_state(512);
    let pane = state.split.active().id;
    let app = Shell::with_state(1280, state);
    let rail = format!("desktop.outline.rail.{pane}");
    let panel = format!("desktop.outline.rail.panel.{pane}");
    let heading = |i: usize| format!("desktop.outline.rail.heading.{pane}.{}", ids[i]);
    let prefix = format!("desktop.outline.rail.heading.{pane}.");
    let mounted = || {
        app.update(|_, window, _| {
            window
                .frame_snapshot()
                .elements
                .keys()
                .filter(|id| id.starts_with(&prefix))
                .count()
        })
    };

    app.hover(&rail);
    let open = app.bounds(&panel);
    // 1 px border and 8 px padding above and below the list.
    let list_top = open.y + 9.0;
    let list_bottom = open.y + open.height - 9.0;
    // The pane body starts below the 52 px header; the panel keeps 204 px above it and
    // 76 px below it, less its border and padding.
    let body = app.bounds("desktop.pane.0");
    let list_height = body.height - 52.0 - 204.0 - 76.0 - 18.0;
    assert_eq!(list_bottom - list_top, list_height);
    // The showcase document has headings of its own above the added ones.
    let base = ((app.bounds(&heading(0)).y - list_top) / ROW) as usize;
    let max_scroll = (base + 512) as f32 * ROW - list_height;
    let (x, y) = (open.x + open.width / 2.0, open.y + open.height / 2.0);

    for (delta, offset) in [
        (0.0, 0.0),
        (-5952.0, 5952.0),
        (-1.0e6, max_scroll),
        (ROW, max_scroll - ROW),
        (-1.0e6, max_scroll),
        (1.0e6, 0.0),
    ] {
        app.scroll(x, y, delta);
        let count = mounted();
        assert!(
            (16..=MAX_MOUNTED).contains(&count),
            "{count} rows mounted at offset {offset}"
        );
        // The first added heading at or below the top edge of the list.
        let first = ((offset / ROW) as usize).max(base) - base;
        assert_eq!(
            app.bounds(&heading(first)).y,
            list_top + (base + first) as f32 * ROW - offset,
            "offset {offset}"
        );
        if offset == max_scroll {
            let last = app.bounds(&heading(511));
            assert_eq!(last.y + last.height, list_bottom);
        }
    }

    for (delta, target) in [(-5952.0, 250), (-1.0e6, 511)] {
        app.scroll(x, y, delta);
        let block = format!("page.block.{}", ids[target]);
        assert!(!app.contains(&block));
        app.click(&heading(target));
        assert!(app.contains(&block), "heading {target} revealed");
        assert_eq!(app.route(), DesktopRoute::Doc("doc-arch".into()));
        app.hover(&rail);
    }
}

#[test]
fn outline_rail_keeps_first_visible_heading_when_the_list_shrinks_and_grows() {
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
    let doc = state.store.create_doc("Outline", DocMode::Page, None, 10);
    let ids = add_outline_headings(&mut state, &doc, 90);
    state.open_doc_in_active_pane(&doc);
    let pane = state.split.active().id;
    let app = Shell::with_state(1280, state);
    let prefix = format!("desktop.outline.rail.heading.{pane}.");
    let first_visible_heading = || {
        app.update(|_, window, _| {
            window
                .frame_snapshot()
                .elements
                .iter()
                .filter(|(id, row)| {
                    id.starts_with(&prefix)
                        && row.bounds.y + row.bounds.height > row.content_mask.y
                        && row.bounds.y < row.content_mask.y + row.content_mask.height
                })
                .min_by(|(_, a), (_, b)| a.bounds.y.total_cmp(&b.bounds.y))
                .expect("visible outline heading")
                .0
                .clone()
        })
    };
    let set_tail_type = |kind: &str, now| {
        app.update(|shell, _, cx| {
            let entry = shell.state.store.docs.get_mut(&doc).unwrap();
            entry
                .session
                .structural_edit(now, |page| {
                    for id in &ids[40..] {
                        page.set_block_prop(
                            id,
                            "prop:type",
                            y_octo::SessionValue::Any(y_octo::Any::String(kind.into())),
                            now,
                        )?;
                    }
                    Ok(())
                })
                .unwrap();
            entry.snapshot = entry.session.read_page_snapshot().unwrap();
            entry.revision = entry.session.revision();
            cx.notify();
        });
        app.window.request_frame();
    };

    app.hover(&format!("desktop.outline.rail.{pane}"));
    let center = app.position(&format!("desktop.outline.rail.panel.{pane}"));
    app.scroll(center.x.into(), center.y.into(), -1.0e6);
    let bottom = first_visible_heading();
    let last = format!("{prefix}{}", ids[89]);
    assert!(app.contains(&last));

    set_tail_type("text", 1000);
    let shortened = first_visible_heading();
    assert_ne!(shortened, bottom);
    assert!(!app.contains(&last));
    assert!(app.contains(&format!("{prefix}{}", ids[39])));

    set_tail_type("h2", 2000);
    assert_eq!(first_visible_heading(), shortened);
    assert!(app.contains(&format!("{prefix}{}", ids[40])));
}

// The line ceiling counts this file as production code. This block is test code only.
#[cfg(test)]
mod peer_tag_colors {
    use image::GenericImageView;

    use super::*;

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
            for rgb in [known, UNHYDRATED_TAG_FALLBACK_RGB] {
                let [_, r, g, b] = rgb.to_be_bytes();
                let dot = row.pixels().any(|(_, _, pixel)| pixel.0[..3] == [r, g, b]);
                assert!(dot, "grid {grid}: no tag dot of #{rgb:06x}");
            }
        }
    }
}
