//! Desktop floating `FormatToolbar` painting (`overlay.format_toolbar`), including
//! `Turn into ▾` dropdown (reusing `SLASH_ITEMS`), `Highlight` 9+9 color/background palette
//! dropdown, and inline `LinkBar` field.

use blocksuite_playground_doc::read::TextAlign as BlockAlign;
use ui::{
    AnyElement, ClickEvent, Context, FontWeight, Hsla, MouseButton, SharedString, TextRun, Window,
    div, prelude::*, px,
};

use crate::{
    block_flow::FlowRect,
    theme::{FONT_SANS, Palette, TYPOGRAPHY},
};

use super::*;

impl Overlays {
    pub(super) fn render_toolbar<V: OverlayHost>(
        &mut self,
        scene: &OverlayScene<'_>,
        palette: &Palette,
        now_ms: f64,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let standalone_link = self
            .toolbar
            .as_ref()
            .is_some_and(|t| t.link.is_some() && t.standalone_link_block_id.is_some());
        let suppress_buttons = self.keyboard_toolbar.visible
            || scene.suppress_floating_format_buttons
            || standalone_link;
        let Some(toolbar) = self.toolbar.as_mut() else {
            return out;
        };
        toolbar.rect = None;
        toolbar.submenu_rect = None;
        if suppress_buttons && toolbar.link.is_none() {
            return out;
        }
        let link_only = suppress_buttons && toolbar.link.is_some();
        let progress = toolbar.presence.progress(now_ms);
        if toolbar.presence.closing && progress <= 0.0 {
            return out;
        }
        let interactive = !toolbar.presence.closing;
        let progress = if interactive {
            progress.max(0.01)
        } else {
            progress
        };
        if !scene.anchor_visible(&toolbar.selection.anchor_world) {
            return out;
        }
        let anchor = scene.world_to_screen(&toolbar.selection.anchor_world);
        let viewport = scene.popover_viewport();
        let marks = toolbar.selection.marks.clone();
        let align = toolbar.selection.align;
        let active_submenu = if link_only { None } else { toolbar.submenu };

        let buttons = FormatAction::ALL.len() as f32;
        let chrome = 2.0 * (TOOLBAR_PADDING + POPOVER_BORDER);
        let max_inner = (viewport.w - 2.0 * POPOVER_EDGE_MARGIN - chrome).max(200.0);
        // Full 28px pills on desktop; compact to 24px pills on narrow (320px) viewports so all
        // 11 buttons stay >= 24x24 and never overflow the 8px viewport margins.
        let full_sep = 2.0 * (1.0 + 2.0 * TOOLBAR_SEPARATOR_MARGIN);
        let full_inner = buttons * (TOOLBAR_BUTTON + TOOLBAR_GAP) + full_sep;
        let (btn_size, btn_gap, sep_margin) = if full_inner <= max_inner {
            (TOOLBAR_BUTTON, TOOLBAR_GAP, TOOLBAR_SEPARATOR_MARGIN)
        } else {
            (24.0, 1.0, 4.0)
        };
        let sep_total = 2.0 * (1.0 + 2.0 * sep_margin);
        let inner_width = buttons * (btn_size + btn_gap) + sep_total;
        let width = inner_width + chrome;
        let rows = if toolbar.link.is_some() && !link_only {
            2.0
        } else {
            1.0
        };
        let height = rows * TOOLBAR_BUTTON + (rows - 1.0) * TOOLBAR_ROW_GAP + chrome;
        let placed = place_popover(
            anchor,
            (width, height),
            viewport,
            Placement::Above,
            POPOVER_GAP,
            POPOVER_EDGE_MARGIN,
        );
        toolbar.rect = Some(placed.rect);

        let field_width =
            inner_width - btn_gap - LINK_APPLY_WIDTH - LINK_REMOVE_WIDTH - 2.0 * LINK_GAP;
        if let Some(link) = toolbar.link.as_mut() {
            let inset = POPOVER_BORDER + TOOLBAR_PADDING;
            let row_offset = if link_only {
                0.0
            } else {
                TOOLBAR_BUTTON + TOOLBAR_ROW_GAP
            };
            link.bounds = Some(FlowRect::new(
                placed.rect.x + inset + btn_gap / 2.0,
                placed.rect.y + inset + row_offset,
                field_width,
                TOOLBAR_BUTTON,
            ));
        }

        let radius = TOOLBAR_RADIUS - TOOLBAR_PADDING;
        let hover = palette.hover;
        let active_wash = palette.brand.opacity(0.12);
        let active_fg_swatch = marks
            .color
            .as_deref()
            .and_then(|v| palette.theme.css_color(v));
        let active_bg_swatch = marks
            .background
            .as_deref()
            .and_then(|v| palette.theme.css_color(v));

        let mut row = div()
            .flex_none()
            .w(px(inner_width))
            .h(px(TOOLBAR_BUTTON))
            .flex()
            .items_center();
        for action in FormatAction::ALL {
            if matches!(action, FormatAction::Bold | FormatAction::AlignLeft) {
                row = row.child(
                    div()
                        .flex_none()
                        .w(px(1.0))
                        .h(px(16.0))
                        .mx(px(sep_margin))
                        .bg(palette.border),
                );
            }
            let active = match action {
                FormatAction::TurnInto => active_submenu == Some(ToolbarSubmenu::TurnInto),
                FormatAction::Highlight => {
                    active_submenu == Some(ToolbarSubmenu::Highlight)
                        || marks.color.is_some()
                        || marks.background.is_some()
                }
                FormatAction::Link => marks.link.is_some() || toolbar.link.is_some(),
                _ => match (action.mark_key(), action.align()) {
                    (Some(key), _) => marks.has(key),
                    (_, Some(wanted)) => Some(wanted) == align,
                    _ => false,
                },
            };
            let ink = if active { palette.brand } else { palette.icon };
            let group = SharedString::from(format!("format-{}", action.id()));
            let mut pill = div()
                .flex_none()
                .w(px(btn_size))
                .h(px(TOOLBAR_BUTTON))
                .rounded(px(radius))
                .flex()
                .items_center()
                .justify_center()
                .when(active, |pill| pill.bg(active_wash));
            let mut button = div()
                .id(action.id())
                .group(group.clone())
                .flex_none()
                .w(px(btn_size + btn_gap))
                .h(px(TOOLBAR_BUTTON))
                .rounded(px(radius))
                .flex()
                .items_center()
                .justify_center()
                .snapshot(
                    SharedString::from(format!("overlay.format_toolbar.{}", action.id())),
                    Some("overlay.format_toolbar"),
                )
                .snapshot_focused(active)
                .snapshot_text(action.label());
            if interactive {
                pill = pill.group_hover(group, move |style| style.bg(hover));
                button = button
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| OverlayEvent::Format(action)));
            }
            let icon_size = if btn_size < 26.0 { 16.0 } else { 18.0 };
            let content = match action {
                FormatAction::TurnInto => pill.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(1.0))
                        .child(icon("TextIcon", icon_size - 2.0, ink))
                        .child(icon("ToggleDownIcon", 10.0, ink)),
                ),
                FormatAction::Highlight => {
                    let bar_color = active_fg_swatch
                        .or(active_bg_swatch)
                        .unwrap_or(palette.brand);
                    pill.child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .line_height(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(active_fg_swatch.unwrap_or(ink))
                                    .child("A"),
                            )
                            .child(div().w(px(12.0)).h(px(2.5)).rounded(px(1.0)).bg(bar_color)),
                    )
                }
                _ => match (action.icon(), action.align()) {
                    (Some(name), _) => pill.child(icon(name, icon_size, ink)),
                    (None, align) => {
                        pill.child(align_glyph(align.unwrap_or(BlockAlign::Left), ink))
                    }
                },
            };
            row = row.child(button.child(content));
        }

        let mut root = place(placed.rect)
            .id("format-toolbar")
            .flex()
            .flex_col()
            .gap(px(TOOLBAR_ROW_GAP))
            .p(px(TOOLBAR_PADDING))
            .rounded(px(TOOLBAR_RADIUS))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .shadow(palette.theme.shadows("--affine-toolbar-shadow").into())
            .opacity(progress)
            .snapshot("overlay.format_toolbar", Some("root.canvas"))
            .snapshot_focused(interactive)
            .when(!link_only, |el| el.child(row));
        if interactive {
            root = root.occlude();
        }

        if let Some(link) = &toolbar.link {
            root = root.child(render_toolbar_link_row(
                link,
                inner_width,
                btn_gap,
                field_width,
                radius,
                interactive,
                palette,
                window,
                cx,
            ));
        }
        out.push(root.into_any_element());

        // Render attached dropdown submenu (`Turn into ▾` or `Highlight` 9+9 palette).
        if let Some(submenu) = active_submenu {
            let sub_el = match submenu {
                ToolbarSubmenu::TurnInto => render_turn_into_dropdown(
                    placed.rect,
                    viewport,
                    progress,
                    interactive,
                    palette,
                    cx,
                ),
                ToolbarSubmenu::Highlight => render_highlight_dropdown(
                    placed.rect,
                    viewport,
                    &marks,
                    progress,
                    interactive,
                    palette,
                    cx,
                ),
            };
            if let Some((sub_rect, el)) = sub_el {
                toolbar.submenu_rect = Some(sub_rect);
                out.push(el);
            }
        }
        out
    }
}

