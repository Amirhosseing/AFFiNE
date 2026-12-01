//! Mobile bottom table action bar (`overlay.table_toolbar`) for touch viewports.

use ui::{AnyElement, FontWeight, MouseButton, SharedString, Window, div, prelude::*, px};

use crate::{PlaygroundView, theme::Palette};

use super::PageViewport;

impl PlaygroundView {
    pub(super) fn build_touch_table_toolbar(
        &self,
        v: PageViewport,
        viewport_width: f32,
        palette: &Palette,
        cx: &mut ui::Context<Self>,
    ) -> AnyElement {
        let hover = palette.hover;
        let slot_h = super::KEYBOARD_TOOLBAR_HEIGHT;
        let bar_w = viewport_width.max(240.0).floor();
        let screen_y = (v.height - self.ime_insets.last_bottom - slot_h)
            .max(8.0)
            .floor();
        let btn =
            |id: &'static str,
             snap_suffix: &'static str,
             label: &'static str,
             on_click: fn(&mut Self, &mut Window, &mut ui::Context<Self>) -> bool| {
                div()
                    .id(id)
                    .min_w(px(44.0))
                    .h(px(44.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(palette.text_primary)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, win, cx| {
                        let _ = on_click(this, win, cx);
                    }))
                    .snapshot(
                        SharedString::from(format!("overlay.table_toolbar.{snap_suffix}")),
                        Some("overlay.table_toolbar"),
                    )
                    .snapshot_text(label)
                    .child(label)
            };
        div()
            .id("table-toolbar")
            .absolute()
            .left(px(0.0))
            .top(px(screen_y))
            .w(px(bar_w))
            .h(px(slot_h))
            .px(px(8.0))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .snapshot("overlay.table_toolbar", Some("root.canvas"))
            .child(btn(
                "tbl-add-row",
                "add_row",
                "+ Row",
                Self::table_insert_row_after,
            ))
            .child(btn(
                "tbl-del-row",
                "del_row",
                "- Row",
                Self::table_delete_focused_row,
            ))
            .child(btn(
                "tbl-add-col",
                "add_col",
                "+ Col",
                Self::table_insert_column_after,
            ))
            .child(btn(
                "tbl-del-col",
                "del_col",
                "- Col",
                Self::table_delete_focused_column,
            ))
            .child(
                div()
                    .id("tbl-more")
                    .min_w(px(44.0))
                    .h(px(44.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, win, cx| {
                        this.finish_inline_targets(
                            super::InlineTargetEnd::CommitPreedit,
                            Some(win),
                            Some(cx),
                        );
                        cx.notify();
                    }))
                    .snapshot("overlay.table_toolbar.more", Some("overlay.table_toolbar"))
                    .snapshot_text("More")
                    .child({
                        let ink = palette.text_secondary;
                        ui::canvas(
                            |_, _, _| (),
                            move |bounds, (), window, cx| {
                                crate::theme::IconPaint::named("MoreHorizontalIcon")
                                    .paint(bounds, ink, window, cx);
                            },
                        )
                        .w(px(16.0))
                        .h(px(16.0))
                    }),
            )
            .into_any_element()
    }
}
