use std::{cell::RefCell, rc::Rc};

use blocksuite_playground_doc::{
    read::TextAlign as BlockAlign,
    schema::{BlockSpec, ParagraphType},
};
use ui::{
    AppContext as _, Application, Bounds, Direction, HeadlessPlatform, WindowBounds, WindowHandle,
    WindowOptions, point, px, size,
};
use y_octo::{Any, SessionValue};

use super::slice_utf16;
use crate::{
    DocState, PlaygroundOptions, PlaygroundView,
    editor_session::{DocPoint, DocumentSelection},
    theme::register_bundled_fonts,
};

fn ref_slice_utf16(text: &str, start: usize, end: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let s = start.min(units.len());
    let e = end.min(units.len());
    if s >= e {
        String::new()
    } else {
        String::from_utf16_lossy(&units[s..e])
    }
}

#[test]
fn slice_utf16_matches_encode_utf16_across_bmp_surrogates_and_bounds() {
    let samples = [
        "",
        "hello world",
        "a😀b",
        "😀😀",
        "中文🚀测试✨end",
        "x\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}y",
    ];
    for sample in samples {
        let max_u16 = sample.encode_utf16().count();
        for start in 0..=(max_u16 + 2) {
            for end in 0..=(max_u16 + 2) {
                assert_eq!(
                    slice_utf16(sample, start, end),
                    ref_slice_utf16(sample, start, end),
                    "sample={sample:?} start={start} end={end}"
                );
            }
        }
    }
}

fn with_view(
    direction: Direction,
    f: impl FnOnce(&ui::ApplicationHandle, &WindowHandle<PlaygroundView>, &ui::HeadlessWindow),
) {
    let platform = HeadlessPlatform::new(960, 640, 1.0);
    let handle_cell: Rc<RefCell<Option<WindowHandle<PlaygroundView>>>> =
        Rc::new(RefCell::new(None));
    let handle_out = handle_cell.clone();
    let app = Application::with_platform(platform.clone()).run_embedded(move |cx| {
        register_bundled_fonts(cx).expect("fonts");
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.0), px(0.0)),
                        size(px(960.0), px(640.0)),
                    ))),
                    ..Default::default()
                },
                |window, cx| {
                    window.set_root_layout_direction(direction);
                    cx.new(|cx| PlaygroundView::with_options(PlaygroundOptions::default(), cx))
                },
            )
            .expect("open window");
        *handle_out.borrow_mut() = Some(window);
    });
    let window = handle_cell.borrow_mut().take().expect("window");
    let headless_win = platform.windows().into_iter().next().expect("headless win");
    f(&app, &window, &headless_win);
}

