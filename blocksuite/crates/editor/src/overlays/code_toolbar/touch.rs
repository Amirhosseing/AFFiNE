//! Bottom-docked `>= 44 × 44 pt` horizontally scrollable context toolbar for focused
//! `affine:code` blocks on touch viewports (Phone, Tablet, or touch host).

use blocksuite_playground_doc::read::BlockContent;
use ui::{
    AnyElement, ClickEvent, Context, FontWeight, MouseButton, MouseDownEvent, ScrollEvent,
    SharedString, div, prelude::*, px,
};

use crate::{
    block_flow::{CodePreviewKind, FormFactor, code_line_number_default},
    theme::{Palette, TYPOGRAPHY},
};

use super::{
    CodeMoreActionKind, OverlayEvent, OverlayHost, OverlayScene, Overlays, POPOVER_BORDER,
    POPOVER_EDGE_MARGIN, TOOLBAR_PADDING, TOOLBAR_RADIUS, display_code_language, emit, icon, place,
    place_touch_docked_toolbar,
};

impl Overlays {
    /// Vertical height reserved at the bottom of the viewport by the docked touch code
    /// toolbar and its outer margin, matching [`Self::render_touch_code_toolbar`].
    pub fn touch_code_toolbar_reserved_height(
        &self,
        is_touch_or_mobile: bool,
        has_focused_code: bool,
    ) -> f32 {
        if is_touch_or_mobile && has_focused_code && self.code_lang_picker().is_none() {
            (44.0 + 2.0 * TOOLBAR_PADDING + 2.0 * POPOVER_BORDER).round() + POPOVER_EDGE_MARGIN
        } else {
            0.0
        }
    }

    /// Render the bottom-docked `>= 44 × 44 pt` code block context bar on touch viewports
    /// when a code block holds the caret or whole-block selection.
    pub(crate) fn render_touch_code_toolbar<V: OverlayHost>(
        &mut self,
        scene: &OverlayScene<'_>,
        palette: &Palette,
        cx: &mut Context<V>,
    ) -> Option<AnyElement> {
        self.code_toolbar_rect = None;
        let touch =
            scene.is_touch || matches!(scene.form_factor, FormFactor::Phone | FormFactor::Tablet);
        if !touch || self.code_lang_picker().is_some() {
            return None;
        }
        let block_id = scene.focused_code_block?;
        let flow_block = scene.layout.block(block_id)?;
        let block_world = flow_block.rect();
        if !scene.anchor_visible(&block_world) {
            return None;
        }
        let node = scene.snapshot.block(block_id)?;
        let (code_lang, code_wrap, code_line_number, code_collapsed) = match &node.content {
            BlockContent::Code { language, wrap, .. } => (
                language.as_str(),
                *wrap,
                node.props
                    .get("prop:lineNumber")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(code_line_number_default(scene.form_factor)),
                node.props
                    .get("prop:collapsed")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            ),
            _ => return None,
        };
        let preview_kind = CodePreviewKind::from_language(code_lang)
            .filter(|k| crate::block_flow::code_preview_supported(*k));
        let in_preview = flow_block.body.text.is_none();
        let copied = self.copied_block() == Some(block_id);

        let btn = 44.0_f32;
        let gap = 2.0_f32;
        let sep_slot = 9.0_f32;
        let vp = scene.popover_viewport();
        let max_w = (vp.w - 2.0 * POPOVER_EDGE_MARGIN).max(200.0);
        let chrome = 2.0 * (TOOLBAR_PADDING + POPOVER_BORDER);
        let hover_bg = palette.hover;
        let brand_bg = palette.brand.opacity(0.14);
        let danger = palette
            .theme
            .css_var("--affine-error-color")
            .unwrap_or(palette.icon);
        let snap_prefix = flow_block.snapshot_id.clone();

        let make_icon_item = |suffix: &'static str,
                              active: bool,
                              label: &'static str,
                              ev: OverlayEvent,
                              glyph: AnyElement,
                              cx: &mut Context<V>|
         -> (f32, Box<dyn FnOnce(bool) -> AnyElement>) {
            let click_handler = emit(cx, move |_: &ClickEvent| ev.clone());
            let snap_id = SharedString::from(format!("{snap_prefix}.{suffix}"));
            let dom_id = SharedString::from(format!("code-touch-{suffix}-{block_id}"));
            (
                btn,
                Box::new(move |fully_visible| {
                    let mut el = div()
                        .id(dom_id)
                        .w(px(btn))
                        .h(px(btn))
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .when(active, |d| d.bg(brand_bg))
                        .hover(move |s| s.bg(hover_bg))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(click_handler)
                        .child(glyph);
                    if fully_visible {
                        el = el
                            .snapshot(snap_id, Some("root.canvas"))
                            .snapshot_focused(active)
                            .snapshot_text(label);
                    }
                    el.into_any_element()
                }),
            )
        };

        let mut items: Vec<(f32, Box<dyn FnOnce(bool) -> AnyElement>)> = Vec::new();

        // 1. Language picker trigger (writable only)
        if !scene.page_readonly {
            let lang_display = display_code_language(code_lang);
            let lang_w = 80.0_f32;
            let lang_ev = OverlayEvent::OpenCodeLangPicker(block_id.to_string());
            let click_handler = emit(cx, move |_: &ClickEvent| lang_ev.clone());
            let snap_id = SharedString::from(format!("{snap_prefix}.language"));
            let dom_id = SharedString::from(format!("code-touch-lang-{block_id}"));
            let text_col = palette.text_primary;
            let chevron = icon("ArrowDownSmallIcon", 16.0, palette.icon);
            items.push((
                lang_w,
                Box::new(move |fully_visible| {
                    let mut el = div()
                        .id(dom_id)
                        .w(px(lang_w))
                        .h(px(btn))
                        .px(px(6.0))
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(2.0))
                        .overflow_hidden()
                        .cursor_pointer()
                        .text_size(px(TYPOGRAPHY.font_xs_px))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(text_col)
                        .hover(move |s| s.bg(hover_bg))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(click_handler)
                        .child(lang_display.clone())
                        .child(chevron);
                    if fully_visible {
                        el = el
                            .snapshot(snap_id, Some("root.canvas"))
                            .snapshot_text(lang_display);
                    }
                    el.into_any_element()
                }),
            ));
        }

