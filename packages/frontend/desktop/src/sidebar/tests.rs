use std::rc::Rc;

use ui::{
    AnyWindowHandle, AppContext, Application, ApplicationHandle, Bounds, Context, HeadlessPlatform,
    HeadlessWindow, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    PlatformInput, PlatformInputHandler, PlatformWindow, Point, Window, WindowBounds, WindowHandle,
    WindowOptions, point, px, size,
};
use ui_tokens::ThemeMode;

use crate::{DesktopAppState, DesktopShellView, doc_store::LocalUpdates, register_desktop_fonts};

struct TestShell {
    app: ApplicationHandle,
    handle: WindowHandle<DesktopShellView>,
    window: HeadlessWindow,
    platform: Rc<HeadlessPlatform>,
    storage: Rc<LocalUpdates>,
}

impl TestShell {
    fn new() -> Self {
        Self::at_width(1280, false)
    }

    fn at_width(width: u32, web_chrome: bool) -> Self {
        let storage = Rc::new(LocalUpdates::default());
        let (mut state, sessions) =
            DesktopAppState::open_local(&storage.0.borrow(), ThemeMode::Light, "2026-12-02", 123)
                .expect("local workspace");
        state.web_chrome = web_chrome;
        let platform = HeadlessPlatform::new(width, 800, 1.0);
        let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
        let handle = app.update(|cx| {
            register_desktop_fonts(cx).expect("desktop fonts");
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.0), px(0.0)),
                        size(px(width as f32), px(800.0)),
                    ))),
                    ..WindowOptions::default()
                },
                |_, cx| {
                    cx.new(|cx| {
                        let mut view = DesktopShellView::new(state, cx);
                        view.bind_local_workspaces(sessions, storage.clone(), 123, cx);
                        view
                    })
                },
            )
            .expect("desktop window")
        });
        let window = platform.windows().remove(0);
        let shell = Self {
            app,
            handle,
            window,
            platform,
            storage,
        };
        shell.frame();
        shell
    }

    fn frame(&self) {
        self.window.request_frame();
        self.platform.run_until_parked();
    }

    fn shell<T>(
        &self,
        f: impl FnOnce(&mut DesktopShellView, &mut Window, &mut Context<DesktopShellView>) -> T,
    ) -> T {
        self.app
            .update(|cx| self.handle.update(cx, f).expect("desktop shell"))
    }

    fn center(&self, id: &str) -> Point<Pixels> {
        self.shell(|_, window, _| {
            let area = window.frame_snapshot().elements[id].bounds;
            point(
                px(area.x + area.width / 2.0),
                px(area.y + area.height / 2.0),
            )
        })
    }

    fn click(&self, id: &str) {
        self.window.simulate_click(self.center(id));
        self.frame();
    }

    fn hover(&self, id: &str) {
        self.move_pointer(self.center(id));
    }

    fn move_pointer(&self, position: Point<Pixels>) {
        self.window
            .dispatch_input(PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Default::default(),
            }));
        self.frame();
    }

    fn right_click(&self, id: &str) {
        let position = self.center(id);
        self.hover(id);
        self.window
            .dispatch_input(PlatformInput::MouseDown(MouseDownEvent {
                position,
                button: MouseButton::Right,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }));
        self.window
            .dispatch_input(PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Right,
                modifiers: Default::default(),
                click_count: 1,
            }));
        self.frame();
    }

    fn key(&self, key: &'static str) {
        self.app.update(|cx| {
            AnyWindowHandle::from(self.handle)
                .update(cx, |_, window, cx| {
                    window.dispatch_keystroke(Keystroke::parse(key).expect("keystroke"), cx);
                })
                .expect("desktop window");
        });
        self.frame();
    }

    fn input<T>(&self, f: impl FnOnce(&mut PlatformInputHandler) -> T) -> T {
        let mut window = self.window.clone();
        let mut handler = window.take_input_handler().expect("sidebar name input");
        let out = f(&mut handler);
        window.set_input_handler(handler);
        self.frame();
        out
    }

    fn open_tag_input(&self) {
        self.hover("desktop.sidebar.sec.tags");
        self.click("desktop.sidebar.sec.tags.add");
    }

    fn name_is_open(&self) -> bool {
        self.shell(|_, window, _| {
            window
                .frame_snapshot()
                .elements
                .contains_key("desktop.sidebar.rename")
        })
    }

    fn reopen(&self) -> DesktopAppState {
        self.shell(|view, _, _| view.save_local_workspaces());
        DesktopAppState::open_local(
            &self.storage.0.borrow(),
            ThemeMode::Light,
            "2026-12-02",
            321,
        )
        .expect("cold reopen of the persisted workspace")
        .0
    }
}