#[test]
fn selection_format_reads_inherited_ltr_rtl_and_absorbing_block_selection_alignment() {
    let cases = [
        (Direction::Ltr, Some("center"), None, BlockAlign::Center),
        (Direction::Rtl, None, None, BlockAlign::Right),
        (Direction::Rtl, None, Some("left"), BlockAlign::Left),
    ];
    for (dir, parent_align, child_align, expected) in cases {
        with_view(dir, |app, window, headless_win| {
            let mut doc = DocState::new("align-doc", 91).expect("doc");
            doc.workspace
                .create_page("align-doc", "Align", 1)
                .expect("create page");
            let page = doc.workspace.page_mut("align-doc").expect("page");
            page.add_block(
                "root",
                BlockSpec::Page {
                    title: "Align".into(),
                },
                None,
                None,
                1,
            )
            .expect("root");
            page.add_block(
                "note",
                BlockSpec::Note { xywh: None },
                Some("root"),
                None,
                2,
            )
            .expect("note");
            page.add_block(
                "parent",
                BlockSpec::Paragraph {
                    paragraph_type: ParagraphType::Text,
                    text: "Parent text".into(),
                },
                Some("note"),
                None,
                3,
            )
            .expect("parent");
            if let Some(a) = parent_align {
                page.set_block_prop(
                    "parent",
                    "prop:textAlign",
                    SessionValue::Any(Any::String(a.into())),
                    4,
                )
                .expect("parent align");
            }
            page.add_block(
                "child",
                BlockSpec::Paragraph {
                    paragraph_type: ParagraphType::Text,
                    text: "Child text".into(),
                },
                Some("parent"),
                None,
                5,
            )
            .expect("child");
            if let Some(a) = child_align {
                page.set_block_prop(
                    "child",
                    "prop:textAlign",
                    SessionValue::Any(Any::String(a.into())),
                    6,
                )
                .expect("child align");
            }
            // Extra trailing empty block with opposite alignment to test absorbing-state loop
            // does not skip alignment/anchor computation for remaining blocks.
            page.add_block(
                "tail_empty",
                BlockSpec::Paragraph {
                    paragraph_type: ParagraphType::Text,
                    text: String::new(),
                },
                Some("note"),
                None,
                7,
            )
            .expect("tail");
            let opposite = match expected {
                BlockAlign::Center => "right",
                BlockAlign::Right => "center",
                BlockAlign::Left => "center",
            };
            page.set_block_prop(
                "tail_empty",
                "prop:textAlign",
                SessionValue::Any(Any::String(opposite.into())),
                8,
            )
            .expect("tail align");

            app.update(|cx| {
                window
                    .update(cx, |view, w, cx| {
                        view.set_document(doc, cx);
                        view.change_selection(
                            DocumentSelection {
                                anchor: DocPoint::new("child", 0),
                                focus: DocPoint::new("child", 5),
                            },
                            w,
                            cx,
                        );
                    })
                    .expect("setup");
            });
            headless_win.request_frame();

            app.update(|cx| {
                window
                    .update(cx, |view, w, cx| {
                        let layout = view.flow_layout().expect("layout");
                        let text_fmt = view.selection_format(&layout).expect("text format");
                        assert_eq!(
                            text_fmt.align,
                            Some(expected),
                            "dir={dir:?} parent={parent_align:?} child={child_align:?} text"
                        );
                        assert_eq!(text_fmt.selected_text.as_deref(), Some("Child"));

                        // Whole-block selection on `child` alone matches expected alignment.
                        view.set_block_selection(vec!["child".into()], false, w, cx);
                        let blk_fmt = view.selection_format(&layout).expect("block format");
                        assert_eq!(blk_fmt.align, Some(expected), "dir={dir:?} block single");

                        // Adding `tail_empty` (different alignment) after plain `child` (which
                        // already reaches mark absorbing state) must clear shared alignment
                        // and expand anchor_world to include `tail_empty`.
                        let child_rect = layout.block("child").unwrap().rect();
                        let tail_rect = layout.block("tail_empty").unwrap().rect();
                        view.set_block_selection(
                            vec!["child".into(), "tail_empty".into()],
                            false,
                            w,
                            cx,
                        );
                        let multi_fmt = view.selection_format(&layout).expect("multi block format");
                        assert_eq!(
                            multi_fmt.align, None,
                            "mixed alignment must become None even after marks absorb"
                        );
                        assert!(
                            multi_fmt.anchor_world.bottom() >= tail_rect.bottom() - 0.1
                                && multi_fmt.anchor_world.y <= child_rect.y + 0.1
                        );
                    })
                    .expect("verify");
            });
        });
    }
}