#[allow(clippy::too_many_arguments)]
fn render_toolbar_link_row<V: OverlayHost>(
    link: &LinkBar,
    inner_width: f32,
    btn_gap: f32,
    field_width: f32,
    radius: f32,
    interactive: bool,
    palette: &Palette,
    window: &mut Window,
    cx: &mut Context<V>,
) -> ui::Div {
    let hover = palette.hover;
    let text_room = (field_width - 2.0 * (8.0 + POPOVER_BORDER)).max(16.0);
    let inner_height = TOOLBAR_BUTTON - 2.0 * POPOVER_BORDER;
    let caret_height = 16.0;
    let caret_top = (inner_height - caret_height) / 2.0;
    let text = link.text();
    let (selection, reversed) = link.shown_selection();
    let marked = link.marked_range();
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
    if marked.is_none() && !selection.is_empty() {
        inner = inner.child(strip(
            selection.start,
            selection.end,
            caret_top,
            caret_height,
            palette.brand.opacity(0.22),
        ));
    }
    let caption = |left: f32, color: Hsla, text: SharedString| {
        div()
            .absolute()
            .left(px(left))
            .top(px(0.0))
            .h(px(inner_height))
            .flex()
            .items_center()
            .whitespace_nowrap()
            .text_color(color)
            .child(text)
    };
    inner = inner.child(if text.is_empty() {
        caption(1.0, palette.placeholder, "Paste or type a link".into())
    } else {
        caption(-scroll, palette.text_primary, shown)
    });
    if let Some(m) = &marked {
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
    inner = inner.child(
        div()
            .absolute()
            .left(px((caret_x - scroll).round()))
            .top(px(caret_top))
            .w(px(1.0))
            .h(px(caret_height))
            .bg(palette.text_primary),
    );
    let field = div()
        .flex_none()
        .w(px(field_width))
        .h(px(TOOLBAR_BUTTON))
        .px(px(8.0))
        .rounded(px(radius))
        .bg(palette.background)
        .border_1()
        .border_color(palette.brand)
        .flex()
        .items_center()
        .overflow_hidden()
        .text_size(px(TYPOGRAPHY.font_xs_px))
        .snapshot(
            "overlay.format_toolbar.link_input",
            Some("overlay.format_toolbar"),
        )
        .snapshot_focused(true)
        .snapshot_text(text)
        .child(inner);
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
    let mut apply = label(LINK_APPLY_WIDTH)
        .id("link_apply")
        .bg(palette.brand)
        .text_color(palette.on_accent)
        .snapshot(
            "overlay.format_toolbar.link_apply",
            Some("overlay.format_toolbar"),
        )
        .snapshot_text("Apply")
        .child("Apply");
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
        apply = apply
            .cursor_pointer()
            .on_click(emit(cx, |_: &ClickEvent| OverlayEvent::LinkApply));
        remove_pill = remove_pill.group_hover("link-remove", move |style| style.bg(hover));
        remove = remove
            .cursor_pointer()
            .on_click(emit(cx, |_: &ClickEvent| OverlayEvent::LinkRemove));
    }
    div()
        .flex_none()
        .w(px(inner_width))
        .h(px(TOOLBAR_BUTTON))
        .px(px(btn_gap / 2.0))
        .flex()
        .items_center()
        .child(field.mr(px(LINK_GAP)))
        .child(apply)
        .child(remove.child(remove_pill))
}

