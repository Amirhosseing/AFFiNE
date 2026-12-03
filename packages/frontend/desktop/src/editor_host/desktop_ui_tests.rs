#![cfg(not(target_family = "wasm"))]

use playground::EditorFontStyle::{self, Mono, Sans, Serif};
use ui::{Context, HeadlessPlatform, HeadlessWindow, Window, WindowHandle, point, px};
use ui_tokens::ThemeMode;

use super::tests::{add_presentation_frames, open_test_shell};
use crate::{DesktopAppState, DesktopRoute, DesktopShellView, DocViewMode, ThemePreference};

struct Desktop {
    platform: std::rc::Rc<HeadlessPlatform>,
    app: ui::ApplicationHandle,
    handle: WindowHandle<DesktopShellView>,
    window: HeadlessWindow,
}

impl Desktop {
    fn new(state: DesktopAppState) -> Self {
        let (platform, app, handle, window) = open_test_shell(state, 1280, 800);
        let desktop = Self {
            platform,
            app,
            handle,
            window,
        };
        desktop.frame();
        desktop
    }

    fn frame(&self) {
        self.window.request_frame();
        self.platform.run_until_parked();
    }

    fn inspect<T>(
        &self,
        f: impl FnOnce(&mut DesktopShellView, &mut Window, &mut Context<DesktopShellView>) -> T,
    ) -> T {
        self.app.update(|cx| self.handle.update(cx, f).unwrap())
    }

    fn change(&self, f: impl FnOnce(&mut DesktopAppState)) {
        self.inspect(|shell, _, cx| {
            f(&mut shell.state);
            cx.notify();
        });
        self.frame();
    }

    fn click_at(&self, id: &str, fraction: f32) {
        let p = self.inspect(|_, window, _| {
            let b = window.frame_snapshot().elements[id].bounds;
            point(px(b.x + b.width * fraction), px(b.y + b.height / 2.0))
        });
        self.window.simulate_click(p);
        self.frame();
    }

    fn click(&self, id: &str) {
        self.click_at(id, 0.5);
    }

    fn key(&self, key: &'static str) {
        self.app.update(|cx| {
            ui::AnyWindowHandle::from(self.handle)
                .update(cx, |_, window, cx| {
                    window.dispatch_keystroke(ui::Keystroke::parse(key).unwrap(), cx);
                })
                .unwrap();
        });
        self.frame();
    }

    fn evidence(&self, file: &str) {
        let Some(dir) = std::env::var_os("DESKTOP_24E2B_EVIDENCE") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let image = self.inspect(|_, window, _| window.render_to_image().unwrap());
        assert_eq!(image.dimensions(), (1280, 800));
        image.save(dir.join(file)).unwrap();
    }

    fn assert_font(&self, style: EditorFontStyle, size: u8) {
        self.inspect(|shell, _, cx| {
            assert_eq!(shell.state.editor_font.style, style);
            assert_eq!(shell.state.editor_font.size(), size);
            let host = shell.editor_host();
            let editors = shell
                .state
                .split
                .panes
                .iter()
                .map(|pane| host.pane_entity(pane.id).unwrap())
                .chain(host.peek_entity());
            for editor in editors {
                assert_eq!(editor.read(cx).editor_font_style(), style);
                assert_eq!(editor.read(cx).editor_font_size(), f32::from(size));
            }
        });
    }
}

