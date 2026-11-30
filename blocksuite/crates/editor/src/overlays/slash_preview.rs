//! Desktop Slash menu 800 ms hover/selection preview card (`overlay.slash_menu.preview`).
//!
//! Floats beside the active Slash menu row after hovering or staying selected for 800 ms,
//! rendering a lightweight schematic illustration alongside the command's title, description,
//! and optional shortcut hint.

use ui::{AnyElement, FontWeight, div, prelude::*, px};

use crate::{
    block_flow::FlowRect,
    theme::{Palette, TYPOGRAPHY},
};

use super::{POPOVER_EDGE_MARGIN, SLASH_MENU_RADIUS, SlashCommand, SlashEntry, icon, place};

/// Delay in milliseconds before the right-side Slash preview card appears.
pub const SLASH_PREVIEW_DELAY_MS: f64 = 800.0;

const PREVIEW_WIDTH: f32 = 220.0;
const PREVIEW_GAP: f32 = 12.0;
const PREVIEW_HEIGHT: f32 = 148.0;

fn shortcut_hint(entry: SlashEntry) -> Option<&'static str> {
    let SlashEntry::Item(item) = entry else {
        return None;
    };
    match item.command {
        SlashCommand::Paragraph(p) => {
            use blocksuite_playground_doc::schema::ParagraphType;
            match p {
                ParagraphType::H1 => Some("# "),
                ParagraphType::H2 => Some("## "),
                ParagraphType::H3 => Some("### "),
                ParagraphType::H4 => Some("#### "),
                ParagraphType::H5 => Some("##### "),
                ParagraphType::H6 => Some("###### "),
                ParagraphType::Quote => Some("> "),
                ParagraphType::Text => None,
            }
        }
        SlashCommand::List(l) => {
            use blocksuite_playground_doc::schema::ListType;
            match l {
                ListType::Bulleted => Some("- "),
                ListType::Numbered => Some("1. "),
                ListType::Todo => Some("[] "),
                ListType::Toggle => Some("> "),
            }
        }
        SlashCommand::Code => Some("```"),
        SlashCommand::Divider => Some("---"),
        SlashCommand::InlineEquation => Some("$$"),
        SlashCommand::LinkedDoc => Some("@ / [["),
        SlashCommand::Style("bold") => Some("Mod+B"),
        SlashCommand::Style("italic") => Some("Mod+I"),
        SlashCommand::Style("underline") => Some("Mod+U"),
        SlashCommand::Style("strike") => Some("Mod+Shift+S"),
        _ => None,
    }
}

