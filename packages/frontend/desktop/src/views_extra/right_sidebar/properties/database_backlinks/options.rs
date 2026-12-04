//! The `select` and `multi-select` cells of a database backlink row and their option picker.

use std::rc::Rc;

use blocksuite_editor::database::TAG_COLOR_PALETTE;
use blocksuite_playground_doc::{
    read::{DatabaseCellValue, DatabaseColumn, DatabaseSelectOption},
    schema::DatabaseCellSpec,
};
use ui::{
    Anchor, App, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, anchored, deferred, div, point, px,
};
use ui_tokens::icons;

use super::{Panel, PropertyFocusStop, activate, icon, row_key, scroll_menu};
use crate::{
    DesktopFlexExt, DesktopPalette,
    doc_store::{DatabaseBacklink, DatabaseCellEdit, select_option_rgb},
};

impl Panel<'_> {
    pub(super) fn options(
        &mut self,
        row: &DatabaseBacklink,
        column: &DatabaseColumn,
        value: &DatabaseCellValue,
        key: &str,
    ) -> ui::AnyElement {
        let palette = self.properties.palette;
        let theme = self.properties.shell.read(self.app).state.theme;
        let options = column.select_options();
        let selected = value.as_string_list();
        let mut chips = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.0))
            .min_h(px(30.0))
            .px(px(6.0));
        let mut any = false;
        for option in options
            .iter()
            .filter(|option| selected.contains(&option.id))
        {
            any = true;
            chips = chips.child(option_chip(
                &option.value,
                select_option_rgb(&option.color, theme),
                palette,
            ));
        }
        if !any {
            chips = chips.child(div().text_color(palette.text_muted).child("Empty"));
        }
        if !self.writable {
            return chips.into_any_element();
        }
        let row_key = row_key(row);
        let open = self.sections.read(self.app).picker.as_ref()
            == Some(&(row_key.clone(), column.id.clone()));
        let stop = self.focus_stop(&format!("{key}.value"));
        let focused = stop.handle.is_focused(self.window);
        let sections = self.sections.clone();
        let picker_key = (row_key, column.id.clone());
        let toggle = Rc::new(move |app: &mut App| {
            sections.update(app, |state, cx| {
                state.picker = if state.picker.as_ref() == Some(&picker_key) {
                    None
                } else {
                    Some(picker_key.clone())
                };
                cx.notify();
            });
        });
        let click = toggle.clone();
        let close = self.sections.clone();
        let trigger = chips
            .id(&stop.handle)
            .snapshot(
                ui::snap_id!(
                    "{}.database.{key}.value",
                    self.properties.location.snapshot_prefix()
                ),
                Some(self.properties.location.parent_snapshot()),
            )
            .snapshot_focused(focused)
            .track_focus(&stop.handle)
            .tab_stop(true)
            .relative()
            .rounded(px(4.0))
            .border(px(PropertyFocusStop::BORDER_WIDTH))
            .border_color(if focused {
                palette.accent
            } else {
                ui::transparent_black()
            })
            .cursor_pointer()
            .hover(move |style| style.bg(palette.hover_overlay))
            .child(stop.measure())
            .on_click(move |_, _, app| click(app))
            .on_key_down(move |event, window, app| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    toggle(app);
                } else if open && event.keystroke.key == "escape" {
                    // An open picker takes `Escape` before the dialog around it.
                    close.update(app, |state, cx| {
                        state.picker = None;
                        cx.notify();
                    });
                } else {
                    return;
                }
                window.prevent_default();
                app.stop_propagation();
            });
        let mut cell = div().relative().child(trigger);
        if let Some(bounds) = open.then(|| stop.bounds.get()).flatten() {
            cell = cell.child(self.picker(row, column, &options, &selected, key, bounds, stop));
        }
        cell.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn picker(
        &mut self,
        row: &DatabaseBacklink,
        column: &DatabaseColumn,
        options: &[DatabaseSelectOption],
        selected: &[String],
        key: &str,
        bounds: ui::Bounds<ui::Pixels>,
        anchor: PropertyFocusStop,
    ) -> impl IntoElement + use<> {
        let palette = self.properties.palette;
        let theme = self.properties.shell.read(self.app).state.theme;
        let multiple = column.column_type == "multi-select";
        let prefix = self.properties.location.snapshot_prefix();
        let mut menu = div()
            .w(px(220.0))
            .occlude()
            .snapshot(ui::snap_id!("{prefix}.database.{key}.picker"), None)
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p(px(4.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(palette.border)
            .bg(palette.bg_elevated)
            .text_size(px(13.0))
            .text_color(palette.text_primary);
        let first_stop = self.stops.len();
        let epoch = self.sections.read(self.app).query_epoch;
        let search = self.input(
            &format!("{key}.search.{epoch}"),
            "",
            "Select an option or create one",
            Rc::new(|_, _| false),
            false,
        );
        let query = search.read(self.app).text().trim().to_owned();
        let search_stop = search.read(self.app).focus_stop();
        menu = menu.child(search);
        let mut choices = Vec::new();
        let mut list = div().flex().flex_col().gap(px(2.0));
        let needle = query.to_lowercase();
        let shown: Vec<_> = options
            .iter()
            .filter(|option| option.value.to_lowercase().contains(&needle))
            .collect();
        if !query.is_empty()
            && !options
                .iter()
                .any(|option| option.value.to_lowercase() == needle)
        {
            let save = self.write(row, &column.id);
            let sections = self.sections.clone();
            let (control, stop) = self.control(&format!("{key}.create"), Some(icons::PLUS));
            let control = control
                .child(div().text_color(palette.text_muted).child("Create"))
                .child(option_chip(
                    &query,
                    select_option_rgb(
                        TAG_COLOR_PALETTE[options.len() % TAG_COLOR_PALETTE.len()],
                        theme,
                    ),
                    palette,
                ));
            let value = query.clone();
            choices.push((stop.clone(), None));
            list = list.child(activate(control, stop, move |_, app| {
                if save(DatabaseCellEdit::CreateOption(value.clone()), app) {
                    sections.update(app, |state, cx| {
                        state.query_epoch += 1;
                        cx.notify();
                    });
                }
            }));
        } else if shown.is_empty() {
            list = list.child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .text_color(palette.text_muted)
                    .child("No options"),
            );
        }
        let option_menu = self.sections.read(self.app).option_menu.clone();
        for option in shown {
            let checked = selected.contains(&option.id);
            let edit = if multiple {
                DatabaseCellEdit::ToggleOption(option.id.clone())
            } else {
                DatabaseCellEdit::Value(if checked {
                    DatabaseCellSpec::Null
                } else {
                    DatabaseCellSpec::Text(option.id.clone())
                })
            };
            let save = self.write(row, &column.id);
            let sections = self.sections.clone();
            let (control, stop) = self.control(&format!("{key}.option.{}", option.id), None);
            let control = control
                .child(option_chip(
                    &option.value,
                    select_option_rgb(&option.color, theme),
                    palette,
                ))
                .child(div().flex_1())
                .children(checked.then(|| icon(icons::DONE, palette.text_primary)));
            let (more, more_stop) = {
                let sections = self.sections.clone();
                let id = option.id.clone();
                let (control, stop) = self.control(
                    &format!("{key}.option.{}.more", option.id),
                    Some(icons::MORE_HORIZONTAL),
                );
                let button = activate(control.px(px(4.0)), stop.clone(), move |_, app| {
                    sections.update(app, |state, cx| {
                        state.option_menu = if state.option_menu.as_deref() == Some(&id) {
                            None
                        } else {
                            Some(id.clone())
                        };
                        cx.notify();
                    });
                });
                (button, stop)
            };
            choices.push((stop.clone(), Some(more_stop)));
            let anchor = anchor.clone();
            let pick = activate(control.flex_1().min_w_0(), stop, move |window, app| {
                save(edit.clone(), app);
                if !multiple {
                    sections.update(app, |state, cx| {
                        state.picker = None;
                        cx.notify();
                    });
                    anchor.handle.focus(window, app);
                }
            });
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(pick)
                    .child(more),
            );
            if option_menu.as_deref() == Some(option.id.as_str()) {
                list = list.child(self.option_editor(row, column, option, key));
            }
        }
        // `0.27.5` `TagsInlineEditor` scrolls its options in a viewport up to 200 px tall
        // under the fixed search field.
        let rows = self.stops[first_stop + 1..].to_vec();
        // The properties panel keeps the trigger in view. The picker scrolls its own rows.
        for stop in &mut self.stops[first_stop..] {
            stop.bounds = anchor.bounds.clone();
        }
        menu = menu.child(scroll_menu(
            self.properties.database_key(&format!("{key}.options")),
            list,
            rows,
            (px(212.0), px(200.0)),
            self.window,
            self.app,
        ));
        let sections = self.sections.clone();
        let escape = self.sections.clone();
        let anchor_bounds = anchor.bounds.clone();
        deferred(
            anchored()
                .attach(bounds, Anchor::BottomLeft)
                .offset(point(px(0.0), px(4.0)))
                .child(
                    menu.on_mouse_down_out(move |event, _, app| {
                        if !anchor_bounds
                            .get()
                            .is_some_and(|bounds| bounds.contains(&event.position))
                        {
                            sections.update(app, |state, cx| {
                                state.picker = None;
                                cx.notify();
                            });
                        }
                    })
                    .capture_key_down(move |event, window, app| {
                        let down = match event.keystroke.key.as_str() {
                            "down" => true,
                            "up" => false,
                            _ => return,
                        };
                        let current = choices.iter().position(|(row, more)| {
                            row.handle.is_focused(window)
                                || more
                                    .as_ref()
                                    .is_some_and(|stop| stop.handle.is_focused(window))
                        });
                        let next = match current {
                            Some(index) if down => choices.get(index + 1).or(choices.first()),
                            Some(index) => index
                                .checked_sub(1)
                                .and_then(|index| choices.get(index))
                                .or(choices.last()),
                            None if search_stop.handle.is_focused(window) && down => {
                                choices.first()
                            }
                            None if search_stop.handle.is_focused(window) => choices.last(),
                            None => return,
                        };
                        if let Some((row, _)) = next {
                            row.handle.focus(window, app);
                            window.prevent_default();
                            app.stop_propagation();
                        }
                    })
                    .on_key_down(move |event, window, app| {
                        if event.keystroke.key == "escape" {
                            escape.update(app, |state, cx| {
                                state.picker = None;
                                cx.notify();
                            });
                            anchor.handle.focus(window, app);
                            window.prevent_default();
                            app.stop_propagation();
                        }
                    }),
                ),
        )
        .priority(2)
    }

    /// Rename, recolor or delete one option, as the option menu of `0.27.5` `TagsInlineEditor`.
    fn option_editor(
        &mut self,
        row: &DatabaseBacklink,
        column: &DatabaseColumn,
        option: &DatabaseSelectOption,
        key: &str,
    ) -> Div {
        let palette = self.properties.palette;
        let theme = self.properties.shell.read(self.app).state.theme;
        let base = format!("{key}.option.{}", option.id);
        let rename = {
            let write = self.write(row, &column.id);
            let (id, color) = (option.id.clone(), option.color.clone());
            Rc::new(move |value: String, app: &mut App| {
                let value = value.trim().to_owned();
                !value.is_empty()
                    && write(
                        DatabaseCellEdit::UpdateOption {
                            id: id.clone(),
                            value,
                            color: color.clone(),
                        },
                        app,
                    )
            })
        };
        let name = self.input(
            &format!("{base}.name"),
            &option.value,
            "Option name",
            rename,
            false,
        );
        let mut swatches = div().flex().flex_wrap().gap(px(2.0));
        for color in TAG_COLOR_PALETTE {
            let write = self.write(row, &column.id);
            let (id, value) = (option.id.clone(), option.value.clone());
            let name = color
                .trim_start_matches("var(--affine-tag-")
                .trim_end_matches(')');
            let (control, stop) = self.control(&format!("{base}.color.{name}"), None);
            let selected = option.color == color;
            let control = control.px(px(4.0)).child(
                div()
                    .size(px(16.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(if selected {
                        palette.text_primary
                    } else {
                        ui::transparent_black()
                    })
                    .bg(ui::rgb(select_option_rgb(color, theme) & 0x00ff_ffff)),
            );
            swatches = swatches.child(activate(control, stop, move |_, app| {
                write(
                    DatabaseCellEdit::UpdateOption {
                        id: id.clone(),
                        value: value.clone(),
                        color: color.to_owned(),
                    },
                    app,
                );
            }));
        }
        let delete = {
            let write = self.write(row, &column.id);
            let sections = self.sections.clone();
            let id = option.id.clone();
            let (control, stop) = self.control(&format!("{base}.delete"), Some(icons::DELETE));
            activate(
                control
                    .text_color(palette.danger)
                    .child(div().child("Delete")),
                stop,
                move |_, app| {
                    if write(DatabaseCellEdit::DeleteOption(id.clone()), app) {
                        sections.update(app, |state, cx| {
                            state.option_menu = None;
                            cx.notify();
                        });
                    }
                },
            )
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .p(px(4.0))
            .rounded(px(6.0))
            .bg(palette.bg_hover)
            .child(name)
            .child(swatches)
            .child(delete)
    }
}

/// A `select` option as the `0.27.5` inline tag draws it: the option color fills the chip.
fn option_chip(label: &str, rgb: u32, palette: DesktopPalette) -> Div {
    div()
        .flex()
        .items_center()
        .min_w_0()
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(4.0))
        .bg(ui::rgb(rgb & 0x00ff_ffff))
        .text_size(px(12.0))
        .text_color(palette.text_primary)
        .child(div().truncate().child(label.to_owned()))
}
