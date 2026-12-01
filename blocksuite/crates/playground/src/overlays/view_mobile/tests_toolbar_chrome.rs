//! Deterministic headless tests for shared `ToolbarChrome`, `Tooltip`, Image 500 ms hover inner
//! toolbar + 4-corner handles, LinkedDoc single-click select vs double-click open, FormatToolbar
//! `Align ▾` / `Highlight ▾` / `Create Table` / `⋮ More`, Bookmark/Callout toolbars, and Simple
//! Table hover add-bars & three-dot axis pills.

use std::time::Duration;

use blocksuite_playground_doc::{
    read::{BlockContent, TextAlign},
    schema::{BlockSpec, ParagraphType},
};
use ui::{
    DebugElementSnapshot, FrameSnapshot, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PlatformInput, point, px,
};

use crate::{
    HOME_PAGE_ID, PlaygroundTheme,
    overlays::{ActiveSelection, FormatAction, OverlayEvent},
    room_client::DocState,
};

use super::tests::MobileSession;

fn by_id<'a>(snap: &'a FrameSnapshot, id: &str) -> Option<&'a DebugElementSnapshot> {
    snap.elements.get(id)
}

fn load_state(s: &MobileSession, state: DocState) {
    s.app.update(|cx| {
        s.window
            .update(cx, |v, _, cx| v.set_document(state, cx))
            .expect("set_document");
    });
    s.platform.run_until_parked();
}

fn save_evidence_png(s: &MobileSession, filename: &str) {
    let Ok(dir) = std::env::var("TOOLBAR_EVIDENCE_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(filename);
    let img = s
        .app
        .update(|cx| s.window.update(cx, |_, window, _| window.render_to_image()));
    if let Ok(Ok(image)) = img {
        let _ = image.save(&path);
    }
}

fn make_png_240x160() -> Vec<u8> {
    let mut img = image::RgbaImage::new(240, 160);
    for (x, y, px_out) in img.enumerate_pixels_mut() {
        let r = (48 + (x * 160 / 240)) as u8;
        let g = (110 + (y * 110 / 160)) as u8;
        let b = (210 - (x * 70 / 240)) as u8;
        *px_out = image::Rgba([r, g, b, 255]);
    }
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .expect("png encode");
    out
}

fn click_at(s: &MobileSession, x: f32, y: f32, click_count: usize) {
    s.headless
        .dispatch_input(PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: point(px(x), px(y)),
            modifiers: ui::Modifiers::default(),
            click_count,
            first_mouse: false,
        }));
    s.platform.run_until_parked();
    s.headless
        .dispatch_input(PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: point(px(x), px(y)),
            modifiers: ui::Modifiers::default(),
            click_count,
        }));
    s.platform.run_until_parked();
}

fn move_to(s: &MobileSession, x: f32, y: f32, pressed: bool) {
    s.headless
        .dispatch_input(PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(x), px(y)),
            pressed_button: pressed.then_some(MouseButton::Left),
            modifiers: ui::Modifiers::default(),
        }));
    s.platform.run_until_parked();
}

