//! The header confirmation and the scroll viewport its body shares with the document menu.

use std::{cell::Cell, rc::Rc};

use blocksuite_editor::scroll::{ScrollAxis, wheel_delta};
use ui::{
    AnyElement, Context, Div, EntityId, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Stateful, Styled, Window, canvas, div, prelude::FluentBuilder, px, svg,
};
use ui_tokens::{TYPOGRAPHY, icons};

use super::{
    DesktopPalette, DesktopShellView, DocTarget, HeaderOverlay, OverlayKind, backdrop, button,
    button_with_hover,
};
use crate::split_view::DesktopRoute;

#[derive(Default)]
pub(super) struct OverlayScroll(Rc<Cell<ScrollAxis>>);

impl OverlayScroll {
    pub(super) fn viewport(&self, content: Div, entity: EntityId) -> Div {
        let offset = self.0.get().offset;
        let measure = Rc::clone(&self.0);
        let wheel = Rc::clone(&self.0);
        let measure_content = canvas(
            move |bounds, window, app| {
                let height = window.content_mask().bounds.size.height;
                let axis = ScrollAxis::new(offset, (bounds.size.height - height).into());
                measure.set(axis);
                if axis.offset != offset {
                    app.notify(entity);
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();

        div()
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_hidden()
            .on_scroll(move |event, _, app| {
                let mut axis = wheel.get();
                if axis.apply(wheel_delta(event, 0.0).1) {
                    wheel.set(axis);
                    app.stop_propagation();
                    app.notify(entity);
                }
            })
            .child(
                content
                    .relative()
                    .top(px(-offset))
                    .flex_shrink(0.0)
                    .child(measure_content),
            )
    }
}

pub(super) struct TrashConfirm {
    close: FocusHandle,
    cancel: FocusHandle,
    delete: FocusHandle,
    focus_on_open: Cell<bool>,
    scroll: OverlayScroll,
}

impl HeaderOverlay {
    pub(super) fn trash(target: DocTarget, cx: &Context<DesktopShellView>) -> Self {
        Self {
            target,
            kind: OverlayKind::Trash(TrashConfirm {
                close: cx.focus_handle(),
                cancel: cx.focus_handle(),
                delete: cx.focus_handle(),
                focus_on_open: Cell::new(true),
                scroll: OverlayScroll::default(),
            }),
        }
    }
}

impl DesktopShellView {
    fn confirm_header_trash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(overlay) = self.header_overlay.as_ref().filter(|overlay| {
            matches!(overlay.kind, OverlayKind::Trash(_)) && overlay.is_current(self)
        }) else {
            return;
        };
        if self.state.store.is_readonly_sqlite() {
            return;
        }
        let target = overlay.target.clone();
        self.sync_editors(cx);
        let pane = target.pane_index(self).or_else(|| {
            self.state
                .split
                .panes
                .iter()
                .position(|pane| pane.active_route().doc_id() == Some(target.doc.as_str()))
        });
        if let Some(pane) = pane {
            self.state.split.focus_pane(pane);
            self.state.trash_header_doc(&target.doc);
        } else {
            self.state.trash_doc(&target.doc);
        }
        self.close_header_overlay(window, cx);
    }

    fn capture_header_trash_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(HeaderOverlay {
            kind: OverlayKind::Trash(prompt),
            ..
        }) = &self.header_overlay
        else {
            return;
        };
        window.prevent_default();
        cx.stop_propagation();

        let writable = !self.state.store.is_readonly_sqlite();
        if !writable && prompt.delete.is_focused(window) {
            window.focus(&prompt.cancel, cx);
        }
        let key = &event.keystroke;
        let modifiers = &key.modifiers;
        match key.key.as_str() {
            "escape" => self.close_header_overlay(window, cx),
            "tab" if modifiers.number_of_modifiers() == u8::from(modifiers.shift) => {
                let stops: &[&FocusHandle] = if writable {
                    &[&prompt.close, &prompt.cancel, &prompt.delete]
                } else {
                    &[&prompt.close, &prompt.cancel]
                };
                let next = stops.iter().position(|focus| focus.is_focused(window));
                let len = stops.len();
                let next = match (next, modifiers.shift) {
                    (Some(index), true) => (index + len - 1) % len,
                    (Some(index), false) => (index + 1) % len,
                    (None, true) => len - 1,
                    (None, false) => 0,
                };
                window.focus(stops[next], cx);
            }
            "enter" | "space" | " " if !modifiers.modified() && !event.is_held => {
                if prompt.close.is_focused(window) || prompt.cancel.is_focused(window) {
                    self.close_header_overlay(window, cx);
                } else if writable && prompt.delete.is_focused(window) {
                    self.confirm_header_trash(window, cx);
                }
            }
            _ => {}
        }
    }
}

impl TrashConfirm {
    pub(super) fn render(
        &self,
        target: &DocTarget,
        shell: &DesktopShellView,
        (width, height): (f32, f32),
        palette: DesktopPalette,
        cx: &mut Context<DesktopShellView>,
    ) -> Stateful<Div> {
        let writable = !shell.state.store.is_readonly_sqlite();
        let entity = cx.entity_id();
        let opening = self.focus_on_open.replace(false);
        if opening || !writable {
            let focus = if writable { &self.delete } else { &self.cancel }.clone();
            let delete = self.delete.clone();
            let scope = shell.header_focus.clone();
            // Focus the button after it mounts under the header focus scope.
            cx.defer(move |app| {
                let _ = app.with_window(entity, |window, app| {
                    if (opening || delete.is_focused(window)) && scope.contains(&focus, window) {
                        window.focus(&focus, app);
                    }
                });
            });
        }
        let ring = move |style: ui::StyleRefinement| style.border_color(palette.text_primary);
        let close = button_with_hover(
            "desktop.header.dialog.close",
            false,
            palette.hover_overlay,
            palette,
            cx.listener(|shell, _, window, cx| shell.close_header_overlay(window, cx)),
        )
        .snapshot_text("Close")
        .track_focus(&self.close)
        .border_2()
        .border_color(ui::transparent_black())
        .focus_visible(ring)
        .absolute()
        .top(px(22.0))
        .right(px(20.0))
        .w(px(24.0))
        .h(px(24.0))
        .rounded(px(4.0))
        .child(
            svg()
                .snapshot(
                    "desktop.header.dialog.close.icon",
                    Some("desktop.header.dialog.close"),
                )
                .data(icons::CLOSE.svg.as_bytes())
                .size(px(20.0))
                .flex_shrink(0.0)
                .text_color(palette.text_secondary),
        );
        let heading = div()
            .flex_shrink(0.0)
            .mr(px(24.0))
            .mb(px(12.0))
            .snapshot("desktop.header.trash.title", Some("desktop.header.dialog"))
            .text_size(px(18.0))
            .line_height(px(26.0))
            .font_weight(ui::FontWeight::SEMIBOLD)
            .child("Delete doc?");
        let name = shell
            .state
            .route_title(&DesktopRoute::Doc(target.doc.clone()));
        let title = if name.trim().is_empty() {
            "Untitled"
        } else {
            &name
        };
        let description = format!("{title} will be moved to trash");
        let content = div()
            .snapshot(
                "desktop.header.trash.description",
                Some("desktop.header.trash.body"),
            )
            .snapshot_text(description.clone())
            .text_size(px(14.0))
            .line_height(px(22.0))
            .child(description);
        let body = self
            .scroll
            .viewport(content, entity)
            .snapshot("desktop.header.trash.body", Some("desktop.header.dialog"));
        let footer_button = |button: Stateful<Div>| {
            button
                .h(px(28.0))
                .px(px(12.0))
                .rounded(px(8.0))
                .text_size(px(TYPOGRAPHY.font_xs_px))
                .line_height(px(20.0))
                .font_weight(ui::FontWeight::MEDIUM)
        };
        let cancel = footer_button(button(
            "desktop.header.trash.cancel",
            false,
            palette,
            cx.listener(|shell, _, window, cx| shell.close_header_overlay(window, cx)),
        ))
        .track_focus(&self.cancel)
        .border_2()
        .border_color(ui::transparent_black())
        .focus(ring)
        .snapshot_text("Cancel")
        .child("Cancel");
        let delete = footer_button(button_with_hover(
            "desktop.header.trash.confirm",
            !writable,
            palette.danger.opacity(0.88),
            palette,
            cx.listener(|shell, _, window, cx| shell.confirm_header_trash(window, cx)),
        ))
        .border_2()
        .border_color(ui::transparent_black())
        .when(writable, |button| {
            button.track_focus(&self.delete).focus(ring)
        })
        .focus_visible(move |style| style.bg(palette.danger))
        .snapshot_text("Delete")
        .bg(palette.danger)
        .text_color(ui::white())
        .child("Delete");
        let mut footer = div()
            .flex()
            .flex_wrap()
            .flex_shrink(0.0)
            .pt(px(40.0))
            .gap(px(20.0))
            .child(cancel)
            .child(delete);
        footer.style().margin.top = Some(ui::Length::Auto);
        footer.style().justify_content = Some(ui::JustifyContent::FlexEnd);

        let max_height = (height - 32.0).max(0.0);
        let mut card = div()
            .id("desktop.header.dialog")
            .snapshot("desktop.header.dialog", Some("desktop.shell.root"))
            .snapshot_text("Delete doc?")
            .track_focus(&shell.header_focus)
            .capture_key_down(cx.listener(DesktopShellView::capture_header_trash_key))
            .relative()
            .w(px((width - 20.0).clamp(0.0, 480.0)))
            .min_h(px(194.0_f32.min(max_height)))
            .overflow_hidden()
            .flex()
            .flex_col()
            .px(px(24.0))
            .py(px(20.0))
            .rounded(px(12.0))
            .bg(palette.bg_elevated)
            .shadow(crate::theme_shadow(
                shell.state.theme,
                "--affine-popover-shadow",
            ))
            .text_color(palette.text_primary)
            .occlude()
            .child(close)
            .child(heading)
            .child(body)
            .child(footer);
        card.style().max_size.height = Some(px(max_height).into());
        card
    }
}

pub(super) fn center_dialog(
    card: impl IntoElement,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(backdrop(
            "desktop.header.dialog.backdrop",
            palette,
            cx.listener(|shell, _, window, cx| shell.close_header_overlay(window, cx)),
        ))
        .child(card)
        .into_any_element()
}