#[test]
fn settings_apply_editor_font_to_both_split_panes_and_center_peek() {
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-03");
    state.sidebar.open = true;
    state.open_doc_in_active_pane("doc-arch");
    state.open_doc_in_split_with_mode("doc-arch".into(), DocViewMode::Page);
    let desktop = Desktop::new(state);

    // Mount CenterPeek first. Settings dismisses the modal but keeps its editor in the host.
    desktop.change(|state| state.open_peek_view_with_mode("doc-arch", Some(DocViewMode::Page)));
    desktop.inspect(|shell, _, _| assert!(shell.editor_host().peek_entity().is_some()));
    desktop.change(|state| state.peek_view.close());
    desktop.assert_font(Sans, 16);
    desktop.evidence("desktop-font-sans-16-light.png");

    desktop.click("desktop.sidebar.settings");
    desktop.click("desktop.settings.editor");
    for size in [12_u8, 16, 18, 24] {
        desktop.change(|state| state.editor_font.set_size(size));
        let center = desktop.inspect(|_, window, _| {
            let elements = &window.frame_snapshot().elements;
            let track = elements["desktop.settings.font.size"].bounds;
            let thumb = elements["desktop.settings.font.size.thumb"].bounds;
            let fraction = f32::from(size - 12) / 12.0;
            let expected_left = track.x + (track.width - 12.0) * fraction;
            assert_eq!((thumb.width, thumb.height), (12.0, 12.0));
            assert!(
                (thumb.x - expected_left).abs() <= 0.5,
                "size {size}: thumb {thumb:?}, track {track:?}, expected_left {expected_left}"
            );
            assert!(
                thumb.x >= track.x - 0.5,
                "size {size}: {thumb:?} < {track:?}"
            );
            assert!(
                thumb.x + thumb.width <= track.x + track.width + 0.5,
                "size {size}: {thumb:?} > {track:?}"
            );
            point(
                px(thumb.x + thumb.width / 2.0),
                px(thumb.y + thumb.height / 2.0),
            )
        });
        desktop.window.simulate_click(center);
        desktop.frame();
        desktop.assert_font(Sans, size);
    }
    desktop.change(|state| state.editor_font.set_size(16));
    desktop.evidence("desktop-settings-font-slider-light.png");
    desktop.click("desktop.settings.close");

    for (choice, style, size, theme, file) in [
        (
            "desktop.settings.font.serif",
            Serif,
            20,
            ThemePreference::Light,
            "desktop-font-serif-20-light.png",
        ),
        (
            "desktop.settings.font.mono",
            Mono,
            14,
            ThemePreference::Dark,
            "desktop-font-mono-14-dark.png",
        ),
    ] {
        desktop.click("desktop.sidebar.settings");
        desktop.click("desktop.settings.editor");
        desktop.click(choice);
        desktop.click_at("desktop.settings.font.size", f32::from(size - 12) / 12.0);
        desktop.assert_font(style, size);
        desktop.key("right");
        desktop.assert_font(style, size + 1);
        desktop.key("left");
        desktop.assert_font(style, size);
        desktop.click("desktop.settings.close");
        desktop.change(|state| state.set_theme_preference(theme));
        desktop.evidence(file);

        desktop.change(|state| state.open_peek_view_with_mode("doc-arch", Some(DocViewMode::Page)));
        desktop.inspect(|shell, _, _| assert!(shell.editor_host().peek_entity().is_some()));
        desktop.assert_font(style, size);
        desktop.key("escape");
    }
}

fn count_pixels(
    image: &image::RgbaImage,
    bounds: ui::SnapshotRect,
    height_limit: Option<f32>,
    predicate: impl Fn([u8; 4]) -> bool,
) -> usize {
    let x0 = (bounds.x.floor() as i32).max(0) as u32;
    let y0 = (bounds.y.floor() as i32).max(0) as u32;
    let h = height_limit.map_or(bounds.height, |limit| bounds.height.min(limit));
    let x1 = ((bounds.x + bounds.width).ceil() as u32).min(image.width());
    let y1 = ((bounds.y + h).ceil() as u32).min(image.height());
    let mut matches = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            if predicate(image.get_pixel(x, y).0) {
                matches += 1;
            }
        }
    }
    matches
}

fn is_accent([r, g, b, a]: [u8; 4]) -> bool {
    a > 200 && b > r.saturating_add(100) && b > g.saturating_add(40)
}

fn is_pure_white([r, g, b, a]: [u8; 4]) -> bool {
    a == 255 && r >= 252 && g >= 252 && b >= 252
}