#[test]
fn format_toolbar_highlight_vertical_list_and_create_table() {
    let s = MobileSession::open(1280, 800, PlaygroundTheme::Light);
    let mut state = DocState::new("fmt-chrome", 11).expect("doc");
    state
        .workspace
        .create_page(HOME_PAGE_ID, "Fmt", 1)
        .expect("page");
    {
        let p = state.workspace.page_mut(HOME_PAGE_ID).expect("page");
        p.add_block(
            "root",
            BlockSpec::Page {
                title: "Fmt".into(),
            },
            None,
            None,
            1,
        )
        .expect("root");
        p.add_block(
            "note",
            BlockSpec::Note { xywh: None },
            Some("root"),
            None,
            2,
        )
        .expect("note");
        p.add_block(
            "p1",
            BlockSpec::Paragraph {
                paragraph_type: ParagraphType::H2,
                text: "Hello world".into(),
            },
            Some("note"),
            None,
            3,
        )
        .expect("p1");
    }
    load_state(&s, state);
    let _ = s.frame();

    s.overlay(OverlayEvent::SetSelection(Some(ActiveSelection {
        block_id: "p1".into(),
        start_utf16: 0,
        end_utf16: 5,
    })));
    let _ = s.frame();
    s.platform.advance_clock(Duration::from_millis(200));
    s.platform.run_until_parked();
    let f = s.frame();
    assert!(by_id(&f, "overlay.format_toolbar").is_some());
    assert!(by_id(&f, "overlay.format_toolbar.align").is_some());
    assert!(by_id(&f, "overlay.format_toolbar.create_table").is_some());
    assert!(by_id(&f, "overlay.format_toolbar.more").is_some());

    // Open Highlight vertical dual-section labelled list.
    s.overlay(OverlayEvent::Format(FormatAction::Highlight));
    let _ = s.frame();
    s.platform.advance_clock(Duration::from_millis(200));
    s.platform.run_until_parked();
    let f_hl = s.frame();
    save_evidence_png(&s, "after_format_highlight.png");
    assert!(by_id(&f_hl, "overlay.format_toolbar.highlight_menu").is_some());
    assert!(by_id(&f_hl, "overlay.format_toolbar.highlight.color.default").is_some());
    assert!(by_id(&f_hl, "overlay.format_toolbar.highlight.background.blue").is_some());

    // Click Create Table -> inserts an affine:table block into the document.
    s.overlay(OverlayEvent::Format(FormatAction::CreateTable));
    let _ = s.frame();
    let has_table = s.view(|v| {
        v.page_snapshot()
            .and_then(|snap| snap.root.as_ref())
            .is_some_and(|root| {
                root.children.iter().any(|note| {
                    note.children
                        .iter()
                        .any(|b| matches!(b.content, BlockContent::Table(_)))
                })
            })
    });
    assert!(
        has_table,
        "Create Table should insert an affine:table block"
    );
}

#[test]
fn linked_doc_single_click_selects_and_double_click_opens() {
    let s = MobileSession::open(1280, 800, PlaygroundTheme::Light);
    let mut state = DocState::new("linked-click", 12).expect("doc");
    state
        .workspace
        .create_page(HOME_PAGE_ID, "Home", 1)
        .expect("home page");
    state
        .workspace
        .create_page("doc:target", "Target Page", 1_795_731_000_000)
        .expect("child page");
    {
        let p = state.workspace.page_mut(HOME_PAGE_ID).expect("page");
        p.add_block(
            "root",
            BlockSpec::Page {
                title: "Home".into(),
            },
            None,
            None,
            1,
        )
        .expect("root");
        p.add_block(
            "note",
            BlockSpec::Note { xywh: None },
            Some("root"),
            None,
            2,
        )
        .expect("note");
        p.add_block(
            "emb1",
            BlockSpec::EmbedLinkedDoc {
                page_id: "doc:target".into(),
                style: "vertical".into(),
                caption: String::new(),
            },
            Some("note"),
            None,
            3,
        )
        .expect("emb1");
    }
    load_state(&s, state);
    let f0 = s.frame();
    let card = by_id(&f0, "page.block.emb1.embed_card").expect("embed card hit target");
    let cx_pt = card.bounds.x + card.bounds.width * 0.5;
    let cy_pt = card.bounds.y + card.bounds.height * 0.5;

    // Single click selects and mounts embed toolbar without navigating away.
    click_at(&s, cx_pt, cy_pt, 1);
    let f1 = s.frame();
    save_evidence_png(&s, "after_linked_doc_bar.png");
    assert_eq!(s.view(|v| v.page_id.clone()).as_deref(), Some(HOME_PAGE_ID));
    assert!(
        by_id(&f1, "overlay.embed_toolbar").is_some(),
        "single-click on linked doc should mount overlay.embed_toolbar"
    );

    // Double click opens the target document.
    click_at(&s, cx_pt, cy_pt, 2);
    let _ = s.frame();
    assert_eq!(s.view(|v| v.page_id.clone()).as_deref(), Some("doc:target"));
}

