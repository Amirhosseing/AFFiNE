//! Bar below a trashed document that restores it or deletes it permanently.

use ui::{
    App, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, Window, div, px, svg,
};
use ui_tokens::FONT_SANS;

use super::{DeleteRequest, TrashConfirmations, TrashControls, TrashSelection, confirmation};
use crate::{
    DesktopFlexExt, DesktopPalette, TRASH_ICON_SVG, views_extra::PaneLocation,
    workbench::DesktopShellView,
};

/// Height of the bar: a 1 px top border, 14 px padding and 36 px buttons.
pub(crate) const TRASH_FOOTER_HEIGHT: f32 = 65.0;

pub(crate) fn render_trash_footer(
    pane_idx: usize,
    doc: &str,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement {
    ui::ViewElement::new(TrashFooter {
        pane_idx,
        doc: doc.to_owned(),
        palette,
        shell: cx.entity(),
    })
}

struct TrashFooter {
    pane_idx: usize,
    doc: String,
    palette: DesktopPalette,
    shell: Entity<DesktopShellView>,
}

impl RenderOnce for TrashFooter {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let Some(location) = PaneLocation::read(self.shell.read(app), self.pane_idx) else {
            return div().into_any_element();
        };
        let selection =
            window.use_keyed_state(location.key("desktop.trash.footer.state"), app, |_, _| {
                TrashSelection::default()
            });
        let controls = TrashControls {
            shell: self.shell.clone(),
            location,
            selection,
        };
        let palette = self.palette;
        let shell = self.shell.read(app);
        let writable = !shell.state.store.is_readonly_sqlite();
        let footer_button = |id: &'static str, icon: &'static [u8], fill| {
            let button = div()
                .id(id)
                .snapshot(id, Some("desktop.trash.footer"))
                .flex()
                .flex_shrink(0.0)
                .items_center()
                .justify_center()
                .h(px(36.0))
                .px(px(18.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(fill)
                .child(
                    svg()
                        .data(icon)
                        .size(px(20.0))
                        .flex_shrink(0.0)
                        .text_color(ui::white()),
                );
            if writable {
                button
                    .tab_stop(true)
                    .cursor_pointer()
                    .hover(move |style| style.bg(fill).opacity(0.9))
            } else {
                button.opacity(0.55)
            }
        };
        let mut restore = footer_button(
            "desktop.trash.footer.restore",
            ui_tokens::icons::UNDO.svg.as_bytes(),
            palette.accent,
        );
        let mut delete = footer_button(
            "desktop.trash.footer.delete",
            TRASH_ICON_SVG,
            palette.danger,
        );
        if writable {
            let ids = vec![self.doc.clone()];
            restore = restore.on_click(controls.action(ids.clone(), |_, state, ids| {
                for id in ids {
                    state.restore_doc(&id);
                }
            }));
            delete = delete.on_click(controls.action(ids, |selection, _, ids| {
                selection.pending = Some(DeleteRequest {
                    ids,
                    empty_trash: false,
                });
            }));
        }
        let mut footer = div()
            .id("desktop.trash.footer")
            .snapshot("desktop.trash.footer", Some("desktop.workbench"))
            .flex()
            .flex_shrink(0.0)
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .w_full()
            .h(px(TRASH_FOOTER_HEIGHT))
            .px(px(20.0))
            .overflow_hidden()
            .border_t_1()
            .border_color(palette.border)
            .bg(palette.bg_canvas)
            .font_family(FONT_SANS)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(15.0))
                    .line_height(px(24.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(palette.text_secondary)
                    .child(
                        "This doc has been moved to the trash, you can either restore or \
                         permanently delete it.",
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink(0.0)
                    .items_center()
                    .justify_center()
                    .gap(px(16.0))
                    .child(restore)
                    .child(delete),
            );
        let pending = controls.selection.read(app).pending.is_some();
        if pending
            && self.pane_idx == shell.state.split.active_pane
            && app.has_global::<TrashConfirmations>()
            && app
                .global::<TrashConfirmations>()
                .owns(self.shell.entity_id(), &controls.selection)
        {
            footer = footer.child(confirmation(
                window.viewport_size(),
                &controls,
                palette,
                shell.state.theme,
                1,
                false,
                writable,
            ));
        }
        footer.into_any_element()
    }
}