#[test]
fn sidebar_new_tag_saves_caret_insertions_and_clipboard_edits() {
    let app = TestShell::new();
    app.open_tag_input();
    for key in [
        "a", "b", "left", "shift-x", "ctrl-a", "ctrl-c", "ctrl-x", "ctrl-v", "enter",
    ] {
        app.key(key);
    }
    assert!(!app.name_is_open());
    let reopened = app.reopen();
    assert!(
        reopened
            .store
            .tag_colors
            .keys()
            .any(|id| reopened.store.tag_label(id) == "aXb")
    );
}

#[test]
fn sidebar_new_tag_handles_ime_before_submitting() {
    let app = TestShell::new();
    app.open_tag_input();
    app.key("a");
    app.input(|handler| handler.replace_and_mark_text_in_range(None, "zhong", Some(5..5)));
    app.key("escape");
    assert!(app.name_is_open());
    app.input(|handler| {
        assert_eq!(handler.marked_text_range(), None);
        assert_eq!(
            handler.text_for_range(0..10, &mut None).as_deref(),
            Some("a")
        );
        handler.replace_and_mark_text_in_range(None, "中文", Some(2..2));
    });
    app.key("enter");
    assert!(app.name_is_open());
    app.input(|handler| {
        assert_eq!(handler.marked_text_range(), Some(1..3));
        handler.replace_text_in_range(None, "中文");
    });
    app.key("enter");
    assert!(!app.name_is_open());
    let reopened = app.reopen();
    assert!(
        reopened
            .store
            .tag_colors
            .keys()
            .any(|id| reopened.store.tag_label(id) == "a中文")
    );
}

#[test]
fn sidebar_document_rename_accepts_platform_text_after_right_click() {
    let app = TestShell::new();
    let doc_id = app.shell(|view, _, _| view.state().store.favorite_docs()[0].id.clone());
    app.right_click(&format!("desktop.sidebar.fav.{doc_id}"));
    app.click("Rename");
    app.input(|handler| handler.replace_text_in_range(None, "中文标题"));
    app.key("enter");
    assert!(!app.name_is_open());
    assert_eq!(
        app.reopen()
            .store
            .get_doc(&doc_id)
            .expect("persisted document")
            .meta
            .title,
        "中文标题",
    );
}

#[test]
fn web_sidebar_starts_at_the_top_and_has_one_collapse_control() {
    let app = TestShell::at_width(1280, true);
    app.shell(|_, window, _| {
        let frame = window.frame_snapshot();
        assert_eq!(frame.elements["desktop.sidebar"].bounds.y, 0.0);
        assert!(
            frame.elements["desktop.sidebar.workspace_switcher"]
                .bounds
                .y
                < 52.0
        );
        assert!(!frame.elements.contains_key("desktop.sidebar.collapse"));
        assert!(!frame.elements.contains_key("desktop.topbar.sidebar_toggle"));
    });
    app.click("desktop.sidebar.switch");
    app.shell(|shell, _, _| assert!(!shell.state.sidebar.open));
    app.click("desktop.topbar.sidebar_toggle");
    app.shell(|shell, _, _| assert!(shell.state.sidebar.open));
}

#[test]
fn sidebar_menus_anchor_below_their_triggers_and_dismiss_in_each_layout() {
    for (width, web_chrome) in [(1280, false), (1280, true), (390, true)] {
        let app = TestShell::at_width(width, web_chrome);
        for (trigger, panel) in [
            (
                "desktop.sidebar.workspace_switcher",
                "desktop.sidebar.workspace_menu",
            ),
            (
                "desktop.sidebar.new_doc_options",
                "desktop.sidebar.new_doc_menu",
            ),
        ] {
            if !app.shell(|view, _, _| view.state.sidebar.open) {
                app.click("desktop.topbar.sidebar_toggle");
            }
            let bounds = |id: &str| {
                app.shell(|_, window, _| window.frame_snapshot().elements.get(id).map(|e| e.bounds))
            };
            app.click(trigger);
            let trigger_bounds = bounds(trigger).unwrap();
            assert_eq!(
                bounds(panel).unwrap().y,
                trigger_bounds.y + trigger_bounds.height + 4.0,
                "{width}px, web={web_chrome}, {panel}"
            );
            app.click(trigger);
            assert!(
                bounds(panel).is_none(),
                "pressing the trigger again closes its menu"
            );
            app.click(trigger);
            assert!(bounds(panel).is_some());
            app.window
                .simulate_click(point(px(width as f32 - 8.0), px(24.0)));
            app.frame();
            assert!(bounds(panel).is_none(), "clicking outside closes the menu");
        }
    }
}

