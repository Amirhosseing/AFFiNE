//! Integration tests for multi-file media picker ordering, cancel & page/readonly guards,
//! Slash capability gating, touch corner-handle image resize, and ultra-wide/BMP edge cases.

use std::rc::Rc;

use blocksuite_playground_doc::{
    read::{BlockContent, TextAlign as BlockAlign},
    schema::{BlockSpec, ParagraphType},
};
use ui::{
    AppContext, HeadlessPlatform, MouseButton, MouseMoveEvent, MouseUpEvent, PlatformInput,
    TouchEvent, TouchId, TouchPhase, point, px,
};

use super::{
    ImageToolbarAction, OverlayEvent, SlashCommand, tests_image_and_slash_media::open_showcase_view,
};
use crate::{
    DocState, FormFactor, HOME_PAGE_ID, PlaygroundMode, PlaygroundOptions, PlaygroundView,
    editor_session::{DocPoint, DocumentSelection},
};

fn encode_test_png(width: u32, height: u32) -> Vec<u8> {
    let mut img = image::RgbaImage::new(width, height);
    for (x, y, p) in img.enumerate_pixels_mut() {
        *p = image::Rgba([(x * 17) as u8, (y * 29) as u8, (width * 7) as u8, 255]);
    }
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .expect("encode png");
    out
}

fn build_multi_media_doc() -> DocState {
    let mut state = DocState::new("multi-media", 77).unwrap();
    state
        .workspace
        .create_page(HOME_PAGE_ID, "Media", 1)
        .unwrap();
    state
        .workspace
        .create_page("page-other", "Other", 2)
        .unwrap();
    {
        let page = state.workspace.ensure_page(HOME_PAGE_ID).unwrap();
        page.add_block(
            "root",
            BlockSpec::Page {
                title: "Media".into(),
            },
            None,
            None,
            1,
        )
        .unwrap();
        page.add_block(
            "note",
            BlockSpec::Note { xywh: None },
            Some("root"),
            Some(0),
            1,
        )
        .unwrap();
        for (idx, (id, text)) in [
            ("p-top", "Top"),
            ("p-a", ""),
            ("p-mid", "Middle"),
            ("p-b", ""),
            ("p-end", "End"),
        ]
        .into_iter()
        .enumerate()
        {
            page.add_block(
                id,
                BlockSpec::Paragraph {
                    paragraph_type: ParagraphType::Text,
                    text: text.into(),
                },
                Some("note"),
                Some(idx as u64),
                2 + idx as u64,
            )
            .unwrap();
        }
        page.stop_capturing().unwrap();
    }
    {
        let other = state.workspace.ensure_page("page-other").unwrap();
        other
            .add_block(
                "other-root",
                BlockSpec::Page {
                    title: "Other".into(),
                },
                None,
                None,
                1,
            )
            .unwrap();
        other
            .add_block(
                "other-note",
                BlockSpec::Note { xywh: None },
                Some("other-root"),
                Some(0),
                1,
            )
            .unwrap();
        other
            .add_block(
                "other-p",
                BlockSpec::Paragraph {
                    paragraph_type: ParagraphType::Text,
                    text: "Other".into(),
                },
                Some("other-note"),
                Some(0),
                2,
            )
            .unwrap();
        other.stop_capturing().unwrap();
    }
    state
}

fn note_summary(v: &PlaygroundView) -> Vec<String> {
    v.page_snapshot()
        .unwrap()
        .block("note")
        .unwrap()
        .children
        .iter()
        .map(|c| match &c.content {
            BlockContent::Paragraph { text, .. } => format!("P:{}", text.plain),
            BlockContent::Image { width, .. } => format!("IMG:{}", width.unwrap_or(0.0) as i32),
            BlockContent::Attachment { name, .. } => format!("ATT:{name}"),
            _ => "OTHER".into(),
        })
        .collect()
}

