use std::rc::Rc;

use ui::{App, Div, Entity, InteractiveElement, ParentElement, Styled, div, px};
use ui_tokens::{
    ThemeMode,
    icons::{self, IconDef},
};

use super::{
    custom_rows::{KINDS, Menu, Panel, Row, activate, builtin_icon, close_menu, icon},
    property_input::PropertyInput,
    row_order::OrderedRow,
};

const VISIBILITY: [(&str, &str, IconDef); 3] = [
    ("always-show", "Always show", icons::VIEW),
    ("hide-when-empty", "Hide when empty", icons::INVISIBLE),
    ("always-hide", "Always hide", icons::INVISIBLE),
];

impl Panel<'_> {
    pub(super) fn add_menu(&mut self, rows: &[OrderedRow<'_>]) -> Div {
        let input = self.input("create.name", "", "Property name", None, false);
        let mut menu = self
            .menu("create")
            .child(self.name_field(input.clone()))
            .child(self.menu_label("Type"));
        for (kind, label, glyph) in KINDS {
            let (button, stop) = self.control(&format!("create.{kind}"), label, Some(glyph));
            let controls = self.controls.clone();
            let input = input.clone();
            let shell = self.properties.shell.clone();
            let doc = self.properties.doc.clone();
            let workspace = self.properties.workspace.clone();
            menu = menu.child(activate(button, stop, move |window, app| {
                let name = input.read(app).text();
                let name = if name.trim().is_empty() { label } else { &name };
                let created = shell.update(app, |shell, cx| {
                    if shell.state.store.active_workspace().id != workspace {
                        return false;
                    }
                    let created = shell
                        .state
                        .store
                        .create_custom_property(&doc, name, kind)
                        .is_some();
                    if created {
                        shell.flush_persistence();
                        cx.notify();
                    }
                    created
                });
                if created {
                    close_menu(&controls, window, app);
                }
            }));
        }
        for row in rows.iter().copied().filter(|row| row.hidden()) {
            let (id, label, icon) = match row {
                OrderedRow::Custom(row) => (row.info.id.as_str(), row.label, row.icon),
                OrderedRow::Builtin(row) => (row.id, row.label, builtin_icon(row.id)),
            };
            let (button, stop) = self.control(&format!("show.{id}"), label, Some(icon));
            let controls = self.controls.clone();
            let edit = self.edit(id);
            menu = menu.child(activate(button, stop, move |window, app| {
                edit(None, Some("always-show"), false, app);
                close_menu(&controls, window, app);
            }));
        }
        menu
    }

    pub(super) fn edit_menu(&mut self, row: Row<'_>) -> Div {
        let edit = self.edit(&row.info.id);
        let field = self.input(
            &format!("{}.edit.name", row.info.id),
            row.label,
            "Property name",
            Some(Rc::new(move |value, app| {
                edit(Some(&value), None, false, app)
            })),
            false,
        );
        let mut menu = self
            .menu("edit")
            .child(self.name_field(field))
            .child(self.menu_label(&format!("Type  {}", row.kind)))
            .child(self.menu_label("Visibility"));
        let palette = self.properties.palette;
        let theme = if palette.bg_canvas.l < 0.5 {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        let tokens = crate::theme_tokens_for(theme);
        let icon_primary =
            crate::theme_color(tokens, "--affine-v2-icon-primary", tokens.text_secondary);
        for (mode, label, glyph) in VISIBILITY {
            let selected = row.info.show.as_deref().unwrap_or("always-show") == mode;
            let color = if selected {
                palette.accent
            } else {
                icon_primary
            };
            let (button, stop) = self.control_row(&format!("visibility.{mode}"));
            let prefix = self.properties.location.snapshot_prefix();
            let button = button
                // The focus border supplies one pixel of the four-pixel inset.
                .pl(px(3.0))
                .gap(px(8.0))
                .child(icon(glyph, color).size(px(20.0)))
                .child(
                    div()
                        .snapshot(
                            ui::snap_id!("{prefix}.custom.visibility.{mode}.label"),
                            None,
                        )
                        .truncate()
                        .child(label),
                );
            let button = if selected {
                button
                    .text_color(palette.accent)
                    .child(div().flex_1())
                    .child(icon(icons::DONE, color).size(px(20.0)))
            } else {
                button
            };
            let controls = self.controls.clone();
            let edit = self.edit(&row.info.id);
            menu = menu.child(activate(button, stop, move |window, app| {
                close_menu(&controls, window, app);
                edit(None, Some(mode), false, app);
            }));
        }
        let (button, stop) = self.control("delete", "Delete property", Some(icons::DELETE));
        let controls = self.controls.clone();
        let id = row.info.id.clone();
        menu.child(activate(
            button.text_color(self.properties.palette.danger),
            stop,
            move |window, app| {
                controls.update(app, |state, cx| {
                    if let Some((menu, anchor)) = &mut state.menu {
                        anchor.handle.focus(window, cx);
                        *menu = Menu::Delete(id.clone());
                        cx.notify();
                    }
                });
            },
        ))
    }

    pub(super) fn delete_menu(&mut self, row: Row<'_>) -> Div {
        let (button, stop) = self.control("delete.confirm", "Delete property", Some(icons::DELETE));
        let controls = self.controls.clone();
        let edit = self.edit(&row.info.id);
        let (cancel, cancel_stop) = self.control("delete.cancel", "Cancel", None);
        let cancel_controls = controls.clone();
        self.menu("delete")
            .child(self.menu_label("Delete this property from all documents?"))
            .child(activate(
                button.text_color(self.properties.palette.danger),
                stop,
                move |window, app| {
                    close_menu(&controls, window, app);
                    edit(None, None, true, app);
                },
            ))
            .child(activate(cancel, cancel_stop, move |window, app| {
                close_menu(&cancel_controls, window, app);
            }))
    }

    fn name_field(&mut self, input: Entity<PropertyInput>) -> Div {
        input.update(self.app, |field, _| {
            field.frame_for_popover(self.properties.palette);
        });
        div().mx(px(4.0)).mt(px(4.0)).mb(px(2.0)).child(input)
    }

    fn edit(
        &self,
        id: &str,
    ) -> impl Fn(Option<&str>, Option<&str>, bool, &mut App) -> bool + use<> {
        let shell = self.properties.shell.clone();
        let workspace = self.properties.workspace.clone();
        let doc = self.properties.doc.clone();
        let property = id.to_owned();
        move |name, visibility, delete, app| {
            shell.update(app, |shell, cx| {
                if shell.state.store.active_workspace().id == workspace
                    && shell
                        .state
                        .store
                        .edit_custom_property(&doc, &property, name, visibility, delete)
                {
                    shell.flush_persistence();
                    cx.notify();
                    return true;
                }
                false
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use ui::{
        AnyWindowHandle, AppContext, Application, Bounds, HeadlessPlatform, Keystroke,
        MouseMoveEvent, PlatformInput, WindowBounds, WindowOptions, point, size,
    };

    use super::*;
    use crate::{DesktopAppState, DesktopShellView, DocInspectorTab, register_desktop_fonts};

    #[test]
    fn property_popovers_draw_name_field_borders_in_both_focus_states() {
        const DOC: &str = "doc-sync";
        const PREFIX: &str = "desktop.inspector.custom";

        for theme in [ThemeMode::Light, ThemeMode::Dark] {
            let mut state = DesktopAppState::seed_showcase(theme, "2026-12-02");
            state.open_doc_in_active_pane(DOC);
            state.inspector_tab = Some(DocInspectorTab::Info);
            let id = state
                .store
                .create_custom_property(DOC, "Priority", "text")
                .expect("create property");
            let platform = HeadlessPlatform::new(1280, 800, 1.0);
            let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
            let handle = app.update(|cx| {
                register_desktop_fonts(cx).expect("desktop fonts");
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.0), px(0.0)),
                            size(px(1280.0), px(800.0)),
                        ))),
                        ..WindowOptions::default()
                    },
                    |_, cx| cx.new(|cx| DesktopShellView::new(state, cx)),
                )
                .expect("desktop window")
            });
            let platform_window = platform.windows().pop().expect("headless window");
            platform_window.request_frame();

            let click = |id: &str| {
                let bounds = app.update(|cx| {
                    handle
                        .update(cx, |_, window, _| {
                            window.frame_snapshot().elements[id].bounds
                        })
                        .expect("desktop view")
                });
                platform_window.simulate_click(point(
                    px(bounds.x + bounds.width / 2.0),
                    px(bounds.y + bounds.height / 2.0),
                ));
                platform_window.dispatch_input(PlatformInput::MouseMove(MouseMoveEvent {
                    position: point(px(0.0), px(0.0)),
                    ..Default::default()
                }));
                platform_window.request_frame();
            };
            for (menu, anchor, name) in [
                ("create", "add".to_owned(), "create.name".to_owned()),
                ("edit", format!("{id}.name"), format!("{id}.edit.name")),
            ] {
                let anchor = format!("{PREFIX}.{anchor}");
                let input_id = format!("{PREFIX}.{name}");
                let menu_id = format!("{PREFIX}.menu.{menu}");
                click(&anchor);
                let capture = |focused| {
                    app.update(|cx| {
                        handle
                            .update(cx, |_, window, _| {
                                let frame = window.render_to_image().expect("offscreen frame");
                                let snapshot = window.frame_snapshot();
                                let input = &snapshot.elements[&input_id];
                                assert_eq!(input.focused, focused, "{theme:?} {menu}");
                                (frame, input.bounds, snapshot.elements[&menu_id].bounds)
                            })
                            .expect("desktop view")
                    })
                };
                let (resting, bounds, menu_bounds) = capture(false);
                click(&input_id);
                let (focused, focused_bounds, _) = capture(true);
                app.update(|cx| {
                    AnyWindowHandle::from(handle)
                        .update(cx, |_, window, cx| {
                            let escape = Keystroke::parse("escape").expect("escape key");
                            window.dispatch_keystroke(escape, cx);
                        })
                        .expect("desktop view");
                });
                platform_window.request_frame();

                assert_eq!(bounds, focused_bounds, "{theme:?} {menu}");
                assert_eq!(bounds.height, 30.0, "{theme:?} {menu}");
                assert_eq!(bounds.x - menu_bounds.x, 9.0, "{theme:?} {menu}");
                assert_eq!(
                    menu_bounds.right() - bounds.right(),
                    9.0,
                    "{theme:?} {menu}"
                );
                assert_eq!(bounds.y - menu_bounds.y, 9.0, "{theme:?} {menu}");

                let x = bounds.x as u32;
                let y = bounds.y as u32;
                let w = bounds.width as u32;
                let h = bounds.height as u32;
                let accent = ui::Rgba::from(crate::palette_for(theme).accent);
                let accent = [accent.r, accent.g, accent.b].map(|channel| (channel * 255.0) as u8);
                let fill = resting.get_pixel(x + w / 2, y + h / 2);
                for (x, y) in [
                    (x + w / 2, y),
                    (x + w / 2, y + h - 1),
                    (x, y + h / 2),
                    (x + w - 1, y + h / 2),
                ] {
                    let border = resting.get_pixel(x, y);
                    assert_ne!(border, fill, "{theme:?} {menu} border at {x}, {y}");
                    let painted = focused.get_pixel(x, y);
                    assert!(
                        painted.0[..3]
                            .iter()
                            .zip(accent)
                            .all(|(actual, expected)| actual.abs_diff(expected) <= 3),
                        "{theme:?} {menu} focus border at {x}, {y}: {painted:?}"
                    );
                }
            }
        }
    }
}
