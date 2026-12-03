use std::rc::Rc;

use affine_store::{
    directory::DocMode,
    workspace_db::{NavigationEdit, WorkspaceDb, WorkspaceTag},
};
use blocksuite_playground_doc::schema::BlockSpec;
use ui::{
    AppContext as _, Application, Bounds, HeadlessPlatform, PlatformInput, ScrollDelta,
    ScrollEvent, WindowBounds, WindowOptions, point, px, size,
};
use ui_tokens::{DARK_THEME, LIGHT_THEME, ThemeMode};

use super::{FALLBACK_TAG_RGB, resolve_tag_color};
use crate::{
    DesktopAppState, DesktopRoute, doc_store::DesktopDocStore, doc_store::LocalUpdates,
    register_desktop_fonts, workbench::DesktopShellView, workbench::DocInspectorTab,
};

#[test]
fn inspector_and_sidebar_tag_colors_track_the_theme_and_preserve_literal_rgb() {
    let mut store = DesktopDocStore::seed_showcase("2026-12-02");
    let cases = [
        ("literal", "#E1EEFF", 0xe1eeff),
        ("token", "var(--affine-tag-blue)", 0x084388),
        ("bare-token", "--affine-tag-blue", 0x084388),
    ];
    for (id, color, _) in cases {
        store
            .directory
            .db_mut()
            .edit_navigation(
                &NavigationEdit::CreateTag(WorkspaceTag {
                    id: id.into(),
                    name: id.into(),
                    color: color.into(),
                }),
                1_764_300_950,
            )
            .unwrap()
            .unwrap();
    }
    store.load_navigation();
    store.touch_meta();

    let views = store.views();
    for (id, _, dark) in cases {
        let tag = views.tag(id).expect("sidebar tag");
        for (mode, tokens, expected) in [
            (ThemeMode::Light, &LIGHT_THEME, 0xe1eeff),
            (ThemeMode::Dark, &DARK_THEME, dark),
        ] {
            assert_eq!(tag.color(tokens), expected, "{id} in {mode:?}");
            assert_eq!(
                resolve_tag_color(id, &store, mode),
                expected,
                "{id} in {mode:?}"
            );
        }
    }
    store.tag_colors.insert("cached-only".into(), 0xe1eeff);
    assert!(store.views().tag("cached-only").is_none());
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        assert_eq!(resolve_tag_color("cached-only", &store, mode), 0xe1eeff);
        assert_eq!(resolve_tag_color("missing", &store, mode), FALLBACK_TAG_RGB);
    }
}

#[test]
fn inspector_renders_peer_tags_before_navigation_reload() {
    const DOC_ID: &str = "doc-sync";
    const NOW: i64 = 1_764_301_000;
    let tags = ["architecture".into(), "peer-new".into()];
    let platform = HeadlessPlatform::new(1280, 800, 1.0);
    let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
    let handle = app.update(|cx| {
        register_desktop_fonts(cx).expect("fonts");
        let (mut state, sessions) =
            DesktopAppState::open_local(&Default::default(), ThemeMode::Dark, "2026-12-02", NOW)
                .expect("open workspace");
        state.open_doc_in_active_pane(DOC_ID);
        state.inspector_tab = Some(DocInspectorTab::Info);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.0), px(0.0)),
                    size(px(1280.0), px(800.0)),
                ))),
                ..WindowOptions::default()
            },
            |_, cx| {
                cx.new(|cx| {
                    let mut shell = DesktopShellView::new(state, cx);
                    shell.bind_local_workspaces(
                        sessions,
                        Rc::new(LocalUpdates::default()),
                        NOW,
                        cx,
                    );
                    let store = &mut shell.state.store;
                    let peer_tags = store
                        .with_session(NOW, |session| {
                            let mut dir = session.directory().lock_directory();
                            let db = dir.db_mut();
                            let mut peer = WorkspaceDb::from_root_update_v1(
                                db.space_id(),
                                "u-peer",
                                2,
                                &db.root().encode_update_v1()?,
                                &[],
                            )?;
                            let update = peer.set_page_tags(DOC_ID, &tags)?.unwrap();
                            db.apply_remote_root_update(&update)?;
                            Ok(db.root().get_page(DOC_ID)?.unwrap().tags)
                        })
                        .expect("bound writer")
                        .expect("apply peer update");
                    assert_eq!(peer_tags, tags);
                    store.docs.get_mut(DOC_ID).unwrap().meta.tags = peer_tags;
                    store.touch_meta();
                    assert!(store.views().tag("architecture").is_some());
                    assert!(store.views().tag("peer-new").is_none());
                    shell
                })
            },
        )
        .expect("window")
    });
    platform
        .windows()
        .into_iter()
        .next()
        .unwrap()
        .request_frame();
    platform.run_until_parked();

    app.update(|cx| {
        handle
            .update(cx, |_, window, _| {
                let inspector = window.frame_snapshot().elements["desktop.inspector"].bounds;
                let frame = window.render_to_image().expect("render inspector");
                for (tag, rgb) in [
                    ("architecture", [0x7c, 0x5c, 0xfa]),
                    ("peer-new", [0x64, 0x74, 0x8b]),
                ] {
                    assert!(
                        frame.enumerate_pixels().any(|(x, y, pixel)| {
                            x >= inspector.x as u32
                                && x < (inspector.x + inspector.width) as u32
                                && y < 300
                                && pixel.0[..3] == rgb
                        }),
                        "no color dot for {tag}"
                    );
                }
            })
            .expect("view");
    });
}