#[test]
fn multi_file_picker_ordering_cancel_readonly_and_capability_gating() {
    // 1. Empty paragraph `/image` with 2 files replaces `p-a` and appends second image right after it.
    for (is_image, on_empty) in [(true, true), (false, true), (true, false), (false, false)] {
        let state = build_multi_media_doc();
        let platform = HeadlessPlatform::new(1280, 800, 1.0);
        let app = ui::Application::with_platform(platform.clone()).run_embedded(|cx| {
            crate::register_bundled_fonts(cx).unwrap();
        });
        let win = app.update(|cx| {
            cx.open_window(ui::WindowOptions::default(), |_, cx| {
                cx.new(|cx| {
                    let mut v = PlaygroundView::with_options(PlaygroundOptions::default(), cx);
                    v.set_document(state, cx);
                    v.set_image_picker(Some(Rc::new(|| {})));
                    v.set_attachment_picker(Some(Rc::new(|| {})));
                    v
                })
            })
            .unwrap()
        });
        let hw = platform.windows().into_iter().next().unwrap();
        hw.request_frame();
        let (target_block, offset) = if on_empty {
            (if is_image { "p-a" } else { "p-b" }, 0)
        } else {
            ("p-mid", 6)
        };
        let cmd = if is_image {
            SlashCommand::Image
        } else {
            SlashCommand::Attachment
        };
        app.update(|cx| {
            win.update(cx, |v, w, cx| {
                v.select_document_range(
                    DocumentSelection::caret(DocPoint::new(target_block, offset)),
                    w,
                    cx,
                );
                v.run_slash_command(target_block, cmd, false, w, cx)
                    .unwrap();
            })
            .unwrap();
        });
        hw.request_frame();
        for (idx, name) in [(0u32, "spec.txt"), (1u32, "second.txt")] {
            app.update(|cx| {
                win.update(cx, |v, w, cx| {
                    let ev = if is_image {
                        OverlayEvent::InsertImageBytes {
                            bytes: encode_test_png(16 + 8 * idx, 10),
                            caption: String::new(),
                        }
                    } else {
                        OverlayEvent::InsertAttachmentBytes {
                            name: name.into(),
                            mime_type: "text/plain".into(),
                            bytes: format!("file-{idx}").into_bytes(),
                        }
                    };
                    v.dispatch_overlay(ev, w, cx);
                })
                .unwrap();
            });
            hw.request_frame();
        }
        let summary = app.update(|cx| win.update(cx, |v, _, _| note_summary(v)).unwrap());
        let expected: Vec<&str> = match (is_image, on_empty) {
            (true, true) => vec!["P:Top", "IMG:16", "IMG:24", "P:Middle", "P:", "P:End"],
            (false, true) => vec![
                "P:Top",
                "P:",
                "P:Middle",
                "ATT:spec.txt",
                "ATT:second.txt",
                "P:End",
            ],
            (true, false) => vec!["P:Top", "P:", "P:Middle", "IMG:16", "IMG:24", "P:", "P:End"],
            (false, false) => vec![
                "P:Top",
                "P:",
                "P:Middle",
                "ATT:spec.txt",
                "ATT:second.txt",
                "P:",
                "P:End",
            ],
        };
        assert_eq!(summary, expected);
    }

    // 2. Cancelled picker + caret moved via `select_document_range` clears stale anchor;
    //    `page_readonly` and cross-page navigation reject late deliveries with 0 blob writes;
    //    host without pickers omits `/image` and `/attachment` from `SlashMenu`.
    let state = build_multi_media_doc();
    let platform = HeadlessPlatform::new(1280, 800, 1.0);
    let app = ui::Application::with_platform(platform.clone()).run_embedded(|cx| {
        crate::register_bundled_fonts(cx).unwrap();
    });
    let win = app.update(|cx| {
        cx.open_window(ui::WindowOptions::default(), |_, cx| {
            cx.new(|cx| {
                let mut v = PlaygroundView::with_options(PlaygroundOptions::default(), cx);
                v.set_document(state, cx);
                v
            })
        })
        .unwrap()
    });
    let hw = platform.windows().into_iter().next().unwrap();
    hw.request_frame();

    // Host without pickers: `SlashMenu` omits `image` & `attachment`, and `/image` text is not stripped.
    app.update(|cx| {
        win.update(cx, |v, w, cx| {
            let items = blocksuite_editor::overlays::filter_slash_items_with_caps(
                "",
                true,
                v.can_pick_images(),
                v.can_pick_attachments(),
            );
            assert!(
                !items
                    .iter()
                    .any(|i| i.id == "image" || i.id == "attachment")
            );
            assert!(items.iter().any(|i| i.id == "link"));
            v.select_document_range(DocumentSelection::caret(DocPoint::new("p-a", 0)), w, cx);
            v.run_slash_command("p-a", SlashCommand::Image, false, w, cx)
                .unwrap();
            assert!(v.pending_media_pick.is_none());
        })
        .unwrap();
    });

    // Enable pickers -> open on `p-a` -> cancel & move caret to `p-end` -> delivery lands after `p-end`.
    app.update(|cx| {
        win.update(cx, |v, w, cx| {
            v.set_image_picker(Some(Rc::new(|| {})));
            v.set_attachment_picker(Some(Rc::new(|| {})));
            v.select_document_range(DocumentSelection::caret(DocPoint::new("p-a", 0)), w, cx);
            v.run_slash_command("p-a", SlashCommand::Image, false, w, cx)
                .unwrap();
            assert!(v.pending_media_pick.is_some());
            v.select_document_range(DocumentSelection::caret(DocPoint::new("p-end", 3)), w, cx);
            assert!(v.pending_media_pick.is_none());
            v.dispatch_overlay(
                OverlayEvent::InsertImageBytes {
                    bytes: encode_test_png(20, 10),
                    caption: String::new(),
                },
                w,
                cx,
            );
            assert_eq!(
                note_summary(v),
                vec!["P:Top", "P:", "P:Middle", "P:", "P:End", "IMG:20"]
            );

            // Readonly rejects picked media with 0 new blobs.
            let blobs_before = v.state.blobs.len();
            v.set_page_readonly(true, cx);
            v.dispatch_overlay(
                OverlayEvent::InsertAttachmentBytes {
                    name: "blocked.txt".into(),
                    mime_type: "text/plain".into(),
                    bytes: b"nope".to_vec(),
                },
                w,
                cx,
            );
            assert_eq!(v.state.blobs.len(), blobs_before);

            // Cross-page navigation clears/rejects pending picker bound to HOME_PAGE_ID.
            v.set_page_readonly(false, cx);
            v.select_document_range(DocumentSelection::caret(DocPoint::new("p-a", 0)), w, cx);
            v.run_slash_command("p-a", SlashCommand::Image, false, w, cx)
                .unwrap();
            v.open_linked_doc("page-other", Some(w), cx);
            assert!(v.pending_media_pick.is_none());
        })
        .unwrap();
    });
}

