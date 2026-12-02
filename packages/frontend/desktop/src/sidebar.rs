//! Collapsible and resizable left `AppSidebar` matching `0.27.5` AFFiNE Web Desktop:
//! workspace switcher, Quick Search, New Page/Edgeless, All Docs / Favorites / Journals,
//! hierarchical Folders / Collections / Tags tree, Trash, and Settings.

use std::collections::BTreeSet;

use ui::{
    Context, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px, svg,
};
use ui_tokens::FONT_SANS;

use crate::{
    DesktopFlexExt, DesktopPalette, EDGELESS_ICON_SVG, PLUS_ICON_SVG, SEARCH_ICON_SVG,
    SETTINGS_ICON_SVG, TRASH_ICON_SVG,
    doc_store::DesktopDocStore,
    sidebar_tree::{SidebarRowIndex, nav_row, render_tree_rows},
    split_view::DesktopRoute,
    workbench::DesktopShellView,
};

/// Height of everything in `AppSidebar` except the scrollable tree: `10 px` padding above and
/// below, the `40 px` workspace switcher, the `68 px` quick actions, the `71 px` footer, and
/// three `10 px` gaps.
pub(crate) const SIDEBAR_CHROME_HEIGHT: f32 = 229.0;

/// Expandable section identifiers in `AppSidebar`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd, Hash)]
pub enum SidebarSection {
    Favorites,
    Folders,
    Collections,
    Tags,
}

/// Persistent UI state for `AppSidebar`.
#[derive(Clone, Debug)]
pub struct SidebarState {
    pub open: bool,
    pub width: f32,
    pub scroll_y: f32,
    pub expanded_sections: BTreeSet<SidebarSection>,
    pub expanded_folders: BTreeSet<String>,
    pub workspace_menu_open: bool,
}

impl Default for SidebarState {
    fn default() -> Self {
        Self {
            open: true,
            width: 260.0,
            scroll_y: 0.0,
            expanded_sections: BTreeSet::from([
                SidebarSection::Favorites,
                SidebarSection::Folders,
                SidebarSection::Collections,
                SidebarSection::Tags,
            ]),
            expanded_folders: BTreeSet::from([
                "f-eng".into(),
                "f-desktop".into(),
                "f-specs".into(),
            ]),
            workspace_menu_open: false,
        }
    }
}

impl SidebarState {
    pub const MIN_WIDTH: f32 = 200.0;
    pub const MAX_WIDTH: f32 = 420.0;

    pub fn toggle_open(&mut self) {
        self.open = !self.open;
    }

    pub fn set_width(&mut self, width: f32) {
        self.width = width.clamp(Self::MIN_WIDTH, Self::MAX_WIDTH);
    }

    pub fn toggle_section(&mut self, section: SidebarSection) {
        if !self.expanded_sections.remove(&section) {
            self.expanded_sections.insert(section);
        }
    }

    pub fn toggle_folder(&mut self, folder_id: &str) {
        if !self.expanded_folders.remove(folder_id) {
            self.expanded_folders.insert(folder_id.to_string());
        }
    }
}

