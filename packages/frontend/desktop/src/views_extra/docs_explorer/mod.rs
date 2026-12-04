mod cache;
mod collection_editor;
mod confirm;
mod header;
mod menu;
mod new_tab;
mod rows;
mod text_field;

use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

use affine_store::directory::DocMode;
use ui::{
    App, ClickEvent, Context, Entity, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, RenderOnce, SharedString, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder as _, px, svg,
};
use ui_tokens::FONT_SANS;

use cache::ExplorerOrderCache;
pub(super) use confirm::{TrashPrompt, render_trash_prompt};
use header::{collection_actions, new_doc_button, tag_breadcrumb};
use menu::render_menu;
pub(super) use new_tab::open_in_new_tab;
use rows::{doc_row, empty};

use super::{
    PaneLocation, button,
    doc_order::{DocOrder, order_docs},
    journals::LocalZone,
    menu_button,
    scroll::{DocRowKey, RowStyle, virtual_scroll_shared},
    update_tag, vertical_scroll,
};
use crate::{
    COLLECTION_ICON_SVG, DesktopFlexExt as _, DesktopPalette, TAG_ICON_SVG,
    doc_store::DesktopDocMeta, split_view::DesktopRoute, workbench::DesktopShellView,
};

pub(crate) fn render_doc_list_view(
    pane_idx: usize,
    heading: &str,
    _subtitle: &str,
    docs: Vec<&DesktopDocMeta>,
    _scroll_y: f32,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement {
    ui::ViewElement::new(DocsExplorer {
        pane_idx,
        heading: heading.into(),
        ids: docs.into_iter().map(|doc| doc.id.clone()).collect(),
        palette,
        shell: cx.entity(),
    })
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Destination {
    #[default]
    Docs,
    Collections,
    Tags,
}

enum Menu {
    Row(String),
    Order,
    Filter,
    Tag,
    TagSwitch(String, Entity<text_field::TextField>),
    NewDoc,
}

struct Popup {
    menu: Menu,
    position: Point<Pixels>,
}

#[derive(Default)]
struct ExplorerState {
    grid: bool,
    order: DocOrder,
    ascending: bool,
    filter: Option<DocMode>,
    selecting: bool,
    selected: BTreeSet<String>,
    /// The row that the last selection click toggled. `Shift+Click` selects from it.
    anchor: Option<String>,
    popup: Option<Popup>,
    order_cache: RefCell<Option<ExplorerOrderCache>>,
}

struct DocsExplorer {
    pane_idx: usize,
    heading: SharedString,
    ids: Vec<String>,
    palette: DesktopPalette,
    shell: Entity<DesktopShellView>,
}

#[derive(Clone)]
struct Controls {
    shell: Entity<DesktopShellView>,
    location: PaneLocation,
    state: Entity<ExplorerState>,
    overview: Entity<Destination>,
    focus: FocusHandle,
    prompt: Entity<TrashPrompt>,
}

impl Controls {
    fn change(
        &self,
        action: impl Fn(&mut ExplorerState, &ClickEvent) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let state = self.state.clone();
        let focus = self.focus.clone();
        move |event, window, app| {
            app.stop_propagation();
            window.focus(&focus, app);
            state.update(app, |state, cx| {
                action(state, event);
                cx.notify();
            });
        }
    }

    fn open_popup(
        &self,
        menu: impl Fn() -> Menu + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        self.change(move |state, event| {
            state.popup = Some(Popup {
                menu: menu(),
                position: event.position(),
            });
        })
    }

    fn navigate(
        &self,
        route: DesktopRoute,
        overview: Option<Destination>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let this = self.clone();
        move |_, _, app| {
            this.shell.update(app, |shell, cx| {
                if let Some(index) = this.location.pane_index(shell) {
                    shell.state.split.focus_pane(index);
                    if let Some(destination) = overview {
                        this.overview.write(cx, destination);
                    }
                    this.state.update(cx, |state, cx| {
                        state.leave_selection();
                        state.popup = None;
                        cx.notify();
                    });
                    shell.state.navigate_active_pane(route.clone());
                    cx.notify();
                }
            });
        }
    }

    fn doc_action(
        &self,
        ids: Vec<String>,
        action: DocAction,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let this = self.clone();
        move |_, _, app| {
            app.stop_propagation();
            this.run(&ids, &action, app);
        }
    }

    fn run(&self, ids: &[String], action: &DocAction, app: &mut App) {
        self.shell.update(app, |shell, cx| {
            let Some(index) = self.location.pane_index(shell) else {
                return;
            };
            shell.state.split.focus_pane(index);
            let mut completed = Vec::new();
            for id in ids {
                if shell
                    .state
                    .store
                    .get_doc(id)
                    .is_none_or(|doc| doc.meta.trashed)
                {
                    continue;
                }
                if matches!(action, DocAction::NewTab) {
                    open_in_new_tab(shell, id);
                    continue;
                }
                let state = &mut shell.state;
                match action {
                    DocAction::Open | DocAction::NewTab => state.open_doc_in_active_pane(id),
                    DocAction::Peek => state.open_peek_view(id),
                    DocAction::Split => state.open_doc_in_split(id),
                    DocAction::Duplicate => {
                        state.duplicate_header_doc(id);
                    }
                    DocAction::Favorite => {
                        if !state.store.is_readonly_sqlite() {
                            state.store.toggle_favorite(id);
                        }
                    }
                    DocAction::Tag(tag) => {
                        if update_tag(state, id, tag, true) {
                            completed.push(id);
                        }
                    }
                }
            }
            self.state.update(cx, |state, cx| {
                for id in completed {
                    state.selected.remove(id);
                }
                state.popup = None;
                cx.notify();
            });
            cx.notify();
        });
    }

    fn trash(&self, ids: Vec<String>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let this = self.clone();
        move |_, window, app| {
            app.stop_propagation();
            this.state.update(app, |state, cx| {
                state.popup = None;
                cx.notify();
            });
            TrashPrompt::open(
                &this.prompt,
                ids.clone(),
                Some(this.focus.clone()),
                window,
                app,
            );
        }
    }

    /// A primary click on a row: toggles the row while selecting, enters selection on
    /// `Shift+Click`, opens a new tab on `Cmd/Ctrl+Click`, and opens the document otherwise.
    fn row_click(
        &self,
        id: String,
        order: Rc<Vec<String>>,
        writable: bool,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let this = self.clone();
        move |event, window, app| {
            app.stop_propagation();
            let modifiers = event.modifiers();
            let selecting = this.state.read(app).selecting;
            if writable && (selecting || modifiers.shift) {
                window.focus(&this.focus, app);
                this.state.update(app, |state, cx| {
                    if !state.selecting {
                        state.selecting = true;
                        state.selected.clear();
                        state.anchor = None;
                        state.toggle(&id);
                    } else if modifiers.shift {
                        state.select_range(&order, &id);
                    } else {
                        state.toggle(&id);
                    }
                    state.popup = None;
                    cx.notify();
                });
            } else if modifiers.platform || modifiers.control {
                this.run(std::slice::from_ref(&id), &DocAction::NewTab, app);
            } else {
                this.run(std::slice::from_ref(&id), &DocAction::Open, app);
            }
        }
    }

    /// A secondary click: the middle button opens a new tab, and the right button or a long
    /// press opens the row menu.
    fn row_aux_click(&self, id: String) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let this = self.clone();
        let menu = self.open_popup({
            let id = id.clone();
            move || Menu::Row(id.clone())
        });
        move |event, window, app| match event {
            ClickEvent::Mouse(click) if click.down.button == ui::MouseButton::Middle => {
                app.stop_propagation();
                this.run(std::slice::from_ref(&id), &DocAction::NewTab, app);
            }
            // The browser back and forward buttons keep their navigation meaning.
            ClickEvent::Mouse(click) if click.down.button != ui::MouseButton::Right => {}
            _ => menu(event, window, app),
        }
    }

    fn new_doc(
        &self,
        mode: Option<DocMode>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let this = self.clone();
        move |_, _, app| {
            app.stop_propagation();
            this.state.update(app, |state, cx| {
                state.popup = None;
                cx.notify();
            });
            this.shell.update(app, |shell, cx| {
                let Some(index) = this.location.pane_index(shell) else {
                    return;
                };
                shell.sync_editors(cx);
                shell.state.split.focus_pane(index);
                let mode = mode
                    .unwrap_or_else(|| crate::settings_modal::new_doc_default_mode(&shell.state));
                shell.state.create_new_doc(mode);
                cx.notify();
            });
        }
    }
}

enum DocAction {
    Open,
    NewTab,
    Peek,
    Split,
    Duplicate,
    Favorite,
    Tag(String),
}

impl RenderOnce for DocsExplorer {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let Some(location) = PaneLocation::read(self.shell.read(app), self.pane_idx) else {
            return div().into_any_element();
        };
        let state = window.use_keyed_state(location.key("desktop.explorer.state"), app, |_, _| {
            ExplorerState::default()
        });
        let overview = window.use_keyed_state(
            location.tab_key("desktop.explorer.overview"),
            app,
            |_, _| Destination::Docs,
        );
        let focus = window.use_keyed_state(location.key("desktop.explorer.focus"), app, |_, cx| {
            cx.focus_handle()
        });
        let focus = focus.read(app).clone();
        let prompt = TrashPrompt::keyed(location.key("desktop.explorer.trash_prompt"), window, app);
        let controls = Controls {
            shell: self.shell.clone(),
            location,
            state,
            overview,
            focus,
            prompt,
        };
        let state = controls.state.read(app);
        let palette = self.palette;
        let shell = self.shell.read(app);
        let store = &shell.state.store;
        let on_route = &controls.location.route;
        let destination = match on_route {
            DesktopRoute::Collection(_) => Destination::Collections,
            DesktopRoute::Tag(_) => Destination::Tags,
            DesktopRoute::AllDocs => *controls.overview.read(app),
            _ => Destination::Docs,
        };
        let overview = *on_route == DesktopRoute::AllDocs && destination != Destination::Docs;
        let mut header = div().flex().flex_wrap().items_center().gap(px(2.0));
        for (id, name, target) in [
            ("desktop.explorer.nav.docs", "All Docs", Destination::Docs),
            (
                "desktop.explorer.nav.collections",
                "Collections",
                Destination::Collections,
            ),
            ("desktop.explorer.nav.tags", "Tags", Destination::Tags),
        ] {
            let active = destination == target;
            header = header.child(
                button(id, name, palette, true)
                    .snapshot(id, Some("desktop.workbench"))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .bg(if active {
                        palette.bg_pill
                    } else {
                        ui::transparent_black()
                    })
                    .on_click(controls.navigate(DesktopRoute::AllDocs, Some(target))),
            );
        }

        let cached = (!overview).then(|| {
            ExplorerOrderCache::resolve(
                &state.order_cache,
                store,
                self.ids,
                state.filter,
                state.order,
                state.ascending,
            )
        });
        let selected = cached
            .as_ref()
            .filter(|_| state.selecting)
            .map(|cached| cached.selected(&state.selected))
            .unwrap_or_default();
        let writable = !store.is_readonly_sqlite();
        let escape = {
            let state = controls.state.clone();
            move |event: &ui::KeyDownEvent, window: &mut Window, app: &mut App| {
                if event.keystroke.key != "escape" {
                    return;
                }
                let handled = state.update(app, |state, cx| {
                    // A first Escape closes the open menu, and a second one ends the selection.
                    let handled = state.popup.take().is_some() || {
                        let selecting = state.selecting;
                        state.leave_selection();
                        selecting
                    };
                    cx.notify();
                    handled
                });
                if handled {
                    window.prevent_default();
                    app.stop_propagation();
                }
            }
        };
        let mut root = div()
            .id("desktop.explorer")
            .track_focus(&controls.focus)
            .on_key_down(escape)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .px(px(24.0))
            .pt(px(14.0))
            .gap(px(12.0))
            .font_family(FONT_SANS)
            .text_color(palette.text_primary);
        if !overview {
            header = header
                .child(div().flex_1())
                .child(
                    button("desktop.explorer.list", "List", palette, true)
                        .bg(if state.grid {
                            ui::transparent_black()
                        } else {
                            palette.bg_pill
                        })
                        .on_click(controls.change(|state, _| {
                            state.grid = false;
                            state.popup = None;
                        })),
                )
                .child(
                    button("desktop.explorer.grid", "Grid", palette, true)
                        .snapshot("desktop.explorer.grid", Some("desktop.workbench"))
                        .bg(if state.grid {
                            palette.bg_pill
                        } else {
                            ui::transparent_black()
                        })
                        .on_click(controls.change(|state, _| {
                            state.grid = true;
                            state.popup = None;
                        })),
                )
                .child(
                    menu_button("desktop.explorer.sort", "Sort", palette, true)
                        .on_click(controls.open_popup(|| Menu::Order)),
                )
                .child(
                    menu_button(
                        "desktop.explorer.filter",
                        match state.filter {
                            None => "All types",
                            Some(DocMode::Page) => "Page",
                            Some(DocMode::Edgeless) => "Edgeless",
                        },
                        palette,
                        true,
                    )
                    .on_click(controls.open_popup(|| Menu::Filter)),
                )
                .child(
                    button(
                        "desktop.explorer.select",
                        if state.selecting { "Done" } else { "Select" },
                        palette,
                        writable,
                    )
                    .snapshot("desktop.explorer.select", Some("desktop.workbench"))
                    .when(writable, |button| {
                        button.on_click(controls.change(|state, _| {
                            if state.selecting {
                                state.leave_selection();
                            } else {
                                state.selecting = true;
                            }
                            state.popup = None;
                        }))
                    }),
                )
                .when(*on_route == DesktopRoute::AllDocs, |header| {
                    header.child(
                        div()
                            .pl(px(8.0))
                            .child(new_doc_button(&controls, palette, writable)),
                    )
                });
        }
        let mut tag_menu = None;
        let mut popup_menu = None;
        let mut position = ui::point(px(0.0), px(0.0));
        if let Some(popup) = &state.popup {
            let tags = if matches!(popup.menu, Menu::Tag | Menu::TagSwitch(..)) {
                store
                    .all_tags_with_counts()
                    .into_iter()
                    .map(|(tag, _, _)| {
                        let label = store.tag_label(&tag);
                        let color = super::resolve_tag_color(&tag, store, shell.state.theme);
                        (tag, label, color)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let favorite = match &popup.menu {
                Menu::Row(id) => store.get_doc(id).is_some_and(|doc| doc.meta.is_favorite),
                _ => false,
            };
            let menu = render_menu(
                popup,
                &controls,
                palette,
                (
                    writable,
                    window.viewport_size().width >= px(640.0),
                    favorite,
                ),
                tags,
                selected.clone(),
                shell.state.theme,
                app,
            );
            position = popup.position;
            if matches!(popup.menu, Menu::TagSwitch(..)) {
                tag_menu = Some(menu);
            } else {
                popup_menu = Some((&popup.menu, menu));
            }
        }
        root = root.child(header);
        if let DesktopRoute::Tag(tag) = on_route {
            root = root.child(tag_breadcrumb(
                tag,
                &controls,
                (palette, shell.state.theme),
                store,
                tag_menu,
            ));
        } else if !overview && !matches!(on_route, DesktopRoute::AllDocs) {
            let heading = div()
                .snapshot("desktop.explorer.heading", Some("desktop.workbench"))
                .snapshot_text(self.heading.clone())
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(20.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(self.heading);
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(heading)
                    .children(collection_actions(
                        on_route, &controls, palette, writable, false,
                    )),
            );
        }
        if state.selecting
            && writable
            && let Some(cached) = cached.as_ref()
        {
            let all_selected =
                !cached.order_ids.is_empty() && cached.order_ids.len() == selected.len();
            let shown = if all_selected {
                BTreeSet::new()
            } else {
                cached.order_ids.iter().cloned().collect()
            };
            root = root.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child({
                        let label = format!("{} selected", selected.len());
                        div()
                            .snapshot("desktop.explorer.selected", Some("desktop.workbench"))
                            .snapshot_text(label.clone())
                            .child(label)
                    })
                    .child(
                        button(
                            "desktop.explorer.select_all",
                            if all_selected { "Clear" } else { "Select all" },
                            palette,
                            true,
                        )
                        .snapshot("desktop.explorer.select_all", Some("desktop.workbench"))
                        .on_click(controls.change(move |state, _| {
                            state.selected = shown.clone();
                        })),
                    )
                    .child(
                        menu_button(
                            "desktop.explorer.add_tag",
                            "Add tag",
                            palette,
                            !selected.is_empty(),
                        )
                        .when(!selected.is_empty(), |button| {
                            button.on_click(controls.open_popup(|| Menu::Tag))
                        }),
                    )
                    .child(
                        button(
                            "desktop.explorer.trash",
                            "Move to Trash",
                            palette,
                            !selected.is_empty(),
                        )
                        .snapshot("desktop.explorer.trash", Some("desktop.workbench"))
                        .when(!selected.is_empty(), |button| {
                            button.on_click(controls.trash(selected.clone()))
                        }),
                    ),
            );
        }
        let mut content = div().flex().flex_col().pb(px(20.0)).w_full();
        if overview {
            let rows = match destination {
                Destination::Collections => store
                    .collections
                    .iter()
                    .zip(&store.views().collection_counts)
                    .map(|(collection, &count)| {
                        (
                            collection.name.clone(),
                            count,
                            DesktopRoute::Collection(collection.id.clone()),
                            COLLECTION_ICON_SVG,
                        )
                    })
                    .collect::<Vec<_>>(),
                Destination::Tags => store
                    .all_tags_with_counts()
                    .into_iter()
                    .map(|(tag, _, count)| {
                        (
                            store.tag_label(&tag),
                            count,
                            DesktopRoute::Tag(tag),
                            TAG_ICON_SVG,
                        )
                    })
                    .collect(),
                Destination::Docs => Vec::new(),
            };
            if rows.is_empty() {
                content = content.child(empty(
                    if destination == Destination::Tags {
                        "No tags"
                    } else {
                        "No collections"
                    },
                    palette,
                ));
            }
            for (index, (title, count, route, icon)) in rows.into_iter().enumerate() {
                content = content.child(
                    div()
                        .id(("desktop.explorer.group", index))
                        .snapshot(
                            ui::snap_id!("desktop.explorer.group.{index}"),
                            Some("desktop.workbench"),
                        )
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .min_h(px(40.0))
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .hover(move |style| style.bg(palette.hover_overlay))
                        .child(
                            svg()
                                .data(icon)
                                .size(px(18.0))
                                .text_color(palette.text_muted),
                        )
                        .child(div().flex_1().truncate().child(title))
                        .child(
                            div()
                                .text_color(palette.text_muted)
                                .child(count.to_string()),
                        )
                        .on_click(controls.navigate(route, None)),
                );
            }
        } else if cached
            .as_ref()
            .is_some_and(|cached| cached.order_ids.is_empty())
        {
            content = content
                .child(empty("No documents", palette))
                .children(collection_actions(
                    on_route, &controls, palette, writable, true,
                ));
        }
        let scroll_key = format!("desktop.explorer.scroll.{}", self.pane_idx);
        root = if let Some(cached) = cached.filter(|cached| !cached.order_ids.is_empty()) {
            let (render_controls, grid) = (controls.clone(), state.grid);
            let selecting = state.selecting && writable;
            let style = if grid {
                RowStyle::Grid { selecting }
            } else {
                RowStyle::List { selecting }
            };
            let order = cached.order_ids;
            root.child(virtual_scroll_shared(
                scroll_key,
                controls.location.key("desktop.explorer.scroll"),
                cached.row_keys,
                style,
                move |keys, app| {
                    doc_row(
                        keys,
                        (grid, writable),
                        &order,
                        palette,
                        &render_controls,
                        app,
                    )
                },
            ))
        } else {
            root.child(vertical_scroll(scroll_key, content))
        };
        if let Some((popup, menu)) = popup_menu {
            if !matches!(popup, Menu::TagSwitch(..)) {
                root = root.child(ui::deferred(ui::anchored().position(position).child(menu)));
            }
        }
        let on_trashed = {
            let state = controls.state.clone();
            move |trashed: &[String], app: &mut App| {
                state.update(app, |state, cx| {
                    for id in trashed {
                        state.selected.remove(id);
                    }
                    cx.notify();
                });
            }
        };
        if let Some(prompt) = render_trash_prompt(
            &controls.prompt,
            &self.shell,
            (palette, shell.state.theme),
            window,
            app,
            on_trashed,
        ) {
            root = root.child(prompt);
        }
        root.into_any_element()
    }
}
