//! Interactive Page-layer controls for `affine:code` (Copy, Wrap, Preview)
//! and `affine:embed-*` external embed cards (real block selection + external URL open).

use blocksuite_playground_doc::read::{BlockContent, ExternalEmbedKind};
use ui::{
    AnyElement, ClickEvent, Context, FontWeight, Hsla, MouseButton, SharedString, prelude::*, px,
};

use crate::{
    block_flow::{
        CODE_RADIUS, CodePreviewKind, FlowBlock, FlowRect, PAGE_SURFACE_ID, PageViewport,
    },
    theme::Palette,
};

use super::{
    COPY_BUTTON_INSET, COPY_BUTTON_SIZE, OverlayEvent, OverlayHost, OverlayScene, Overlays, emit,
    icon, place,
};

fn check_icon_glyph(color: Hsla) -> AnyElement {
    ui::canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let x = f32::from(bounds.origin.x);
            let y = f32::from(bounds.origin.y);
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let mut path = ui::PathBuilder::stroke(px(1.75));
            path.move_to(ui::point(px(x + w * 0.20), px(y + h * 0.52)));
            path.line_to(ui::point(px(x + w * 0.42), px(y + h * 0.74)));
            path.line_to(ui::point(px(x + w * 0.82), px(y + h * 0.28)));
            if let Ok(built) = path.build() {
                window.paint_path(built, color);
            }
        },
    )
    .w(px(16.0))
    .h(px(16.0))
    .into_any_element()
}

