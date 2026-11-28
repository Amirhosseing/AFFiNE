//! End-to-end tests for E1 EditorWidgets:
//! - C-E4-1: Unified command registry, desktop Slash `Other Headings ▸` submenu + `Page` group + 390px scroll + flat filtering
//! - FormatToolbar `Turn into ▾` + 9+9 Highlight palette + `@` menu scroll
//! - Desktop & mobile `link-popup` / `reference-popup` lightweight capsule
//! - C-E1-2: Code copy fixed 28x28 in-place feedback + C-E2-Mobile single exclusive bottom slot

use blocksuite_playground_doc::{
    read::BlockContent,
    schema::{BlockSpec, ParagraphType},
};
use ui::{PlatformInput, TouchEvent, TouchId, TouchPhase, point, px};
use y_octo::{Any, TextAttributes};

use crate::{
    FormFactor, HOME_PAGE_ID, PlaygroundOptions, PlaygroundTheme,
    block_flow::page_geometry,
    directory::{EditorDocId, EditorDocMode, EditorDocSummary, InMemoryDocDirectory},
    overlays::{
        ActiveSelection, COPIED_MS, FormatAction, HighlightColor, LinkPopupAction, OverlayEvent,
        SLASH_MENU_MAX_HEIGHT, TURN_INTO_PANEL_ITEMS, marks_in_range, slash_entries_for,
        slash_item_const,
    },
    room_client::DocState,
};

use super::tests::{element, open};

#[test]
fn e1_slash_other_headings_submenu_page_group_and_flat_filter() {
    // 1. Unfiltered desktop entries collapse H4-H6 into `Other Headings ▸` and include `Page`.
    let unfiltered = slash_entries_for("", true);
    assert!(unfiltered.iter().any(|e| e.id() == "h3"));
    assert!(unfiltered.iter().any(|e| e.id() == "other_headings"));
    assert!(!unfiltered.iter().any(|e| e.id() == "h4"));
    assert!(
        unfiltered
            .iter()
            .any(|e| e.group() == "Page" && e.id() == "new_doc")
    );
    assert!(
        unfiltered
            .iter()
            .any(|e| e.group() == "Page" && e.id() == "linked_doc")
    );

    // 2. Filtering flattens H4-H6 directly so every heading is one filter away.
    let filtered_h5 = slash_entries_for("h5", true);
    assert!(filtered_h5.iter().any(|e| e.id() == "h5"));
    assert!(!filtered_h5.iter().any(|e| e.id() == "other_headings"));

    // 3. Mobile Turn into stays flat and reuses SLASH_ITEMS icons.
    assert!(TURN_INTO_PANEL_ITEMS.iter().any(|i| i.id == "h4"));
    assert!(TURN_INTO_PANEL_ITEMS.iter().any(|i| i.id == "h6"));
    assert_eq!(
        TURN_INTO_PANEL_ITEMS
            .iter()
            .find(|i| i.id == "h4")
            .unwrap()
            .icon,
        slash_item_const("h4").icon
    );

    // 4. Desktop Slash menu renders <= 390px maxHeight, opens `Other Headings ▸` submenu,
    //    and executes H5 in one undo step.
    let session = open(1280, 800, PlaygroundTheme::Light);
    let block = "showcase-intro";
    session.overlay(OverlayEvent::OpenSlashMenu {
        block_id: block.into(),
        utf16_offset: 0,
        anchor: None,
    });
    let frame = session.settle();
    let menu = element(&frame, "overlay.slash_menu");
    assert!(
        menu.bounds.height <= SLASH_MENU_MAX_HEIGHT + 0.5,
        "slash menu height {} must stay <= {SLASH_MENU_MAX_HEIGHT}",
        menu.bounds.height
    );
    assert!(
        frame
            .elements
            .contains_key("overlay.slash_menu.item.other_headings")
    );
    assert!(!frame.elements.contains_key("overlay.slash_menu.submenu"));

    // Click `Other Headings ▸` to expand H4-H6 submenu.
    session.click(&frame, "overlay.slash_menu.item.other_headings");
    let sub_frame = session.frame();
    assert!(
        sub_frame
            .elements
            .contains_key("overlay.slash_menu.submenu")
    );
    assert!(
        sub_frame
            .elements
            .contains_key("overlay.slash_menu.item.h4")
    );
    assert!(
        sub_frame
            .elements
            .contains_key("overlay.slash_menu.item.h5")
    );
    assert!(
        sub_frame
            .elements
            .contains_key("overlay.slash_menu.item.h6")
    );

    // Execute H5 from submenu -> converts block in 1 undo step.
    session.click(&sub_frame, "overlay.slash_menu.item.h5");
    assert!(matches!(
        session.node(block).map(|n| n.content),
        Some(BlockContent::Paragraph {
            kind: ParagraphType::H5,
            ..
        })
    ));
    session.undo();
    assert!(matches!(
        session.node(block).map(|n| n.content),
        Some(BlockContent::Paragraph {
            kind: ParagraphType::Text,
            ..
        })
    ));
}