        // 2. [Code | Preview] toggle (only for supported preview languages)
        if preview_kind.is_some() {
            let preview_w = 64.0_f32;
            let preview_label = if in_preview { "Code" } else { "Preview" };
            let preview_ev = OverlayEvent::ToggleCodePreview(block_id.to_string());
            let click_handler = emit(cx, move |_: &ClickEvent| preview_ev.clone());
            let snap_id = SharedString::from(format!("{snap_prefix}.preview"));
            let dom_id = SharedString::from(format!("code-touch-preview-{block_id}"));
            let text_col = if in_preview {
                palette.brand
            } else {
                palette.text_primary
            };
            items.push((
                preview_w,
                Box::new(move |fully_visible| {
                    let mut el = div()
                        .id(dom_id)
                        .w(px(preview_w))
                        .h(px(btn))
                        .px(px(6.0))
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_size(px(TYPOGRAPHY.font_xs_px))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(text_col)
                        .when(in_preview, |d| d.bg(brand_bg))
                        .hover(move |s| s.bg(hover_bg))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(click_handler)
                        .child(preview_label);
                    if fully_visible {
                        el = el
                            .snapshot(snap_id, Some("root.canvas"))
                            .snapshot_focused(in_preview)
                            .snapshot_text(preview_label);
                    }
                    el.into_any_element()
                }),
            ));
        }

        // 3. Copy (always available)
        let copy_glyph = if copied {
            icon("DoneIcon", 16.0, palette.brand).into_any_element()
        } else {
            icon("CopyIcon", 16.0, palette.icon).into_any_element()
        };
        items.push(make_icon_item(
            "copy",
            copied,
            if copied { "Copied" } else { "Copy" },
            OverlayEvent::CopyCode(block_id.to_string()),
            copy_glyph,
            cx,
        ));

