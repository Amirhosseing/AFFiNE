//! Offscreen PNG evidence renderer for Page-mode `affine:image` selection/toolbar/resize/caption,
//! Slash media menu (`Image`, `Bookmark`, `Attachment`), RTL `DocPanel` docking, Typst math code
//! preview, and Dark Edgeless Frame title pill contrast.

use std::{path::Path, rc::Rc};

use anyhow::Result;
use blocksuite_playground_doc::{
    read::TextAlign as BlockAlign,
    schema::{BlockSpec, ParagraphType},
};
use playground::{
    DocPanelTab, HOME_PAGE_ID, PlaygroundMode, PlaygroundOptions, PlaygroundTheme,
    overlays::{ImageResizeSide, ImageToolbarAction, OverlayEvent},
};

use super::{
    s3_evidence_fixtures::{new_doc_state, save_session_png},
    start_headless_session,
};

pub(super) fn render_editor_media_evidence(out_dir: &Path) -> Result<()> {
    std::fs::create_dir_all(out_dir)?;

    // 1. Showcase image block: idle (before) vs selected with `overlay.image_toolbar` + 4 corner handles,
    //    and resized + left-aligned + captioned (after), driven strictly via input & `dispatch_overlay`.
    {
        let session = start_headless_session(
            1280,
            760,
            PlaygroundOptions {
                theme: PlaygroundTheme::Light,
                ..Default::default()
            },
        )?;
        session.scroll_block_to("showcase-image", 110.0)?;
        session.settle(100);
        save_session_png(
            &session,
            &out_dir.join("before-image-idle-light.png"),
            "before-image-idle-light",
        )?;

        session.overlay(OverlayEvent::SelectImageBlock("showcase-image".into()))?;
        session.settle(100);
        save_session_png(
            &session,
            &out_dir.join("after-image-selected-toolbar-light.png"),
            "after-image-selected-toolbar-light",
        )?;

        session.overlay(OverlayEvent::ImageResizeStart {
            block_id: "showcase-image".into(),
            side: ImageResizeSide::Right,
            start_x: 720.0,
        })?;
        session.pointer_move(640.0, 260.0, true);
        session.pointer_up(640.0, 260.0);
        session.overlay(OverlayEvent::ImageToolbarAction {
            block_id: "showcase-image".into(),
            action: ImageToolbarAction::Align(BlockAlign::Left),
        })?;
        session.overlay(OverlayEvent::OpenCaptionPrompt {
            block_id: "showcase-image".into(),
        })?;
        session.key("a", false, true);
        session.type_text("Resized & left-aligned figure")?;
        session.overlay(OverlayEvent::BookmarkApply)?;
        session.overlay(OverlayEvent::SelectImageBlock("showcase-image".into()))?;
        session.settle(100);
        save_session_png(
            &session,
            &out_dir.join("after-image-resized-left-caption-light.png"),
            "after-image-resized-left-caption-light",
        )?;
    }

    // 2. Slash menu `Content & Media` (`Image`, `Bookmark`, `Attachment`, `Table`, `Equation`, `Database`)
    //    + Typst math code preview block.
    {
        let mut state = new_doc_state("Slash Media & Typst Math Preview")?;
        {
            let page = state.workspace.page_mut(HOME_PAGE_ID).unwrap();
            page.add_block(
                "b-typst",
                BlockSpec::Code {
                    language: Some("typst".into()),
                    text: "$ sum_(k=1)^n k^2 = frac(n(n+1)(2n+1), 6) $".into(),
                    caption: "Typst OpenType MATH preview".into(),
                },
                Some("p-note"),
                None,
                10,
            )?;
            page.add_block(
                "p-slash",
                BlockSpec::Paragraph {
                    paragraph_type: ParagraphType::Text,
                    text: String::new(),
                },
                Some("p-note"),
                None,
                11,
            )?;
        }
        let session = start_headless_session(1280, 760, PlaygroundOptions::default())?;
        session.view(|v, cx| {
            v.set_image_picker(Some(Rc::new(|| {})));
            v.set_attachment_picker(Some(Rc::new(|| {})));
            v.set_document(state, cx);
        })?;
        session.frame()?;
        session.settle(100);
        session.scroll_block_to("b-typst", 40.0)?;
        session.overlay(OverlayEvent::ToggleCodePreview("b-typst".into()))?;
        let _ = session.frame()?;
        playground::block_flow::flush_native_code_previews();
        session.view(|_, cx| cx.notify())?;
        let _ = session.frame()?;
        session.overlay(OverlayEvent::OpenSlashMenu {
            block_id: "p-slash".into(),
            utf16_offset: 0,
            anchor: None,
        })?;
        session.overlay(OverlayEvent::SlashScroll(-560.0))?;
        session.settle(250);
        save_session_png(
            &session,
            &out_dir.join("after-slash-media-and-typst-light.png"),
            "after-slash-media-and-typst-light",
        )?;
    }

    // 3. Narrow RTL `DocPanel` docked at physical left = 12px.
    {
        let session = start_headless_session(
            390,
            844,
            PlaygroundOptions {
                form_factor: playground::FormFactor::Phone,
                ..Default::default()
            },
        )?;
        session.update(|v, w, cx| {
            w.set_root_layout_direction(ui::Direction::Rtl);
            v.set_doc_panel_tab(Some(DocPanelTab::Outline), cx);
        })?;
        session.settle(200);
        save_session_png(
            &session,
            &out_dir.join("after-rtl-doc-panel-390x844.png"),
            "after-rtl-doc-panel-390x844",
        )?;
    }

    // 4. Dark Edgeless Frame title pill contrast (`palette.panel` over `"frame-overview"`).
    {
        let state = new_doc_state("Dark Edgeless Frame Contrast")?;
        let session = start_headless_session(
            1280,
            760,
            PlaygroundOptions {
                theme: PlaygroundTheme::Dark,
                mode: PlaygroundMode::Edgeless,
                ..Default::default()
            },
        )?;
        session.view(|v, cx| v.set_document(state, cx))?;
        session.frame()?;
        session.settle(200);
        save_session_png(
            &session,
            &out_dir.join("after-edgeless-frame-pill-dark.png"),
            "after-edgeless-frame-pill-dark",
        )?;
    }

    Ok(())
}
