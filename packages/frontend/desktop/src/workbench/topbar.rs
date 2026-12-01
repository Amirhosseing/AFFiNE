//! Top workbench header bar and segmented mode switcher for [`super::DesktopShellView`].

use ui::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, svg,
};

use crate::{
    CHEVRON_LEFT_SVG, CHEVRON_RIGHT_SVG, DOC_ICON_SVG, DesktopFlexExt, DesktopPalette,
    EDGELESS_ICON_SVG, INFO_ICON_SVG, PEEK_ICON_SVG, SIDEBAR_TOGGLE_SVG, SPLIT_ICON_SVG,
    STAR_FILLED_SVG, STAR_ICON_SVG, split_view::DocViewMode,
};

use super::DesktopShellView;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_topbar(
    active_title: &str,
    active_doc_id: Option<String>,
    active_mode: DocViewMode,
    is_fav: bool,
    can_back: bool,
    can_fwd: bool,
    is_readonly_sqlite: bool,
    is_split: bool,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement + use<> {
    // Top Workbench bar
    let topbar = div()
        .id("desktop.workbench.topbar")
        .snapshot("desktop.workbench.topbar", Some("desktop.workbench"))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .h(px(48.0))
        .px(px(14.0))
        .flex_shrink(0.0)
        .bg(palette.bg_canvas)
        .border_b_1()
        .border_color(palette.border)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(icon_btn(
                    "desktop.topbar.sidebar_toggle",
                    SIDEBAR_TOGGLE_SVG,
                    false,
                    palette,
                    cx.listener(|this, _, _, cx| {
                        this.state.sidebar.toggle_open();
                        cx.notify();
                    }),
                ))
                .child(icon_btn(
                    "desktop.topbar.nav_back",
                    CHEVRON_LEFT_SVG,
                    !can_back,
                    palette,
                    cx.listener(|this, _, _, cx| {
                        this.state.split.active_mut().go_back();
                        cx.notify();
                    }),
                ))
                .child(icon_btn(
                    "desktop.topbar.nav_forward",
                    CHEVRON_RIGHT_SVG,
                    !can_fwd,
                    palette,
                    cx.listener(|this, _, _, cx| {
                        this.state.split.active_mut().go_forward();
                        cx.notify();
                    }),
                ))
                .child(
                    div()
                        .pl(px(4.0))
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette.text_primary)
                        .child(active_title.to_string()),
                )
                .when_some(active_doc_id.clone(), |el, doc_id| {
                    let fav_btn = div()
                        .id("desktop.topbar.favorite")
                        .w(px(28.0))
                        .h(px(28.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(is_readonly_sqlite, |el| el.opacity(0.4))
                        .child(
                            svg()
                                .data(if is_fav {
                                    STAR_FILLED_SVG
                                } else {
                                    STAR_ICON_SVG
                                })
                                .w(px(15.0))
                                .h(px(15.0))
                                .text_color(if is_fav {
                                    ui::hsla(0.11, 0.92, 0.52, 1.0)
                                } else {
                                    palette.text_muted
                                }),
                        );
                    el.child(if is_readonly_sqlite {
                        fav_btn
                    } else {
                        fav_btn.on_click(cx.listener(move |this, _, _, cx| {
                            this.state.store.toggle_favorite(&doc_id);
                            cx.notify();
                        }))
                    })
                })
                .when(is_readonly_sqlite, |el| {
                    el.child(crate::pane_render::render_readonly_sqlite_badge(palette))
                }),
        )
        .child(
            // Page / Edgeless segmented switcher
            div()
                .id("desktop.topbar.mode_switch")
                .snapshot(
                    "desktop.topbar.mode_switch",
                    Some("desktop.workbench.topbar"),
                )
                .flex()
                .flex_row()
                .items_center()
                .p(px(3.0))
                .gap(px(2.0))
                .rounded(px(9.0))
                .bg(palette.bg_pill)
                .child(mode_pill(
                    "desktop.topbar.mode.page",
                    DOC_ICON_SVG,
                    "Page",
                    active_mode == DocViewMode::Page,
                    DocViewMode::Page,
                    palette,
                    cx,
                ))
                .child(mode_pill(
                    "desktop.topbar.mode.edgeless",
                    EDGELESS_ICON_SVG,
                    "Edgeless",
                    active_mode == DocViewMode::Edgeless,
                    DocViewMode::Edgeless,
                    palette,
                    cx,
                )),
        )
        .child(
            // Right action buttons: Peek, Split View, DocInfo/Outline
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .id("desktop.topbar.peek_ref")
                        .h(px(28.0))
                        .px(px(9.0))
                        .rounded(px(7.0))
                        .bg(palette.bg_pill)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .text_size(px(12.0))
                        .text_color(palette.text_secondary)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(doc_id) = this.state.resolve_peek_target() {
                                this.state.open_peek_view(&doc_id);
                                cx.notify();
                            }
                        }))
                        .child(
                            svg()
                                .data(PEEK_ICON_SVG)
                                .w(px(14.0))
                                .h(px(14.0))
                                .text_color(palette.text_secondary),
                        )
                        .child("Peek"),
                )
                .child(
                    div()
                        .id("desktop.topbar.split_btn")
                        .snapshot("desktop.topbar.split_btn", Some("desktop.workbench.topbar"))
                        .h(px(28.0))
                        .px(px(9.0))
                        .rounded(px(7.0))
                        .bg(if is_split {
                            palette.accent_soft
                        } else {
                            palette.bg_pill
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if is_split {
                            palette.accent
                        } else {
                            palette.text_secondary
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.editor_host.sync_all(&mut this.state.store, cx);
                            if this.state.split.is_split() {
                                while this.state.split.panes.len() > 1 {
                                    let last = this.state.split.panes.len() - 1;
                                    this.state.split.close_pane(last);
                                }
                            } else {
                                this.state.open_split_edgeless_for_active_doc();
                            }
                            cx.notify();
                        }))
                        .child(
                            svg()
                                .data(SPLIT_ICON_SVG)
                                .w(px(14.0))
                                .h(px(14.0))
                                .text_color(if is_split {
                                    palette.accent
                                } else {
                                    palette.text_secondary
                                }),
                        )
                        .child(if is_split { "Split On" } else { "Split" }),
                )
                .child(icon_btn(
                    "desktop.topbar.inspector_toggle",
                    INFO_ICON_SVG,
                    false,
                    palette,
                    cx.listener(|this, _, _, cx| {
                        this.state.toggle_inspector();
                        cx.notify();
                    }),
                )),
        );

    topbar
}