fn render_turn_into_dropdown<V: OverlayHost>(
    toolbar_rect: FlowRect,
    viewport: FlowRect,
    progress: f32,
    interactive: bool,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Option<(FlowRect, AnyElement)> {
    let row_h = 28.0_f32;
    let pad = 4.0_f32;
    let width = 180.0_f32.min((viewport.w - 2.0 * POPOVER_EDGE_MARGIN).max(120.0));
    let height = (2.0 * (pad + POPOVER_BORDER) + FORMAT_TURN_INTO_IDS.len() as f32 * row_h)
        .min((viewport.h - 2.0 * POPOVER_EDGE_MARGIN).max(row_h + 10.0))
        .round();
    let placed = place_popover(
        toolbar_rect,
        (width, height),
        viewport,
        Placement::BelowStart,
        4.0,
        POPOVER_EDGE_MARGIN,
    );
    let hover = palette.hover;
    let mut panel = place(placed.rect)
        .id("format-turn-into-menu")
        .flex()
        .flex_col()
        .p(px(pad))
        .rounded(px(TOOLBAR_RADIUS))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border)
        .shadow(
            palette
                .theme
                .shadows("--affine-overlay-panel-shadow")
                .into(),
        )
        .overflow_hidden()
        .opacity(progress)
        .snapshot(
            "overlay.format_toolbar.turn_into_menu",
            Some("overlay.format_toolbar"),
        )
        .snapshot_focused(interactive);
    if interactive {
        panel = panel
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    }
    for slash_id in FORMAT_TURN_INTO_IDS {
        let item = slash_item_const(slash_id);
        let cmd = item.command;
        let mut row = div()
            .id(SharedString::from(format!("fmt-turn-{}", item.id)))
            .flex_none()
            .w_full()
            .h(px(row_h))
            .px(px(8.0))
            .rounded(px(4.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .text_size(px(TYPOGRAPHY.font_xs_px))
            .text_color(palette.text_primary)
            .snapshot(
                SharedString::from(format!("overlay.format_toolbar.turn_into.{}", item.id)),
                Some("overlay.format_toolbar.turn_into_menu"),
            )
            .snapshot_text(item.title)
            .child(icon(item.icon, 16.0, palette.icon))
            .child(item.title);
        if interactive {
            row = row
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(emit(cx, move |_: &ClickEvent| {
                    OverlayEvent::FormatTurnInto(cmd)
                }));
        }
        panel = panel.child(row);
    }
    Some((placed.rect, panel.into_any_element()))
}

fn render_highlight_dropdown<V: OverlayHost>(
    toolbar_rect: FlowRect,
    viewport: FlowRect,
    marks: &MarkState,
    progress: f32,
    interactive: bool,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Option<(FlowRect, AnyElement)> {
    let swatch = 24.0_f32;
    let gap = 4.0_f32;
    let pad = 8.0_f32;
    let row_w =
        HighlightColor::ALL.len() as f32 * swatch + (HighlightColor::ALL.len() - 1) as f32 * gap;
    let width = (row_w + 2.0 * (pad + POPOVER_BORDER))
        .min((viewport.w - 2.0 * POPOVER_EDGE_MARGIN).max(160.0))
        .round();
    // 2 headers (16px) + 2 swatch rows (24px) + gaps + padding
    let height = (2.0 * (pad + POPOVER_BORDER) + 2.0 * (16.0 + 4.0 + swatch) + 8.0).round();
    let placed = place_popover(
        toolbar_rect,
        (width, height),
        viewport,
        Placement::BelowStart,
        4.0,
        POPOVER_EDGE_MARGIN,
    );
    let hover = palette.hover;
    let mut panel = place(placed.rect)
        .id("format-highlight-menu")
        .flex()
        .flex_col()
        .gap(px(6.0))
        .p(px(pad))
        .rounded(px(TOOLBAR_RADIUS))
        .bg(palette.panel)
        .border_1()
        .border_color(palette.border)
        .shadow(
            palette
                .theme
                .shadows("--affine-overlay-panel-shadow")
                .into(),
        )
        .opacity(progress)
        .snapshot(
            "overlay.format_toolbar.highlight_menu",
            Some("overlay.format_toolbar"),
        )
        .snapshot_focused(interactive);
    if interactive {
        panel = panel
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    }

    for (section_id, title, is_bg) in [
        ("color", "Color", false),
        ("background", "Background", true),
    ] {
        let mut strip = div().flex().items_center().gap(px(gap));
        for color in HighlightColor::ALL {
            let selected = if is_bg {
                marks.background.as_deref() == color.bg_css_var()
            } else {
                marks.color.as_deref() == color.fg_css_var()
            };
            let bg = if is_bg {
                color
                    .bg_css_var()
                    .and_then(|v| palette.theme.css_color(v))
                    .unwrap_or(palette.background_secondary)
            } else {
                palette.background_secondary
            };
            let fg = if is_bg {
                palette.text_primary
            } else {
                color
                    .fg_css_var()
                    .and_then(|v| palette.theme.css_color(v))
                    .unwrap_or(palette.text_primary)
            };
            let mut tile = div()
                .id(SharedString::from(format!(
                    "fmt-hl-{section_id}-{}",
                    color.id()
                )))
                .flex_none()
                .w(px(swatch))
                .h(px(swatch))
                .rounded(px(4.0))
                .bg(bg)
                .border_1()
                .border_color(if selected {
                    palette.brand
                } else {
                    palette.border
                })
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .snapshot(
                    SharedString::from(format!(
                        "overlay.format_toolbar.highlight.{section_id}.{}",
                        color.id()
                    )),
                    Some("overlay.format_toolbar.highlight_menu"),
                )
                .snapshot_focused(selected)
                .snapshot_text(color.label())
                .child("A");
            if interactive {
                tile = tile
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| {
                        if is_bg {
                            OverlayEvent::FormatBgColor(color)
                        } else {
                            OverlayEvent::FormatTextColor(color)
                        }
                    }));
            }
            strip = strip.child(tile);
        }
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .h(px(16.0))
                        .flex()
                        .items_center()
                        .text_size(px(TYPOGRAPHY.font_xs_px))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.text_secondary)
                        .child(title),
                )
                .child(strip),
        );
    }

    Some((placed.rect, panel.into_any_element()))
}
