//! Interactive Page-layer controls for `affine:code` (Copy, Wrap, Preview)
//! and `affine:embed-*` external embed cards (real block selection + external URL open).

use blocksuite_playground_doc::read::{BlockContent, ExternalEmbedKind, TextAlign as BlockAlign};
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
    CONTROL_HIT_SIZE, COPY_BUTTON_INSET, COPY_BUTTON_SIZE, ImageResizeSide, OverlayEvent,
    OverlayHost, OverlayScene, Overlays, emit, icon, place,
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
        let (code_lang, code_wrap) = scene
            .snapshot
            .block(&block.block_id)
            .and_then(|n| match &n.content {
                BlockContent::Code { language, wrap, .. } => Some((language.as_str(), *wrap)),
                _ => None,
            })
            .unwrap_or(("", false));
        let preview_kind = CodePreviewKind::from_language(code_lang)
            .filter(|k| crate::block_flow::code_preview_supported(*k));
        if !hovered && !copied && !focused && !touch_browse && preview_kind.is_none() {
            return;
        }
        let subtle = touch_browse && !hovered && !focused && !copied;
        // Fixed 28x28 button geometry: swaps CopyIcon -> CheckIcon in place so adjacent
        // Wrap / Preview buttons never shift horizontally when copied.
        let width = COPY_BUTTON_SIZE;
        let target = FlowRect::new(
            rect.right() - COPY_BUTTON_INSET - width,
            rect.y + COPY_BUTTON_INSET,
            width,
            COPY_BUTTON_SIZE,
        );
        let event = OverlayEvent::CopyCode(block.block_id.clone());
        let mut element = place(viewport.to_local(&target))
            .id(SharedString::from(format!("copy-{}", block.block_id)))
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
            .cursor_pointer()
            .hover(move |style| style.bg(hover_filled))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(emit(cx, move |_: &ClickEvent| event.clone()));
        if viewport.fully_visible(&target) {
            element = element
                .snapshot(
                    SharedString::from(format!("{}.copy", block.snapshot_id)),
                    Some(PAGE_SURFACE_ID),
                )
                .snapshot_focused(copied || focused)
                .snapshot_text(if copied { "Copied" } else { "Copy" });
        }
        let element = if copied {
            element.child(check_icon_glyph(palette.brand))
        } else {
            element.child(icon(
                "CopyIcon",
                16.0,
                if subtle {
                    palette.icon.opacity(0.55)
                } else {
                    palette.icon
                },
            ))
        };
        elements.push(element.into_any_element());

        let mut cursor_x = target.x - 4.0;
        let wrap_w = 46.0;
        if cursor_x - wrap_w >= rect.x + 96.0 {
            cursor_x -= wrap_w;
            let wrap_rect = FlowRect::new(cursor_x, target.y, wrap_w, COPY_BUTTON_SIZE);
            let wrap_ev = OverlayEvent::ToggleCodeWrap(block.block_id.clone());
            let mut wrap_el = place(viewport.to_local(&wrap_rect))
                .id(SharedString::from(format!("wrap-{}", block.block_id)))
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
                .cursor_pointer()
                .hover(move |s| s.bg(hover_filled))
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if code_wrap {
                    palette.brand
                } else {
                    palette.text_secondary
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(emit(cx, move |_: &ClickEvent| wrap_ev.clone()))
                .child("Wrap");
            if viewport.fully_visible(&wrap_rect) {
                wrap_el = wrap_el
                    .snapshot(
                        SharedString::from(format!("{}.wrap", block.snapshot_id)),
                        Some(PAGE_SURFACE_ID),
                    )
                    .snapshot_focused(code_wrap)
                    .snapshot_text("Wrap");
            }
            elements.push(wrap_el.into_any_element());
            cursor_x -= 4.0;
        }

        if preview_kind.is_some() {
            let prev_w = 56.0;
            if cursor_x - prev_w >= rect.x + 96.0 {
                cursor_x -= prev_w;
                let prev_rect = FlowRect::new(cursor_x, target.y, prev_w, COPY_BUTTON_SIZE);
                let in_preview = block.body.text.is_none();
                let prev_label = if in_preview { "Code" } else { "Preview" };
                let prev_ev = OverlayEvent::ToggleCodePreview(block.block_id.clone());
                let mut prev_el = place(viewport.to_local(&prev_rect))
                    .id(SharedString::from(format!("preview-{}", block.block_id)))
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
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_filled))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if in_preview {
                        palette.brand
                    } else {
                        palette.text_secondary
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| prev_ev.clone()))
                    .child(prev_label);
                if viewport.fully_visible(&prev_rect) {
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

    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_image_controls<V: OverlayHost>(
        &self,
        block: &FlowBlock,
        rect: FlowRect,
        scene: &OverlayScene<'_>,
        viewport: PageViewport,
        palette: &Palette,
        cx: &mut Context<V>,
        elements: &mut Vec<AnyElement>,
    ) {
        let Some(img_local) = block.body.image_box() else {
            return;
        };
        let img_world = img_local.translated(rect.x, rect.y);
        let selected = scene.selected_image_block == Some(block.block_id.as_str());
        let resizable = selected && !scene.page_readonly && block.body.is_resizable_image();

        if viewport.intersects(&img_world) {
            let card_rect = FlowRect::new(
                img_world.x.round(),
                img_world.y.round(),
                img_world.w.round().max(CONTROL_HIT_SIZE),
                img_world.h.round().max(CONTROL_HIT_SIZE),
            );
            let select_ev = OverlayEvent::SelectImageBlock(block.block_id.clone());
            let mut card = place(viewport.to_local(&card_rect))
                .id(SharedString::from(format!("image-card-{}", block.block_id)))
                .cursor_pointer()
                .when(resizable, |el| el.border_2().border_color(palette.brand))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(emit(cx, move |_: &ClickEvent| select_ev.clone()));
            if viewport.fully_visible(&card_rect) {
                card = card
                    .snapshot(
                        SharedString::from(format!("{}.image_card", block.snapshot_id)),
                        Some(PAGE_SURFACE_ID),
                    )
                    .snapshot_focused(selected);
            }
            elements.push(card.into_any_element());
        }

        if !scene.page_readonly && block.body.height > img_local.bottom() + 1.0 {
            let cap_y = (rect.y + img_local.bottom()).round();
            let cap_h = (rect.bottom() - cap_y).max(CONTROL_HIT_SIZE).round();
            let cap_rect = FlowRect::new(
                rect.x.round(),
                cap_y,
                rect.w.round().max(CONTROL_HIT_SIZE),
                cap_h,
            );
            if viewport.intersects(&cap_rect) {
                let cap_ev = OverlayEvent::OpenCaptionPrompt {
                    block_id: block.block_id.clone(),
                };
                let mut cap = place(viewport.to_local(&cap_rect))
                    .id(SharedString::from(format!(
                        "image-caption-{}",
                        block.block_id
                    )))
                    .cursor(ui::CursorStyle::IBeam)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| cap_ev.clone()));
                if viewport.fully_visible(&cap_rect) {
                    cap = cap.snapshot(
                        SharedString::from(format!("{}.caption", block.snapshot_id)),
                        Some(PAGE_SURFACE_ID),
                    );
                }
                elements.push(cap.into_any_element());
            }
        }

        if resizable {
            let img_align = scene
                .snapshot
                .block(&block.block_id)
                .and_then(|n| match &n.content {
                    BlockContent::Image { text_align, .. } => *text_align,
                    _ => None,
                })
                .unwrap_or(BlockAlign::Center);
            for (suffix, corner_x, corner_y, side, cursor) in [
                (
                    "resize_nw",
                    img_world.x,
                    img_world.y,
                    ImageResizeSide::Left,
                    ui::CursorStyle::ResizeUpLeftDownRight,
                ),
                (
                    "resize_ne",
                    img_world.right(),
                    img_world.y,
                    ImageResizeSide::Right,
                    ui::CursorStyle::ResizeUpRightDownLeft,
                ),
                (
                    "resize_sw",
                    img_world.x,
                    img_world.bottom(),
                    ImageResizeSide::Left,
                    ui::CursorStyle::ResizeUpRightDownLeft,
                ),
                (
                    "resize_se",
                    img_world.right(),
                    img_world.bottom(),
                    ImageResizeSide::Right,
                    ui::CursorStyle::ResizeUpLeftDownRight,
                ),
            ] {
                if (img_align == BlockAlign::Left && side == ImageResizeSide::Left)
                    || (img_align == BlockAlign::Right && side == ImageResizeSide::Right)
                {
                    continue;
                }
                let h_rect = FlowRect::new(
                    (corner_x - CONTROL_HIT_SIZE * 0.5).round(),
                    (corner_y - CONTROL_HIT_SIZE * 0.5).round(),
                    CONTROL_HIT_SIZE,
                    CONTROL_HIT_SIZE,
                );
                if !viewport.intersects(&h_rect) {
                    continue;
                }
                let bid = block.block_id.clone();
                let knob = ui::div()
                    .flex_none()
                    .w(px(10.0))
                    .h(px(10.0))
                    .rounded(px(5.0))
                    .bg(palette.panel)
                    .border_2()
                    .border_color(palette.brand);
                let mut handle = place(viewport.to_local(&h_rect))
                    .id(SharedString::from(format!("{suffix}-{}", block.block_id)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(cursor)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |view: &mut V, ev: &ui::MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            view.dispatch_overlay(
                                OverlayEvent::ImageResizeStart {
                                    block_id: bid.clone(),
                                    side,
                                    start_x: f32::from(ev.position.x),
                                },
                                w,
                                cx,
                            );
                        }),
                    )
                    .child(knob);
                if viewport.fully_visible(&h_rect) {
                    handle = handle.snapshot(
                        SharedString::from(format!("{}.{suffix}", block.snapshot_id)),
                        Some(PAGE_SURFACE_ID),
                    );
                }
                elements.push(handle.into_any_element());
            }
        }
    }
}