fn preview_illustration(entry: SlashEntry, palette: &Palette) -> AnyElement {
    let muted = palette.text_secondary.opacity(0.22);
    let accent = palette.brand.opacity(0.24);
    let line = |w: f32, h: f32, color: ui::Hsla| div().w(px(w)).h(px(h)).rounded(px(2.0)).bg(color);

    let body = match entry {
        SlashEntry::Item(item) => match item.command {
            SlashCommand::Callout => div()
                .w(px(164.0))
                .p(px(8.0))
                .rounded(px(6.0))
                .bg(accent)
                .border_1()
                .border_color(palette.brand.opacity(0.35))
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(icon("InformationIcon", 16.0, palette.brand))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(line(96.0, 6.0, palette.text_primary.opacity(0.65)))
                        .child(line(72.0, 5.0, muted)),
                )
                .into_any_element(),
            SlashCommand::Table
            | SlashCommand::Database
            | SlashCommand::DatabaseKanban
            | SlashCommand::DatabaseCalendar => div()
                .w(px(164.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(palette.border)
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .h(px(18.0))
                        .bg(accent)
                        .border_b_1()
                        .border_color(palette.border)
                        .flex()
                        .items_center()
                        .px(px(6.0))
                        .gap(px(8.0))
                        .child(line(44.0, 5.0, palette.brand))
                        .child(line(44.0, 5.0, palette.brand)),
                )
                .child(
                    div()
                        .h(px(18.0))
                        .border_b_1()
                        .border_color(palette.border)
                        .flex()
                        .items_center()
                        .px(px(6.0))
                        .gap(px(8.0))
                        .child(line(52.0, 5.0, muted))
                        .child(line(36.0, 5.0, muted)),
                )
                .child(
                    div()
                        .h(px(18.0))
                        .flex()
                        .items_center()
                        .px(px(6.0))
                        .gap(px(8.0))
                        .child(line(40.0, 5.0, muted))
                        .child(line(48.0, 5.0, muted)),
                )
                .into_any_element(),
            SlashCommand::Code => div()
                .w(px(164.0))
                .p(px(8.0))
                .rounded(px(6.0))
                .bg(palette.hover)
                .border_1()
                .border_color(palette.border)
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(line(64.0, 5.0, palette.brand.opacity(0.65)))
                .child(line(120.0, 5.0, muted))
                .child(line(92.0, 5.0, muted))
                .into_any_element(),
            SlashCommand::Divider => div()
                .w(px(164.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(line(110.0, 5.0, muted))
                .child(div().w(px(164.0)).h(px(1.5)).bg(palette.border))
                .child(line(88.0, 5.0, muted))
                .into_any_element(),
            _ => div()
                .w(px(164.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(34.0))
                        .h(px(34.0))
                        .rounded(px(6.0))
                        .bg(palette.panel)
                        .border_1()
                        .border_color(palette.border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(item.icon, 20.0, palette.brand)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .child(line(96.0, 7.0, palette.text_primary.opacity(0.65)))
                        .child(line(74.0, 5.0, muted))
                        .child(line(56.0, 5.0, muted)),
                )
                .into_any_element(),
        },
        SlashEntry::Submenu {
            icon: icon_name, ..
        } => div()
            .w(px(164.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(icon(icon_name, 22.0, palette.brand))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(line(84.0, 6.0, palette.text_primary.opacity(0.65)))
                    .child(line(64.0, 5.0, muted)),
            )
            .into_any_element(),
    };

    div()
        .w(px(PREVIEW_WIDTH - 20.0))
        .h(px(72.0))
        .rounded(px(6.0))
        .bg(palette.background)
        .border_1()
        .border_color(palette.border)
        .flex()
        .items_center()
        .justify_center()
        .child(body)
        .into_any_element()
}

/// Build the floating 800 ms Slash preview card beside `menu_rect` at `row_screen_y`.
///
/// Returns `None` when the viewport lacks horizontal space to place the card beside
/// `menu_rect` without overlapping it.
pub(super) fn render_slash_preview_card(
    entry: SlashEntry,
    menu_rect: FlowRect,
    row_screen_y: f32,
    viewport: FlowRect,
    palette: &Palette,
    progress: f32,
) -> Option<(AnyElement, FlowRect)> {
    let w = PREVIEW_WIDTH;
    let h = PREVIEW_HEIGHT;
    let right_x = menu_rect.right() + PREVIEW_GAP;
    let left_x = menu_rect.x - PREVIEW_GAP - w;
    let x = if right_x + w <= viewport.right() - POPOVER_EDGE_MARGIN {
        right_x
    } else if left_x >= viewport.x + POPOVER_EDGE_MARGIN {
        left_x
    } else {
        return None;
    }
    .round();
    let y = row_screen_y
        .min(viewport.bottom() - POPOVER_EDGE_MARGIN - h)
        .max(viewport.y + POPOVER_EDGE_MARGIN)
        .round();
    let rect = FlowRect::new(x, y, w, h);

    let mut title_row = div().w_full().flex().items_center().gap(px(6.0)).child(
        div()
            .flex_1()
            .min_w(px(0.0))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_size(px(TYPOGRAPHY.font_sm_px))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(palette.text_primary)
            .child(entry.title()),
    );
    if let Some(hint) = shortcut_hint(entry) {
        title_row = title_row.child(
            div()
                .flex_none()
                .px(px(5.0))
                .py(px(1.0))
                .rounded(px(4.0))
                .bg(palette.hover)
                .text_size(px(TYPOGRAPHY.font_xs_px))
                .text_color(palette.text_secondary)
                .child(hint),
        );
    }

    let card = place(rect)
        .id("slash-preview-card")
        .flex()
        .flex_col()
        .gap(px(6.0))
        .p(px(10.0))
        .rounded(px(SLASH_MENU_RADIUS))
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
        .snapshot("overlay.slash_menu.preview", Some("root.canvas"))
        .snapshot_text(entry.title())
        .child(preview_illustration(entry, palette))
        .child(title_row)
        .child(
            div()
                .w_full()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_size(px(TYPOGRAPHY.font_xs_px))
                .text_color(palette.text_secondary)
                .child(entry.description()),
        )
        .into_any_element();

    Some((card, rect))
}
