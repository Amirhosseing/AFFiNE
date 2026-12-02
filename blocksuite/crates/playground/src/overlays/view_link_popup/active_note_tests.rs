use ui::{EntityInputHandler as _, point, px};

use crate::{
    PlaygroundMode, PlaygroundView,
    block_flow::FlowRect,
    overlays::{LINK_HOVER_DELAY_MS, TOOLBAR_CHROME_OFFSET, tests::Session},
    rich_text::DecorationKind,
};

use super::{LinkPopupTarget, OverlayEvent, matching_link_subranges, tests::open_links};

const POPUP: &str = "overlay.link_popup";
const URL: &str = "https://same.example/";
const NEW_URL: &str = "https://updated.example/";

fn advance(session: &Session) {
    session
        .platform
        .advance_clock(std::time::Duration::from_millis(LINK_HOVER_DELAY_MS as u64));
    session.platform.run_until_parked();
}

fn link_screen(view: &PlaygroundView, id: &str) -> FlowRect {
    let (_, layout, transform) = view.active_overlay_target().unwrap();
    let block = layout.block(id).unwrap();
    let text = block.body.text.as_ref().unwrap();
    let decoration = text
        .layout
        .decorations()
        .iter()
        .find(|d| {
            matches!(
                d.kind,
                DecorationKind::Link(_) | DecorationKind::ReferenceChip(_)
            )
        })
        .unwrap();
    let b = decoration.bounds;
    transform.unwrap().rect_to_screen(&FlowRect::new(
        block.x + text.x + f32::from(b.origin.x),
        block.y + text.y + f32::from(b.origin.y),
        b.size.width.into(),
        b.size.height.into(),
    ))
}

fn hover(session: &Session, span: FlowRect) -> ui::FrameSnapshot {
    session.pointer(span.x + span.w * 0.5, span.y + span.h * 0.5, false);
    advance(session);
    session.settle()
}

fn check_popup_anchor(frame: &ui::FrameSnapshot, span: FlowRect) {
    let popup = frame.elements[POPUP].bounds;
    let above = (popup.bottom() + TOOLBAR_CHROME_OFFSET - span.y).abs() < 1.0;
    let below = (popup.y - TOOLBAR_CHROME_OFFSET - span.bottom()).abs() < 1.0;
    assert!(above || below, "{popup:?} should sit next to {span:?}");
    assert!(popup.x < span.right() && popup.right() > span.x);
}

fn save_frame(session: &Session, name: &str) {
    if let Some(dir) = std::env::var_os("EDGELESS_EVIDENCE_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        session
            .app
            .update(|cx| {
                session
                    .window
                    .update(cx, |_, window, _| window.render_to_image())
                    .unwrap()
            })
            .unwrap()
            .save(dir.join(name))
            .unwrap();
    }
}