#[test]
fn collapsed_sidebar_floats_without_moving_the_pane_and_closes_after_navigation() {
    for (web, top, collapse) in [
        (true, 52.0, "desktop.sidebar.switch"),
        (false, 92.0, "desktop.sidebar.collapse"),
    ] {
        let app = TestShell::at_width(1280, web);
        let bounds = |id: &str| {
            app.shell(|_, window, _| window.frame_snapshot().elements.get(id).map(|el| el.bounds))
        };
        let floating = "desktop.sidebar.floating";
        let toggle = "desktop.topbar.sidebar_toggle";
        app.click(collapse);
        let pane = bounds("desktop.pane.0");
        app.hover(toggle);
        assert!(bounds(floating).is_none(), "the collapse suppresses hover");
        app.move_pointer(point(px(100.0), px(20.0)));
        app.hover(toggle);
        let panel = bounds(floating).expect("floating sidebar");
        assert_eq!(
            (panel.x, panel.y, panel.width, panel.height),
            (4.0, top, 248.0, 792.0 - top)
        );
        assert_eq!(bounds("desktop.pane.0"), pane);
        assert!(bounds("desktop.sidebar.switch").is_none());

        app.move_pointer(point(px(268.0), px(200.0)));
        assert!(
            bounds(floating).is_some(),
            "the 20px margin keeps the panel open"
        );
        app.move_pointer(point(px(269.0), px(200.0)));
        assert!(bounds(floating).is_none());
        app.move_pointer(point(px(6.0), px(140.0)));
        assert!(bounds(floating).is_some(), "the left edge opens the panel");
        let doc = app.shell(|view, _, _| view.state().store.favorite_docs()[0].id.clone());
        app.click(&format!("desktop.sidebar.fav.{doc}"));
        assert!(bounds(floating).is_none());
        app.shell(|view, _, _| {
            assert_eq!(
                view.state.split.active().active_route().doc_id(),
                Some(doc.as_str())
            );
        });

        app.hover(toggle);
        assert!(bounds(floating).is_some());
        app.click("desktop.sidebar.all_docs");
        assert!(bounds(floating).is_none());
        app.shell(|view, _, _| {
            assert_eq!(
                view.state.split.active().active_route(),
                &crate::split_view::DesktopRoute::AllDocs
            );
        });

        app.hover(toggle);
        app.click(toggle);
        assert!(bounds(floating).is_none());
        app.shell(|view, _, _| assert!(view.state.sidebar.open));
    }
}

#[test]
fn floating_sidebar_keeps_popups_open_and_yields_to_modals_and_narrow_windows() {
    let app = TestShell::at_width(1280, true);
    let has =
        |id: &str| app.shell(|_, window, _| window.frame_snapshot().elements.contains_key(id));
    let floating = "desktop.sidebar.floating";
    let toggle = "desktop.topbar.sidebar_toggle";
    let switcher = "desktop.sidebar.workspace_switcher";
    app.click("desktop.sidebar.switch");
    app.move_pointer(point(px(100.0), px(20.0)));
    app.hover(toggle);
    app.click(switcher);
    app.move_pointer(point(px(500.0), px(200.0)));
    assert!(has(floating) && has("desktop.sidebar.workspace_menu"));
    app.click(switcher);
    app.move_pointer(point(px(500.0), px(200.0)));
    assert!(!has(floating));

    for (trigger, modal) in [
        ("desktop.sidebar.quick_search", "desktop.qs.modal"),
        ("desktop.sidebar.settings", "desktop.settings.modal"),
    ] {
        app.hover(toggle);
        app.click(trigger);
        assert!(has(modal) && !has(floating));
        app.key("escape");
    }

    app.hover(toggle);
    assert!(has(floating));
    let mut window = app.window.clone();
    window.resize(size(px(767.0), px(800.0)));
    app.frame();
    assert!(!has(floating));
    app.hover(toggle);
    app.move_pointer(point(px(6.0), px(140.0)));
    assert!(!has(floating));
}