#[test]
fn settings_modal_keyboard_navigation_shows_focus_rings_and_configures_editor_font() {
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-03");
    state.sidebar.open = true;
    state.open_doc_in_active_pane("doc-arch");
    let desktop = Desktop::new(state);

    desktop.click("desktop.sidebar.settings");
    desktop.key("tab");
    desktop.key("tab");
    desktop.inspect(|_, window, _| {
        let image = window.render_to_image().unwrap();
        let elements = &window.frame_snapshot().elements;
        assert!(elements["desktop.settings.editor"].focused);
        assert!(
            count_pixels(
                &image,
                elements["desktop.settings.editor"].bounds,
                None,
                is_accent
            ) > 40
        );
        assert_eq!(
            count_pixels(
                &image,
                elements["desktop.settings.appearance"].bounds,
                None,
                is_accent,
            ),
            0
        );
    });
    desktop.evidence("after-settings-focus-editor-light.png");
    desktop.key("enter");

    // Tab across Shortcuts, Preference, Storage, About, Page, Edgeless, Sans -> Serif.
    for _ in 0..8 {
        desktop.key("tab");
    }
    desktop.inspect(|_, window, _| {
        let image = window.render_to_image().unwrap();
        let elements = &window.frame_snapshot().elements;
        assert!(elements["desktop.settings.font.serif"].focused);
        // Serif shows a visible keyboard focus ring while Sans visibly retains its active pill.
        assert!(
            count_pixels(
                &image,
                elements["desktop.settings.font.serif"].bounds,
                None,
                is_accent,
            ) > 40
        );
        assert_eq!(
            count_pixels(
                &image,
                elements["desktop.settings.font.sans"].bounds,
                None,
                is_accent,
            ),
            0
        );
        assert!(
            count_pixels(
                &image,
                elements["desktop.settings.font.sans"].bounds,
                None,
                is_pure_white,
            ) > 400
        );
        assert_eq!(
            count_pixels(
                &image,
                elements["desktop.settings.font.mono"].bounds,
                None,
                is_pure_white,
            ),
            0
        );
        assert_eq!(
            count_pixels(
                &image,
                elements["desktop.settings.font.size"].bounds,
                Some(4.0),
                is_accent,
            ),
            0
        );
        assert_eq!(
            count_pixels(
                &image,
                elements["desktop.settings.close"].bounds,
                None,
                is_accent,
            ),
            0
        );
    });
    desktop.evidence("after-settings-focus-serif-light.png");
    desktop.key("enter");
    desktop.assert_font(Serif, 16);

    desktop.key("tab");
    desktop.key("tab");
    desktop.inspect(|_, window, _| {
        let image = window.render_to_image().unwrap();
        let elements = &window.frame_snapshot().elements;
        assert!(elements["desktop.settings.font.size"].focused);
        assert!(
            count_pixels(
                &image,
                elements["desktop.settings.font.size"].bounds,
                Some(4.0),
                is_accent,
            ) > 100
        );
    });
    desktop.evidence("after-settings-focus-slider-light.png");
    for _ in 0..4 {
        desktop.key("right");
    }
    desktop.assert_font(Serif, 20);

    desktop.key("shift-tab");
    desktop.inspect(|_, window, _| {
        assert!(window.frame_snapshot().elements["desktop.settings.font.mono"].focused);
    });
    desktop.key("tab");
    desktop.key("home");
    desktop.assert_font(Serif, 12);
    desktop.key("end");
    desktop.assert_font(Serif, 24);

    // Tab across Standard, Full width -> Close button, verify focus ring, and dismiss with Enter.
    for _ in 0..3 {
        desktop.key("tab");
    }
    desktop.inspect(|_, window, _| {
        let image = window.render_to_image().unwrap();
        let elements = &window.frame_snapshot().elements;
        assert!(elements["desktop.settings.close"].focused);
        assert!(
            count_pixels(
                &image,
                elements["desktop.settings.close"].bounds,
                None,
                is_accent
            ) > 20
        );
    });
    desktop.evidence("after-settings-focus-close-light.png");
    desktop.key("enter");
    desktop.inspect(|_, window, _| {
        assert!(
            !window
                .frame_snapshot()
                .elements
                .contains_key("desktop.settings.modal")
        );
    });

    // Mouse focus suppresses focus-visible rings; Dark mode keyboard Tab renders them cleanly.
    desktop.change(|state| state.set_theme_preference(ThemePreference::Dark));
    desktop.click("desktop.sidebar.settings");
    desktop.click("desktop.settings.editor");
    desktop.inspect(|_, window, _| {
        let image = window.render_to_image().unwrap();
        let elements = &window.frame_snapshot().elements;
        assert!(elements["desktop.settings.editor"].focused);
        assert_eq!(
            count_pixels(
                &image,
                elements["desktop.settings.editor"].bounds,
                None,
                is_accent
            ),
            0
        );
    });
    for _ in 0..7 {
        desktop.key("tab");
    }
    desktop.inspect(|_, window, _| {
        let image = window.render_to_image().unwrap();
        let elements = &window.frame_snapshot().elements;
        assert!(elements["desktop.settings.font.sans"].focused);
        assert!(
            count_pixels(
                &image,
                elements["desktop.settings.font.sans"].bounds,
                None,
                is_accent,
            ) > 40
        );
    });
    desktop.evidence("after-settings-focus-sans-dark.png");
}