        // 4..8. Writable actions: Caption, Wrap, Line number, Collapse, Duplicate
        if !scene.page_readonly {
            items.push(make_icon_item(
                "caption_btn",
                false,
                "Caption",
                OverlayEvent::EditCaption {
                    block_id: block_id.to_string(),
                },
                icon("CaptionIcon", 16.0, palette.icon).into_any_element(),
                cx,
            ));
            let wrap_icon = if code_wrap {
                "CancelWrapIcon"
            } else {
                "WrapIcon"
            };
            let wrap_color = if code_wrap {
                palette.brand
            } else {
                palette.icon
            };
            items.push(make_icon_item(
                "wrap",
                code_wrap,
                "Wrap",
                OverlayEvent::ToggleCodeWrap(block_id.to_string()),
                icon(wrap_icon, 16.0, wrap_color).into_any_element(),
                cx,
            ));
            let ln_color = if code_line_number {
                palette.brand
            } else {
                palette.icon
            };
            let ln_glyph = div()
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ln_color)
                .child("#")
                .into_any_element();
            items.push(make_icon_item(
                "line_number",
                code_line_number,
                "Line number",
                OverlayEvent::ToggleCodeLineNumber(block_id.to_string()),
                ln_glyph,
                cx,
            ));
            let fold_icon = if code_collapsed {
                "ExpandIcon"
            } else {
                "CollapseIcon"
            };
            let fold_color = if code_collapsed {
                palette.brand
            } else {
                palette.icon
            };
            items.push(make_icon_item(
                "collapse",
                code_collapsed,
                if code_collapsed { "Expand" } else { "Collapse" },
                OverlayEvent::ToggleCodeCollapsed(block_id.to_string()),
                icon(fold_icon, 16.0, fold_color).into_any_element(),
                cx,
            ));
            items.push(make_icon_item(
                "duplicate",
                false,
                "Duplicate",
                OverlayEvent::CodeMoreAction {
                    block_id: block_id.to_string(),
                    action: CodeMoreActionKind::Duplicate,
                },
                icon("DuplicateIcon", 16.0, palette.icon).into_any_element(),
                cx,
            ));
        }

        let mut content_w = 0.0_f32;
        for (i, (w, _)) in items.iter().enumerate() {
            if i > 0 {
                content_w += gap;
            }
            content_w += *w;
        }
        let pinned_right_w = if scene.page_readonly {
            0.0
        } else {
            sep_slot + btn + 2.0 * gap
        };
        let width = (content_w + pinned_right_w + chrome).min(max_w).round();
        let height = (btn + chrome).round();
        let avail_w = (width - chrome - pinned_right_w).max(btn);
        let max_scroll = (content_w - avail_w).max(0.0).ceil();
        let scroll_key = format!("code:{block_id}");
        let scroll_x = self.sync_touch_bar_scroll(&scroll_key, max_scroll);

        let rect = place_touch_docked_toolbar(vp, width, height);
        self.code_toolbar_rect = Some(rect);

        let strip = Self::build_touch_scroll_strip(avail_w, btn, gap, scroll_x, palette, items);
        let mut root = place(rect)
            .id(SharedString::from(format!("code-touch-toolbar-{block_id}")))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(|_: &MouseDownEvent, _, _| {})
            .on_scroll(emit(cx, |event: &ScrollEvent| {
                let d = event.delta.pixel_delta(px(20.0));
                let dx = f32::from(d.x);
                OverlayEvent::TouchContextBarScroll(if dx != 0.0 { dx } else { f32::from(d.y) })
            }))
            .p(px(TOOLBAR_PADDING))
            .rounded(px(TOOLBAR_RADIUS))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .shadow(palette.theme.shadows("--affine-toolbar-shadow").into())
            .flex()
            .items_center()
            .gap(px(gap))
            .snapshot(
                SharedString::from(format!("{snap_prefix}.toolbar")),
                Some("root.canvas"),
            )
            .child(strip);

        if !scene.page_readonly {
            let del_ev = OverlayEvent::CodeMoreAction {
                block_id: block_id.to_string(),
                action: CodeMoreActionKind::Delete,
            };
            let del_btn = div()
                .id(SharedString::from(format!("code-touch-delete-{block_id}")))
                .flex_none()
                .w(px(btn))
                .h(px(btn))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(emit(cx, move |_: &ClickEvent| del_ev.clone()))
                .snapshot(
                    SharedString::from(format!("{snap_prefix}.delete")),
                    Some("root.canvas"),
                )
                .snapshot_text("Delete")
                .child(icon("DeleteIcon", 16.0, danger));
            root = root
                .child(
                    div()
                        .flex_none()
                        .w(px(sep_slot))
                        .h(px(btn))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().w(px(1.0)).h(px(20.0)).bg(palette.divider)),
                )
                .child(del_btn);
        }

        Some(root.into_any_element())
    }
}