impl Overlays {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_code_controls<V: OverlayHost>(
        &self,
        block: &FlowBlock,
        rect: FlowRect,
        hovered: bool,
        scene: &OverlayScene<'_>,
        viewport: PageViewport,
        palette: &Palette,
        hover_filled: Hsla,
        cx: &mut Context<V>,
        elements: &mut Vec<AnyElement>,
    ) {
        let copied = self.copied_block() == Some(block.block_id.as_str());
        let focused = scene.focused_code_block == Some(block.block_id.as_str());
        let touch_browse = scene.form_factor != crate::block_flow::FormFactor::Desktop;
        let (code_lang, code_wrap, code_line_number, code_collapsed, code_line_count, has_caption) =
            scene
                .snapshot
                .block(&block.block_id)
                .and_then(|n| match &n.content {
                    BlockContent::Code {
                        language,
                        wrap,
                        text,
                        caption,
                    } => Some((
                        language.as_str(),
                        *wrap,
                        n.props
                            .get("prop:lineNumber")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(!touch_browse),
                        n.props
                            .get("prop:collapsed")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                        text.split('\n').count(),
                        !caption.is_empty(),
                    )),
                    _ => None,
                })
                .unwrap_or(("", false, !touch_browse, false, 0, false));
        let preview_kind = CodePreviewKind::from_language(code_lang)
            .filter(|k| crate::block_flow::code_preview_supported(*k));
        if !hovered && !copied && !focused && !touch_browse && preview_kind.is_none() {
            return;
        }
        let subtle = touch_browse && !hovered && !focused && !copied;
        // Left-top clickable language switcher button (`page.block.<id>.language`), capped on
        // narrow viewports so it never overlaps the first line of code or top-right buttons.
        let touch_hit =
            scene.is_touch || scene.form_factor != crate::block_flow::FormFactor::Desktop;
        let (_, pad_x) = crate::block_flow::CODE_PADDING;
        let lang_w = if touch_hit && rect.w < 460.0 {
            (rect.w * 0.28).clamp(64.0, 92.0)
        } else {
            (rect.w - 2.0 * pad_x).clamp(56.0, 124.0)
        };
        let lang_right = rect.x + pad_x - 4.0 + lang_w;
        if !scene.page_readonly {
            let lang_h = if touch_hit { 44.0 } else { 24.0 };
            let lang_y = if touch_hit {
                (rect.y - 6.0).max(0.0)
            } else {
                rect.y + 4.0
            };
            let lang_rect = FlowRect::new(rect.x + pad_x - 4.0, lang_y, lang_w, lang_h);
            if viewport.intersects(&lang_rect) {
                let lang_ev = OverlayEvent::OpenCodeLangPicker(block.block_id.clone());
                let lang_display = super::display_code_language(code_lang);
                let lang_hover = palette.text_primary.opacity(0.07);
                let mut lang_btn = place(viewport.to_local(&lang_rect))
                    .id(SharedString::from(format!("code-lang-{}", block.block_id)))
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(lang_hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| lang_ev.clone()));
                if viewport.fully_visible(&lang_rect) {
                    lang_btn = lang_btn
                        .snapshot(
                            SharedString::from(format!("{}.language", block.snapshot_id)),
                            Some(PAGE_SURFACE_ID),
                        )
                        .snapshot_text(lang_display);
                }
                elements.push(lang_btn.into_any_element());
            }
        }
        // Fixed 28x28 visual box inside a 44x44 touch hit target on touch hosts: swaps
        // CopyIcon -> CheckIcon in place so adjacent Wrap / Preview buttons never shift.
        let width = COPY_BUTTON_SIZE;
        let visual_copy = FlowRect::new(
            rect.right() - COPY_BUTTON_INSET - width,
            rect.y + COPY_BUTTON_INSET,
            width,
            COPY_BUTTON_SIZE,
        );
        let hit_pad = if touch_hit { 8.0 } else { 0.0 };
        let target = FlowRect::new(
            visual_copy.x - hit_pad,
            visual_copy.y - hit_pad,
            visual_copy.w + 2.0 * hit_pad,
            visual_copy.h + 2.0 * hit_pad,
        );
        let event = OverlayEvent::CopyCode(block.block_id.clone());
        let glyph = if copied {
            check_icon_glyph(palette.brand).into_any_element()
        } else {
            icon(
                "CopyIcon",
                16.0,
                if subtle {
                    palette.icon.opacity(0.55)
                } else {
                    palette.icon
                },
            )
            .into_any_element()
        };
        let pill = ui::div()
            .flex_none()
            .w(px(width))
            .h(px(COPY_BUTTON_SIZE))
            .rounded(px(CODE_RADIUS - COPY_BUTTON_INSET))
            .bg(if copied {
                palette.brand.opacity(0.14)
            } else if subtle {
                palette.background.opacity(0.6)
            } else {
                palette.background
            })
            .border_1()
            .border_color(if copied {
                palette.brand
            } else if subtle {
                palette.border.opacity(0.6)
            } else {
                palette.border
            })
            .flex()
            .items_center()
            .justify_center()
            .hover(move |style| style.bg(hover_filled))
            .child(glyph);
        let mut element = place(viewport.to_local(&target))
            .id(SharedString::from(format!("copy-{}", block.block_id)))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(emit(cx, move |_: &ClickEvent| event.clone()))
            .child(pill);
        if viewport.fully_visible(&visual_copy) {
            element = element
                .snapshot(
                    SharedString::from(format!("{}.copy", block.snapshot_id)),
                    Some(PAGE_SURFACE_ID),
                )
                .snapshot_focused(copied || focused)
                .snapshot_text(if copied { "Copied" } else { "Copy" });
        }
        elements.push(element.into_any_element());