fn icon_btn(
    id: &'static str,
    icon: &'static [u8],
    disabled: bool,
    palette: DesktopPalette,
    on_click: impl Fn(&ui::ClickEvent, &mut Window, &mut ui::App) + 'static,
) -> ui::Stateful<ui::Div> {
    div()
        .id(id)
        .w(px(28.0))
        .h(px(28.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .on_click(on_click)
        .child(
            svg()
                .data(icon)
                .w(px(15.0))
                .h(px(15.0))
                .text_color(if disabled {
                    palette.border_strong
                } else {
                    palette.text_secondary
                }),
        )
}

fn mode_pill(
    id: &'static str,
    icon: &'static [u8],
    label: &'static str,
    active: bool,
    mode: DocViewMode,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> ui::Stateful<ui::Div> {
    div()
        .id(id)
        .h(px(26.0))
        .px(px(10.0))
        .rounded(px(6.0))
        .bg(if active {
            palette.bg_elevated
        } else {
            ui::hsla(0.0, 0.0, 0.0, 0.0)
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .text_size(px(12.0))
        .font_weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            palette.text_primary
        } else {
            palette.text_muted
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.state.split.active_mut().set_mode(mode);
            cx.notify();
        }))
        .child(
            svg()
                .data(icon)
                .w(px(13.0))
                .h(px(13.0))
                .text_color(if active {
                    palette.accent
                } else {
                    palette.text_muted
                }),
        )
        .child(label)
}
