mod menu;
mod rows;

use std::collections::BTreeSet;

use affine_store::directory::DocMode;
use ui::{
    App, ClickEvent, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Pixels, Point, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _, px, svg,
};
use ui_tokens::FONT_SANS;

use menu::render_menu;
use rows::{doc_row, empty};

use super::{
    PaneLocation, button,
    doc_order::{DocOrder, order_docs},
    menu_button,
    scroll::{DocRowKey, RowStyle, virtual_scroll},
    update_tag, vertical_scroll,
};
use crate::{
    COLLECTION_ICON_SVG, DesktopPalette, TAG_ICON_SVG, doc_store::DesktopDocMeta,
    split_view::DesktopRoute, workbench::DesktopShellView,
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
    popup: Option<Popup>,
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
}

impl Controls {
    fn change(
        &self,
        action: impl Fn(&mut ExplorerState, &ClickEvent) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let state = self.state.clone();
        move |event, _, app| {
            app.stop_propagation();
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
                        this.state.update(cx, |state, cx| {
                            state.selected.clear();
                            state.popup = None;
                            cx.notify();
                        });
                    }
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
        move |event, _, app| {
            app.stop_propagation();
            this.shell.update(app, |shell, cx| {
                let Some(index) = this.location.pane_index(shell) else {
                    return;
                };
                shell.state.split.focus_pane(index);
                let mut completed = Vec::new();
                for id in &ids {
                    if shell
                        .state
                        .store
                        .get_doc(id)
                        .is_none_or(|doc| doc.meta.trashed)
                    {
                        continue;
                    }
                    match &action {
                        DocAction::Open if event.modifiers().shift => {
                            shell.state.open_peek_view(id)
                        }
                        DocAction::Open => shell.state.open_doc_in_active_pane(id),
                        DocAction::Peek => shell.state.open_peek_view(id),
                        DocAction::Split => shell.state.open_doc_in_split(id),
                        DocAction::Trash => {
                            if shell.state.trash_doc(id) {
                                completed.push(id);
                            }
                        }
                        DocAction::Tag(tag) => {
                            if update_tag(&mut shell.state, id, tag, true) {
                                completed.push(id);
                            }
                        }
                    }
                }
                this.state.update(cx, |state, cx| {
                    for id in completed {
                        state.selected.remove(id);
                    }
                    state.popup = None;
                    cx.notify();
                });
                cx.notify();
            });
        }
    }
}

enum DocAction {
    Open,
    Peek,
    Split,
    Trash,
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
        let controls = Controls {
            shell: self.shell.clone(),
            location,
            state,
            overview,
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

        let available = if overview {
            Vec::new()
        } else {
            self.ids
                .iter()
                .filter_map(|id| store.get_doc(id).map(|entry| &entry.meta))
                .collect()
        };
        let docs = order_docs(store, available, state.filter, state.order, state.ascending);
        let selected: Vec<_> = if state.selecting {
            docs.iter()
                .filter(|doc| state.selected.contains(&doc.id))
                .map(|doc| doc.id.clone())
                .collect()
        } else {
            Vec::new()
        };
        let writable = !store.is_readonly_sqlite();
        let mut root = div()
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
                            state.selecting = !state.selecting;
                            state.selected.clear();
                            state.popup = None;
                        }))
                    }),
                );
        }
        root = root.child(header);
        if !overview && !matches!(on_route, DesktopRoute::AllDocs) {
            root = root.child(
                div()
                    .snapshot("desktop.explorer.heading", Some("desktop.workbench"))
                    .snapshot_text(self.heading.clone())
                    .text_size(px(20.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.heading),
            );
        }
        if state.selecting && !overview && writable {
            let all_selected = !docs.is_empty() && docs.len() == selected.len();
            let shown = if all_selected {
                BTreeSet::new()
            } else {
                docs.iter().map(|doc| doc.id.clone()).collect()
            };
            root = root.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(format!("{} selected", selected.len()))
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
                            button.on_click(controls.doc_action(selected.clone(), DocAction::Trash))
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
        } else if docs.is_empty() {
            content = content.child(empty("No documents", palette));
        }
        let scroll_key = format!("desktop.explorer.scroll.{}", self.pane_idx);
        root = if overview || docs.is_empty() {
            root.child(vertical_scroll(scroll_key, content))
        } else {
            let render_controls = controls.clone();
            let grid = state.grid;
            let selecting = state.selecting && writable;
            let style = if grid {
                RowStyle::Grid { selecting }
            } else {
                RowStyle::List { selecting }
            };
            let views = store.views();
            root.child(virtual_scroll(
                scroll_key,
                controls.location.key("desktop.explorer.scroll"),
                docs.into_iter()
                    .map(|doc| DocRowKey::explorer(doc, &views))
                    .collect(),
                style,
                move |keys, app| doc_row(keys, grid, writable, palette, &render_controls, app),
            ))
        };
        if let Some(popup) = &state.popup {
            let tags = if matches!(popup.menu, Menu::Tag) {
                store
                    .all_tags_with_counts()
                    .into_iter()
                    .map(|(tag, _, _)| {
                        let label = store.tag_label(&tag);
                        (tag, label)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            root = root.child(ui::deferred(ui::anchored().position(popup.position).child(
                render_menu(
                    popup,
                    &controls,
                    palette,
                    (writable, window.viewport_size().width >= px(640.0)),
                    tags,
                    selected,
                    shell.state.theme,
                ),
            )));
        }
        root.into_any_element()
    }
}
