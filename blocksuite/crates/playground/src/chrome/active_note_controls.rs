//! Active Note controls for Code toolbars, Image selection/resize handles,
//! and block-level `+ |` drag handles.

use blocksuite_editor::{
    block_flow::{FlowBlock, FlowKind, FlowLayout, FlowRect, PAGE_SURFACE_ID},
    overlays::{
        ADD_BLOCK_BUTTON_GAP, ADD_BLOCK_BUTTON_SIZE, CONTROL_HIT_SIZE, DRAG_HANDLE_SIZE,
        DROP_INDICATOR_THICKNESS, ImageResizeSide, OverlayEvent, OverlayScreenTransform,
    },
    theme::Palette,
};
use blocksuite_playground_doc::read::{BlockContent, PageSnapshot};
use ui::{
    AnyElement, ClickEvent, Context, MouseButton, MouseDownEvent, SharedString, div, prelude::*, px,
};

use crate::PlaygroundView;

use super::active_note::{
    fully_visible_in_viewport, icon_el, intersects_viewport, place_rect, to_viewport,
};

impl PlaygroundView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_active_note_code_toolbar(
        &self,
        block: &FlowBlock,
        layout: &FlowLayout,
        snapshot: &PageSnapshot,
        transform: OverlayScreenTransform,
        vp_origin: (f32, f32),
        vp_w: f32,
        vp_h: f32,
        hovered: bool,
        readonly: bool,
        palette: &Palette,
        cx: &mut Context<Self>,
        elements: &mut Vec<AnyElement>,
    ) {
        let focused = self.focused_code_block_id(layout) == Some(block.block_id.as_str());
        let picker_open = self
            .overlays
            .code_lang_picker()
            .is_some_and(|p| p.block_id == block.block_id)
            || self
                .overlays
                .code_more_menu()
                .is_some_and(|m| m.block_id == block.block_id);
        if !hovered && !focused && !picker_open {
            return;
        }
        let code_lang = snapshot
            .block(&block.block_id)
            .and_then(|n| match &n.content {
                BlockContent::Code { language, .. } => Some(language.as_str()),
                _ => None,
            })
            .unwrap_or("Plain Text");
        let lang_display = if code_lang.trim().is_empty() {
            "Plain Text".to_string()
        } else {
            code_lang.to_string()
        };
        let vp_rect = to_viewport(transform, vp_origin, &block.rect());
        let pad_x = (12.0 * transform.scale).clamp(6.0, 20.0);
        let bar_rect = FlowRect::new(
            vp_rect.x + pad_x,
            vp_rect.y + 4.0,
            (vp_rect.w - 2.0 * pad_x).max(120.0),
            28.0,
        );
        if !intersects_viewport(&bar_rect, vp_w, vp_h) {
            return;
        }
        let bid_lang = block.block_id.clone();
        let bid_copy = block.block_id.clone();
        let bid_cap = block.block_id.clone();
        let bid_more = block.block_id.clone();
        let hover_bg = palette.hover;
        let btn_bg = palette
            .theme
            .css_var("--affine-v2-button-secondary")
            .unwrap_or(palette.panel);
        let more_anchor = FlowRect::new(
            bar_rect.right() - 28.0,
            bar_rect.y + self.topbar_height(),
            28.0,
            28.0,
        );

        let mut lang_btn = div()
            .id(SharedString::from(format!("an-code-lang-{bid_lang}")))
            .flex_none()
            .h(px(28.0))
            .px(px(6.0))
            .rounded(px(4.0))
            .bg(btn_bg)
            .flex()
            .items_center()
            .gap(px(2.0))
            .text_size(px(12.0))
            .text_color(palette.text_secondary)
            .child(lang_display);
        if !readonly {
            lang_btn = lang_btn
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                    this.dispatch_overlay(
                        OverlayEvent::OpenCodeLangPicker(bid_lang.clone()),
                        w,
                        cx,
                    );
                }))
                .child(icon_el("ArrowDownSmallIcon", 14.0, palette.icon));
        }
        if fully_visible_in_viewport(&bar_rect, vp_w, vp_h) {
            lang_btn = lang_btn.snapshot(
                format_args!("{}.toolbar.language", block.snapshot_id()),
                Some(PAGE_SURFACE_ID),
            );
        }

        let copy_btn = div()
            .id(SharedString::from(format!("an-code-copy-{bid_copy}")))
            .flex_none()
            .w(px(28.0))
            .h(px(28.0))
            .rounded(px(4.0))
            .bg(btn_bg)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                this.dispatch_overlay(OverlayEvent::CopyCode(bid_copy.clone()), w, cx);
            }))
            .child(icon_el("CopyIcon", 16.0, palette.icon));

        let cap_btn = div()
            .id(SharedString::from(format!("an-code-cap-{bid_cap}")))
            .flex_none()
            .w(px(28.0))
            .h(px(28.0))
            .rounded(px(4.0))
            .bg(btn_bg)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                this.dispatch_overlay(
                    OverlayEvent::EditCaption {
                        block_id: bid_cap.clone(),
                    },
                    w,
                    cx,
                );
            }))
            .child(icon_el("CaptionIcon", 16.0, palette.icon));

        let more_btn = div()
            .id(SharedString::from(format!("an-code-more-{bid_more}")))
            .flex_none()
            .w(px(28.0))
            .h(px(28.0))
            .rounded(px(4.0))
            .bg(btn_bg)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                this.dispatch_overlay(
                    OverlayEvent::ToggleCodeMoreMenu {
                        block_id: bid_more.clone(),
                        anchor: more_anchor,
                    },
                    w,
                    cx,
                );
            }))
            .child(icon_el("MoreVerticalIcon", 16.0, palette.icon));

        let mut bar = place_rect(bar_rect)
            .id(SharedString::from(format!(
                "an-code-toolbar-{}",
                block.block_id
            )))
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(lang_btn)
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(copy_btn)
                    .when(!readonly, |el| el.child(cap_btn).child(more_btn)),
            );
        if fully_visible_in_viewport(&bar_rect, vp_w, vp_h) {
            bar = bar.snapshot(
                format_args!("{}.toolbar", block.snapshot_id()),
                Some(PAGE_SURFACE_ID),
            );
        }
        elements.push(bar.into_any_element());
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_active_note_image_controls(
        &self,
        block: &FlowBlock,
        transform: OverlayScreenTransform,
        vp_origin: (f32, f32),
        vp_w: f32,
        vp_h: f32,
        selected: bool,
        readonly: bool,
        palette: &Palette,
        cx: &mut Context<Self>,
        elements: &mut Vec<AnyElement>,
    ) {
        let Some(img_local) = block.body.image_box() else {
            return;
        };
        let rect = block.rect();
        let img_vp = to_viewport(transform, vp_origin, &img_local.translated(rect.x, rect.y));
        if !intersects_viewport(&img_vp, vp_w, vp_h) {
            return;
        }
        let show_frame = selected && block.body.is_resizable_image();
        let resizable = show_frame && !readonly;
        let bid = block.block_id.clone();
        let can_lightbox = block.body.is_resizable_image();
        let mut card = place_rect(img_vp)
            .id(SharedString::from(format!("an-img-{bid}")))
            .cursor_pointer()
            .when(show_frame, |el| el.border_2().border_color(palette.brand))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, ev: &ClickEvent, w, cx| {
                let event = if ev.click_count() >= 2 && can_lightbox {
                    OverlayEvent::OpenImageLightbox(bid.clone())
                } else {
                    OverlayEvent::SelectImageBlock(bid.clone())
                };
                this.dispatch_overlay(event, w, cx);
            }));
        if fully_visible_in_viewport(&img_vp, vp_w, vp_h) {
            card = card
                .snapshot(
                    format_args!("{}.image_card", block.snapshot_id()),
                    Some(PAGE_SURFACE_ID),
                )
                .snapshot_focused(selected);
        }
        elements.push(card.into_any_element());

        if resizable {
            for (suffix, cx_vp, cy_vp, side, cursor) in [
                (
                    "resize_nw",
                    img_vp.x,
                    img_vp.y,
                    ImageResizeSide::Left,
                    ui::CursorStyle::ResizeUpLeftDownRight,
                ),
                (
                    "resize_ne",
                    img_vp.right(),
                    img_vp.y,
                    ImageResizeSide::Right,
                    ui::CursorStyle::ResizeUpRightDownLeft,
                ),
                (
                    "resize_sw",
                    img_vp.x,
                    img_vp.bottom(),
                    ImageResizeSide::Left,
                    ui::CursorStyle::ResizeUpRightDownLeft,
                ),
                (
                    "resize_se",
                    img_vp.right(),
                    img_vp.bottom(),
                    ImageResizeSide::Right,
                    ui::CursorStyle::ResizeUpLeftDownRight,
                ),
            ] {
                let h_rect = FlowRect::new(
                    (cx_vp - CONTROL_HIT_SIZE * 0.5).round(),
                    (cy_vp - CONTROL_HIT_SIZE * 0.5).round(),
                    CONTROL_HIT_SIZE,
                    CONTROL_HIT_SIZE,
                );
                let bid = block.block_id.clone();
                let knob = div()
                    .flex_none()
                    .w(px(10.0))
                    .h(px(10.0))
                    .rounded(px(5.0))
                    .bg(palette.panel)
                    .border_2()
                    .border_color(palette.brand);
                let mut handle = place_rect(h_rect)
                    .id(SharedString::from(format!("an-{suffix}-{bid}")))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(cursor)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            this.dispatch_overlay(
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
                if fully_visible_in_viewport(&h_rect, vp_w, vp_h) {
                    handle = handle.snapshot(
                        format_args!("{}.{suffix}", block.snapshot_id()),
                        Some(PAGE_SURFACE_ID),
                    );
                }
                elements.push(handle.into_any_element());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_active_note_drag_handle(
        &self,
        layout: &FlowLayout,
        transform: OverlayScreenTransform,
        vp_origin: (f32, f32),
        vp_w: f32,
        vp_h: f32,
        direction: ui::Direction,
        readonly: bool,
        palette: &Palette,
        cx: &mut Context<Self>,
        elements: &mut Vec<AnyElement>,
    ) {
        if readonly {
            return;
        }
        let dragging = self.overlays.dragged_block().is_some();
        let handle_block = self
            .overlays
            .dragged_block()
            .or_else(|| self.overlays.hovered_block())
            .and_then(|id| layout.block(id));
        if let Some(block) = handle_block
            && block.body.kind != FlowKind::Title
        {
            let center_y = match &block.body.text {
                Some(text) if block.body.kind != FlowKind::Code => {
                    text.y + text.layout.line_height() * 0.5
                }
                _ => (block.body.height * 0.5).min(18.0),
            };
            let anchor_x = match direction {
                ui::Direction::Ltr => {
                    block.x
                        - if block.has_gutter_chevron {
                            CONTROL_HIT_SIZE
                        } else {
                            0.0
                        }
                }
                ui::Direction::Rtl => {
                    block.rect().right()
                        + if block.has_gutter_chevron {
                            CONTROL_HIT_SIZE
                        } else {
                            0.0
                        }
                }
            };
            let anchor_vp = to_viewport(
                transform,
                vp_origin,
                &FlowRect::new(anchor_x, block.y + center_y, 0.0, 0.0),
            );
            let handle_x = match direction {
                ui::Direction::Ltr => (anchor_vp.x - DRAG_HANDLE_SIZE).max(4.0),
                ui::Direction::Rtl => anchor_vp.x.min(vp_w - 4.0 - DRAG_HANDLE_SIZE),
            };
            let handle_rect = FlowRect::new(
                handle_x.round(),
                (anchor_vp.y - DRAG_HANDLE_SIZE * 0.5).round(),
                DRAG_HANDLE_SIZE,
                DRAG_HANDLE_SIZE,
            );
            if intersects_viewport(&handle_rect, vp_w, vp_h) {
                if !dragging {
                    let plus_x = match direction {
                        ui::Direction::Ltr => {
                            handle_rect.x - ADD_BLOCK_BUTTON_GAP - ADD_BLOCK_BUTTON_SIZE
                        }
                        ui::Direction::Rtl => handle_rect.right() + ADD_BLOCK_BUTTON_GAP,
                    };
                    if plus_x >= 4.0 && plus_x + ADD_BLOCK_BUTTON_SIZE <= vp_w - 4.0 {
                        let plus_rect = FlowRect::new(
                            plus_x.round(),
                            (handle_rect.y + (handle_rect.h - ADD_BLOCK_BUTTON_SIZE) * 0.5).round(),
                            ADD_BLOCK_BUTTON_SIZE,
                            ADD_BLOCK_BUTTON_SIZE,
                        );
                        let add_id = block.block_id.clone();
                        let hover_bg = palette.hover;
                        let mut plus = place_rect(plus_rect)
                            .id(SharedString::from(format!("an-add-block-{add_id}")))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _: &ClickEvent, w, cx| {
                                this.dispatch_overlay(
                                    OverlayEvent::AddBlockBelow(add_id.clone()),
                                    w,
                                    cx,
                                );
                            }))
                            .child(icon_el("PlusIcon", 14.0, palette.icon));
                        if fully_visible_in_viewport(&plus_rect, vp_w, vp_h) {
                            plus = plus
                                .snapshot("overlay.add_block_button", Some(PAGE_SURFACE_ID))
                                .snapshot_text(block.block_id.clone());
                        }
                        elements.push(plus.into_any_element());
                    }
                }
                let bid = block.block_id.clone();
                let grip_w = if dragging { 2.0_f32 } else { 4.0_f32 };
                let grip_color = if dragging {
                    palette.icon
                } else {
                    palette.placeholder
                };
                let mut handle = place_rect(handle_rect)
                    .id("an-drag-handle")
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_grab()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            this.dispatch_overlay(
                                OverlayEvent::DragHandlePress {
                                    block_id: bid.clone(),
                                    anchor: (f32::from(ev.position.x), f32::from(ev.position.y)),
                                },
                                w,
                                cx,
                            );
                        }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(grip_w))
                            .h(px(12.0))
                            .rounded(px(1.0))
                            .bg(grip_color),
                    );
                if fully_visible_in_viewport(&handle_rect, vp_w, vp_h) {
                    handle = handle
                        .snapshot("overlay.drag_handle", Some(PAGE_SURFACE_ID))
                        .snapshot_focused(dragging)
                        .snapshot_text(block.block_id.clone());
                }
                elements.push(handle.into_any_element());
            }
        }

        if let Some(slot) = self.overlays.tree_drop_target()
            && dragging
        {
            let line_world = FlowRect::new(
                slot.indicator_world_x,
                slot.indicator_world_y - DROP_INDICATOR_THICKNESS * 0.5,
                slot.indicator_world_width.max(0.0),
                DROP_INDICATOR_THICKNESS,
            );
            let line_vp = to_viewport(transform, vp_origin, &line_world);
            if intersects_viewport(&line_vp, vp_w, vp_h) {
                elements.push(
                    place_rect(line_vp)
                        .bg(palette.brand)
                        .snapshot("overlay.drop_indicator", Some(PAGE_SURFACE_ID))
                        .into_any_element(),
                );
            }
        }
    }
}
