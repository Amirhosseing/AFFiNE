//! Table axis action menu and color swatches.

use std::{cell::Cell, rc::Rc};

use ui::{AnyElement, FontWeight, MouseButton, div, prelude::*, px};

use crate::{
    PlaygroundMode, PlaygroundView,
    overlays::{
        TOOLBAR_CHROME_BORDER, TOOLBAR_CHROME_RADIUS, TOOLBAR_MENU_MIN_W, TOOLBAR_MENU_PADDING,
        TOOLBAR_MENU_ROW_H, TableAxisMenu, chrome_border_color, chrome_error_bg, chrome_error_fg,
        chrome_panel_bg, menu_horizontal_separator,
    },
    theme::{Palette, TYPOGRAPHY},
};

const SWATCHES: [(&str, &str, &str, &str); 9] = [
    (
        "Default",
        "default",
        "tbl-bg-Default",
        "var(--affine-v2-table-headerBackground-default)",
    ),
    (
        "Blue",
        "blue",
        "tbl-bg-Blue",
        "var(--affine-v2-table-headerBackground-blue)",
    ),
    (
        "Green",
        "green",
        "tbl-bg-Green",
        "var(--affine-v2-table-headerBackground-green)",
    ),
    (
        "Grey",
        "grey",
        "tbl-bg-Grey",
        "var(--affine-v2-table-headerBackground-grey)",
    ),
    (
        "Orange",
        "orange",
        "tbl-bg-Orange",
        "var(--affine-v2-table-headerBackground-orange)",
    ),
    (
        "Purple",
        "purple",
        "tbl-bg-Purple",
        "var(--affine-v2-table-headerBackground-purple)",
    ),
    (
        "Red",
        "red",
        "tbl-bg-Red",
        "var(--affine-v2-table-headerBackground-red)",
    ),
    (
        "Teal",
        "teal",
        "tbl-bg-Teal",
        "var(--affine-v2-table-headerBackground-teal)",
    ),
    (
        "Yellow",
        "yellow",
        "tbl-bg-Yellow",
        "var(--affine-v2-table-headerBackground-yellow)",
    ),
];