        let min_left_x = if scene.page_readonly {
            rect.x + 16.0
        } else {
            (lang_right + 4.0).max(rect.x + 96.0)
        };
        let btn_gap = if touch_hit { 2.0 } else { 4.0 };
        let hit_h = if touch_hit { 44.0 } else { COPY_BUTTON_SIZE };
        let hit_y = if touch_hit {
            visual_copy.y - 8.0
        } else {
            visual_copy.y
        };
        let mut cursor_x = target.x - btn_gap;
        let wrap_w = 46.0;
        if cursor_x - wrap_w >= min_left_x {
            cursor_x -= wrap_w;
            let visual_wrap = FlowRect::new(cursor_x, visual_copy.y, wrap_w, COPY_BUTTON_SIZE);
            let wrap_rect = FlowRect::new(cursor_x, hit_y, wrap_w, hit_h);
            let wrap_ev = OverlayEvent::ToggleCodeWrap(block.block_id.clone());
            let wrap_pill = ui::div()
                .flex_none()
                .w(px(wrap_w))
                .h(px(COPY_BUTTON_SIZE))
                .rounded(px(CODE_RADIUS - COPY_BUTTON_INSET))
                .bg(if code_wrap {
                    palette.brand.opacity(0.14)
                } else {
                    palette.background
                })
                .border_1()
                .border_color(if code_wrap {
                    palette.brand
                } else {
                    palette.border
                })
                .flex()
                .items_center()
                .justify_center()
                .hover(move |s| s.bg(hover_filled))
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if code_wrap {
                    palette.brand
                } else {
                    palette.text_secondary
                })
                .child("Wrap");
            let mut wrap_el = place(viewport.to_local(&wrap_rect))
                .id(SharedString::from(format!("wrap-{}", block.block_id)))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(emit(cx, move |_: &ClickEvent| wrap_ev.clone()))
                .child(wrap_pill);
            if viewport.fully_visible(&visual_wrap) {
                wrap_el = wrap_el
                    .snapshot(
                        SharedString::from(format!("{}.wrap", block.snapshot_id)),
                        Some(PAGE_SURFACE_ID),
                    )
                    .snapshot_focused(code_wrap)
                    .snapshot_text("Wrap");
            }
            elements.push(wrap_el.into_any_element());
            cursor_x -= btn_gap;
        }

        // Extra code controls: Line number (`#`), 8-line Collapse/Expand, Caption.
        let narrow_desktop = !touch_browse && rect.w < 460.0;
        let extra_min_x = if touch_hit {
            min_left_x
        } else {
            min_left_x.max(rect.x + 132.0)
        };
        if !narrow_desktop && !scene.page_readonly {
            let ln_pill_w = 28.0;
            let ln_hit_w = if touch_hit { 44.0 } else { ln_pill_w };
            if cursor_x - ln_hit_w >= extra_min_x {
                cursor_x -= ln_hit_w;
                let ln_visual = FlowRect::new(
                    cursor_x + (ln_hit_w - ln_pill_w) * 0.5,
                    visual_copy.y,
                    ln_pill_w,
                    COPY_BUTTON_SIZE,
                );
                let ln_rect = FlowRect::new(cursor_x, hit_y, ln_hit_w, hit_h);
                let ln_ev = OverlayEvent::ToggleCodeLineNumber(block.block_id.clone());
                let ln_pill = ui::div()
                    .flex_none()
                    .w(px(ln_pill_w))
                    .h(px(COPY_BUTTON_SIZE))
                    .rounded(px(CODE_RADIUS - COPY_BUTTON_INSET))
                    .bg(if code_line_number {
                        palette.brand.opacity(0.14)
                    } else {
                        palette.background
                    })
                    .border_1()
                    .border_color(if code_line_number {
                        palette.brand
                    } else {
                        palette.border
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(move |s| s.bg(hover_filled))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if code_line_number {
                        palette.brand
                    } else {
                        palette.text_secondary
                    })
                    .child("#");
                let mut ln_el = place(viewport.to_local(&ln_rect))
                    .id(SharedString::from(format!("lineno-{}", block.block_id)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| ln_ev.clone()))
                    .child(ln_pill);
                if viewport.fully_visible(&ln_visual) {
                    ln_el = ln_el
                        .snapshot(
                            SharedString::from(format!("{}.line_number", block.snapshot_id)),
                            Some(PAGE_SURFACE_ID),
                        )
                        .snapshot_focused(code_line_number)
                        .snapshot_text("Line numbers");
                }
                elements.push(ln_el.into_any_element());
                cursor_x -= btn_gap;
            }

            if code_line_count > 8 || code_collapsed {
                let fold_w = 56.0;
                if cursor_x - fold_w >= extra_min_x {
                    cursor_x -= fold_w;
                    let fold_visual =
                        FlowRect::new(cursor_x, visual_copy.y, fold_w, COPY_BUTTON_SIZE);
                    let fold_rect = FlowRect::new(cursor_x, hit_y, fold_w, hit_h);
                    let fold_ev = OverlayEvent::ToggleCodeCollapsed(block.block_id.clone());
                    let fold_label = if code_collapsed { "Expand" } else { "Collapse" };
                    let fold_pill = ui::div()
                        .flex_none()
                        .w(px(fold_w))
                        .h(px(COPY_BUTTON_SIZE))
                        .rounded(px(CODE_RADIUS - COPY_BUTTON_INSET))
                        .bg(if code_collapsed {
                            palette.brand.opacity(0.14)
                        } else {
                            palette.background
                        })
                        .border_1()
                        .border_color(if code_collapsed {
                            palette.brand
                        } else {
                            palette.border
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(move |s| s.bg(hover_filled))
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if code_collapsed {
                            palette.brand
                        } else {
                            palette.text_secondary
                        })
                        .child(fold_label);
                    let mut fold_el = place(viewport.to_local(&fold_rect))
                        .id(SharedString::from(format!("fold-{}", block.block_id)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(emit(cx, move |_: &ClickEvent| fold_ev.clone()))
                        .child(fold_pill);
                    if viewport.fully_visible(&fold_visual) {
                        fold_el = fold_el
                            .snapshot(
                                SharedString::from(format!("{}.collapse", block.snapshot_id)),
                                Some(PAGE_SURFACE_ID),
                            )
                            .snapshot_focused(code_collapsed)
                            .snapshot_text(fold_label);
                    }
                    elements.push(fold_el.into_any_element());
                    cursor_x -= btn_gap;
                }
            }

            let cap_pill_w = 28.0;
            let cap_hit_w = if touch_hit { 44.0 } else { cap_pill_w };
            if cursor_x - cap_hit_w >= extra_min_x {
                cursor_x -= cap_hit_w;
                let cap_visual = FlowRect::new(
                    cursor_x + (cap_hit_w - cap_pill_w) * 0.5,
                    visual_copy.y,
                    cap_pill_w,
                    COPY_BUTTON_SIZE,
                );
                let cap_rect = FlowRect::new(cursor_x, hit_y, cap_hit_w, hit_h);
                let cap_ev = OverlayEvent::OpenCaptionPrompt {
                    block_id: block.block_id.clone(),
                };
                let cap_pill = ui::div()
                    .flex_none()
                    .w(px(cap_pill_w))
                    .h(px(COPY_BUTTON_SIZE))
                    .rounded(px(CODE_RADIUS - COPY_BUTTON_INSET))
                    .bg(if has_caption {
                        palette.brand.opacity(0.14)
                    } else {
                        palette.background
                    })
                    .border_1()
                    .border_color(if has_caption {
                        palette.brand
                    } else {
                        palette.border
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(move |s| s.bg(hover_filled))
                    .child(icon(
                        "AddTextIcon",
                        15.0,
                        if has_caption {
                            palette.brand
                        } else {
                            palette.icon
                        },
                    ));
                let mut cap_el = place(viewport.to_local(&cap_rect))
                    .id(SharedString::from(format!("code-cap-{}", block.block_id)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| cap_ev.clone()))
                    .child(cap_pill);
                if viewport.fully_visible(&cap_visual) {
                    cap_el = cap_el
                        .snapshot(
                            SharedString::from(format!("{}.caption_btn", block.snapshot_id)),
                            Some(PAGE_SURFACE_ID),
                        )
                        .snapshot_focused(has_caption)
                        .snapshot_text("Caption");
                }
                elements.push(cap_el.into_any_element());
                cursor_x -= btn_gap;
            }
        }

        if preview_kind.is_some() {
            let prev_w = 56.0;
            if cursor_x - prev_w >= min_left_x {
                cursor_x -= prev_w;
                let prev_visual = FlowRect::new(cursor_x, visual_copy.y, prev_w, COPY_BUTTON_SIZE);
                let prev_rect = FlowRect::new(cursor_x, hit_y, prev_w, hit_h);
                let in_preview = block.body.text.is_none();
                let prev_label = if in_preview { "Code" } else { "Preview" };
                let prev_ev = OverlayEvent::ToggleCodePreview(block.block_id.clone());
                let prev_pill = ui::div()
                    .flex_none()
                    .w(px(prev_w))
                    .h(px(COPY_BUTTON_SIZE))
                    .rounded(px(CODE_RADIUS - COPY_BUTTON_INSET))
                    .bg(if in_preview {
                        palette.brand.opacity(0.14)
                    } else {
                        palette.background
                    })
                    .border_1()
                    .border_color(if in_preview {
                        palette.brand
                    } else {
                        palette.border
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(move |s| s.bg(hover_filled))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if in_preview {
                        palette.brand
                    } else {
                        palette.text_secondary
                    })
                    .child(prev_label);
                let mut prev_el = place(viewport.to_local(&prev_rect))
                    .id(SharedString::from(format!("preview-{}", block.block_id)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| prev_ev.clone()))
                    .child(prev_pill);
                if viewport.fully_visible(&prev_visual) {
                    prev_el = prev_el
                        .snapshot(
                            SharedString::from(format!("{}.preview", block.snapshot_id)),
                            Some(PAGE_SURFACE_ID),
                        )
                        .snapshot_focused(in_preview)
                        .snapshot_text(prev_label);
                }
                elements.push(prev_el.into_any_element());
            }
        }
    }

    pub(super) fn push_external_embed_controls<V: OverlayHost>(
        &self,
        block: &FlowBlock,
        rect: FlowRect,
        scene: &OverlayScene<'_>,
        viewport: PageViewport,
        cx: &mut Context<V>,
        elements: &mut Vec<AnyElement>,
    ) {
        let embed_meta = scene
            .snapshot
            .block(&block.block_id)
            .and_then(|n| match &n.content {
                BlockContent::ExternalEmbed { kind, url, .. } => Some((*kind, url.as_str())),
                _ => None,
            });
        let has_open_action = embed_meta.is_some_and(|(kind, url)| {
            if kind == ExternalEmbedKind::Html {
                cfg!(target_arch = "wasm32")
            } else {
                let u = url.trim();
                u.starts_with("https://") || u.starts_with("http://")
            }
        });
        let select_ev = OverlayEvent::ExternalEmbedInteract {
            block_id: block.block_id.clone(),
            activate: false,
        };
        let activate_ev = OverlayEvent::ExternalEmbedInteract {
            block_id: block.block_id.clone(),
            activate: true,
        };
        let mut shield = place(viewport.to_local(&rect))
            .id(SharedString::from(format!(
                "embed-shield-{}",
                block.block_id
            )))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(emit(cx, move |ev: &ClickEvent| {
                if ev.click_count() >= 2 && has_open_action {
                    activate_ev.clone()
                } else {
                    select_ev.clone()
                }
            }));
        if viewport.fully_visible(&rect) {
            shield = shield.snapshot(
                SharedString::from(format!("{}.embed_shield", block.snapshot_id)),
                Some(PAGE_SURFACE_ID),
            );
        }
        elements.push(shield.into_any_element());

        if has_open_action {
            let touch = scene.form_factor != crate::block_flow::FormFactor::Desktop;
            let pill_w = 64.0;
            let pill_h = if touch { 32.0 } else { 24.0 };
            let pill_rect = FlowRect::new(
                (rect.right() - 14.0 - pill_w).max(rect.x + 14.0),
                rect.y + 13.0,
                pill_w,
                pill_h,
            );
            let act_ev = OverlayEvent::ExternalEmbedInteract {
                block_id: block.block_id.clone(),
                activate: true,
            };
            let mut act_btn = place(viewport.to_local(&pill_rect))
                .id(SharedString::from(format!(
                    "embed-activate-{}",
                    block.block_id
                )))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(emit(cx, move |_: &ClickEvent| act_ev.clone()));
            if viewport.fully_visible(&pill_rect) {
                act_btn = act_btn.snapshot(
                    SharedString::from(format!("{}.embed_activate", block.snapshot_id)),
                    Some(PAGE_SURFACE_ID),
                );
            }
            elements.push(act_btn.into_any_element());
        }
    }
}
