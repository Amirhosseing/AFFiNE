//! Deterministic tests for the link popup dropdown rows under real clicks, the hover leave
//! delay of the link popup under a moving pointer, and the closing of block toolbar submenus.

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use blocksuite_playground_doc::{
        read::BlockContent,
        schema::{BlockSpec, ParagraphType},
        session::PageDocSession,
    };
    use y_octo::{Any, TextAttributes};

    use crate::{
        HOME_PAGE_ID, PlaygroundTheme, TOPBAR_HEIGHT,
        editor_session::DocPoint,
        overlays::{
            ActiveSelection, BlockToolbarSubmenu, BookmarkCardStyle, BookmarkToolbarAction,
            CalloutAction, LINK_HOVER_DELAY_MS, OverlayEvent, marks_in_range,
        },
        room_client::DocState,
    };

    use super::super::tests::{Session, element, open};

    /// A page with a note `n` whose blocks `build` adds.
    fn open_page(build: impl FnOnce(&mut PageDocSession)) -> Session {
        open_page_at(1280, build)
    }

    fn open_page_at(width: u32, build: impl FnOnce(&mut PageDocSession)) -> Session {
        let session = open(width, 800, PlaygroundTheme::Light);
        let mut state = DocState::new("link-popup-submenus", 93).unwrap();
        state
            .workspace
            .create_page(HOME_PAGE_ID, "Page", 1)
            .unwrap();
        {
            let page = state.workspace.page_mut(HOME_PAGE_ID).unwrap();
            page.add_block(
                "page-root",
                BlockSpec::Page {
                    title: "Page".into(),
                },
                None,
                None,
                1,
            )
            .unwrap();
            page.add_block(
                "n",
                BlockSpec::Note {
                    xywh: Some("[0,0,800,600]".into()),
                },
                Some("page-root"),
                None,
                2,
            )
            .unwrap();
            build(page);
        }
        session.view(|v, cx| v.set_document(state, cx));
        let _ = session.settle();
        session
    }

    fn linked_paragraph(
        page: &mut PageDocSession,
        id: &str,
        text: &str,
        link: (u64, u64),
        url: &str,
    ) {
        page.add_block(
            id,
            BlockSpec::Paragraph {
                paragraph_type: ParagraphType::Text,
                text: text.into(),
            },
            Some("n"),
            None,
            3,
        )
        .unwrap();
        page.format_text(
            id,
            "prop:text",
            link.0,
            link.1,
            TextAttributes::from([("link".to_string(), Any::String(url.into()))]),
            4,
        )
        .unwrap();
    }

    #[test]
    fn long_link_actions_fit_and_submenus_align_to_their_buttons() {
        for width in [320, 360, 960] {
            for direction in [ui::Direction::Ltr, ui::Direction::Rtl] {
                let session = open_page_at(width, |page| {
                    linked_paragraph(
                        page,
                        "link",
                        "Read the guide",
                        (9, 5),
                        "https://editor-handbook.example.com/keyboard-shortcuts",
                    );
                });
                session.app.update(|cx| {
                    session
                        .window
                        .update(cx, |_, window, cx| {
                            window.set_root_layout_direction(direction);
                            cx.notify();
                        })
                        .unwrap()
                });
                session.overlay(OverlayEvent::SetSelection(Some(ActiveSelection::caret(
                    "link", 11,
                ))));
                let frame = session.settle();
                for action in ["open", "edit", "more"] {
                    let bounds = element(&frame, &format!("overlay.link_popup.{action}")).bounds;
                    assert!(
                        bounds.x >= 8.0 && bounds.x + bounds.width <= width as f32 - 8.0,
                        "{width} {direction:?} {action}: {bounds:?}"
                    );
                }
                for action in ["view", "more"] {
                    let trigger = format!("overlay.link_popup.{action}");
                    session.click(&session.settle(), &trigger);
                    let frame = session.settle();
                    let button = element(&frame, &trigger).bounds;
                    let menu = element(&frame, &format!("{trigger}_menu")).bounds;
                    let start = if direction.is_rtl() {
                        button.x + button.width - menu.width
                    } else {
                        button.x
                    };
                    let expected = start.clamp(8.0, width as f32 - menu.width - 8.0);
                    assert!(
                        (menu.x - expected).abs() <= 1.0,
                        "{action} {width} {direction:?} {button:?} {menu:?}"
                    );
                    session.click(&frame, &trigger);
                }
            }
        }
    }

    #[test]
    fn scrolling_an_extra_narrow_link_popup_reveals_more() {
        let session = open_page_at(240, |page| {
            linked_paragraph(
                page,
                "link",
                "Open guide",
                (5, 5),
                "https://example.com/handbook/",
            );
        });
        session.overlay(OverlayEvent::SetSelection(Some(ActiveSelection::caret(
            "link", 7,
        ))));
        let frame = session.settle();
        let bar = element(&frame, "overlay.link_popup").bounds;
        session
            .headless
            .dispatch_input(ui::PlatformInput::Scroll(ui::ScrollEvent {
                position: ui::point(
                    ui::px(bar.x + bar.width / 2.0),
                    ui::px(bar.y + bar.height / 2.0),
                ),
                delta: ui::ScrollDelta::Pixels(ui::point(ui::px(-200.0), ui::px(0.0))),
                modifiers: Default::default(),
                touch_phase: ui::TouchPhase::Moved,
                source: ui::ScrollSource::Pointer,
            }));
        let frame = session.settle();
        let more = element(&frame, "overlay.link_popup.more").bounds;
        assert!(
            more.x >= bar.x && more.x + more.width <= bar.x + bar.width,
            "{more:?} {bar:?}"
        );
        session.click(&frame, "overlay.link_popup.more");
        assert!(
            session
                .settle()
                .elements
                .contains_key("overlay.link_popup.more_menu")
        );
    }

    #[test]
    fn link_popup_view_and_more_rows_act_on_a_real_click() {
        let session = open_page(|page| {
            linked_paragraph(
                page,
                "p-card",
                "Visit AFFiNE docs",
                (6, 6),
                "https://www.affine.pro/docs/",
            );
            linked_paragraph(
                page,
                "p-unlink",
                "Read the guide",
                (9, 5),
                "https://example.com/",
            );
        });

        // `Inline view ▾` -> `Card view`: the press on the row lies outside the capsule.
        session.overlay(OverlayEvent::SetSelection(Some(ActiveSelection::caret(
            "p-card", 8,
        ))));
        let frame = session.settle();
        session.click(&frame, "overlay.link_popup.view");
        let frame = session.settle();
        session.click(&frame, "overlay.link_popup.card");
        let _ = session.settle();
        let note = session.node("n").expect("note");
        let card_at = note
            .children
            .iter()
            .position(|c| matches!(&c.content, BlockContent::Bookmark { url, .. } if url == "https://www.affine.pro/docs/"))
            .expect("Card view adds a bookmark card");
        assert_eq!(
            note.children[card_at - 1].id,
            "p-card",
            "the card goes right below the link"
        );
        assert_eq!(marks_in_range(&session.text("p-card"), 6, 12).link, None);

        // `⋮ More` -> `Remove link`.
        session.overlay(OverlayEvent::SetSelection(Some(ActiveSelection::caret(
            "p-unlink", 11,
        ))));
        let frame = session.settle();
        session.click(&frame, "overlay.link_popup.more");
        let frame = session.settle();
        session.click(&frame, "overlay.link_popup.unlink");
        let _ = session.settle();
        assert_eq!(marks_in_range(&session.text("p-unlink"), 9, 14).link, None);
    }

    #[test]
    fn hover_link_popup_closes_after_leave_delay_while_pointer_keeps_moving() {
        let session = open_page(|page| {
            linked_paragraph(
                page,
                "p-link",
                "Visit AFFiNE site",
                (6, 6),
                "https://affine.pro/",
            );
        });
        let (hx, hy) = session.view(|v, _| {
            let layout = v.flow_layout().unwrap();
            let block = layout.block("p-link").unwrap();
            let geom = v.current_page_geometry(1280.0);
            let caret = block.caret_rect(DocPoint::new("p-link", 8).caret).unwrap();
            (
                geom.column_x + caret.x + 4.0,
                TOPBAR_HEIGHT + caret.y + caret.h * 0.5,
            )
        });
        session.pointer(hx, hy, false);
        session
            .platform
            .advance_clock(Duration::from_millis(LINK_HOVER_DELAY_MS as u64 + 10));
        session.platform.run_until_parked();
        assert!(session.settle().elements.contains_key("overlay.link_popup"));

        // Leave the link and keep moving every 80 ms over empty page space.
        for step in 0..4 {
            session.pointer(1200.0, 700.0 - step as f32 * 6.0, false);
            assert!(
                session.frame().elements.contains_key("overlay.link_popup"),
                "{} ms after leaving the popup is still in its 250 ms leave delay",
                step * 80
            );
            session.platform.advance_clock(Duration::from_millis(80));
            session.platform.run_until_parked();
        }
        assert!(
            !session.settle().elements.contains_key("overlay.link_popup"),
            "320 ms of pointer moves after leaving must close the hover popup"
        );
    }

    #[test]
    fn block_toolbar_submenus_close_on_actions_reselection_and_outside_press() {
        let session = open_page(|page| {
            page.add_block(
                "b-bm",
                BlockSpec::Bookmark {
                    url: "https://affine.pro".into(),
                    title: Some("AFFiNE".into()),
                    description: None,
                },
                Some("n"),
                None,
                3,
            )
            .unwrap();
            page.add_block(
                "b-callout",
                BlockSpec::Callout {
                    icon: "\u{1F4A1}".into(),
                    background_color: Some("grey".into()),
                },
                Some("n"),
                None,
                4,
            )
            .unwrap();
            page.add_block(
                "b-other",
                BlockSpec::Paragraph {
                    paragraph_type: ParagraphType::Text,
                    text: "Other".into(),
                },
                Some("n"),
                None,
                5,
            )
            .unwrap();
        });
        let open_menu = |block: &str, sub: BlockToolbarSubmenu, menu: &str| {
            session.overlay(OverlayEvent::SelectBlock(block.into()));
            session.overlay(OverlayEvent::ToggleBlockSubmenu(sub));
            assert!(session.settle().elements.contains_key(menu), "{menu} opens");
        };
        let cases = [
            (
                "b-bm",
                BlockToolbarSubmenu::BookmarkStyle("b-bm".into()),
                "overlay.bookmark_toolbar.style_menu",
                OverlayEvent::BookmarkToolbarAction {
                    block_id: "b-bm".into(),
                    action: BookmarkToolbarAction::SetStyle(BookmarkCardStyle::List),
                },
            ),
            (
                "b-bm",
                BlockToolbarSubmenu::BookmarkMore("b-bm".into()),
                "overlay.bookmark_toolbar.more_menu",
                OverlayEvent::BookmarkToolbarAction {
                    block_id: "b-bm".into(),
                    action: BookmarkToolbarAction::Copy,
                },
            ),
            (
                "b-callout",
                BlockToolbarSubmenu::CalloutColor("b-callout".into()),
                "overlay.callout_toolbar.color_menu",
                OverlayEvent::CalloutAction {
                    block_id: "b-callout".into(),
                    action: CalloutAction::SetBackground("blue".into()),
                },
            ),
            (
                "b-callout",
                BlockToolbarSubmenu::CalloutMore("b-callout".into()),
                "overlay.callout_toolbar.more_menu",
                OverlayEvent::CalloutAction {
                    block_id: "b-callout".into(),
                    action: CalloutAction::Delete,
                },
            ),
        ];
        for (block, sub, menu, action) in cases {
            open_menu(block, sub, menu);
            session.overlay(action);
            assert!(
                !session.settle().elements.contains_key(menu),
                "{menu} closes after its action"
            );
        }

        // Selecting another block and coming back shows the toolbar without the old submenu.
        open_menu(
            "b-bm",
            BlockToolbarSubmenu::BookmarkMore("b-bm".into()),
            "overlay.bookmark_toolbar.more_menu",
        );
        session.overlay(OverlayEvent::SelectBlock("b-other".into()));
        session.overlay(OverlayEvent::SelectBlock("b-bm".into()));
        let frame = session.settle();
        assert!(frame.elements.contains_key("overlay.bookmark_toolbar"));
        assert!(
            !frame
                .elements
                .contains_key("overlay.bookmark_toolbar.more_menu")
        );

        // A press outside the submenu and its toolbar closes it; a press on the toolbar does not.
        open_menu(
            "b-bm",
            BlockToolbarSubmenu::BookmarkMore("b-bm".into()),
            "overlay.bookmark_toolbar.more_menu",
        );
        let frame = session.settle();
        let bar = element(&frame, "overlay.bookmark_toolbar").bounds;
        session.headless.simulate_click(ui::point(
            ui::px(bar.x + 2.0),
            ui::px(bar.y + bar.height * 0.5),
        ));
        session.platform.run_until_parked();
        assert!(
            session
                .settle()
                .elements
                .contains_key("overlay.bookmark_toolbar.more_menu")
        );
        session
            .headless
            .simulate_click(ui::point(ui::px(1276.0), ui::px(TOPBAR_HEIGHT * 0.5)));
        session.platform.run_until_parked();
        assert!(
            !session
                .settle()
                .elements
                .contains_key("overlay.bookmark_toolbar.more_menu")
        );
    }
}