#[test]
fn inspector_outline_and_rail_preserve_snapshots_across_scroll_and_body_edits() {
    let platform = HeadlessPlatform::new(1280, 800, 1.0);
    let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
    let handle = app.update(|cx| {
        register_desktop_fonts(cx).expect("fonts");
        let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
        state.inspector_tab = Some(DocInspectorTab::Outline);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.0), px(0.0)),
                    size(px(1280.0), px(800.0)),
                ))),
                ..WindowOptions::default()
            },
            |_, cx| cx.new(|cx| DesktopShellView::new(state, cx)),
        )
        .expect("window")
    });
    let win = platform.windows().into_iter().next().expect("window");
    win.request_frame();
    platform.run_until_parked();

    app.update(|cx| {
        handle
            .update(cx, |_, window, _| {
                let elements = &window.frame_snapshot().elements;
                assert!(elements.contains_key("desktop.inspector"));
                assert!(elements.contains_key("desktop.inspector.heading.h1-1"));
                assert!(elements.contains_key("desktop.inspector.heading.h2-1"));
            })
            .expect("view")
    });

    // Scroll inspector outline and re-render.
    win.dispatch_input(PlatformInput::Scroll(ScrollEvent {
        position: point(px(1160.0), px(300.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-40.0))),
        modifiers: ui::Modifiers::default(),
        touch_phase: ui::TouchPhase::Moved,
        source: ui::ScrollSource::Pointer,
    }));
    win.request_frame();
    platform.run_until_parked();

    // Pure body edit without touching headings.
    app.update(|cx| {
        handle
            .update(cx, |shell, _, cx| {
                let doc_id = shell
                    .state
                    .split
                    .active()
                    .active_route()
                    .doc_id()
                    .expect("doc")
                    .to_owned();
                let now = shell.state.logical_clock_ms + 10;
                shell
                    .state
                    .store
                    .append_paragraph(&doc_id, "Body paragraph edit", now);
                cx.notify();
            })
            .expect("update")
    });
    win.request_frame();
    platform.run_until_parked();

    app.update(|cx| {
        handle
            .update(cx, |_, window, _| {
                let elements = &window.frame_snapshot().elements;
                assert!(elements.contains_key("desktop.inspector.heading.h1-1"));
                assert!(elements.contains_key("desktop.inspector.heading.h2-1"));
            })
            .expect("view")
    });
}

#[test]
fn inspector_outline_empty_state_matches_web_copy() {
    for mode in [DocMode::Page, DocMode::Edgeless] {
        let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
        let doc = state.store.create_doc("Empty Outline", mode, None, 10);
        if mode == DocMode::Edgeless {
            let entry = state.store.docs.get_mut(&doc).unwrap();
            entry
                .session
                .structural_edit(20, |page| {
                    page.add_block(
                        "edgeless-only-note",
                        BlockSpec::Note {
                            xywh: Some("[0,0,400,200]".into()),
                        },
                        Some("root"),
                        None,
                        20,
                    )?;
                    page.set_block_prop(
                        "edgeless-only-note",
                        "prop:displayMode",
                        y_octo::SessionValue::Any(y_octo::Any::String("edgeless".into())),
                        21,
                    )?;
                    Ok(())
                })
                .unwrap();
            entry.snapshot = entry.session.read_page_snapshot().unwrap();
            entry.revision = entry.session.revision();
        }
        state.open_doc_in_active_pane(&doc);
        state.inspector_tab = Some(DocInspectorTab::Outline);

        let platform = HeadlessPlatform::new(1280, 800, 1.0);
        let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
        let handle = app.update(|cx| {
            register_desktop_fonts(cx).expect("fonts");
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.0), px(0.0)),
                        size(px(1280.0), px(800.0)),
                    ))),
                    ..WindowOptions::default()
                },
                |_, cx| cx.new(|cx| DesktopShellView::new(state, cx)),
            )
            .expect("window")
        });
        let win = platform.windows().into_iter().next().expect("window");
        win.request_frame();
        platform.run_until_parked();

        app.update(|cx| {
            handle
                .update(cx, |_, window, _| {
                    let elements = &window.frame_snapshot().elements;
                    let empty = elements
                        .get("desktop.inspector.outline.empty")
                        .expect("empty outline placeholder");
                    assert_eq!(
                        empty.text.as_deref(),
                        Some("Use headings to create a table of contents.")
                    );
                    assert!(!window.rendered_scene().monochrome_sprites.is_empty());
                })
                .expect("view")
        });
    }
}

