//! Floating selection toolbar and resize handle types for Page-mode `affine:image` blocks,
//! matching BlockSuite `0.27.5` `blocks/image/src/configs/toolbar.ts` and `image-selected-rect.ts`.

use blocksuite_playground_doc::read::{BlockContent, TextAlign as BlockAlign};
use ui::{
    AnyElement, ClickEvent, Context, MouseButton, MouseDownEvent, SharedString, div, prelude::*, px,
};

use crate::theme::Palette;

use super::{
    OverlayEvent, OverlayHost, OverlayScene, Overlays, POPOVER_BORDER, POPOVER_EDGE_MARGIN,
    POPOVER_GAP, Placement, TOOLBAR_BUTTON, TOOLBAR_GAP, TOOLBAR_PADDING, TOOLBAR_RADIUS,
    TOOLBAR_SEPARATOR_MARGIN, align_glyph, emit, icon, place, place_popover,
};

/// Horizontal side of an `affine:image` corner resize handle (`nw`/`sw` = `Left`, `ne`/`se` = `Right`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageResizeSide {
    Left,
    Right,
}

/// Actions offered by the floating `overlay.image_toolbar` above a selected `affine:image` block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageToolbarAction {
    Caption,
    Align(BlockAlign),
    Copy,
    Duplicate,
    TurnIntoCardView,
    Delete,
}