const PRESENT: &str = "chrome.edgeless_toolbar.present";
const FULLSCREEN: &str = "chrome.edgeless_toolbar.presentation.fullscreen";
const STOP: &str = "chrome.edgeless_toolbar.presentation.stop";

fn presentation_desktop() -> Desktop {
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-03");
    state.sidebar.open = true;
    state.open_doc_in_active_pane("doc-arch");
    state.open_doc_in_split_with_mode("doc-board".into(), DocViewMode::Edgeless);
    state.inspector_tab = Some(crate::DocInspectorTab::Outline);
    let desktop = Desktop::new(state);
    desktop.inspect(|shell, _, cx| {
        shell
            .editor_host()
            .pane_entity(shell.state.split.active().id)
            .unwrap()
            .update(cx, add_presentation_frames);
    });
    desktop.frame();
    desktop
}

fn assert_presentation_shell(desktop: &Desktop, stage: bool, split: bool, inspector: bool) {
    desktop.inspect(|shell, window, cx| {
        let elements = &window.frame_snapshot().elements;
        for id in [
            "desktop.sidebar",
            "desktop.app_tabs",
            "desktop.workbench.topbar",
        ] {
            assert_eq!(elements.contains_key(id), !stage, "{id}");
        }
        assert_eq!(elements.contains_key("desktop.pane.1"), split && !stage);
        assert_eq!(
            elements.contains_key("desktop.inspector"),
            inspector && !stage
        );
        if stage {
            let viewport = elements["edgeless.viewport"].bounds;
            assert_eq!(
                (viewport.x, viewport.y, viewport.width, viewport.height),
                (0.0, 0.0, 1280.0, 800.0)
            );
            let editor = shell
                .editor_host()
                .pane_entity(shell.state.split.active().id)
                .unwrap();
            assert!(editor.read(cx).is_presentation_fullscreen());
        }
    });
}

