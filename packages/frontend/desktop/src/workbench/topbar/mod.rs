//! Document headers and window-level desktop controls.

mod menu;
mod tabs;
mod title;

pub(super) use menu::{HeaderOverlay, render_header_overlay};
pub(super) use tabs::{ThreePaneDrag, render_app_tabs, render_split_dividers};
pub(super) use title::TitleEdit;

use ui::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px, svg,
};

use super::{DesktopShellView, backdrop, interaction};
use crate::{
    CLOSE_ICON_SVG, DOC_ICON_SVG, DesktopFlexExt, DesktopPalette, EDGELESS_ICON_SVG, INFO_ICON_SVG,
    SIDEBAR_TOGGLE_SVG, STAR_FILLED_SVG,
    split_view::{DocViewMode, PaneId},
};

pub(super) const HEADER_HEIGHT: f32 = 52.0;
pub(super) const APP_TABS_HEIGHT: f32 = 40.0;
pub(super) const SPLIT_BREAKPOINT: f32 = 640.0;

#[derive(Clone, PartialEq, Eq)]
struct DocTarget {
    workspace: String,
    pane: PaneId,
    tab: u64,
    doc: String,
}

impl DocTarget {
    fn pane_index(&self, shell: &DesktopShellView) -> Option<usize> {
        (shell.state.store.active_workspace().id == self.workspace)
            .then(|| {
                shell.state.split.panes.iter().position(|pane| {
                    pane.id == self.pane
                        && pane.active_tab().id == self.tab
                        && pane.active_route().doc_id() == Some(self.doc.as_str())
                })
            })
            .flatten()
    }

    fn activate(&self, shell: &mut DesktopShellView) -> bool {
        let Some(index) = self.pane_index(shell) else {
            return false;
        };
        shell.state.split.focus_pane(index);
        true
    }
}

pub(super) fn button(
    id: impl Into<SharedString>,
    disabled: bool,
    palette: DesktopPalette,
    on_click: impl Fn(&ui::ClickEvent, &mut Window, &mut ui::App) + 'static,
) -> Stateful<ui::Div> {
    button_with_hover(id, disabled, palette.bg_hover, palette, on_click)
}

fn button_with_hover(
    id: impl Into<SharedString>,
    disabled: bool,
    hover: ui::Hsla,
    palette: DesktopPalette,
    on_click: impl Fn(&ui::ClickEvent, &mut Window, &mut ui::App) + 'static,
) -> Stateful<ui::Div> {
    let id = id.into();
    let element = div()
        .id(id.clone())
        .snapshot(id, Some("desktop.workbench.topbar"))
        .h(px(32.0))
        .flex_shrink(0.0)
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center();
    if disabled {
        element.opacity(0.3).cursor(ui::CursorStyle::Arrow)
    } else {
        element
            .tab_index(0)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .focus_visible(move |s| s.bg(palette.bg_active))
            .on_click(on_click)
    }
}

fn glyph(icon: &'static [u8], color: ui::Hsla) -> impl IntoElement {
    svg().data(icon).w(px(18.0)).h(px(18.0)).text_color(color)
}

fn icon_button(
    id: impl Into<SharedString>,
    icon: &'static [u8],
    disabled: bool,
    palette: DesktopPalette,
    on_click: impl Fn(&ui::ClickEvent, &mut Window, &mut ui::App) + 'static,
) -> Stateful<ui::Div> {
    button(id, disabled, palette, on_click)
        .w(px(32.0))
        .child(glyph(icon, palette.text_secondary))
}

pub(super) fn sidebar_switch(
    id: &'static str,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> Stateful<ui::Div> {
    icon_button(
        id,
        SIDEBAR_TOGGLE_SVG,
        false,
        palette,
        cx.listener(|this, _, _, cx| {
            this.state.sidebar.toggle_open();
            cx.notify();
        }),
    )
}