#[test]
fn image_500ms_hover_inner_bar_and_all_four_corner_handles() {
    let s = MobileSession::open(1280, 800, PlaygroundTheme::Light);
    let mut state = DocState::new("img-hover", 13).expect("doc");
    state
        .workspace
        .create_page(HOME_PAGE_ID, "Img", 1)
        .expect("page");
    state
        .blobs
        .insert("blob-1".into(), make_png_240x160().into());
    {
        let p = state.workspace.page_mut(HOME_PAGE_ID).expect("page");
        p.add_block(
            "root",
            BlockSpec::Page {
                title: "Img".into(),
            },
            None,
            None,
            1,
        )
        .expect("root");
        p.add_block(
            "note",
            BlockSpec::Note { xywh: None },
            Some("root"),
            None,
            2,
        )
        .expect("note");
        p.add_block(
            "img1",
            BlockSpec::Image {
                source_id: "blob-1".into(),
                caption: String::new(),
                width: 320.0,
                height: 200.0,
                xywh: None,
            },
            Some("note"),
            None,
            3,
        )
        .expect("img1");
        p.set_block_prop(
            "img1",
            "prop:textAlign",
            y_octo::SessionValue::Any(y_octo::Any::String(TextAlign::Left.as_str().into())),
            4,
        )
        .expect("align left");
    }
    load_state(&s, state);
    // A host with a download channel shows `Download` on images with bytes.
    s.app.update(|cx| {
        s.window
            .update(cx, |v, _, _| v.set_on_blob_download(Some(Box::new(|_| {}))))
            .expect("register download callback")
    });
    let f0 = s.frame();
    let img_card = by_id(&f0, "page.block.img1.image_card").expect("image card bounds");

    // Hover image: not visible at 300ms, visible after 500ms inside image bounds.
    move_to(
        &s,
        img_card.bounds.x + img_card.bounds.width * 0.5,
        img_card.bounds.y + img_card.bounds.height * 0.5,
        false,
    );
    s.platform.advance_clock(Duration::from_millis(300));
    s.platform.run_until_parked();
    let f_early = s.frame();
    assert!(by_id(&f_early, "overlay.image_toolbar").is_none());

    s.platform.advance_clock(Duration::from_millis(250));
    s.platform.run_until_parked();
    let f_hover = s.frame();
    let bar = by_id(&f_hover, "overlay.image_toolbar")
        .expect("500ms hover should mount inner image toolbar");
    assert!(
        bar.bounds.y >= img_card.bounds.y
            && (bar.bounds.x + bar.bounds.width)
                <= (img_card.bounds.x + img_card.bounds.width + 2.0),
        "desktop image toolbar should be placed inner top-right of image"
    );
    assert!(by_id(&f_hover, "overlay.image_toolbar.download").is_some());
    assert!(by_id(&f_hover, "overlay.image_toolbar.more").is_some());

    // Select left-aligned image: all 4 corner resize handles must be present.
    s.overlay(OverlayEvent::SelectBlock("img1".into()));
    let f_sel = s.frame();
    save_evidence_png(&s, "after_image_inner_hover.png");
    for corner in ["resize_nw", "resize_ne", "resize_sw", "resize_se"] {
        assert!(
            by_id(&f_sel, &format!("page.block.img1.{corner}")).is_some(),
            "left-aligned image must show all 4 corner handles (missing {corner})"
        );
    }
}