#[test]
fn active_note_link_hover_actions_and_exit_at_camera_zooms() {
    for zoom in [0.75, 0.45, 1.0] {
        let (session, _) = open_links();
        session.view(|view, cx| {
            view.set_mode_immediate(PlaygroundMode::Edgeless, cx);
            view.set_edgeless_camera(-200.0, -140.0, zoom, cx);
        });
        let _ = session.settle();
        session.app.update(|cx| {
            session
                .window
                .update(cx, |view, window, cx| {
                    assert!(view.edgeless_begin_inline_edit("n", window, cx));
                })
                .unwrap();
        });
        let _ = session.settle();

        let link = session.view(|view, _| link_screen(view, "p-two"));
        let frame = hover(&session, link);
        if zoom == 0.75 {
            save_frame(&session, "active-note-link-zoom075.png");
        }
        check_popup_anchor(&frame, link);
        session.click(&frame, "overlay.link_popup.copy");
        assert_eq!(
            session
                .app
                .update(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
                .as_deref(),
            Some(URL)
        );

        session.click(&session.settle(), "overlay.link_popup.edit");
        let editor = session.settle();
        assert!(
            editor
                .elements
                .contains_key("overlay.format_toolbar.link_input")
        );
        session.app.update(|cx| {
            session
                .window
                .update(cx, |view, window, cx| {
                    view.replace_text_in_range(Some(0..URL.len()), NEW_URL, window, cx);
                })
                .unwrap();
        });
        session.click(&session.settle(), "overlay.format_toolbar.link_apply");
        let marks = |url| {
            session.view(|view, _| {
                let (text, _) = view.page().unwrap().read_editable_text("p-two").unwrap();
                matching_link_subranges(&text, 0, 20, url)
            })
        };
        assert_eq!(marks(NEW_URL), [(2, 7)]);
        assert_eq!(marks(URL), [(12, 17)]);
        session.undo();
        assert!(marks(NEW_URL).is_empty());
        assert_eq!(marks(URL), [(2, 7), (12, 17)]);

        // Clear the range left by Undo before opening the hover capsule again.
        session.overlay(OverlayEvent::SetSelection(None));
        let _ = session.settle();
        let link = session.view(|view, _| link_screen(view, "p-two"));
        session.pointer(1100.0, 700.0, false);
        session.click(&hover(&session, link), "overlay.link_popup.more");
        session.click(&session.settle(), "overlay.link_popup.unlink");
        assert_eq!(marks(URL), [(12, 17)]);
        session.undo();
        assert_eq!(marks(URL), [(2, 7), (12, 17)]);

        session.overlay(OverlayEvent::SetSelection(None));
        let _ = session.settle();
        let reference = session.view(|view, _| link_screen(view, "p-ref"));
        let frame = hover(&session, reference);
        check_popup_anchor(&frame, reference);
        assert!(session.view(|view, _| matches!(
            view.overlays.link_popup().map(|p| &p.target),
            Some(LinkPopupTarget::Reference { page_id, .. }) if page_id == "target"
        )));

        // A click outside the Note ends inline editing and dismisses an open capsule.
        let outside = point(px(1100.0), px(700.0));
        session.headless.simulate_click(outside);
        assert!(!session.settle().elements.contains_key(POPUP));
        assert!(session.view(|v, _| v.edgeless.authoring.editing_spatial_block().is_none()));
        assert!(!hover(&session, link).elements.contains_key(POPUP));
    }
}

#[test]
fn active_note_reference_hover_aligns_and_opens_in_offset_pane() {
    use ui::{
        AppContext as _, Application, Entity, HeadlessPlatform, WindowOptions, div, prelude::*,
    };

    use crate::PlaygroundOptions;

    const PANE_X: f32 = 240.0;
    const PANE_Y: f32 = 86.0;

    struct SplitPane(Entity<PlaygroundView>);

    impl Render for SplitPane {
        fn render(&mut self, _: &mut ui::Window, _: &mut ui::Context<Self>) -> impl IntoElement {
            div().relative().size_full().child(
                div()
                    .absolute()
                    .left(px(PANE_X))
                    .top(px(PANE_Y))
                    .w(px(800.0))
                    .h(px(600.0))
                    .child(self.0.clone()),
            )
        }
    }

    let platform = HeadlessPlatform::new(1280, 800, 1.0);
    let app = Application::with_platform(platform.clone()).run_embedded(|cx| {
        crate::register_bundled_fonts(cx).unwrap();
    });
    let win = app.update(|cx| {
        cx.open_window(WindowOptions::default(), |_, cx| {
            let editor = cx.new(|cx| {
                let mut view = PlaygroundView::with_options(
                    PlaygroundOptions {
                        hide_chrome: true,
                        mode: PlaygroundMode::Edgeless,
                        ..Default::default()
                    },
                    cx,
                );
                view.set_document(super::tests::link_document().0, cx);
                view.set_edgeless_camera(-300.0, -180.0, 0.75, cx);
                view
            });
            cx.new(|_| SplitPane(editor))
        })
        .unwrap()
    });
    let headless = platform.windows().into_iter().next().unwrap();
    let frame = || {
        headless.request_frame();
        app.update(|cx| {
            win.update(cx, |_, w, _| w.frame_snapshot().clone())
                .unwrap()
        })
    };
    let _ = frame();
    let _ = frame();
    app.update(|cx| {
        win.update(cx, |host, w, cx| {
            host.0.update(cx, |view, cx| {
                assert_eq!(view.pane_origin(), point(px(PANE_X), px(PANE_Y)));
                assert!(view.edgeless_begin_inline_edit("n", w, cx));
            });
        })
        .unwrap();
    });
    let _ = frame();
    let span = app.update(|cx| {
        win.update(cx, |host, _, cx| link_screen(host.0.read(cx), "p-ref"))
            .unwrap()
    });
    headless.dispatch_input(ui::PlatformInput::MouseMove(ui::MouseMoveEvent {
        position: point(px(span.x + span.w * 0.5), px(span.y + span.h * 0.5)),
        pressed_button: None,
        modifiers: ui::Modifiers::default(),
    }));
    platform.run_until_parked();
    platform.advance_clock(std::time::Duration::from_millis(
        (LINK_HOVER_DELAY_MS + 200.0) as u64,
    ));
    platform.run_until_parked();
    let opened = frame();
    check_popup_anchor(&opened, span);
    let open = opened.elements["overlay.link_popup.open"].bounds;
    headless.simulate_click(point(px(open.x + open.width * 0.5), px(open.center_y())));
    platform.run_until_parked();
    assert!(app.update(|cx| {
        win.update(cx, |host, _, cx| {
            host.0.read(cx).page_id.as_deref() == Some("target")
        })
        .unwrap()
    }));
    assert!(!frame().elements.contains_key(POPUP));
}
