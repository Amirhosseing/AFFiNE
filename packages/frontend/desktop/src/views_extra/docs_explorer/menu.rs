use affine_store::directory::DocMode;
use ui::{
    Div, ElementId, InteractiveElement, ParentElement, SharedString, Stateful,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};

use ui_tokens::ThemeMode;

use super::{Controls, DocAction, Menu, Popup};
use crate::{
    DesktopPalette,
    views_extra::{button, doc_order::DocOrder, vertical_scroll},
};

pub(super) fn render_menu(
    popup: &Popup,
    controls: &Controls,
    palette: DesktopPalette,
    (writable, can_split): (bool, bool),
    tags: Vec<(String, String)>,
    selected: Vec<String>,
    theme: ThemeMode,
) -> Stateful<Div> {
    let state = controls.state.clone();
    let mut menu = div()
        .id("desktop.explorer.menu")
        .snapshot("desktop.explorer.menu", Some("desktop.workbench"))
        .occlude()
        .flex()
        .flex_col()
        .w(px(192.0))
        .p(px(4.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.bg_elevated)
        .shadow(crate::theme_shadow(theme, "--affine-menu-shadow"));
    menu.interactivity().on_mouse_down_out(move |_, _, app| {
        state.update(app, |state, cx| {
            state.popup = None;
            cx.notify();
        });
    });
    let option = |label: SharedString, enabled| {
        let mut row = button(label.clone(), label, palette, enabled);
        row.style().justify_content = Some(ui::JustifyContent::FlexStart);
        row
    };
    match &popup.menu {
        Menu::Order => {
            for (label, order) in [
                ("Updated", DocOrder::Updated),
                ("Created", DocOrder::Created),
                ("Title", DocOrder::Title),
            ] {
                for (direction, ascending) in [("ascending", true), ("descending", false)] {
                    menu = menu.child(
                        option(format!("{label} {direction}").into(), true).on_click(
                            controls.change(move |state, _| {
                                state.order = order;
                                state.ascending = ascending;
                                state.popup = None;
                            }),
                        ),
                    );
                }
            }
        }
        Menu::Filter => {
            for (label, filter) in [
                ("All", None),
                ("Page", Some(DocMode::Page)),
                ("Edgeless", Some(DocMode::Edgeless)),
            ] {
                menu = menu.child(option(label.into(), true).on_click(controls.change(
                    move |state, _| {
                        state.filter = filter;
                        state.popup = None;
                    },
                )));
            }
        }
        Menu::Row(id) => {
            menu = menu
                .child(
                    option("Open in center peek".into(), true)
                        .snapshot("desktop.explorer.menu.peek", Some("desktop.explorer.menu"))
                        .on_click(controls.doc_action(vec![id.clone()], DocAction::Peek)),
                )
                .when(can_split, |menu| {
                    menu.child(
                        option("Open in split view".into(), true)
                            .snapshot("desktop.explorer.menu.split", Some("desktop.workbench"))
                            .on_click(controls.doc_action(vec![id.clone()], DocAction::Split)),
                    )
                })
                .child(
                    option("Move to Trash".into(), writable)
                        .snapshot("desktop.explorer.menu.trash", Some("desktop.explorer.menu"))
                        .when(writable, |button| {
                            button
                                .text_color(palette.danger)
                                .on_click(controls.doc_action(vec![id.clone()], DocAction::Trash))
                        }),
                );
        }
        Menu::Tag => {
            if tags.is_empty() {
                menu = menu.child(option("No workspace tags".into(), false));
            } else {
                menu.style().max_size.height = Some(px(224.0).into());
                menu = menu.child(vertical_scroll(
                    "desktop.explorer.tag_picker",
                    div()
                        .flex()
                        .flex_col()
                        .children(tags.into_iter().map(|(tag, label)| {
                            let mut row = button(
                                ElementId::NamedInteger(
                                    SharedString::new_static("explorer-tag-option"),
                                    ui::hash(&tag),
                                ),
                                label,
                                palette,
                                writable,
                            );
                            row.style().justify_content = Some(ui::JustifyContent::FlexStart);
                            row.w_full().when(writable, |button| {
                                button.on_click(
                                    controls.doc_action(selected.clone(), DocAction::Tag(tag)),
                                )
                            })
                        })),
                ));
            }
        }
    }
    menu
}