pub(crate) fn clip_label(s: &str, max: usize) -> String {
    let s = if s.is_empty() { "Untitled" } else { s };
    let mut it = s.chars();
    let head: String = it.by_ref().take(max).collect();
    if it.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// Render the full left `AppSidebar` panel.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_sidebar(
    sidebar: &mut SidebarState,
    store: &DesktopDocStore,
    rows: &mut SidebarRowIndex,
    active_route: &DesktopRoute,
    width: f32,
    viewport_height: f32,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement + use<> {
    let ws = store.active_workspace();
    let trash_count = store.views().trashed.len();
    let tree_col = render_tree_rows(
        rows,
        sidebar,
        store,
        active_route,
        (viewport_height - SIDEBAR_CHROME_HEIGHT).max(0.0),
        palette,
        cx,
    );

    // Workspace header & quick actions
    let ws_header = div()
        .id("desktop.sidebar.workspace_switcher")
        .snapshot(
            "desktop.sidebar.workspace_switcher",
            Some("desktop.sidebar"),
        )
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(40.0))
        .px(px(10.0))
        .rounded(px(9.0))
        .bg(palette.bg_elevated)
        .border_1()
        .border_color(palette.border)
        .on_click(cx.listener(|this, _, _, cx| {
            let next =
                (this.state.store.active_workspace_idx + 1) % this.state.store.workspaces.len();
            #[cfg(not(target_family = "wasm"))]
            if next != this.state.store.active_workspace_idx && this.disconnect_workspace().is_err()
            {
                return;
            }
            this.state.switch_workspace(next);
            cx.notify();
        }))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .w(px(22.0))
                        .h(px(22.0))
                        .rounded(px(6.0))
                        .bg(palette.accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ui::hsla(0.0, 0.0, 1.0, 1.0))
                        .child("A"),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette.text_primary)
                        .child(ws.name.clone()),
                ),
        )
        .child(
            div()
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(5.0))
                .bg(palette.accent_soft)
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.accent)
                .child(ws.kind.badge()),
        );

    let quick_actions = div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(6.0))
        .child(
            div()
                .id("desktop.sidebar.quick_search")
                .snapshot("desktop.sidebar.quick_search", Some("desktop.sidebar"))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .h(px(32.0))
                .px(px(10.0))
                .rounded(px(8.0))
                .bg(palette.bg_elevated)
                .border_1()
                .border_color(palette.border)
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_search(window, cx);
                }))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(7.0))
                        .child(
                            svg()
                                .data(SEARCH_ICON_SVG)
                                .w(px(14.0))
                                .h(px(14.0))
                                .text_color(palette.text_muted),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(palette.text_muted)
                                .child("Quick Search"),
                        ),
                )
                .child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(palette.bg_pill)
                        .text_size(px(10.5))
                        .text_color(palette.text_muted)
                        .child("⌘K"),
                ),
        )
        .child({
            let readonly = store.is_readonly_sqlite();
            let new_page_btn = div()
                .id("desktop.sidebar.new_page")
                .snapshot("desktop.sidebar.new_page", Some("desktop.sidebar"))
                .flex_1()
                .h(px(30.0))
                .rounded(px(7.0))
                .bg(if readonly {
                    palette.bg_surface
                } else {
                    palette.accent
                })
                .when(readonly, |el| {
                    el.border_1().border_color(palette.border).opacity(0.5)
                })
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(5.0))
                .child(
                    svg()
                        .data(PLUS_ICON_SVG)
                        .w(px(13.0))
                        .h(px(13.0))
                        .text_color(if readonly {
                            palette.text_muted
                        } else {
                            ui::hsla(0.0, 0.0, 1.0, 1.0)
                        }),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if readonly {
                            palette.text_muted
                        } else {
                            ui::hsla(0.0, 0.0, 1.0, 1.0)
                        })
                        .child("New Page"),
                );
            let new_edgeless_btn = div()
                .id("desktop.sidebar.new_edgeless")
                .snapshot("desktop.sidebar.new_edgeless", Some("desktop.sidebar"))
                .flex_1()
                .h(px(30.0))
                .rounded(px(7.0))
                .bg(if readonly {
                    palette.bg_surface
                } else {
                    palette.bg_elevated
                })
                .border_1()
                .border_color(palette.border)
                .when(readonly, |el| el.opacity(0.5))
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(5.0))
                .child(
                    svg()
                        .data(EDGELESS_ICON_SVG)
                        .w(px(13.0))
                        .h(px(13.0))
                        .text_color(if readonly {
                            palette.text_muted
                        } else {
                            palette.text_primary
                        }),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if readonly {
                            palette.text_muted
                        } else {
                            palette.text_primary
                        })
                        .child("Edgeless"),
                );
            div()
                .flex()
                .flex_row()
                .w_full()
                .gap(px(6.0))
                .child(if readonly {
                    new_page_btn
                } else {
                    new_page_btn.on_click(cx.listener(|this, _, _, cx| {
                        this.state
                            .create_new_doc(affine_store::directory::DocMode::Page);
                        cx.notify();
                    }))
                })
                .child(if readonly {
                    new_edgeless_btn
                } else {
                    new_edgeless_btn.on_click(cx.listener(|this, _, _, cx| {
                        this.state
                            .create_new_doc(affine_store::directory::DocMode::Edgeless);
                        cx.notify();
                    }))
                })
        });

    // Footer: Trash + Settings
    let footer = div()
        .flex()
        .flex_col()
        .w_full()
        .pt(px(8.0))
        .gap(px(2.0))
        .border_t_1()
        .border_color(palette.border)
        .child(
            nav_row(
                "desktop.sidebar.trash",
                TRASH_ICON_SVG,
                "Trash",
                (trash_count > 0).then(|| trash_count.to_string()),
                matches!(active_route, DesktopRoute::Trash),
                palette,
            )
            .snapshot("desktop.sidebar.trash", Some("desktop.sidebar"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.navigate_active_pane(DesktopRoute::Trash);
                cx.notify();
            })),
        )
        .child(
            nav_row(
                "desktop.sidebar.settings",
                SETTINGS_ICON_SVG,
                "Settings",
                None,
                false,
                palette,
            )
            .snapshot("desktop.sidebar.settings", Some("desktop.sidebar"))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_settings(window, cx);
            })),
        );

    div()
        .id("desktop.sidebar")
        .snapshot("desktop.sidebar", Some("desktop.shell.root"))
        .w(px(width))
        .h_full()
        .flex_shrink(0.0)
        .bg(palette.bg_sidebar)
        .border_r_1()
        .border_color(palette.border)
        .font_family(FONT_SANS)
        .flex()
        .flex_col()
        .p(px(10.0))
        .gap(px(10.0))
        .child(ws_header)
        .child(quick_actions)
        .child(
            div()
                .id("desktop.sidebar.scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .on_scroll(cx.listener(|this, event: &ui::ScrollEvent, _, cx| {
                    let dy: f32 = event.delta.pixel_delta(px(20.0)).y.into();
                    let max_scroll = this.sidebar_rows.max_scroll();
                    this.state.sidebar.scroll_y =
                        (this.state.sidebar.scroll_y - dy).clamp(0.0, max_scroll);
                    cx.notify();
                }))
                .child(div().w_full().mt(px(-sidebar.scroll_y)).child(tree_col)),
        )
        .child(footer)
}
