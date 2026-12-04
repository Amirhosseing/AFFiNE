//! Desktop settings navigation and its responsive modal.

mod controls;
mod font_size;
mod pages;

use affine_store::directory::DocMode;
use ui::{
    App, ClickEvent, Context, Entity, FocusHandle, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, StatefulInteractiveElement, Styled, WeakEntity, Window, div, px, svg,
};
use ui_tokens::FONT_SANS;

pub(crate) use controls::page_width_picker;
use controls::{FocusStops, ScrollRegion, button, focus_stop, navigation, scroll_area};
use pages::Page;

use crate::{
    CLOSE_ICON_SVG, DesktopFlexExt, DesktopPalette,
    doc_store::DesktopDocStore,
    draft_store::{ComposerDraftStore, DesktopDraftBackend},
    rgba_to_hsla,
    state::ThemePreference,
    workbench::{DesktopShellView, backdrop},
};

const SIDEBAR_WIDTH: f32 = 216.0;
const MODAL_ID: &str = "desktop.settings.modal";

pub(crate) fn new_doc_default_mode(state: &crate::DesktopAppState) -> DocMode {
    state.default_doc_mode
}

pub(super) struct SettingsModal {
    pub(super) shell: Entity<DesktopShellView>,
    focus: FocusHandle,
    pub(super) palette: DesktopPalette,
    pub(super) pref: ThemePreference,
}

pub(crate) fn render_settings_modal(
    pref: ThemePreference,
    _store: &DesktopDocStore,
    _draft_store: &ComposerDraftStore<DesktopDraftBackend>,
    focus: &FocusHandle,
    _size: (f32, f32),
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement + use<> {
    ui::ViewElement::new(SettingsModal {
        shell: cx.entity(),
        focus: focus.clone(),
        palette,
        pref,
    })
}

fn dismiss(
    shell: WeakEntity<DesktopShellView>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window, app| {
        let _ = shell.update(app, |view, cx| view.dismiss_modal(window, cx));
    }
}

impl RenderOnce for SettingsModal {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let compact = vw < 720.0;
        let width = (vw - if compact { 32.0 } else { 48.0 }).clamp(0.0, 920.0);
        let height = (vh - if compact { 32.0 } else { 64.0 }).clamp(0.0, 680.0);
        let selection =
            window.use_keyed_state("desktop.settings.selection", app, |_, _| Page::Appearance);
        let page = *selection.read(app);
        let mode = self.shell.read(app).state().theme;
        let palette = self.palette;
        let shell = self.shell.downgrade();
        let theme = crate::theme_tokens_for(mode);
        let mut stops = FocusStops::default();
        let nav_scroll = (!compact)
            .then(|| ScrollRegion::use_state("desktop.settings.navigation.state", window, app));
        stops.set_scroll(nav_scroll.clone());
        let nav = navigation(
            page,
            &selection,
            (palette, mode),
            nav_scroll.as_ref(),
            &mut stops,
            window,
            app,
        );
        let page_scroll = ScrollRegion::use_state(page.id(), window, app);
        stops.set_scroll(Some(page_scroll.clone()));
        let body = div()
            .flex()
            .flex_col()
            .items_center()
            .w_full()
            .flex_shrink(0.0)
            .p(px(if compact { 16.0 } else { 24.0 }))
            .pt(px(if compact { 20.0 } else { 40.0 }))
            .child(self.render_page(page, width < 800.0, &mut stops, window, app));
        let pane = scroll_area("desktop.settings.scroll", &page_scroll, body)
            .flex_1()
            .min_w_0();
        stops.set_scroll(None);
        let close_focus = focus_stop("desktop.settings.close", &mut stops, window, app).handle;
        let close_down = close_focus.clone();
        let close_key_shell = shell.clone();
        let modal = div()
            .id(MODAL_ID)
            .snapshot(MODAL_ID, Some("desktop.shell.root"))
            .relative()
            .w(px(width))
            .h(px(height))
            .track_focus(&self.focus)
            .capture_key_down(move |event, window, app| {
                let m = &event.keystroke.modifiers;
                if event.keystroke.key == "tab"
                    && !m.control
                    && !m.alt
                    && !m.platform
                    && stops.step(m.shift, window, app)
                {
                    window.prevent_default();
                    app.stop_propagation();
                }
            })
            .occlude()
            .overflow_hidden()
            .rounded(px(12.0))
            .bg(rgba_to_hsla(theme.background_overlay_panel))
            .border_1()
            .border_color(palette.border)
            .shadow(crate::theme_shadow(mode, "--affine-popover-shadow"))
            .font_family(FONT_SANS)
            .text_color(palette.text_primary)
            .flex();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(backdrop(
                "desktop.settings.backdrop",
                DesktopPalette {
                    scrim: rgba_to_hsla(theme.background_modal),
                    ..palette
                },
                dismiss(shell.clone()),
            ))
            .child(
                (if compact {
                    modal.flex_col()
                } else {
                    modal.flex_row()
                })
                .child(nav)
                .child(pane)
                .child(
                    button("desktop.settings.close")
                        .track_focus(&close_focus)
                        .snapshot_focused(close_focus.is_focused(window))
                        .border_1()
                        .border_color(ui::transparent_black())
                        .focus_visible(move |style| style.border_color(palette.accent))
                        .hover(move |style| style.bg(palette.hover_overlay))
                        .absolute()
                        .top(px(12.0))
                        .right(px(12.0))
                        .size(px(28.0))
                        .justify_center()
                        .on_mouse_down(ui::MouseButton::Left, move |_, window, app| {
                            window.focus(&close_down, app);
                        })
                        .on_click(dismiss(shell))
                        .on_key_down(move |event, window, app| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space")
                                && !event.keystroke.modifiers.modified()
                            {
                                let _ = close_key_shell
                                    .update(app, |view, cx| view.dismiss_modal(window, cx));
                                window.prevent_default();
                                app.stop_propagation();
                            }
                        })
                        .child(
                            svg()
                                .data(CLOSE_ICON_SVG)
                                .size(px(20.0))
                                .text_color(palette.text_primary),
                        ),
                ),
            )
    }
}