#[test]
fn e1_format_toolbar_turn_into_highlight_and_at_menu_scroll() {
    let session = open(1280, 800, PlaygroundTheme::Light);
    let block = "showcase-intro";
    session.overlay(OverlayEvent::SetSelection(Some(ActiveSelection {
        block_id: block.into(),
        start_utf16: 0,
        end_utf16: 5,
    })));
    let frame = session.settle();
    assert!(
        frame
            .elements
            .contains_key("overlay.format_toolbar.turn_into")
    );
    assert!(
        frame
            .elements
            .contains_key("overlay.format_toolbar.highlight")
    );

    // 1. Highlight 9+9 color palette writes standard delta attributes & supports Default clear.
    session.click(&frame, "overlay.format_toolbar.highlight");
    let hl_frame = session.frame();
    assert!(
        hl_frame
            .elements
            .contains_key("overlay.format_toolbar.highlight_menu")
    );
    assert!(
        hl_frame
            .elements
            .contains_key("overlay.format_toolbar.highlight.color.red")
    );
    assert!(
        hl_frame
            .elements
            .contains_key("overlay.format_toolbar.highlight.background.yellow")
    );

    session.click(&hl_frame, "overlay.format_toolbar.highlight.color.red");
    let m1 = marks_in_range(&session.text(block), 0, 5);
    assert_eq!(m1.color.as_deref(), HighlightColor::Red.fg_css_var());

    session.overlay(OverlayEvent::Format(FormatAction::Highlight));
    let hl_frame2 = session.frame();
    session.click(
        &hl_frame2,
        "overlay.format_toolbar.highlight.background.yellow",
    );
    let m2 = marks_in_range(&session.text(block), 0, 5);
    assert_eq!(
        m2.background.as_deref(),
        HighlightColor::Yellow.bg_css_var()
    );

    // Undo clears background in one step.
    session.undo();
    assert_eq!(marks_in_range(&session.text(block), 0, 5).background, None);

    // 2. Turn into dropdown converts block in one undo step.
    session.overlay(OverlayEvent::Format(FormatAction::TurnInto));
    let ti_frame = session.frame();
    assert!(
        ti_frame
            .elements
            .contains_key("overlay.format_toolbar.turn_into_menu")
    );
    session.click(&ti_frame, "overlay.format_toolbar.turn_into.h2");
    assert!(matches!(
        session.node(block).map(|n| n.content),
        Some(BlockContent::Paragraph {
            kind: ParagraphType::H2,
            ..
        })
    ));
    session.undo();
    assert!(matches!(
        session.node(block).map(|n| n.content),
        Some(BlockContent::Paragraph {
            kind: ParagraphType::Text,
            ..
        })
    ));

    // 3. `@` linked-doc menu scrolls past 6 items and follows keyboard Down navigation.
    let mut dir = InMemoryDocDirectory::new();
    for i in 0..12 {
        dir.upsert(EditorDocSummary {
            id: EditorDocId(format!("doc-{i:02}")),
            title: format!("Workspace Note {i:02}"),
            mode: EditorDocMode::Page,
            updated_at_ms: 100 + i as i64,
        });
    }
    session.app.update(|cx| {
        session
            .window
            .update(cx, |v, _, _| v.set_doc_directory(Box::new(dir)))
            .unwrap();
    });
    session.overlay(OverlayEvent::SetSelection(Some(ActiveSelection::caret(
        block, 0,
    ))));
    session.overlay(OverlayEvent::OpenLinkedDocMenu {
        block_id: block.into(),
        query: String::new(),
    });
    let _ = session.settle();
    for _ in 0..8 {
        session.key("down");
    }
    let scrolled = session.frame();
    assert!(
        scrolled
            .elements
            .contains_key("overlay.linked_doc_menu.item.8"),
        "@ menu must scroll to reveal item 8 beyond the old 6-item cap"
    );
    assert!(element(&scrolled, "overlay.linked_doc_menu.item.8").focused);
}