#[test]
fn layout_cache_key_misses_new_rc_with_same_shape_and_duplicate_id_uses_first_row() {
    with_view(Direction::Ltr, |app, window, headless_win| {
        let mut doc = DocState::new("cache-doc", 92).expect("doc");
        doc.workspace
            .create_page("cache-doc", "Cache", 1)
            .expect("create page");
        let page = doc.workspace.page_mut("cache-doc").expect("page");
        page.add_block(
            "root",
            BlockSpec::Page {
                title: "Cache".into(),
            },
            None,
            None,
            1,
        )
        .expect("root");
        page.add_block(
            "note",
            BlockSpec::Note { xywh: None },
            Some("root"),
            None,
            2,
        )
        .expect("note");
        page.add_block(
            "p1",
            BlockSpec::Paragraph {
                paragraph_type: ParagraphType::Text,
                text: "Hello world".into(),
            },
            Some("note"),
            None,
            3,
        )
        .expect("p1");

        app.update(|cx| {
            window
                .update(cx, |view, w, cx| {
                    view.set_document(doc, cx);
                    view.set_block_selection(vec!["p1".into()], false, w, cx);
                })
                .expect("setup");
        });
        headless_win.request_frame();

        app.update(|cx| {
            window
                .update(cx, |view, w, _cx| {
                    let base_layout = view.flow_layout().expect("layout");
                    let p1_orig = base_layout.block("p1").expect("p1");
                    let make_p1 = |x: f32, y: f32| crate::block_flow::FlowBlock {
                        block_id: "p1".to_string(),
                        snapshot_id: p1_orig.snapshot_id.clone(),
                        x,
                        y,
                        has_gutter_chevron: false,
                        body: std::rc::Rc::clone(&p1_orig.body),
                    };
                    let layout_a = std::rc::Rc::new(crate::block_flow::FlowLayout {
                        blocks: vec![make_p1(10.0, 20.0)],
                        width: 800.0,
                        height: 200.0,
                        direction: Direction::Ltr,
                        stats: Default::default(),
                    });
                    let fmt_a = view.selection_format(&layout_a).expect("fmt a");
                    assert_eq!(fmt_a.align, Some(BlockAlign::Left));
                    assert!((fmt_a.anchor_world.x - 10.0).abs() < 0.01);

                    // Drop layout_a before allocating layout_b with identical width, height,
                    // blocks.len(), and doc_rev to verify Weak<FlowLayout> ABA immunity.
                    drop(layout_a);
                    let layout_b = std::rc::Rc::new(crate::block_flow::FlowLayout {
                        blocks: vec![make_p1(58.0, 20.0)],
                        width: 800.0,
                        height: 200.0,
                        direction: Direction::Ltr,
                        stats: Default::default(),
                    });
                    let fmt_b = view.selection_format(&layout_b).expect("fmt b");
                    assert!((fmt_b.anchor_world.x - 58.0).abs() < 0.01);

                    // Flip direction to RTL at the same doc_rev: fresh layout updates align.
                    w.set_root_layout_direction(Direction::Rtl);
                    let layout_rtl = view.ensure_layout(800.0, w).expect("rtl layout");
                    let fmt_rtl = view.selection_format(&layout_rtl).expect("fmt rtl");
                    assert_eq!(fmt_rtl.align, Some(BlockAlign::Right));

                    // Duplicate block_id in layout: first matching row wins for anchor_world.
                    let layout_dup = std::rc::Rc::new(crate::block_flow::FlowLayout {
                        blocks: vec![make_p1(58.0, 20.0), make_p1(999.0, 999.0)],
                        width: 800.0,
                        height: 200.0,
                        direction: Direction::Ltr,
                        stats: Default::default(),
                    });
                    let fmt_dup = view.selection_format(&layout_dup).expect("fmt dup");
                    assert!((fmt_dup.anchor_world.x - 58.0).abs() < 0.01);
                    assert!((fmt_dup.anchor_world.y - 20.0).abs() < 0.01);
                    assert!(fmt_dup.anchor_world.right() < 900.0);

                    // Overlays::reset drops all caches.
                    view.overlays.reset();
                    assert!(view.overlays.format_cache.is_none());
                    assert!(view.overlays.block_format_cache.is_none());
                    assert!(view.overlays.block_selection_rects_cache.is_none());
                })
                .expect("verify");
        });
    });
}