/// What saves the changes of the active workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkspaceStorage {
    /// A read-only SQLite backup file. It saves nothing.
    Backup,
    /// A connected session that syncs with its server.
    Server,
    /// A session writer of a store on this device, such as the IndexedDB store of Web Desktop.
    Device,
    /// No session writer. Changes stay in memory.
    Memory,
}

impl WorkspaceStorage {
    pub(crate) fn of(shell: &DesktopShellView) -> Self {
        let store = &shell.state().store;
        if store.is_readonly_sqlite() {
            Self::Backup
        } else if syncs_active_workspace(shell) {
            Self::Server
        } else if store.saves_active_workspace() {
            Self::Device
        } else {
            Self::Memory
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn syncs_active_workspace(shell: &DesktopShellView) -> bool {
    shell.syncs_active_workspace()
}

#[cfg(target_family = "wasm")]
fn syncs_active_workspace(_shell: &DesktopShellView) -> bool {
    false
}

pub(crate) struct WorkspaceSummary {
    pub(crate) name: String,
    pub(crate) sync: &'static str,
    /// The storage row of the web `Storage` page: what holds the workspace, and what that means.
    pub(crate) storage: (String, &'static str),
}

impl WorkspaceSummary {
    pub(crate) fn of(shell: &DesktopShellView) -> Self {
        let workspace = shell.state().store.active_workspace();
        Self::new(&workspace.name, WorkspaceStorage::of(shell))
    }

    fn new(name: &str, storage: WorkspaceStorage) -> Self {
        let (sync, storage, detail) = match storage {
            WorkspaceStorage::Backup => (
                "Read-only",
                "Read-only SQLite backup".to_owned(),
                "This workspace opens from a backup file. Changes are not saved to it.",
            ),
            // The session has a server, but the shell does not know if a sync completed.
            WorkspaceStorage::Server => (
                "Server sync configured",
                format!("{name} is configured for server sync"),
                "Local changes are saved on this device and sync with the configured server when connected.",
            ),
            WorkspaceStorage::Device => (
                "Local",
                format!("{name} is saved on this device"),
                "Changes are saved on this device only. They do not sync to AFFiNE Cloud.",
            ),
            WorkspaceStorage::Memory => (
                "In memory only",
                format!("{name} is an in-memory session"),
                "This session is not connected to storage. When it ends, your changes are lost.",
            ),
        };
        Self {
            name: name.to_owned(),
            sync,
            storage: (storage, detail),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use ui::{
        AppContext, Application, ApplicationHandle, Bounds, Context, HeadlessPlatform,
        HeadlessWindow, Pixels, Point, Window, WindowBounds, WindowHandle, WindowOptions, point,
        px, size,
    };
    use ui_tokens::ThemeMode;

    use crate::{DesktopAppState, DesktopModal, DesktopRoute, register_desktop_fonts};

    use super::*;

    struct Session {
        app: ApplicationHandle,
        window: HeadlessWindow,
        handle: WindowHandle<DesktopShellView>,
    }

    impl Session {
        fn new(width: u32, height: u32, theme: ThemeMode) -> Self {
            let platform = HeadlessPlatform::new(width, height, 1.0);
            let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
            let handle = app.update(|cx| {
                register_desktop_fonts(cx).expect("desktop fonts");
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.0), px(0.0)),
                            size(px(width as f32), px(height as f32)),
                        ))),
                        ..WindowOptions::default()
                    },
                    |_, cx| {
                        cx.new(|cx| {
                            let mut state = DesktopAppState::seed_showcase(theme, "2026-12-02");
                            state.navigate_active_pane(DesktopRoute::Trash);
                            state.open_settings();
                            DesktopShellView::new(state, cx)
                        })
                    },
                )
                .expect("desktop window")
            });
            let window = platform
                .windows()
                .into_iter()
                .next()
                .expect("headless window");
            window.request_frame();
            Self {
                app,
                window,
                handle,
            }
        }