#[test]
fn e1_code_copy_fixed_28px_and_link_popup_desktop_and_mobile() {
    // 1. Code copy button keeps fixed 28x28 width, never shifts Wrap, shows toast, reverts after 1.5s.
    let session = open(1280, 1400, PlaygroundTheme::Light);
    let code_id = "showcase-code";
    let frame0 = session.frame();
    let code_bounds = element(&frame0, &format!("page.block.{code_id}")).bounds;
    session.pointer(code_bounds.x + 16.0, code_bounds.y + 16.0, false);
    let hovered = session.frame();
    let copy_before = element(&hovered, &format!("page.block.{code_id}.copy")).bounds;
    let wrap_before = element(&hovered, &format!("page.block.{code_id}.wrap")).bounds;
    assert_eq!(copy_before.width, 28.0);
    assert_eq!(copy_before.height, 28.0);

    session.click(&hovered, &format!("page.block.{code_id}.copy"));
    let copied_frame = session.frame();
    let copy_after = element(&copied_frame, &format!("page.block.{code_id}.copy"));
    let wrap_after = element(&copied_frame, &format!("page.block.{code_id}.wrap")).bounds;
    assert_eq!(
        copy_after.bounds.width, 28.0,
        "Copy button must stay fixed 28px when copied"
    );
    assert_eq!(copy_after.bounds.height, 28.0);
    assert_eq!(
        wrap_after.x, wrap_before.x,
        "Wrap button must not shift horizontally when Copy is clicked"
    );
    assert_eq!(copy_after.text.as_deref(), Some("Copied"));
    assert!(
        copied_frame
            .elements
            .contains_key("overlay.context_menu.toast")
    );

    session
        .platform
        .advance_clock(std::time::Duration::from_millis(COPIED_MS + 50));
    session.platform.run_until_parked();
    let reverted = session.frame();
    assert_eq!(
        element(&reverted, &format!("page.block.{code_id}.copy"))
            .text
            .as_deref(),
        Some("Copy")
    );

    // 2. Link popup on desktop caret: Open / Edit / Copy / Unlink without stealing focus.
    let mut state = DocState::new("e1-link-popup", 77).unwrap();
    state
        .workspace
        .create_page(HOME_PAGE_ID, "Links", 1)
        .unwrap();
    {
        let page = state.workspace.page_mut(HOME_PAGE_ID).unwrap();
        page.add_block(
            "r",
            BlockSpec::Page {
                title: "Links".into(),
            },
            None,
            None,
            1,
        )
        .unwrap();
        page.add_block("n", BlockSpec::Note { xywh: None }, Some("r"), None, 2)
            .unwrap();
        page.add_block(
            "p-link",
            BlockSpec::Paragraph {
                paragraph_type: ParagraphType::Text,
                text: "Visit AFFiNE docs today".into(),
            },
            Some("n"),
            None,
            3,
        )
        .unwrap();
        page.format_text(
            "p-link",
            "prop:text",
            6,
            11,
            TextAttributes::from([("link".to_string(), Any::String("https://affine.pro".into()))]),
            4,
        )
        .unwrap();
    }
    session.app.update(|cx| {
        session
            .window
            .update(cx, |v, _, cx| v.set_document(state, cx))
            .unwrap();
    });
    session.overlay(OverlayEvent::SetSelection(Some(ActiveSelection::caret(
        "p-link", 8,
    ))));
    let popup_frame = session.settle();
    assert!(popup_frame.elements.contains_key("overlay.link_popup"));
    assert!(popup_frame.elements.contains_key("overlay.link_popup.open"));
    assert!(popup_frame.elements.contains_key("overlay.link_popup.edit"));
    assert!(popup_frame.elements.contains_key("overlay.link_popup.copy"));
    assert!(
        popup_frame
            .elements
            .contains_key("overlay.link_popup.unlink")
    );

    // Unlink removes link mark in 1 undo step.
    session.overlay(OverlayEvent::LinkPopupAction(LinkPopupAction::Unlink));
    assert_eq!(marks_in_range(&session.text("p-link"), 6, 17).link, None);
    session.undo();
    assert_eq!(
        marks_in_range(&session.text("p-link"), 6, 17)
            .link
            .as_deref(),
        Some("https://affine.pro")
    );

    // 3. Mobile edit-mode single tap on link opens capsule without jumping; read-only jumps.
    let mut mobile_state = DocState::new("e1-mobile-link", 78).unwrap();
    mobile_state
        .workspace
        .create_page(HOME_PAGE_ID, "MobileLinks", 1)
        .unwrap();
    {
        let page = mobile_state.workspace.page_mut(HOME_PAGE_ID).unwrap();
        page.add_block(
            "r",
            BlockSpec::Page {
                title: "MobileLinks".into(),
            },
            None,
            None,
            1,
        )
        .unwrap();
        page.add_block("n", BlockSpec::Note { xywh: None }, Some("r"), None, 2)
            .unwrap();
        page.add_block(
            "p-link",
            BlockSpec::Paragraph {
                paragraph_type: ParagraphType::Text,
                text: "AFFiNE".into(),
            },
            Some("n"),
            None,
            3,
        )
        .unwrap();
        page.format_text(
            "p-link",
            "prop:text",
            0,
            6,
            TextAttributes::from([("link".to_string(), Any::String("https://affine.pro".into()))]),
            4,
        )
        .unwrap();
    }
    let mobile = super::tests::open_with_options(
        390,
        844,
        PlaygroundOptions {
            theme: PlaygroundTheme::Light,
            form_factor: FormFactor::Phone,
            native_selection_ui: true,
            ..Default::default()
        },
    );
    mobile.app.update(|cx| {
        mobile
            .window
            .update(cx, |v, _, cx| v.set_document(mobile_state, cx))
            .unwrap();
    });
    let _ = mobile.frame();
    let (lx, ly) = mobile.app.update(|cx| {
        mobile
            .window
            .read_with(cx, |v, _| {
                let layout = v.flow_layout().unwrap();
                let b = layout.block("p-link").unwrap();
                let geom = page_geometry(390.0);
                (
                    geom.column_x + b.x + 20.0,
                    crate::TOPBAR_HEIGHT + b.y + 10.0,
                )
            })
            .unwrap()
    });
    let tap = |id: u64| {
        mobile
            .headless
            .dispatch_input(PlatformInput::Touch(TouchEvent {
                id: TouchId(id),
                phase: TouchPhase::Started,
                position: point(px(lx), px(ly)),
                predicted_position: None,
                force: None,
            }));
        mobile
            .headless
            .dispatch_input(PlatformInput::Touch(TouchEvent {
                id: TouchId(id),
                phase: TouchPhase::Ended,
                position: point(px(lx), px(ly)),
                predicted_position: None,
                force: None,
            }));
    };
    tap(1);
    let after_tap = mobile.settle();
    let jumped_in_edit = mobile.app.update(|cx| {
        mobile
            .window
            .read_with(cx, |v, _| v.last_opened_link_url().map(str::to_string))
            .unwrap()
    });
    assert!(
        jumped_in_edit.is_none(),
        "mobile edit-mode single tap must open link-popup, not jump immediately"
    );
    assert!(after_tap.elements.contains_key("overlay.link_popup"));

    // Read-only single tap opens directly (advance clock past double-tap window first).
    mobile
        .platform
        .advance_clock(std::time::Duration::from_millis(700));
    mobile.app.update(|cx| {
        mobile
            .window
            .update(cx, |v, _, cx| v.set_page_readonly(true, cx))
            .unwrap();
    });
    let _ = mobile.frame();
    tap(2);
    let _ = mobile.frame();
    let jumped_in_ro = mobile.app.update(|cx| {
        mobile
            .window
            .read_with(cx, |v, _| v.last_opened_link_url().map(str::to_string))
            .unwrap()
    });
    assert_eq!(jumped_in_ro.as_deref(), Some("https://affine.pro"));
}