#[test]
fn touch_image_toolbar_and_corner_handle_resize_plus_banner_and_bmp() {
    // 1. Phone touch window (`390x844`): tap image mounts `overlay.image_toolbar` + corner handles,
    //    and touch swipe on `resize_se` resizes the image without scrolling the page.
    let platform = HeadlessPlatform::new(390, 844, 1.0);
    let app = ui::Application::with_platform(platform.clone()).run_embedded(|cx| {
        crate::register_bundled_fonts(cx).unwrap();
    });
    let win = app.update(|cx| {
        cx.open_window(ui::WindowOptions::default(), |_, cx| {
            let mut opts = PlaygroundOptions::for_form_factor(FormFactor::Phone);
            opts.mode = PlaygroundMode::Page;
            cx.new(|cx| PlaygroundView::with_options(opts, cx))
        })
        .unwrap()
    });
    let hw = platform.windows().into_iter().next().unwrap();
    let tick = || {
        platform.run_until_parked();
        hw.request_frame();
        platform.run_until_parked();
    };
    tick();
    app.update(|cx| {
        win.update(cx, |v, _, cx| {
            let y = v
                .flow_layout()
                .unwrap()
                .block("showcase-image")
                .unwrap()
                .rect()
                .y
                .max(0.0);
            v.scroll_y = (y - 380.0).clamp(0.0, (v.max_scroll - 120.0).max(0.0));
            cx.notify();
        })
        .unwrap();
    });
    tick();
    let (scroll_before, orig_w, card) = app.update(|cx| {
        win.update(cx, |v, w, _| {
            let w0 = v
                .flow_layout()
                .unwrap()
                .block("showcase-image")
                .unwrap()
                .body
                .image_box()
                .unwrap()
                .w;
            let b = w.frame_snapshot().elements["page.block.showcase-image.image_card"].bounds;
            (v.scroll_y, w0, b)
        })
        .unwrap()
    });
    let tap_pt = point(
        px(card.x + card.width * 0.5),
        px(card.y + card.height * 0.5),
    );
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        hw.dispatch_input(PlatformInput::Touch(TouchEvent {
            id: TouchId(1),
            phase,
            position: tap_pt,
            predicted_position: None,
            force: None,
        }));
        tick();
    }
    let se = app.update(|cx| {
        win.update(cx, |_, w, _| {
            let snap = w.frame_snapshot();
            assert!(
                snap.elements.contains_key("overlay.image_toolbar"),
                "mobile touch image selection must mount floating image_toolbar"
            );
            snap.elements["page.block.showcase-image.resize_se"].bounds
        })
        .unwrap()
    });
    let sx = se.x + se.width * 0.5;
    let sy = se.y + se.height * 0.5;
    for (phase, x, y) in [
        (TouchPhase::Started, sx, sy),
        (TouchPhase::Moved, sx - 20.0, sy + 6.0),
        (TouchPhase::Moved, sx - 55.0, sy + 12.0),
        (TouchPhase::Ended, sx - 55.0, sy + 12.0),
    ] {
        hw.dispatch_input(PlatformInput::Touch(TouchEvent {
            id: TouchId(2),
            phase,
            position: point(px(x), px(y)),
            predicted_position: None,
            force: None,
        }));
        tick();
    }
    let (scroll_after, touch_w) = app.update(|cx| {
        win.update(cx, |v, _, _| {
            let w1 = match &v
                .page_snapshot()
                .unwrap()
                .block("showcase-image")
                .unwrap()
                .content
            {
                BlockContent::Image { width, .. } => width.unwrap(),
                other => panic!("expected image, got {other:?}"),
            };
            (v.scroll_y, w1)
        })
        .unwrap()
    });
    assert_eq!(
        scroll_before, scroll_after,
        "touch corner resize must not scroll page"
    );
    assert!(
        touch_w < f64::from(orig_w) - 40.0,
        "touch drag on resize_se must shrink image from {orig_w}, got {touch_w}"
    );

    // 2. Ultra-wide `500x5` banner preserves exact `100:1` aspect (`500x5 -> 400x4`), missing-blob
    //    `TurnIntoCardView` is a safe no-op, and BMP blob sniffs `"image/bmp"` + `"image.bmp"`.
    let (_d_plat, d_app, d_win, d_hw) = open_showcase_view();
    d_hw.request_frame();
    d_app.update(|cx| {
        d_win
            .update(cx, |v, w, cx| {
                v.select_document_range(
                    DocumentSelection::caret(DocPoint::new("showcase-intro", 0)),
                    w,
                    cx,
                );
                v.dispatch_overlay(
                    OverlayEvent::InsertImageBytes {
                        bytes: encode_test_png(500, 5),
                        caption: String::new(),
                    },
                    w,
                    cx,
                );
            })
            .unwrap();
    });
    d_hw.request_frame();
    d_app.update(|cx| {
        d_win
            .update(cx, |v, w, cx| {
                let banner_id = v
                    .page_snapshot()
                    .unwrap()
                    .block("showcase-note")
                    .unwrap()
                    .children
                    .iter()
                    .find(|n| {
                        matches!(
                            n.content,
                            BlockContent::Image {
                                width: Some(500.0),
                                ..
                            }
                        )
                    })
                    .unwrap()
                    .id
                    .clone();
                v.dispatch_overlay(OverlayEvent::SelectImageBlock(banner_id.clone()), w, cx);
                v.dispatch_overlay(
                    OverlayEvent::ImageToolbarAction {
                        block_id: banner_id.clone(),
                        action: ImageToolbarAction::Align(BlockAlign::Left),
                    },
                    w,
                    cx,
                );
                v.dispatch_overlay(
                    OverlayEvent::ImageResizeStart {
                        block_id: banner_id.clone(),
                        side: super::ImageResizeSide::Right,
                        start_x: 600.0,
                    },
                    w,
                    cx,
                );
                v.root_mouse_move(
                    &MouseMoveEvent {
                        position: point(px(500.0), px(200.0)),
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Default::default(),
                    },
                    w,
                    cx,
                );
                v.root_mouse_up(
                    &MouseUpEvent {
                        button: MouseButton::Left,
                        position: point(px(500.0), px(200.0)),
                        modifiers: Default::default(),
                        click_count: 1,
                    },
                    w,
                    cx,
                );
                match &v
                    .page_snapshot()
                    .unwrap()
                    .block(&banner_id)
                    .unwrap()
                    .content
                {
                    BlockContent::Image {
                        width,
                        height,
                        source_id,
                        ..
                    } => {
                        assert_eq!((*width, *height), (Some(400.0), Some(4.0)));
                        let src = source_id.clone();
                        v.state.blobs.remove(&src);
                        v.dispatch_overlay(
                            OverlayEvent::ImageToolbarAction {
                                block_id: banner_id.clone(),
                                action: ImageToolbarAction::TurnIntoCardView,
                            },
                            w,
                            cx,
                        );
                        assert!(
                            v.page_snapshot().unwrap().block(&banner_id).is_some(),
                            "missing blob must leave affine:image intact"
                        );
                        v.state
                            .blobs
                            .insert(src, std::sync::Arc::new(b"BMfakebmpdata".to_vec()));
                        v.dispatch_overlay(
                            OverlayEvent::ImageToolbarAction {
                                block_id: banner_id.clone(),
                                action: ImageToolbarAction::TurnIntoCardView,
                            },
                            w,
                            cx,
                        );
                    }
                    other => panic!("expected banner image, got {other:?}"),
                }
                let att_id = v.block_selection()[0].clone();
                match &v.page_snapshot().unwrap().block(&att_id).unwrap().content {
                    BlockContent::Attachment {
                        name, mime_type, ..
                    } => {
                        assert_eq!(name, "image.bmp");
                        assert_eq!(mime_type, "image/bmp");
                    }
                    other => panic!("expected bmp attachment, got {other:?}"),
                }
            })
            .unwrap();
    });
}
