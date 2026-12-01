//! Desktop code block `⋮` More menu popover (`overlay.code_more_menu`).

use blocksuite_playground_doc::read::BlockContent;
use ui::{
    AnyElement, ClickEvent, Context, FontWeight, MouseButton, MouseDownEvent, SharedString, Window,
    div, prelude::*, px,
};

use crate::{block_flow::code_line_number_default, theme::Palette};

use super::{
    CODE_MORE_MENU_WIDTH, CodeMoreActionKind, OverlayEvent, OverlayHost, OverlayScene, Overlays,
    POPOVER_EDGE_MARGIN, POPOVER_GAP, Placement, emit, icon, place, place_popover,
};

fn fenced_markdown(language: &str, text: &str) -> String {
    let longest = text.split(|ch| ch != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(3.max(longest + 1));
    let newline = if text.ends_with('\n') { "" } else { "\n" };
    format!("{fence}{language}\n{text}{newline}{fence}")
}

fn toggle_switch(on: bool, palette: &Palette) -> AnyElement {
    let track_bg = if on { palette.brand } else { palette.border };
    let knob_x = if on { 14.0 } else { 2.0 };
    div()
        .relative()
        .flex_none()
        .w(px(28.0))
        .h(px(16.0))
        .rounded(px(8.0))
        .bg(track_bg)
        .child(
            div()
                .absolute()
                .left(px(knob_x))
                .top(px(2.0))
                .w(px(12.0))
                .h(px(12.0))
                .rounded(px(6.0))
                .bg(palette.on_accent),
        )
        .into_any_element()
}

impl Overlays {
    pub(crate) fn render_code_more_menu<V: OverlayHost>(
        &mut self,
        scene: &OverlayScene<'_>,
        palette: &Palette,
        now_ms: f64,
        _window: &mut Window,
        cx: &mut Context<V>,
    ) -> Option<AnyElement> {
        let menu = self.code_more_menu.as_mut()?;
        menu.rect = None;
        let progress = menu.presence.progress(now_ms);
        if menu.presence.closing && progress <= 0.0 {
            return None;
        }
        let interactive = !menu.presence.closing;
        let progress = if interactive {
            progress.max(0.01)
        } else {
            progress
        };

        let block_id = menu.block_id.clone();
        let node = scene.snapshot.block(&block_id)?;
        let (code_wrap, code_line_number) = match &node.content {
            BlockContent::Code { wrap, .. } => (
                *wrap,
                node.props
                    .get("prop:lineNumber")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(code_line_number_default(scene.form_factor)),
            ),
            _ => return None,
        };

        let row_h = 30.0_f32;
        let pad = 4.0_f32;
        let mut content_h = 4.0 * row_h;
        if !scene.page_readonly {
            content_h += 9.0 + 2.0 * row_h;
        }
        let height = content_h + 2.0 * pad + 2.0;

        // Right-align the menu to the ⋮ button's right edge.
        let mut anchor = menu.anchor_screen;
        anchor.x = (anchor.right() - CODE_MORE_MENU_WIDTH).max(POPOVER_EDGE_MARGIN);
        let placed = place_popover(
            anchor,
            (CODE_MORE_MENU_WIDTH, height),
            scene.popover_viewport(),
            Placement::BelowStart,
            POPOVER_GAP,
            POPOVER_EDGE_MARGIN,
        );
        menu.rect = Some(placed.rect);

        let hover_bg = palette.hover;
        let err_bg = palette.error_background;
        let err_fg = palette.error;

        let make_toggle_row = |suffix: &'static str,
                               icon_name: Option<&'static str>,
                               label: &'static str,
                               on: bool,
                               ev: OverlayEvent,
                               cx: &mut Context<V>| {
            let mut left = div().flex().items_center().gap(px(8.0));
            if let Some(name) = icon_name {
                left = left.child(icon(name, 16.0, palette.icon));
            } else {
                left = left.child(
                    div()
                        .w(px(16.0))
                        .h(px(16.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(palette.icon)
                        .child("#"),
                );
            }
            left = left.child(label);
            let mut row = div()
                .id(SharedString::from(format!("code-more-{suffix}")))
                .h(px(row_h))
                .px(px(8.0))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .text_size(px(13.0))
                .text_color(palette.text_primary)
                .child(left)
                .child(div().flex_1())
                .child(toggle_switch(on, palette))
                .snapshot(
                    format_args!("overlay.code_more_menu.{suffix}"),
                    Some("overlay.code_more_menu"),
                )
                .snapshot_focused(on)
                .snapshot_text(label);
            if interactive {
                row = row
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| ev.clone()));
            }
            row
        };

        let wrap_icon = if code_wrap {
            "CancelWrapIcon"
        } else {
            "WrapIcon"
        };
        let mut root = place(placed.rect)
            .id("code-more-menu")
            .flex()
            .flex_col()
            .p(px(pad))
            .rounded(px(8.0))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .shadow(palette.theme.shadows("--affine-overlay-shadow").into())
            .opacity(progress)
            .snapshot("overlay.code_more_menu", Some("root.canvas"))
            .snapshot_focused(interactive)
            .child(make_toggle_row(
                "wrap",
                Some(wrap_icon),
                "Wrap code",
                code_wrap,
                OverlayEvent::CodeMoreAction {
                    block_id: block_id.clone(),
                    action: CodeMoreActionKind::Wrap,
                },
                cx,
            ))
            .child(make_toggle_row(
                "line_number",
                None,
                "Line number",
                code_line_number,
                OverlayEvent::CodeMoreAction {
                    block_id: block_id.clone(),
                    action: CodeMoreActionKind::LineNumber,
                },
                cx,
            ));

        let generation = self.reset_generation;
        for (suffix, label, glyph, markdown) in [
            ("copy_markdown", "Copy as Markdown", "CopyIcon", true),
            ("copy_block_link", "Copy link to block", "LinkIcon", false),
        ] {
            let doc_id = scene.snapshot.doc_id.clone();
            let target = block_id.clone();
            let mut row = div()
                .id(suffix)
                .h(px(row_h))
                .px(px(8.0))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(13.0))
                .text_color(palette.text_primary)
                .child(icon(glyph, 16.0, palette.icon))
                .child(label)
                .snapshot(
                    format_args!("overlay.code_more_menu.{suffix}"),
                    Some("overlay.code_more_menu"),
                )
                .snapshot_text(label);
            if interactive {
                row = row
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |view, _, window, cx| {
                        let Some((language, text)) =
                            view.code_menu_source(generation, &doc_id, &target)
                        else {
                            return;
                        };
                        let value = if markdown {
                            fenced_markdown(language, text)
                        } else {
                            view.block_url(&doc_id, &target)
                        };
                        cx.write_to_clipboard(ui::ClipboardItem::new_string(value));
                        view.dispatch_overlay(OverlayEvent::CloseCodeMoreMenu, window, cx);
                    }));
            }
            root = root.child(row);
        }

        if !scene.page_readonly {
            root = root.child(div().h(px(1.0)).my(px(4.0)).bg(palette.divider));
            let dup_ev = OverlayEvent::CodeMoreAction {
                block_id: block_id.clone(),
                action: CodeMoreActionKind::Duplicate,
            };
            let mut dup_row = div()
                .id("code-more-duplicate")
                .h(px(row_h))
                .px(px(8.0))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(13.0))
                .text_color(palette.text_primary)
                .child(icon("DuplicateIcon", 16.0, palette.icon))
                .child("Duplicate")
                .snapshot(
                    "overlay.code_more_menu.duplicate",
                    Some("overlay.code_more_menu"),
                )
                .snapshot_text("Duplicate");
            if interactive {
                dup_row = dup_row
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| dup_ev.clone()));
            }

            let del_ev = OverlayEvent::CodeMoreAction {
                block_id,
                action: CodeMoreActionKind::Delete,
            };
            let mut del_row = div()
                .id("code-more-delete")
                .h(px(row_h))
                .px(px(8.0))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(13.0))
                .text_color(palette.text_primary)
                .child(icon("DeleteIcon", 16.0, palette.icon))
                .child("Delete")
                .snapshot(
                    "overlay.code_more_menu.delete",
                    Some("overlay.code_more_menu"),
                )
                .snapshot_text("Delete");
            if interactive {
                del_row = del_row
                    .cursor_pointer()
                    .hover(move |s| s.bg(err_bg).text_color(err_fg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| del_ev.clone()));
            }
            root = root.child(dup_row).child(del_row);
        }

        if interactive {
            root = root
                .occlude()
                .on_mouse_down_out(emit(cx, |_: &MouseDownEvent| {
                    OverlayEvent::CloseCodeMoreMenu
                }));
        }
        Some(root.into_any_element())
    }
}