#[test]
fn presentation_stage_uses_the_window_and_exits_on_fullscreen_escape_or_stop() {
    let desktop = presentation_desktop();
    desktop.click(PRESENT);
    assert_presentation_shell(&desktop, true, true, true);
    desktop.evidence("desktop-present-stage-fullscreen-light.png");

    desktop.inspect(|_, window, _| {
        assert_eq!(
            window.frame_snapshot().elements["chrome.edgeless_toolbar.presentation.current"]
                .text
                .as_deref(),
            Some("1 / 2")
        );
    });
    desktop.click("chrome.edgeless_toolbar.presentation.next");
    desktop.click(FULLSCREEN);
    assert_presentation_shell(&desktop, false, true, true);
    desktop.evidence("desktop-present-pane-light.png");
    desktop.inspect(|_, window, _| {
        assert_eq!(
            window.frame_snapshot().elements["chrome.edgeless_toolbar.presentation.current"]
                .text
                .as_deref(),
            Some("2 / 2")
        );
    });
    for escape in [true, false] {
        if escape {
            desktop.click(FULLSCREEN);
        }
        assert_presentation_shell(&desktop, true, true, true);
        if escape {
            desktop.key("escape");
        } else {
            desktop.click(STOP);
        }
        assert_presentation_shell(&desktop, false, true, true);
        desktop.inspect(|_, window, _| {
            assert!(!window.frame_snapshot().elements.contains_key(FULLSCREEN));
        });
        if escape {
            desktop.click(PRESENT);
        }
    }

    desktop.change(|state| state.inspector_tab = None);
    desktop.click("desktop.topbar.1.present");
    assert_presentation_shell(&desktop, true, true, false);
    desktop.click(STOP);
    assert_presentation_shell(&desktop, false, true, false);
}

#[test]
fn presentation_stage_exits_when_the_route_tab_or_document_changes_or_the_pane_closes() {
    for action in ["route", "tab", "trash", "close"] {
        let desktop = presentation_desktop();
        desktop.click(PRESENT);
        let editor = desktop.inspect(|shell, _, _| {
            shell
                .editor_host()
                .pane_entity(shell.state.split.active().id)
                .unwrap()
        });
        desktop.change(|state| match action {
            "route" => state.navigate_active_pane(DesktopRoute::AllDocs),
            "tab" => {
                let pane = state.split.active_mut();
                let scope = pane.history.current().unwrap().scope.clone();
                pane.push_tab(
                    scope,
                    DesktopRoute::Doc("doc-board".into()),
                    DocViewMode::Edgeless,
                );
            }
            "trash" => assert!(state.trash_doc("doc-board")),
            "close" => assert!(state.split.close_pane(1)),
            _ => unreachable!(),
        });
        desktop.inspect(|_, window, cx| {
            let elements = &window.frame_snapshot().elements;
            assert!(elements.contains_key("desktop.sidebar"), "{action}");
            assert!(
                elements.contains_key("desktop.workbench.topbar"),
                "{action}"
            );
            assert!(!editor.read(cx).is_presentation_fullscreen(), "{action}");
        });
    }
}

#[test]
fn center_peek_presentation_does_not_take_over_the_workbench() {
    let desktop = presentation_desktop();
    desktop
        .change(|state| state.open_peek_view_with_mode("doc-board", Some(DocViewMode::Edgeless)));
    desktop.inspect(|shell, window, cx| {
        shell
            .editor_host()
            .peek_entity()
            .unwrap()
            .update(cx, |editor, cx| editor.toggle_presentation(window, cx));
    });
    desktop.frame();
    desktop.click(FULLSCREEN);
    desktop.inspect(|shell, window, cx| {
        assert!(
            shell
                .editor_host()
                .peek_entity()
                .unwrap()
                .read(cx)
                .is_presentation_fullscreen()
        );
        assert!(
            window
                .frame_snapshot()
                .elements
                .contains_key("desktop.sidebar")
        );
        assert!(
            window
                .frame_snapshot()
                .elements
                .contains_key("desktop.workbench.topbar")
        );
    });
    desktop.key("escape");
    desktop.key("escape");
    desktop.inspect(|shell, window, _| {
        assert!(!shell.state.peek_view.is_open());
        assert!(
            window
                .frame_snapshot()
                .elements
                .contains_key("desktop.sidebar")
        );
        assert!(
            window
                .frame_snapshot()
                .elements
                .contains_key("desktop.workbench.topbar")
        );
    });
}