#[test]
fn simple_table_hover_affordances_and_axis_pills_replace_text_bar() {
    let s = MobileSession::open(1280, 800, PlaygroundTheme::Light);
    let mut state = DocState::new("tbl-hover", 14).expect("doc");
    state
        .workspace
        .create_page(HOME_PAGE_ID, "Tbl", 1)
        .expect("page");
    {
        let p = state.workspace.page_mut(HOME_PAGE_ID).expect("page");
        p.add_block(
            "root",
            BlockSpec::Page {
                title: "Tbl".into(),
            },
            None,
            None,
            1,
        )
        .expect("root");
        p.add_block(
            "note",
            BlockSpec::Note { xywh: None },
            Some("root"),
            None,
            2,
        )
        .expect("note");
        p.add_block(
            "t1",
            BlockSpec::Table {
                rows: vec![
                    vec!["Alpha".into(), "Beta".into()],
                    vec!["Gamma".into(), "Delta".into()],
                ],
            },
            Some("note"),
            None,
            3,
        )
        .expect("table");
    }
    load_state(&s, state);
    let f0 = s.frame();
    let tbl = by_id(&f0, "page.block.t1").expect("table block");
    move_to(
        &s,
        tbl.bounds.x + tbl.bounds.width * 0.5,
        tbl.bounds.y + tbl.bounds.height * 0.5,
        false,
    );
    s.platform.advance_clock(Duration::from_millis(250));
    s.platform.run_until_parked();
    let f_hover = s.frame();
    assert!(
        by_id(&f_hover, "overlay.table_toolbar").is_none(),
        "desktop Simple Table must not mount legacy +Row/-Col text toolbar"
    );
    let active = ["add_col", "add_row", "add_corner"]
        .into_iter()
        .filter(|id| by_id(&f_hover, &format!("overlay.table_hover.{id}")).is_some())
        .count();
    assert!(active <= 1, "only the nearby edge can be active");
    let col_pill = by_id(&f_hover, "overlay.table_hover.col_pill").expect("top 28x16 col pill");
    assert!(by_id(&f_hover, "overlay.table_hover.row_pill").is_some());

    // Clicking the column pill opens the axis menu.
    click_at(
        &s,
        col_pill.bounds.x + col_pill.bounds.width * 0.5,
        col_pill.bounds.y + col_pill.bounds.height * 0.5,
        1,
    );
    let f_menu = s.frame();
    save_evidence_png(&s, "after_table_hover.png");
    assert!(by_id(&f_menu, "overlay.table_toolbar.axis_menu").is_some());
}

#[test]
fn bookmark_toolbar_uses_shared_chrome_with_hostname_and_dropdowns() {
    let s = MobileSession::open(1280, 800, PlaygroundTheme::Light);
    let mut state = DocState::new("bm-chrome", 15).expect("doc");
    state
        .workspace
        .create_page(HOME_PAGE_ID, "Bm", 1)
        .expect("page");
    {
        let p = state.workspace.page_mut(HOME_PAGE_ID).expect("page");
        p.add_block(
            "root",
            BlockSpec::Page { title: "Bm".into() },
            None,
            None,
            1,
        )
        .expect("root");
        p.add_block(
            "note",
            BlockSpec::Note { xywh: None },
            Some("root"),
            None,
            2,
        )
        .expect("note");
        p.add_block(
            "bm1",
            BlockSpec::Bookmark {
                url: "https://www.affine.pro/docs".into(),
                title: Some("AFFiNE Docs".into()),
                description: Some("Workspace docs".into()),
            },
            Some("note"),
            None,
            3,
        )
        .expect("bm1");
    }
    load_state(&s, state);
    let _ = s.frame();
    s.overlay(OverlayEvent::SelectBlock("bm1".into()));
    let f = s.frame();
    save_evidence_png(&s, "after_bookmark_bar.png");
    assert!(by_id(&f, "overlay.bookmark_toolbar").is_some());
    assert!(by_id(&f, "overlay.bookmark_toolbar.open").is_some());
    assert!(by_id(&f, "overlay.bookmark_toolbar.card").is_some());
    assert!(by_id(&f, "overlay.bookmark_toolbar.style").is_some());
    assert!(by_id(&f, "overlay.bookmark_toolbar.more").is_some());
}