#[test]
fn inspector_properties_virtualizes_1002_backlinks_and_updates_across_mutations() {
    const MAX_MOUNTED_ROWS: usize = 32;
    let platform = HeadlessPlatform::new(1280, 800, 1.0);
    let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
    let handle = app.update(|cx| {
        register_desktop_fonts(cx).expect("fonts");
        let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
        let existing = state.store.backlinks_for("doc-arch").len();
        let needed = 1002 - existing;
        for i in 0..needed {
            let id = state.store.create_doc(
                format!("Backlink Source {i:04}"),
                DocMode::Page,
                None,
                1_764_400_000 + i as i64,
            );
            // Push duplicate refs to verify deduplication (one row per source doc).
            let refs = &mut state.store.docs.get_mut(&id).unwrap().meta.outgoing_refs;
            refs.push("doc-arch".into());
            refs.push("doc-arch".into());
        }
        state.store.touch_meta();
        assert_eq!(state.store.backlinks_for("doc-arch").len(), 1002);
        state.open_doc_in_active_pane("doc-arch");
        state.inspector_tab = Some(DocInspectorTab::Info);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.0), px(0.0)),
                    size(px(1280.0), px(800.0)),
                ))),
                ..WindowOptions::default()
            },
            |_, cx| cx.new(|cx| DesktopShellView::new(state, cx)),
        )
        .expect("window")
    });
    let win = platform.windows().into_iter().next().expect("window");
    win.request_frame();
    platform.run_until_parked();

    let (first_id, last_id) = app.update(|cx| {
        handle
            .update(cx, |shell, window, _| {
                let backlinks = shell.state.store.backlinks_for("doc-arch");
                assert_eq!(backlinks.len(), 1002);
                let mounted: Vec<_> = window
                    .frame_snapshot()
                    .elements
                    .keys()
                    .filter(|id| id.starts_with("desktop.inspector.backlink."))
                    .cloned()
                    .collect();
                assert!(
                    !mounted.is_empty() && mounted.len() <= MAX_MOUNTED_ROWS,
                    "mounted {} backlinks on first frame",
                    mounted.len()
                );
                let first = backlinks[0].id.clone();
                let last = backlinks[1001].id.clone();
                assert!(
                    mounted.contains(&format!("desktop.inspector.backlink.{first}")),
                    "first backlink missing on initial frame"
                );
                assert!(
                    !mounted.contains(&format!("desktop.inspector.backlink.{last}")),
                    "1002nd backlink should not be mounted at scroll=0"
                );
                (first, last)
            })
            .expect("view")
    });

    // Scroll outer Properties container to bottom and click the 1,002nd backlink.
    win.dispatch_input(PlatformInput::Scroll(ScrollEvent {
        position: point(px(1160.0), px(400.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-1_000_000.0))),
        modifiers: ui::Modifiers::default(),
        touch_phase: ui::TouchPhase::Moved,
        source: ui::ScrollSource::Pointer,
    }));
    win.request_frame();

    let last_pos = app.update(|cx| {
        handle
            .update(cx, |_, window, _| {
                let elements = &window.frame_snapshot().elements;
                let mounted = elements
                    .keys()
                    .filter(|id| id.starts_with("desktop.inspector.backlink."))
                    .count();
                assert!(
                    mounted > 0 && mounted <= MAX_MOUNTED_ROWS,
                    "mounted {mounted} backlinks after scroll to bottom"
                );
                assert!(!elements.contains_key(&format!("desktop.inspector.backlink.{first_id}")));
                let last_el = elements
                    .get(&format!("desktop.inspector.backlink.{last_id}"))
                    .expect("1002nd backlink must be mounted at bottom");
                let b = &last_el.bounds;
                assert!(
                    b.y + b.height <= 800.5,
                    "1002nd row outside viewport: {b:?}"
                );
                point(px(b.x + b.width / 2.0), px(b.y + b.height / 2.0))
            })
            .expect("view")
    });

    win.simulate_click(last_pos);
    win.request_frame();
    app.update(|cx| {
        handle
            .update(cx, |shell, _, _| {
                assert_eq!(
                    shell.state.split.active().active_route(),
                    &DesktopRoute::Doc(last_id.clone())
                );
            })
            .expect("view")
    });

    // Return to doc-arch, scroll to bottom, then rename & trash to verify immediate sync and clamp.
    app.update(|cx| {
        handle
            .update(cx, |shell, _, cx| {
                shell.state.open_doc_in_active_pane("doc-arch");
                cx.notify();
            })
            .expect("view")
    });
    win.request_frame();
    platform.run_until_parked();

    win.dispatch_input(PlatformInput::Scroll(ScrollEvent {
        position: point(px(1160.0), px(400.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-1_000_000.0))),
        modifiers: ui::Modifiers::default(),
        touch_phase: ui::TouchPhase::Moved,
        source: ui::ScrollSource::Pointer,
    }));
    win.request_frame();

    // Rename the 1002nd backlink and trash 900 backlinks -> scroll clamps cleanly and updates immediately.
    let surviving_last = app.update(|cx| {
        handle
            .update(cx, |shell, _, cx| {
                assert!(
                    shell
                        .state
                        .store
                        .rename_doc(&last_id, "Renamed Last Backlink", 10_000)
                );
                let to_trash: Vec<String> = shell
                    .state
                    .store
                    .backlinks_for("doc-arch")
                    .into_iter()
                    .skip(102)
                    .map(|doc| doc.id.clone())
                    .collect();
                for (idx, id) in to_trash.iter().enumerate() {
                    assert!(shell.state.store.trash_doc(id, 20_000 + idx as i64));
                }
                let remaining = shell.state.store.backlinks_for("doc-arch");
                assert_eq!(remaining.len(), 102);
                let new_last = remaining.last().unwrap().id.clone();
                cx.notify();
                new_last
            })
            .expect("view")
    });
    win.request_frame();
    platform.run_until_parked();

    app.update(|cx| {
        handle
            .update(cx, |_, window, _| {
                let elements = &window.frame_snapshot().elements;
                let mounted = elements
                    .keys()
                    .filter(|id| id.starts_with("desktop.inspector.backlink."))
                    .count();
                assert!(mounted > 0 && mounted <= MAX_MOUNTED_ROWS);
                let el = elements
                    .get(&format!("desktop.inspector.backlink.{surviving_last}"))
                    .expect("clamped bottom backlink must be mounted");
                assert!(el.bounds.y + el.bounds.height <= 800.5);
                assert!(!elements.contains_key(&format!("desktop.inspector.backlink.{last_id}")));
            })
            .expect("view")
    });

    // Restore the renamed doc and verify it reappears immediately with its new title.
    app.update(|cx| {
        handle
            .update(cx, |shell, _, cx| {
                assert!(shell.state.store.restore_doc(&last_id, 30_000));
                assert_eq!(
                    shell.state.store.get_doc(&last_id).unwrap().meta.title,
                    "Renamed Last Backlink"
                );
                cx.notify();
            })
            .expect("view")
    });
    win.request_frame();
    platform.run_until_parked();
    win.dispatch_input(PlatformInput::Scroll(ScrollEvent {
        position: point(px(1160.0), px(400.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-1_000_000.0))),
        modifiers: ui::Modifiers::default(),
        touch_phase: ui::TouchPhase::Moved,
        source: ui::ScrollSource::Pointer,
    }));
    win.request_frame();
    app.update(|cx| {
        handle
            .update(cx, |_, window, _| {
                let elements = &window.frame_snapshot().elements;
                let restored = elements
                    .get(&format!("desktop.inspector.backlink.{last_id}"))
                    .expect("restored backlink must be mounted");
                assert_eq!(restored.text.as_deref(), Some("Renamed Last Backlink"));
            })
            .expect("view")
    });

    // Switching workspace immediately clears stale backlinks from the previous workspace.
    app.update(|cx| {
        handle
            .update(cx, |shell, _, cx| {
                assert!(shell.state.store.workspaces.len() >= 2);
                shell.state.switch_workspace(1);
                cx.notify();
            })
            .expect("view")
    });
    win.request_frame();
    platform.run_until_parked();
    app.update(|cx| {
        handle
            .update(cx, |shell, window, _| {
                let expected = shell
                    .state
                    .split
                    .active()
                    .active_route()
                    .doc_id()
                    .map(|id| shell.state.store.backlinks_for(id).len())
                    .unwrap_or(0);
                let mounted = window
                    .frame_snapshot()
                    .elements
                    .keys()
                    .filter(|id| id.starts_with("desktop.inspector.backlink."))
                    .count();
                assert_eq!(mounted, expected);
                assert!(
                    !window
                        .frame_snapshot()
                        .elements
                        .contains_key(&format!("desktop.inspector.backlink.{last_id}"))
                );
            })
            .expect("view")
    });
}