        fn shell<T>(
            &self,
            f: impl FnOnce(&mut DesktopShellView, &mut Window, &mut Context<DesktopShellView>) -> T,
        ) -> T {
            self.app
                .update(|cx| self.handle.update(cx, f).expect("desktop view"))
        }

        fn bounds(&self, id: &str) -> Bounds<Pixels> {
            self.shell(|_, window, _| {
                let bounds = window.frame_snapshot().elements[id].bounds;
                Bounds::new(
                    point(px(bounds.x), px(bounds.y)),
                    size(px(bounds.width), px(bounds.height)),
                )
            })
        }

        fn click(&self, id: &str) {
            self.click_point(self.bounds(id).center());
        }

        fn click_point(&self, at: Point<Pixels>) {
            self.window.simulate_click(at);
            self.window.request_frame();
        }

        fn capture(&self, path: &Path) {
            self.shell(|_, window, _| {
                window
                    .render_to_image()
                    .expect("offscreen render")
                    .save(path)
                    .expect("saving frame");
            });
        }
    }

    #[test]
    fn settings_layout_navigation_theme_and_dismissal() {
        let evidence = std::env::var_os("AFFINE_SETTINGS_EVIDENCE").map(std::path::PathBuf::from);
        if let Some(dir) = &evidence {
            std::fs::create_dir_all(dir).expect("settings evidence folder");
        }
        for (width, height, panel_width, panel_height) in [
            (1280, 800, 920.0, 680.0),
            (720, 560, 672.0, 496.0),
            (390, 844, 358.0, 680.0),
            (320, 640, 288.0, 608.0),
        ] {
            for (name, theme) in [("light", ThemeMode::Light), ("dark", ThemeMode::Dark)] {
                let app = Session::new(width, height, theme);
                let panel = app.bounds(MODAL_ID);
                assert_eq!(panel.size, size(px(panel_width), px(panel_height)));
                assert_eq!(
                    panel.center(),
                    point(px(width as f32 / 2.0), px(height as f32 / 2.0))
                );
                if width >= 720 {
                    assert_eq!(
                        app.bounds("desktop.settings.navigation").size.width,
                        px(SIDEBAR_WIDTH)
                    );
                }
                for page in Page::ALL {
                    let tab = app.bounds(page.id());
                    assert!(tab.left() >= panel.left() && tab.right() <= panel.right());
                    assert!(tab.top() >= panel.top() && tab.bottom() <= panel.bottom());
                    app.click(page.id());
                    if let Some(dir) = &evidence
                        && width != 720
                    {
                        app.capture(&dir.join(format!(
                            "after-{width}x{height}-{name}-{}.png",
                            page.labels().0.to_lowercase()
                        )));
                    }
                }
                app.click(Page::Editor.id());
                app.shell(|view, _, _| {
                    assert_eq!(new_doc_default_mode(view.state()), DocMode::Page)
                });
                for (id, mode) in [
                    ("desktop.settings.mode.edgeless", DocMode::Edgeless),
                    ("desktop.settings.mode.page", DocMode::Page),
                    ("desktop.settings.mode.edgeless", DocMode::Edgeless),
                ] {
                    app.click(id);
                    app.shell(|view, _, _| assert_eq!(new_doc_default_mode(view.state()), mode));
                }
                if let Some(dir) = &evidence
                    && width != 720
                {
                    app.capture(
                        &dir.join(format!("after-{width}x{height}-{name}-editor-edgeless.png")),
                    );
                }
                app.click(Page::Appearance.id());
                let picks = [
                    (
                        "desktop.settings.theme.dark",
                        ThemePreference::Dark,
                        ThemeMode::Dark,
                    ),
                    (
                        "desktop.settings.theme.light",
                        ThemePreference::Light,
                        ThemeMode::Light,
                    ),
                ];
                for (id, pref, mode) in picks {
                    app.click(id);
                    app.shell(|view, _, _| {
                        assert_eq!(view.state.theme_preference, pref);
                        assert_eq!(view.state.theme, mode);
                        assert_eq!(view.state.modal, Some(DesktopModal::Settings));
                    });
                }
                app.click("desktop.settings.theme.system");
                app.shell(|view, _, _| {
                    assert_eq!(view.state.theme_preference, ThemePreference::System);
                });
                app.click_point(point(panel.right() - px(4.0), panel.center().y));
                app.shell(|view, _, _| assert_eq!(view.state.modal, Some(DesktopModal::Settings)));
                app.click("desktop.settings.close");
                app.shell(|view, window, cx| {
                    assert_eq!(view.state.modal, None);
                    assert_eq!(new_doc_default_mode(view.state()), DocMode::Edgeless);
                    view.open_settings(window, cx);
                });
                app.window.request_frame();
                app.click_point(point(px(4.0), px(4.0)));
                app.shell(|view, _, _| assert_eq!(view.state.modal, None));
            }
        }
    }

    #[test]
    fn editor_page_width_prefers_document_overrides_in_single_and_split_views() {
        use crate::doc_store::PageWidth;

        let app = Session::new(1280, 800, ThemeMode::Light);
        const DOC: &str = "doc-arch";
        app.shell(|shell, _, cx| {
            shell
                .state
                .navigate_active_pane(DesktopRoute::Doc(DOC.into()));
            cx.notify();
        });
        app.window.request_frame();
        app.click(Page::Editor.id());
        let widths = |wide| {
            app.shell(|shell, _, cx| {
                shell
                    .state
                    .split
                    .panes
                    .iter()
                    .map(|pane| {
                        let editor = shell
                            .editor_host()
                            .pane_entity(pane.id)
                            .expect("pane editor");
                        let editor = editor.read(cx);
                        assert_eq!(editor.is_current_page_full_width(), wide);
                        editor.flow_layout().expect("page layout").width
                    })
                    .collect::<Vec<_>>()
            })
        };
        let standard = widths(false)[0];
        app.click("desktop.settings.page_width.full");
        assert!(widths(true)[0] > standard);
        app.click("desktop.settings.close");

        app.shell(|shell, window, cx| {
            shell.run_search_command(
                crate::QuickCommandId::SetPageWidth(PageWidth::Standard),
                window,
                cx,
            );
        });
        app.window.request_frame();
        assert_eq!(widths(false), [standard]);
        app.click("desktop.topbar.more");
        app.click("desktop.header.menu.split");
        assert_eq!(widths(false).len(), 2);

        app.click("desktop.pane.1.topbar.more");
        app.click("desktop.header.menu.doc_info");
        app.click("desktop.header.info.page_width.full");
        assert_eq!(widths(true).len(), 2);
        app.click("desktop.header.dialog.close");

        app.shell(|shell, _, cx| {
            shell.state.inspector_tab = Some(crate::DocInspectorTab::Info);
            cx.notify();
        });
        app.window.request_frame();
        app.click("desktop.inspector.page_width.standard");
        assert_eq!(widths(false).len(), 2);

        app.shell(|shell, _, cx| {
            shell.state.open_settings();
            cx.notify();
        });
        app.window.request_frame();
        app.click(Page::Editor.id());
        for (button, default) in [("standard", false), ("full", true)] {
            app.click(&format!("desktop.settings.page_width.{button}"));
            app.shell(|shell, _, _| {
                assert_eq!(shell.state.full_width_layout(), default);
                assert_eq!(
                    shell.state.store.get_doc(DOC).unwrap().meta.page_width,
                    Some(PageWidth::Standard)
                );
            });
            assert_eq!(widths(false).len(), 2);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn changing_theme_in_another_tab_preserves_saved_default_page_width() {
        use crate::{ThemePreference, quick_search::QuickCommandId, wasm_entry::TEST_PAGE_WIDTH};

        let tab_a = Session::new(1280, 800, ThemeMode::Light);
        let tab_b = Session::new(1280, 800, ThemeMode::Light);
        for tab in [&tab_a, &tab_b] {
            tab.shell(|shell, _, _| assert!(!shell.state.full_width_layout()));
        }
        tab_a.click(Page::Editor.id());
        tab_a.click("desktop.settings.page_width.full");
        let stored_width = || TEST_PAGE_WIDTH.with_borrow(Clone::clone);
        assert_eq!(stored_width().as_deref(), Some("true"));

        tab_b.shell(|shell, window, cx| {
            shell.run_search_command(QuickCommandId::ColorMode(ThemePreference::Dark), window, cx);
            assert_eq!(shell.state.theme, ThemeMode::Dark);
            assert!(!shell.state.full_width_layout());
        });
        assert_eq!(stored_width().as_deref(), Some("true"));
    }

    #[test]
    fn header_menu_actions_and_visibility_follow_document_and_view_mode() {
        use crate::{DocInspectorTab, split_view::DocViewMode};

        use ui::PlatformWindow as _;

        let app = Session::new(1280, 800, ThemeMode::Dark);
        let show = |route| {
            app.shell(|shell, _, cx| {
                shell.state.close_modal();
                shell.state.navigate_active_pane(route);
                cx.notify();
            });
            app.window.request_frame();
            app.click("desktop.topbar.more");
        };
        let has = |id: &str| {
            app.shell(|_, window, _| {
                window
                    .frame_snapshot()
                    .elements
                    .contains_key(&format!("desktop.header.menu.{id}"))
            })
        };
        let label = |id: &str| {
            app.shell(|_, window, _| {
                window.frame_snapshot().elements[&format!("desktop.header.menu.{id}")]
                    .text
                    .clone()
            })
        };
        const DOC: &str = "doc-arch";
        show(DesktopRoute::Doc(DOC.into()));
        for id in ["rename", "duplicate", "new_tab", "toc"] {
            assert!(has(id), "{id}");
        }
        for id in ["full_width", "peek", "frames"] {
            assert!(!has(id), "{id}");
        }
        app.click("desktop.header.menu.rename");
        let mut window = app.window.clone();
        let mut input = window.take_input_handler().expect("focused title editor");
        input.replace_text_in_range(None, "New title");
        window.set_input_handler(input);
        app.app.update(|cx| {
            ui::AnyWindowHandle::from(app.handle)
                .update(cx, |_, window, cx| {
                    window.dispatch_keystroke(ui::Keystroke::parse("enter").unwrap(), cx);
                })
                .expect("desktop window");
        });
        app.window.request_frame();
        app.shell(|shell, _, _| {
            assert_eq!(
                shell.state.store.get_doc(DOC).unwrap().meta.title,
                "New title"
            );
        });

        app.click("desktop.topbar.more");
        assert_eq!(label("switch_mode").as_deref(), Some("Convert to Edgeless"));
        app.click("desktop.header.menu.switch_mode");
        app.shell(|shell, _, _| {
            assert_eq!(
                shell.state.store.get_doc(DOC).unwrap().meta.default_mode,
                DocMode::Edgeless
            );
            assert_eq!(
                shell.state.split.active().active_mode(),
                DocViewMode::Edgeless
            );
        });
        app.click("desktop.topbar.more");
        app.click("desktop.header.menu.frames");
        app.shell(|shell, _, _| {
            assert_eq!(shell.state.inspector_tab, Some(DocInspectorTab::Frame));
        });
        app.click("desktop.topbar.more");
        assert!(!has("full_width"));
        assert!(!has("toc"));
        assert_eq!(label("switch_mode").as_deref(), Some("Convert to Page"));
        app.click("desktop.header.menu.switch_mode");
        app.click("desktop.topbar.more");
        app.click("desktop.header.menu.toc");
        app.shell(|shell, _, _| {
            assert_eq!(shell.state.inspector_tab, Some(DocInspectorTab::Outline));
            assert_eq!(shell.state.split.active().active_mode(), DocViewMode::Page);
        });

        let original_tab = app.shell(|shell, _, _| shell.state.split.active().active_tab().id);
        app.click("desktop.topbar.more");
        app.click("desktop.header.menu.new_tab");
        app.shell(|shell, _, _| {
            assert_ne!(shell.state.split.active().active_tab().id, original_tab);
            assert_eq!(
                shell.state.split.active().active_route().doc_id(),
                Some(DOC)
            );
        });

        let journal = app.shell(|shell, _, _| shell.state.store.journal_docs()[0].id.clone());
        show(DesktopRoute::Doc(journal));
        for id in ["rename", "duplicate"] {
            assert!(!has(id), "{id}");
        }
        for id in ["switch_mode", "toc"] {
            assert!(has(id), "{id}");
        }
    }

    #[test]
    fn settings_scrolls_content_without_moving_navigation() {
        let app = Session::new(390, 460, ThemeMode::Light);
        app.click(Page::Shortcuts.id());
        let tab = app.bounds(Page::Shortcuts.id());
        let title_id = Page::Shortcuts.title_id();
        let before = app.bounds(&title_id).top();
        let position = app.bounds("desktop.settings.scroll").center();
        app.window
            .dispatch_input(ui::PlatformInput::MouseMove(ui::MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: ui::Modifiers::default(),
            }));
        app.window
            .dispatch_input(ui::PlatformInput::Scroll(ui::ScrollEvent {
                position,
                delta: ui::ScrollDelta::Pixels(point(px(0.0), px(-90.0))),
                modifiers: ui::Modifiers::default(),
                touch_phase: ui::TouchPhase::Moved,
                source: ui::ScrollSource::Pointer,
            }));
        app.window.request_frame();
        app.shell(|_, window, _| {
            assert!(
                window
                    .frame_snapshot()
                    .elements
                    .get(&title_id)
                    .is_none_or(|heading| px(heading.bounds.y) < before)
            );
        });
        assert_eq!(app.bounds(Page::Shortcuts.id()), tab);
        app.click(Page::Appearance.id());
        app.click(Page::Shortcuts.id());
        assert_eq!(app.bounds(&title_id).top(), before);
    }

    #[test]
    fn settings_alignment_pages_and_appearance_controls() {
        assert_eq!(Page::ALL.len(), 6);
        assert!(
            Page::ALL
                .iter()
                .all(|page| page.labels().0 != "Language"
                    && page.id() != "desktop.settings.language")
        );
        assert_eq!(
            Page::GENERAL,
            [Page::Appearance, Page::Editor, Page::Shortcuts]
        );

        let app = Session::new(1440, 900, ThemeMode::Light);
        let panel = app.bounds(MODAL_ID);
        app.shell(|_, window, _| {
            let snap = window.frame_snapshot();
            let settings_violations: Vec<_> = ui::audit_frame_snapshot(snap)
                .into_iter()
                .filter(|v| v.element_id.starts_with("desktop.settings."))
                .collect();
            assert_eq!(settings_violations, Vec::new());
            for absent in [
                "desktop.settings.language",
                "desktop.settings.sidebar.show",
                "desktop.settings.sidebar.hide",
            ] {
                assert!(
                    !snap.elements.contains_key(absent),
                    "unexpected settings element: {absent}"
                );
            }
        });
        let light = app.bounds("desktop.settings.theme.light");
        let system = app.bounds("desktop.settings.theme.system");
        let language = app.bounds("desktop.settings.appearance.language");
        assert!(language.left() >= panel.left() && language.right() <= panel.right());
        assert!(language.top() > light.bottom());
        assert_eq!(language.size.width, px(250.0));
        assert!((language.right() - (system.right() + px(2.0))).abs() <= px(0.5));

        app.click(Page::Storage.id());
        app.shell(|_, window, _| {
            let snap = window.frame_snapshot();
            let settings_violations: Vec<_> = ui::audit_frame_snapshot(snap)
                .into_iter()
                .filter(|v| v.element_id.starts_with("desktop.settings."))
                .collect();
            assert_eq!(settings_violations, Vec::new());
            assert!(snap.elements.contains_key(&Page::Storage.title_id()));
        });
    }

    #[test]
    fn workspace_summary_reports_what_saves_the_workspace() {
        use WorkspaceStorage::{Backup, Device, Memory, Server};
        for (storage, sync, row, detail) in [
            (
                Backup,
                "Read-only",
                "Read-only SQLite backup",
                "This workspace opens from a backup file. Changes are not saved to it.",
            ),
            (
                Server,
                "Server sync configured",
                "Docs is configured for server sync",
                "Local changes are saved on this device and sync with the configured server when connected.",
            ),
            (
                Device,
                "Local",
                "Docs is saved on this device",
                "Changes are saved on this device only. They do not sync to AFFiNE Cloud.",
            ),
            (
                Memory,
                "In memory only",
                "Docs is an in-memory session",
                "This session is not connected to storage. When it ends, your changes are lost.",
            ),
        ] {
            let summary = WorkspaceSummary::new("Docs", storage);
            assert_eq!(summary.sync, sync, "{storage:?}");
            assert_eq!(summary.storage, (row.to_owned(), detail));
        }
    }
}
