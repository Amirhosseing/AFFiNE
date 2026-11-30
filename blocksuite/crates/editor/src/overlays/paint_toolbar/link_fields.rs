//! Dual-field `Text` + `Link` editor rows mounted inside the desktop `FormatToolbar`.
//!
//! New-link mode hides `Remove`; invalid or empty URLs disable `Apply`.

use ui::{
    ClickEvent, Context, FontWeight, Hsla, MouseButton, SharedString, TextRun, Window, div,
    prelude::*, px,
};

use crate::theme::{FONT_SANS, Palette, TYPOGRAPHY};

use super::{
    LINK_APPLY_WIDTH, LINK_GAP, LINK_REMOVE_WIDTH, LinkBar, LinkEditField, OverlayEvent,
    OverlayHost, POPOVER_BORDER, TOOLBAR_BUTTON, emit, normalize_url, utf16_to_byte,
};

#[allow(clippy::too_many_arguments)]
fn paint_input_inner(
    bar: &LinkBar,
    field_width: f32,
    placeholder: &'static str,
    focused: bool,
    palette: &Palette,
    window: &mut Window,
) -> ui::Div {
    let text_room = (field_width - 2.0 * (8.0 + POPOVER_BORDER)).max(16.0);
    let inner_height = TOOLBAR_BUTTON - 2.0 * POPOVER_BORDER;
    let caret_height = 16.0;
    let caret_top = (inner_height - caret_height) / 2.0;
    let text = bar.text();
    let (selection, reversed) = bar.shown_selection();
    let marked = bar.marked_range();
    let mut font = ui::font(FONT_SANS);
    font.weight = FontWeight::NORMAL;
    font.fallbacks = Some(crate::default_font_fallbacks());
    let shown = SharedString::from(text.clone());
    let line = window.text_system().shape_line(
        shown.clone(),
        px(TYPOGRAPHY.font_xs_px),
        &[TextRun {
            len: shown.len(),
            font,
            color: palette.text_primary,
            background_color: None,
            underline: None,
            strikethrough: None,
        }],
        None,
    );
    let x_at = |offset: usize| f32::from(line.x_for_index(utf16_to_byte(&text, offset)));
    let text_width = f32::from(line.width());
    let caret_x = x_at(if reversed {
        selection.start
    } else {
        selection.end
    });
    let scroll = if text_width + 1.0 <= text_room {
        0.0
    } else {
        (caret_x + 1.0 - text_room)
            .clamp(0.0, text_width + 1.0 - text_room)
            .round()
    };
    let mut inner = div()
        .relative()
        .flex_none()
        .w(px(text_room))
        .h(px(inner_height))
        .overflow_hidden();
    let strip = |from: usize, to: usize, top: f32, height: f32, color: Hsla| {
        div()
            .absolute()
            .left(px((x_at(from) - scroll).round()))
            .top(px(top))
            .w(px((x_at(to) - x_at(from)).round().max(1.0)))
            .h(px(height))
            .bg(color)
    };
    if focused && marked.is_none() && !selection.is_empty() {
        inner = inner.child(strip(
            selection.start,
            selection.end,
            caret_top,
            caret_height,
            palette.brand.opacity(0.22),
        ));
    }
    let caption = |left: f32, color: Hsla, content: SharedString| {
        div()
            .absolute()
            .left(px(left))
            .top(px(0.0))
            .h(px(inner_height))
            .flex()
            .items_center()
            .whitespace_nowrap()
            .text_color(color)
            .child(content)
    };
    inner = inner.child(if text.is_empty() {
        caption(1.0, palette.placeholder, placeholder.into())
    } else {
        caption(-scroll, palette.text_primary, shown)
    });
    if focused && let Some(m) = &marked {
        let (s, e) = (selection.start, selection.end);
        let ul = caret_top + caret_height;
        inner = inner.child(strip(m.start, m.end, ul - 1.0, 1.0, palette.text_secondary));
        if s < e {
            inner = inner
                .child(strip(
                    s,
                    e,
                    caret_top,
                    caret_height,
                    palette.brand.opacity(0.18),
                ))
                .child(strip(s, e, ul - 2.0, 2.0, palette.brand));
        }
    }
    if focused {
        inner = inner.child(
            div()
                .absolute()
                .left(px((caret_x - scroll).round()))
                .top(px(caret_top))
                .w(px(1.0))
                .h(px(caret_height))
                .bg(palette.text_primary),
        );
    }
    inner
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_toolbar_text_row<V: OverlayHost>(
    link_text: &LinkBar,
    inner_width: f32,
    btn_gap: f32,
    radius: f32,
    interactive: bool,
    focused: bool,
    palette: &Palette,
    window: &mut Window,
    cx: &mut Context<V>,
) -> ui::Div {
    let field_width = (inner_width - btn_gap).max(100.0);
    let inner = paint_input_inner(
        link_text,
        field_width,
        "Display text",
        focused,
        palette,
        window,
    );
    let mut field = div()
        .id("link_text_input")
        .flex_none()
        .w(px(field_width))
        .h(px(TOOLBAR_BUTTON))
        .px(px(8.0))
        .rounded(px(radius))
        .bg(palette.background)
        .border_1()
        .border_color(if focused {
            palette.brand
        } else {
            palette.border
        })
        .flex()
        .items_center()
        .overflow_hidden()
        .text_size(px(TYPOGRAPHY.font_xs_px))
        .snapshot(
            "overlay.format_toolbar.link_text_input",
            Some("overlay.format_toolbar"),
        )
        .snapshot_focused(focused)
        .snapshot_text(link_text.text())
        .child(inner);
    if interactive {
        field = field
            .cursor(ui::CursorStyle::IBeam)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(emit(cx, |_: &ClickEvent| {
                OverlayEvent::FocusLinkField(LinkEditField::Text)
            }));
    }
    div()
        .flex_none()
        .w(px(inner_width))
        .h(px(TOOLBAR_BUTTON))
        .px(px(btn_gap / 2.0))
        .flex()
        .items_center()
        .child(field)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_toolbar_link_row<V: OverlayHost>(
    link: &LinkBar,
    inner_width: f32,
    btn_gap: f32,
    field_width: f32,
    radius: f32,
    interactive: bool,
    focused: bool,
    has_existing_link: bool,
    palette: &Palette,
    window: &mut Window,
    cx: &mut Context<V>,
) -> ui::Div {
    let hover = palette.hover;
    let text = link.text();
    let url_valid = !normalize_url(&text).is_empty();
    let inner = paint_input_inner(
        link,
        field_width,
        "Paste or type a link",
        focused,
        palette,
        window,
    );
    let mut field = div()
        .id("link_url_input")
        .flex_none()
        .w(px(field_width))
        .h(px(TOOLBAR_BUTTON))
        .px(px(8.0))
        .rounded(px(radius))
        .bg(palette.background)
        .border_1()
        .border_color(if focused {
            palette.brand
        } else {
            palette.border
        })
        .flex()
        .items_center()
        .overflow_hidden()
        .text_size(px(TYPOGRAPHY.font_xs_px))
        .snapshot(
            "overlay.format_toolbar.link_input",
            Some("overlay.format_toolbar"),
        )
        .snapshot_focused(focused)
        .snapshot_text(text)
        .child(inner);
    if interactive {
        field = field
            .cursor(ui::CursorStyle::IBeam)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(emit(cx, |_: &ClickEvent| {
                OverlayEvent::FocusLinkField(LinkEditField::Url)
            }));
    }
    let label = |width: f32| {
        div()
            .flex_none()
            .w(px(width))
            .h(px(TOOLBAR_BUTTON))
            .rounded(px(radius))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(TYPOGRAPHY.font_xs_px))
            .font_weight(FontWeight::MEDIUM)
    };
    let brand_hover = palette.brand.opacity(0.88);
    let mut apply = label(LINK_APPLY_WIDTH)
        .id("link_apply")
        .bg(if url_valid {
            palette.brand
        } else {
            palette.brand.opacity(0.38)
        })
        .text_color(palette.on_accent)
        .snapshot(
            "overlay.format_toolbar.link_apply",
            Some("overlay.format_toolbar"),
        )
        .snapshot_focused(url_valid)
        .snapshot_text("Apply")
        .child("Apply");
    if interactive && url_valid {
        apply = apply
            .cursor_pointer()
            .hover(move |style| style.bg(brand_hover))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(emit(cx, |_: &ClickEvent| OverlayEvent::LinkApply));
    }

    let mut row = div()
        .flex_none()
        .w(px(inner_width))
        .h(px(TOOLBAR_BUTTON))
        .px(px(btn_gap / 2.0))
        .flex()
        .items_center()
        .child(field.mr(px(LINK_GAP)))
        .child(apply);

    if has_existing_link {
        let mut remove_pill = label(LINK_REMOVE_WIDTH)
            .text_color(palette.text_secondary)
            .child("Remove");
        let mut remove = div()
            .id("link_remove")
            .group("link-remove")
            .flex_none()
            .w(px(LINK_REMOVE_WIDTH + LINK_GAP))
            .h(px(TOOLBAR_BUTTON))
            .pl(px(LINK_GAP))
            .rounded(px(radius))
            .snapshot(
                "overlay.format_toolbar.link_remove",
                Some("overlay.format_toolbar"),
            )
            .snapshot_text("Remove");
        if interactive {
            remove_pill = remove_pill.group_hover("link-remove", move |style| style.bg(hover));
            remove = remove
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(emit(cx, |_: &ClickEvent| OverlayEvent::LinkRemove));
        }
        row = row.child(remove.child(remove_pill));
    }
    row
}