pub(super) struct HeaderPosition {
    pub index: usize,
    pub first: bool,
    pub last: bool,
    pub split_visible: bool,
    pub width: f32,
    pub right: f32,
    pub bottom: f32,
}

pub(super) fn render_detail_header(
    shell: &DesktopShellView,
    position: HeaderPosition,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement + use<> {
    let HeaderPosition {
        index,
        first,
        last,
        split_visible,
        width,
        right,
        bottom,
    } = position;
    let pane = &shell.state.split.panes[index];
    let mode = pane.active_mode();
    let route = pane.active_route();
    let narrow = width < 500.0;
    let inset = if width < 360.0 { 8.0 } else { 16.0 };
    let id = |name: &str| -> SharedString {
        if index == 0 {
            format!("desktop.topbar.{name}").into()
        } else {
            format!("desktop.pane.{index}.topbar.{name}").into()
        }
    };
    let header_id = if index == 0 {
        SharedString::from("desktop.workbench.topbar")
    } else {
        format!("desktop.pane.{index}.topbar").into()
    };
    let mut header = div()
        .id(header_id.clone())
        .snapshot(header_id, Some("desktop.workbench"))
        .relative()
        .flex()
        .items_center()
        .w_full()
        .h(px(HEADER_HEIGHT))
        .flex_shrink(0.0)
        .gap(px(if narrow { 4.0 } else { 8.0 }))
        .px(px(inset))
        .bg(palette.bg_canvas)
        .text_color(palette.text_primary)
        .border_b(px(0.5))
        .border_color(palette.border);
    if first && !shell.state.sidebar.open {
        header = header.child(sidebar_switch("desktop.topbar.sidebar_toggle", palette, cx));
    }
    let close_split = if split_visible {
        let pane_id = pane.id;
        let active = shell.state.split.active_pane == index;
        let indicator = button(
            id("split_indicator"),
            false,
            palette,
            cx.listener(move |this, _, _, cx| {
                if let Some(index) = this
                    .state
                    .split
                    .panes
                    .iter()
                    .position(|pane| pane.id == pane_id)
                {
                    this.state.split.focus_pane(index);
                    cx.notify();
                }
            }),
        )
        .w(px(36.0))
        .h(px(12.0))
        .gap(px(3.0))
        .children((0..3).map(|_| {
            div().w(px(3.0)).h(px(3.0)).rounded(px(1.5)).bg(if active {
                palette.accent
            } else {
                palette.border_strong
            })
        }));
        header = header.child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right(px(0.0))
                .flex()
                .justify_center()
                .child(indicator),
        );
        Some(icon_button(
            id("close_split"),
            CLOSE_ICON_SVG,
            false,
            palette,
            cx.listener(move |this, _, window, cx| {
                if let Some(index) = this
                    .state
                    .split
                    .panes
                    .iter()
                    .position(|pane| pane.id == pane_id)
                {
                    this.sync_editors(cx);
                    this.state.split.close_pane(index);
                    window.focus(&this.focus_handle, cx);
                    cx.notify();
                }
            }),
        ))
    } else {
        None
    };
    let title_label = |name: String| {
        div()
            .truncate()
            .text_size(px(16.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(palette.text_primary)
            .child(name)
    };
    let Some(entry) = route.doc_id().and_then(|id| shell.state.store.get_doc(id)) else {
        return header
            .child(title_label(shell.state.route_title(route)))
            .child(div().flex_1())
            .children(close_split);
    };
    let target = DocTarget {
        workspace: shell.state.store.active_workspace().id.clone(),
        pane: pane.id,
        tab: pane.active_tab().id,
        doc: entry.meta.id.clone(),
    };
    let readonly = shell.state.store.is_readonly_sqlite();
    let writable = !readonly && !entry.meta.trashed && entry.is_hydrated();
    let mut modes = div()
        .id(id("mode_switch"))
        .snapshot(id("mode_switch"), Some("desktop.workbench.topbar"))
        .p(px(4.0))
        .gap(px(8.0))
        .flex()
        .flex_shrink(0.0)
        .rounded(px(8.0))
        .bg(palette.bg_pill);
    for (choice, name, icon) in [
        (DocViewMode::Page, "mode.page", DOC_ICON_SVG),
        (DocViewMode::Edgeless, "mode.edgeless", EDGELESS_ICON_SVG),
    ] {
        if entry.meta.trashed && mode != choice {
            continue;
        }
        let target = target.clone();
        let btn = icon_button(
            id(name),
            icon,
            false,
            palette,
            cx.listener(move |this, _, _, cx| {
                if target.activate(this) && this.state.split.active().active_mode() != choice {
                    this.sync_editors(cx);
                    this.state.split.active_mut().set_mode(choice);
                    cx.notify();
                }
            }),
        )
        .w(px(24.0))
        .h(px(24.0))
        .rounded(px(4.0))
        .when(mode == choice, |el| el.bg(palette.bg_elevated));
        modes = modes.child(btn);
    }
    header = header.child(modes);
    let mut title = div().flex().items_center().min_w_0().gap(px(4.0));
    if let Some(edit) = &shell.title_edit
        && edit.target == target
    {
        title = title.flex_1().child(edit.input.clone());
    } else {
        let label = title_label(shell.state.route_title(route));
        title = if writable {
            let target = target.clone();
            let original = entry.meta.title.clone();
            title.child(
                button(
                    id("title"),
                    false,
                    palette,
                    cx.listener(move |this, _, window, cx| {
                        this.begin_title_edit(
                            target.clone(),
                            original.clone(),
                            palette,
                            window,
                            cx,
                        );
                    }),
                )
                .flex_shrink(1.0)
                .min_w_0()
                .px(px(4.0))
                .child(label),
            )
        } else {
            title.child(label)
        };
    }
    header = header.child(title);
    if readonly {
        header = header.child(crate::pane_render::render_readonly_sqlite_badge(
            id("readonly_sqlite_badge"),
            palette,
        ));
    }
    if let Some(date) = &entry.meta.journal_date {
        header = header.child(
            div()
                .flex_shrink(0.0)
                .text_size(px(12.0))
                .text_color(palette.text_secondary)
                .child(if date == &shell.state.today_date {
                    "Today".into()
                } else {
                    date.clone()
                }),
        );
        if date != &shell.state.today_date {
            let target = target.clone();
            let today_disabled = today_journal_button_disabled(
                &shell.state.store,
                shell.state.today_date.as_str(),
                readonly,
            );
            header = header.child(
                button(
                    id("today"),
                    today_disabled,
                    palette,
                    cx.listener(move |this, _, _, cx| {
                        if target.activate(this) {
                            this.sync_editors(cx);
                            this.state.open_today_journal();
                            cx.notify();
                        }
                    }),
                )
                .px(px(4.0))
                .text_size(px(12.0))
                .text_color(palette.accent)
                .child("Today"),
            );
        }
    }
    if entry.meta.is_favorite && !narrow {
        header = header.child(glyph(STAR_FILLED_SVG, palette.accent));
    }
    header = header.child(div().flex_1().min_w_0());
    if !narrow {
        header = header.child(share_button(id("share"), target.clone(), palette, cx));
    }
    if mode == DocViewMode::Edgeless {
        let target = target.clone();
        header = header.child(
            button(
                id("present"),
                false,
                palette,
                cx.listener(move |this, _, window, cx| {
                    if target.activate(this) {
                        window.toggle_fullscreen();
                        cx.notify();
                    }
                }),
            )
            .px(px(6.0))
            .text_size(px(13.0))
            .text_color(palette.text_secondary)
            .child("Present"),
        );
    }
    let menu_target = target.clone();
    let control_width = if narrow { 36.0 } else { 40.0 };
    let controls_from_more = 1 + u8::from(last) + u8::from(split_visible);
    let menu_right = right - inset - control_width * f32::from(controls_from_more);
    header = header.child(icon_button(
        id("more"),
        ui_tokens::icons::MORE_HORIZONTAL.svg.as_bytes(),
        false,
        palette,
        cx.listener(move |this, _, window, cx| {
            if menu_target.activate(this) {
                this.show_header_overlay(
                    HeaderOverlay::menu(menu_target.clone(), menu_right, bottom, narrow),
                    window,
                    cx,
                );
            }
        }),
    ));
    let info_target = target;
    header = header.child(icon_button(
        id("doc_info"),
        INFO_ICON_SVG,
        false,
        palette,
        cx.listener(move |this, _, window, cx| {
            if info_target.activate(this) {
                this.show_header_overlay(HeaderOverlay::info(info_target.clone()), window, cx);
            }
        }),
    ));
    if last {
        header = header.child(icon_button(
            id("inspector_toggle"),
            SIDEBAR_TOGGLE_SVG,
            false,
            palette,
            cx.listener(|this, _, _, cx| {
                this.state.toggle_inspector();
                cx.notify();
            }),
        ));
    }
    header.children(close_split)
}

fn today_journal_button_disabled(
    store: &crate::doc_store::DesktopDocStore,
    today_date: &str,
    readonly: bool,
) -> bool {
    readonly
        && !store.docs.values().any(|entry| {
            !entry.meta.trashed && entry.meta.journal_date.as_deref() == Some(today_date)
        })
}

fn share_button(
    id: SharedString,
    target: DocTarget,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> Stateful<ui::Div> {
    button_with_hover(
        id,
        false,
        palette.accent.opacity(0.88),
        palette,
        cx.listener(move |this, _, window, cx| {
            if target.activate(this) {
                this.show_header_overlay(HeaderOverlay::share(target.clone()), window, cx);
            }
        }),
    )
    .px(px(8.0))
    .gap(px(4.0))
    .bg(palette.accent)
    .text_size(px(13.0))
    .text_color(ui::white())
    .child(glyph(ui_tokens::icons::LOCK.svg.as_bytes(), ui::white()))
    .child("Share")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use affine_store::directory::DocMode;
    use image::GenericImageView;
    use ui::{
        AppContext, Application, Bounds, HeadlessPlatform, WindowBounds, WindowHandle,
        WindowOptions, point, size,
    };
    use ui_tokens::ThemeMode;

    use super::*;
    use crate::{
        DesktopAppState, DesktopRoute, register_desktop_fonts, sqlite_loader::SqliteLazyBacking,
    };

    fn relative_luminance([r, g, b, _]: [u8; 4]) -> f32 {
        let linear = |channel: u8| {
            let channel = f32::from(channel) / 255.0;
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    #[test]
    fn non_document_topbar_titles_have_contrast_in_dark_theme() {
        let platform = HeadlessPlatform::new(1280, 800, 1.0);
        let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
        let shell = app.update(|cx| {
            register_desktop_fonts(cx).expect("desktop fonts");
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.0), px(0.0)),
                        size(px(1280.0), px(800.0)),
                    ))),
                    ..WindowOptions::default()
                },
                |_, cx| {
                    cx.new(|cx| {
                        let mut state =
                            DesktopAppState::seed_showcase(ThemeMode::Dark, "2026-12-02");
                        state.web_chrome = true;
                        DesktopShellView::new(state, cx)
                    })
                },
            )
            .expect("desktop window")
        });
        let window = platform.windows().pop().expect("headless window");

        for route in [
            DesktopRoute::Trash,
            DesktopRoute::AllDocs,
            DesktopRoute::Journals,
        ] {
            app.update(|cx| {
                shell
                    .update(cx, |view, _, cx| {
                        view.state.navigate_active_pane(route.clone());
                        cx.notify();
                    })
                    .expect("navigate to route");
            });
            window.request_frame();
            platform.run_until_parked();

            app.update(|cx| {
                shell
                    .update(cx, |_, window, _| {
                        let header =
                            window.frame_snapshot().elements["desktop.workbench.topbar"].bounds;
                        assert_eq!(header.y, 0.0);
                        let sidebar_width = header.x as u32;
                        assert!(sidebar_width > 0);
                        let frame = window.render_to_image().expect("offscreen frame");
                        assert_eq!(frame.dimensions(), (1280, 800));

                        // Sample the canvas to the right of the title.
                        let background =
                            relative_luminance(frame.get_pixel(sidebar_width + 160, 26).0);
                        let title_pixels = frame.view(sidebar_width + 12, 12, 148, 28);
                        let bright_pixels = title_pixels
                            .pixels()
                            .filter(|(_, _, pixel)| {
                                (relative_luminance(pixel.0) + 0.05) / (background + 0.05) >= 4.5
                            })
                            .count();
                        assert!(
                            bright_pixels >= 20,
                            "{route:?} title has only {bright_pixels} pixels with 4.5:1 contrast"
                        );
                    })
                    .expect("read topbar frame");
            });
        }
    }

    fn legacy_today_button_disabled(
        store: &crate::doc_store::DesktopDocStore,
        today_date: &str,
        readonly: bool,
    ) -> bool {
        let today_exists = store
            .journal_docs()
            .iter()
            .any(|doc| doc.journal_date.as_deref() == Some(today_date));
        readonly && !today_exists
    }

    #[test]
    fn topbar_today_journal_predicate_matches_legacy_and_skips_view_builds() {
        let cases = [
            (
                "ordinary_page",
                Some(DesktopRoute::Doc("doc-arch".into())),
                false,
                false,
            ),
            (
                "ordinary_page_ro",
                Some(DesktopRoute::Doc("doc-arch".into())),
                true,
                false,
            ),
            ("past_journal_no_today", None, false, false),
            ("past_journal_no_today_ro", None, true, true),
            ("past_journal_with_today", None, true, false),
            ("trash_route", Some(DesktopRoute::Trash), true, false),
            ("empty_workspace", None, true, true),
        ];

        for (label, route_override, readonly, expect_disabled_on_past) in cases {
            let mut state = if label == "empty_workspace" {
                let mut s = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
                s.store.docs.clear();
                s
            } else {
                DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02")
            };

            if label.starts_with("past_journal_no_today") {
                let today_ids: Vec<String> = state
                    .store
                    .docs
                    .iter()
                    .filter(|(_, e)| e.meta.journal_date.as_deref() == Some("2026-12-02"))
                    .map(|(id, _)| id.clone())
                    .collect();
                for id in today_ids {
                    state.store.docs.remove(&id);
                }
                state.store.create_doc(
                    "Journal 2026-12-01",
                    DocMode::Page,
                    Some("2026-12-01".into()),
                    1_000,
                );
            } else if label == "past_journal_with_today" {
                state.store.create_doc(
                    "Journal 2026-12-01",
                    DocMode::Page,
                    Some("2026-12-01".into()),
                    1_000,
                );
            }

            if readonly {
                state.store.sqlite_backing = Some(SqliteLazyBacking::new(
                    PathBuf::from("readonly.affine"),
                    "ws-ro",
                    0,
                ));
            }
            if let Some(route) = route_override {
                state.navigate_active_pane(route);
            }

            let builds_before = state.store.derived_work().view_builds;
            let actual = today_journal_button_disabled(
                &state.store,
                state.today_date.as_str(),
                state.store.is_readonly_sqlite(),
            );
            assert_eq!(
                state.store.derived_work().view_builds,
                builds_before,
                "{label}: zero-alloc predicate must not build derived views"
            );

            let expected = legacy_today_button_disabled(
                &state.store,
                state.today_date.as_str(),
                state.store.is_readonly_sqlite(),
            );
            assert_eq!(actual, expected, "{label}");
            if label.starts_with("past_journal") || label == "empty_workspace" {
                assert_eq!(actual, expect_disabled_on_past, "{label}");
            }
        }
    }

    #[test]
    fn topbar_today_button_and_journals_view_open_same_smallest_id_doc() {
        for readonly in [false, true] {
            let platform = HeadlessPlatform::new(1280, 800, 1.0);
            let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
            let mut yesterday_id = String::new();
            let mut older_today_id = String::new();
            let shell: WindowHandle<DesktopShellView> = app.update(|cx| {
                register_desktop_fonts(cx).expect("desktop fonts");
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.0), px(0.0)),
                            size(px(1280.0), px(800.0)),
                        ))),
                        ..WindowOptions::default()
                    },
                    |_, cx| {
                        cx.new(|cx| {
                            let mut state =
                                DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
                            state
                                .store
                                .docs
                                .get_mut("doc-journal-today")
                                .expect("seeded today journal")
                                .meta
                                .updated_at_ms = 9_999_999_999_000;
                            yesterday_id = state.store.create_doc(
                                "Journal 2026-12-01",
                                DocMode::Page,
                                Some("2026-12-01".into()),
                                1_000,
                            );
                            older_today_id = state.store.create_doc(
                                "Journal 2026-12-02 Older",
                                DocMode::Page,
                                Some("2026-12-02".into()),
                                1_000,
                            );
                            assert_eq!(older_today_id, "doc-102");
                            assert!(older_today_id.as_str() < "doc-journal-today");
                            if readonly {
                                state.store.sqlite_backing = Some(SqliteLazyBacking::new(
                                    PathBuf::from("readonly.affine"),
                                    "ws-ro",
                                    0,
                                ));
                            }
                            state.navigate_active_pane(DesktopRoute::Journals);
                            DesktopShellView::new(state, cx)
                        })
                    },
                )
                .expect("desktop window")
            });
            let window = platform.windows().pop().expect("headless window");
            window.request_frame();

            let journals_open_center = app.update(|cx| {
                shell
                    .update(cx, |_, window, _| {
                        let open_btn = &window.frame_snapshot().elements["desktop.journals.open"];
                        assert_eq!(open_btn.text.as_deref(), Some("Journal 2026-12-02 Older"));
                        let bounds = open_btn.bounds;
                        point(
                            px(bounds.x + bounds.width * 0.5),
                            px(bounds.y + bounds.height * 0.5),
                        )
                    })
                    .expect("journals view")
            });
            window.simulate_click(journals_open_center);
            window.request_frame();

            let topbar_today_center = app.update(|cx| {
                shell
                    .update(cx, |shell, _, cx| {
                        assert_eq!(
                            shell.state.split.active().active_route().doc_id(),
                            Some("doc-102")
                        );
                        shell
                            .state
                            .navigate_active_pane(DesktopRoute::Doc(yesterday_id.clone()));
                        cx.notify();
                    })
                    .expect("navigate yesterday");
            });
            window.request_frame();
            let _ = topbar_today_center;
            let today_btn_center = app.update(|cx| {
                shell
                    .update(cx, |_, window, _| {
                        let today_btn = &window.frame_snapshot().elements["desktop.topbar.today"];
                        assert!(today_btn.interactive);
                        let bounds = today_btn.bounds;
                        point(
                            px(bounds.x + bounds.width * 0.5),
                            px(bounds.y + bounds.height * 0.5),
                        )
                    })
                    .expect("topbar today")
            });
            window.simulate_click(today_btn_center);
            window.request_frame();

            app.update(|cx| {
                shell
                    .update(cx, |shell, _, _| {
                        assert_eq!(
                            shell.state.split.active().active_route().doc_id(),
                            Some("doc-102")
                        );
                    })
                    .expect("topbar result");
            });
        }
    }
}
