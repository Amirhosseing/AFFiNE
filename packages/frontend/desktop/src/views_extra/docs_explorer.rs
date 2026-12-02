use std::collections::BTreeSet;

use affine_store::directory::DocMode;
use ui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, RenderOnce, SharedString, Stateful, StatefulInteractiveElement,
    Styled, Window, div, prelude::FluentBuilder as _, px, svg,
};
use ui_tokens::{FONT_SANS, icons::MORE_HORIZONTAL};

use super::{
    PaneLocation, button, display_time,
    doc_order::{DocOrder, order_docs},
    menu_button, selection_icon, tag_chip, update_tag, vertical_scroll,
};
use crate::{
    COLLECTION_ICON_SVG, DOC_ICON_SVG, DesktopFlexExt, DesktopPalette, EDGELESS_ICON_SVG,
    TAG_ICON_SVG, doc_store::DesktopDocMeta, split_view::DesktopRoute, workbench::DesktopShellView,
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
    heading: String,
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
        let store = &self.shell.read(app).state.store;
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
        let shown: Vec<_> = docs.iter().map(|doc| doc.id.clone()).collect();
        let selected: Vec<_> = shown
            .iter()
            .filter(|id| state.selected.contains(*id))
            .cloned()
            .collect();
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
                    .text_size(px(20.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.heading),
            );
        }
        if state.selecting && !overview && writable {
            let all_selected = !shown.is_empty() && shown.len() == selected.len();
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
                        .on_click(controls.change(move |state, _| {
                            state.selected = if all_selected {
                                BTreeSet::new()
                            } else {
                                shown.iter().cloned().collect()
                            };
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
                        (tag.clone(), count, DesktopRoute::Tag(tag), TAG_ICON_SVG)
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
                            format_args!("desktop.explorer.group.{index}"),
                            Some("desktop.workbench"),
                        )
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .min_h(px(40.0))
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .hover(move |style| style.bg(palette.bg_hover))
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
        } else {
            let colors = &store.tag_colors;
            let cards = docs.iter().map(|doc| {
                doc_item(
                    doc,
                    colors,
                    state.grid,
                    (
                        state.selecting && writable,
                        state.selected.contains(&doc.id),
                    ),
                    palette,
                    &controls,
                )
            });
            if state.grid {
                let mut cards = cards.peekable();
                while let Some(first) = cards.next() {
                    let second = cards
                        .next()
                        .unwrap_or_else(|| div().flex_1().into_any_element());
                    content = content.child(
                        div()
                            .flex()
                            .w_full()
                            .gap(px(12.0))
                            .pb(px(12.0))
                            .child(first)
                            .child(second),
                    );
                }
            } else {
                content = content.children(cards);
            }
        }
        let scroll_key = format!("desktop.explorer.scroll.{}", self.pane_idx);
        root = root.child(vertical_scroll(scroll_key, content));
        if let Some(popup) = &state.popup {
            let tags = store.all_tags_with_counts();
            root = root.child(ui::deferred(ui::anchored().position(popup.position).child(
                render_menu(
                    popup,
                    &controls,
                    palette,
                    (writable, window.viewport_size().width >= px(640.0)),
                    tags,
                    selected,
                ),
            )));
        }
        root.into_any_element()
    }
}

fn empty(label: &'static str, palette: DesktopPalette) -> Div {
    div()
        .flex()
        .justify_center()
        .py(px(64.0))
        .text_color(palette.text_muted)
        .child(label)
}

fn doc_item(
    doc: &DesktopDocMeta,
    colors: &std::collections::BTreeMap<String, u32>,
    grid: bool,
    (selecting, selected): (bool, bool),
    palette: DesktopPalette,
    controls: &Controls,
) -> AnyElement {
    let id = doc.id.clone();
    let menu_id = id.clone();
    let check_id = id.clone();
    let aux_id = id.clone();
    let group: SharedString = format!("desktop.explorer.hover.{id}").into();
    let icon = if doc.default_mode == DocMode::Edgeless {
        EDGELESS_ICON_SVG
    } else {
        DOC_ICON_SVG
    };
    let base = div()
        .id(format!("desktop.list.doc.{id}"))
        .snapshot(
            format_args!("desktop.list.doc.{id}"),
            Some("desktop.workbench"),
        )
        .group(group.clone())
        .min_w_0()
        .rounded(px(6.0))
        .cursor_pointer()
        .hover(move |style| style.bg(palette.bg_hover))
        .bg(if selected {
            palette.bg_active
        } else {
            ui::transparent_black()
        });
    let mut base = if selecting {
        base.on_click(controls.change(move |state, _| {
            if !state.selected.remove(&check_id) {
                state.selected.insert(check_id.clone());
            }
        }))
    } else {
        base.on_click(controls.doc_action(vec![id.clone()], DocAction::Open))
    };
    base.interactivity()
        .on_aux_click(controls.open_popup(move || Menu::Row(aux_id.clone())));
    let more = div()
        .id(format!("desktop.explorer.row.menu.{id}"))
        .size(px(28.0))
        .flex_shrink(0.0)
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.0))
        .cursor_pointer()
        .hover(move |style| style.bg(palette.bg_pill))
        .group_hover(group, |mut style| {
            style.visibility = Some(ui::Visibility::Visible);
            style
        })
        .on_click(controls.open_popup(move || Menu::Row(menu_id.clone())))
        .child(
            svg()
                .data(MORE_HORIZONTAL.svg.as_bytes())
                .size(px(18.0))
                .text_color(palette.text_secondary),
        );
    let mut more = more;
    more.style().visibility = Some(ui::Visibility::Hidden);
    let title = if doc.title.is_empty() {
        "Untitled".to_string()
    } else {
        doc.title.clone()
    };
    let title_row = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .min_w_0()
        .when(selecting, |row| {
            row.child(selection_icon(selected, palette))
        })
        .child(
            svg()
                .data(icon)
                .size(px(18.0))
                .flex_shrink(0.0)
                .text_color(palette.text_secondary),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        );
    let tags = div().flex().flex_wrap().gap(px(4.0)).min_w_0().children(
        doc.tags
            .iter()
            .map(|tag| tag_chip(tag, colors.get(tag).copied(), palette)),
    );
    let timestamp = div()
        .flex_shrink(0.0)
        .text_size(px(12.0))
        .text_color(palette.text_muted)
        .child(display_time(Some(doc.updated_at_ms)));
    if grid {
        base.flex()
            .flex_1()
            .flex_col()
            .min_h(px(148.0))
            .p(px(12.0))
            .gap(px(8.0))
            .border_1()
            .border_color(palette.border)
            .child(title_row.child(more))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .truncate()
                    .text_size(px(13.0))
                    .text_color(palette.text_muted)
                    .child(doc.summary.clone()),
            )
            .child(tags)
            .child(timestamp)
    } else {
        base.flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .min_h(px(38.0))
            .px(px(8.0))
            .py(px(4.0))
            .child(title_row.flex_1().min_w(px(96.0)))
            .child(tags)
            .child(timestamp)
            .child(more)
    }
    .into_any_element()
}

fn render_menu(
    popup: &Popup,
    controls: &Controls,
    palette: DesktopPalette,
    (writable, can_split): (bool, bool),
    tags: Vec<(String, u32, usize)>,
    selected: Vec<String>,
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
        .bg(palette.bg_elevated);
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
                    option("Move to Trash".into(), writable).when(writable, |button| {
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
                        .children(tags.into_iter().map(|(tag, _, _)| {
                            option(tag.clone().into(), writable).when(writable, |button| {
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