impl PlaygroundView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_table_axis_menu(
        &self,
        axis: TableAxisMenu,
        x: f32,
        y: f32,
        viewport_h: f32,
        viewport_w: f32,
        palette: &Palette,
        cx: &mut ui::Context<Self>,
    ) -> AnyElement {
        let is_row = axis == TableAxisMenu::Row;
        let menu_w = TOOLBAR_MENU_MIN_W.max(196.0);
        let max_height = (viewport_h - 16.0).max(120.0);
        let menu_h = (292.0 + TOOLBAR_MENU_ROW_H).min(max_height);
        let left = x.clamp(8.0, (viewport_w - menu_w - 8.0).max(8.0)).round();
        let top = y.clamp(8.0, (viewport_h - menu_h - 8.0).max(8.0)).round();
        let menu = div()
            .id("table-axis-menu")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(menu_w))
            .p(px(TOOLBAR_MENU_PADDING))
            .rounded(px(TOOLBAR_CHROME_RADIUS))
            .bg(chrome_panel_bg(palette))
            .border(px(TOOLBAR_CHROME_BORDER))
            .border_color(chrome_border_color(palette))
            .shadow(palette.theme.shadows("--affine-overlay-shadow").into())
            .flex()
            .flex_col()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if let Some(cell) = this.table_cell.as_mut()
                    && cell.axis_menu.take().is_some()
                {
                    cx.notify();
                }
            }))
            .snapshot(
                format_args!("overlay.table_toolbar.axis_menu"),
                Some("root.canvas"),
            );
        let mut contents = div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .child(
                div()
                    .px(px(8.0))
                    .py(px(2.0))
                    .text_size(px(TYPOGRAPHY.font_xs_px))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(palette.text_secondary)
                    .child("Background color"),
            )
            .child(table_axis_swatches(is_row, palette, cx))
            .child(menu_horizontal_separator(palette));
        let pick = |row, column| if is_row { row } else { column };
        let actions = [
            (
                "insert_before",
                "PlusIcon",
                pick("Insert Above", "Insert Left"),
            ),
            (
                "insert_after",
                "PlusIcon",
                pick("Insert Below", "Insert Right"),
            ),
            (
                "move_earlier",
                pick("ArrowUpBigIcon", "MoveLeftIcon"),
                pick("Move Up", "Move Left"),
            ),
            (
                "move_later",
                pick("ArrowDownBigIcon", "MoveRightIcon"),
                pick("Move Down", "Move Right"),
            ),
            (
                "duplicate",
                "DuplicateIcon",
                pick("Duplicate row", "Duplicate column"),
            ),
            (
                "clear",
                "MinusIcon",
                pick("Clear row contents", "Clear column contents"),
            ),
            ("delete", "DeleteIcon", pick("Delete Row", "Delete Column")),
        ];
        for (op, (snap, icon, label)) in actions.into_iter().enumerate() {
            if snap == "clear" {
                contents = contents.child(menu_horizontal_separator(palette));
            }
            let (h_bg, h_fg) = if snap == "delete" {
                (chrome_error_bg(palette), chrome_error_fg(palette))
            } else {
                (palette.hover, palette.text_primary)
            };
            contents = contents.child(
                div()
                    .id(snap)
                    .w_full()
                    .h(px(TOOLBAR_MENU_ROW_H))
                    .px(px(8.0))
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .text_size(px(TYPOGRAPHY.font_sm_px))
                    .text_color(palette.text_primary)
                    .hover(move |s| s.bg(h_bg).text_color(h_fg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, win, cx| {
                        if let Some(cell) = this.table_cell.as_mut() {
                            cell.axis_menu = None;
                        }
                        match (op, is_row) {
                            (0, true) => _ = this.table_insert_row_before(win, cx),
                            (0, false) => _ = this.table_insert_column_before(win, cx),
                            (1, true) => _ = this.table_insert_row_after(win, cx),
                            (1, false) => _ = this.table_insert_column_after(win, cx),
                            (2, _) => _ = this.table_move_axis(is_row, true, win, cx),
                            (3, _) => _ = this.table_move_axis(is_row, false, win, cx),
                            (4, _) => this.duplicate_table_axis(is_row, win, cx),
                            (5, _) => _ = this.table_clear_axis(is_row, win, cx),
                            (6, true) => _ = this.table_delete_focused_row(win, cx),
                            (6, false) => _ = this.table_delete_focused_column(win, cx),
                            _ => {}
                        }
                        cx.notify();
                    }))
                    .snapshot(
                        format_args!("overlay.table_toolbar.axis_menu.{snap}"),
                        Some("overlay.table_toolbar.axis_menu"),
                    )
                    .snapshot_text(label)
                    .gap(px(8.0))
                    .child(
                        ui::canvas(
                            |_, _, _| (),
                            move |bounds, _, win, cx| {
                                crate::theme::IconPaint::named(icon).paint(bounds, h_fg, win, cx);
                            },
                        )
                        .w(px(16.0))
                        .h(px(16.0)),
                    )
                    .child(label),
            );
        }
        if self.mode != PlaygroundMode::Page || self.uses_touch_table_bar(viewport_w) {
            return menu.child(contents).into_any_element();
        }
        let visible = max_height - 2.0 * (TOOLBAR_MENU_PADDING + TOOLBAR_CHROME_BORDER.ceil());
        let offset = self.overlays.table_axis_scroll.clone();
        let max_scroll = Rc::new(Cell::new(0.0));
        let measured = max_scroll.clone();
        let scroll_position = offset.clone();
        let contents = contents.top(px(-offset.get())).child(
            ui::canvas(
                move |bounds, window, _| {
                    let limit = (f32::from(bounds.size.height) - visible).max(0.0);
                    measured.set(limit);
                    if scroll_position.get() > limit {
                        scroll_position.set(limit);
                        window.refresh();
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        );
        let mut clip = div()
            .overflow_hidden()
            .on_scroll(cx.listener(move |_, event, _, cx| {
                let dy = blocksuite_editor::scroll::wheel_delta(event, visible).1;
                let next = (offset.get() - dy).clamp(0.0, max_scroll.get());
                cx.stop_propagation();
                if next != offset.replace(next) {
                    cx.notify();
                }
            }));
        clip.style().max_size.height = Some(px(visible).into());
        menu.child(clip.child(contents)).into_any_element()
    }
}

fn table_axis_swatches(
    is_row: bool,
    palette: &Palette,
    cx: &ui::Context<PlaygroundView>,
) -> ui::Div {
    let swatches = SWATCHES.into_iter().filter_map(|(name, slug, id, key)| {
        let value = (slug != "default").then_some(key);
        let fill = match value {
            Some(key) => palette.theme.css_color(key)?,
            None => palette
                .theme
                .css_var("--affine-v2-layer-background-primary")?,
        };
        Some((name, slug, id, fill, value))
    });
    swatches.fold(
        div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.0))
            .px(px(6.0))
            .py(px(4.0)),
        |row, (name, slug, id, fill, value)| {
            row.child(
                div()
                    .id(id)
                    .flex_none()
                    .w(px(24.0))
                    .h(px(24.0))
                    .rounded(px(4.0))
                    .bg(fill)
                    .border_1()
                    .border_color(palette.border)
                    .cursor_pointer()
                    .on_mouse_down(ui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, win, cx| {
                        let _ = this.table_set_axis_background(is_row, value, win, cx);
                    }))
                    .snapshot(
                        format_args!("overlay.table_toolbar.axis_menu.bg_{slug}"),
                        Some("overlay.table_toolbar.axis_menu"),
                    )
                    .snapshot_text(name),
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::SWATCHES;

    #[test]
    fn table_axis_swatches_keep_control_ids_and_color_tokens() {
        assert_eq!(
            SWATCHES.map(|(_, slug, _, _)| slug),
            [
                "default", "blue", "green", "grey", "orange", "purple", "red", "teal", "yellow",
            ]
        );
        for (name, slug, id, key) in SWATCHES {
            assert_eq!(name.to_ascii_lowercase(), slug);
            assert_eq!(id, format!("tbl-bg-{name}"));
            assert_eq!(
                key,
                format!("var(--affine-v2-table-headerBackground-{slug})")
            );
        }
    }
}