impl Overlays {
    pub(super) fn render_image_toolbar<V: OverlayHost>(
        &mut self,
        scene: &OverlayScene<'_>,
        palette: &Palette,
        cx: &mut Context<V>,
    ) -> Option<AnyElement> {
        self.image_toolbar_rect = None;
        if scene.page_readonly || self.image_lightbox().is_some() {
            return None;
        }
        let block_id = scene.selected_image_block?;
        if self
            .bookmark_prompt()
            .is_some_and(|p| p.block_id == block_id)
        {
            return None;
        }
        let flow_block = scene.layout.block(block_id)?;
        let img_local = flow_block.body.image_box()?;
        let img_world = img_local.translated(flow_block.x, flow_block.y);
        if !scene.anchor_visible(&img_world) {
            return None;
        }
        let (has_caption, current_align, has_blob) =
            scene
                .snapshot
                .block(block_id)
                .and_then(|n| match &n.content {
                    BlockContent::Image {
                        caption,
                        text_align,
                        source_id,
                        ..
                    } => Some((
                        !caption.is_empty(),
                        text_align.unwrap_or(BlockAlign::Center),
                        !source_id.is_empty() && flow_block.body.is_resizable_image(),
                    )),
                    _ => None,
                })?;

        // Buttons: Caption | AlignLeft AlignCenter AlignRight | Copy Duplicate [CardView] Delete
        let touch = scene.form_factor != crate::block_flow::FormFactor::Desktop;
        let btn_h = if touch { 44.0 } else { TOOLBAR_BUTTON };
        let btn_count = if has_blob { 8usize } else { 7usize };
        let sep_count = 2usize;
        let vp = scene.popover_viewport();
        let max_w = (vp.w - 2.0 * POPOVER_EDGE_MARGIN).max(200.0);
        let chrome = 2.0 * (TOOLBAR_PADDING + POPOVER_BORDER);
        let sep_margin = if touch && max_w < 400.0 {
            2.0
        } else {
            TOOLBAR_SEPARATOR_MARGIN
        };
        let gap = if touch && max_w < 400.0 {
            1.0
        } else {
            TOOLBAR_GAP
        };
        let seps_w = sep_count as f32 * (2.0 * sep_margin + 1.0);
        let gaps_w = (btn_count.saturating_sub(1 + sep_count)) as f32 * gap;
        let btn_w = if touch {
            ((max_w - chrome - seps_w - gaps_w) / btn_count as f32)
                .floor()
                .clamp(36.0, 44.0)
        } else {
            TOOLBAR_BUTTON
        };
        let inner_w = btn_count as f32 * btn_w + gaps_w + seps_w;
        let width = if touch { max_w } else { inner_w + chrome };
        let height = btn_h + chrome;
        let anchor_screen = scene.world_to_screen(&img_world);
        let block_screen = scene.world_to_screen(&flow_block.rect());
        let rect = if touch {
            crate::block_flow::FlowRect::new(
                (vp.x + (vp.w - width) * 0.5).round(),
                (vp.bottom() - height - POPOVER_EDGE_MARGIN).round(),
                width.round(),
                height.round(),
            )
        } else {
            let mut placed = place_popover(
                anchor_screen,
                (width, height),
                vp,
                Placement::Above,
                POPOVER_GAP,
                POPOVER_EDGE_MARGIN,
            );
            let vp_min_x = vp.x + POPOVER_EDGE_MARGIN;
            let vp_max_x = (vp.right() - POPOVER_EDGE_MARGIN - width).max(vp_min_x);
            let col_min_x = block_screen.x.clamp(vp_min_x, vp_max_x);
            let col_max_x = (block_screen.right() - width).clamp(col_min_x, vp_max_x);
            placed.rect.x = placed.rect.x.clamp(col_min_x, col_max_x);
            placed.rect
        };
        self.image_toolbar_rect = Some(rect);

        let hover_bg = palette.hover;
        let sep = || {
            div()
                .flex_none()
                .mx(px(sep_margin))
                .w(px(1.0))
                .h(px(16.0))
                .bg(palette.divider)
        };
        let make_btn = |id_suffix: &'static str,
                        active: bool,
                        action: ImageToolbarAction,
                        glyph: AnyElement,
                        cx: &mut Context<V>| {
            let ev = OverlayEvent::ImageToolbarAction {
                block_id: block_id.to_string(),
                action,
            };
            div()
                .id(SharedString::from(format!("img-tb-{id_suffix}")))
                .flex_none()
                .w(px(btn_w))
                .h(px(btn_h))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .bg(if active {
                    palette.brand.opacity(0.14)
                } else {
                    ui::transparent_black()
                })
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(emit(cx, move |_: &ClickEvent| ev.clone()))
                .snapshot(
                    SharedString::from(format!("overlay.image_toolbar.{id_suffix}")),
                    Some("overlay.image_toolbar"),
                )
                .snapshot_focused(active)
                .child(glyph)
                .into_any_element()
        };

        let mut row = div().flex().items_center().gap(px(gap));
        row = row.child(make_btn(
            "caption",
            has_caption,
            ImageToolbarAction::Caption,
            icon(
                "AddTextIcon",
                16.0,
                if has_caption {
                    palette.brand
                } else {
                    palette.icon
                },
            )
            .into_any_element(),
            cx,
        ));
        row = row.child(sep());
        for (id_suffix, align) in [
            ("align_left", BlockAlign::Left),
            ("align_center", BlockAlign::Center),
            ("align_right", BlockAlign::Right),
        ] {
            let active = current_align == align;
            row = row.child(make_btn(
                id_suffix,
                active,
                ImageToolbarAction::Align(align),
                align_glyph(align, if active { palette.brand } else { palette.icon })
                    .into_any_element(),
                cx,
            ));
        }
        row = row.child(sep());
        row = row.child(make_btn(
            "copy",
            false,
            ImageToolbarAction::Copy,
            icon("CopyIcon", 16.0, palette.icon).into_any_element(),
            cx,
        ));
        row = row.child(make_btn(
            "duplicate",
            false,
            ImageToolbarAction::Duplicate,
            icon("DuplicateIcon", 16.0, palette.icon).into_any_element(),
            cx,
        ));
        if has_blob {
            row = row.child(make_btn(
                "card_view",
                false,
                ImageToolbarAction::TurnIntoCardView,
                icon("PageIcon", 16.0, palette.icon).into_any_element(),
                cx,
            ));
        }
        let danger = palette
            .theme
            .css_var("--affine-error-color")
            .unwrap_or(palette.icon);
        row = row.child(make_btn(
            "delete",
            false,
            ImageToolbarAction::Delete,
            icon("DeleteIcon", 16.0, danger).into_any_element(),
            cx,
        ));

        let root = place(rect)
            .id("image-toolbar")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(|_: &MouseDownEvent, _, _| {})
            .p(px(TOOLBAR_PADDING))
            .rounded(px(TOOLBAR_RADIUS))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .shadow(palette.theme.shadows("--affine-toolbar-shadow").into())
            .flex()
            .items_center()
            .justify_center()
            .snapshot("overlay.image_toolbar", Some("root.canvas"))
            .child(row);
        Some(root.into_any_element())
    }
}
