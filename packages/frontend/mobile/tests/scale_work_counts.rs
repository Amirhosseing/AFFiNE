//! Deterministic work counts at a fixed `390×844` viewport with 10 / 100 / 1,000 extra
//! documents: Explorer frames build only the rows inside the viewport plus overscan, warm
//! Explorer, Search, drawer, and Page frames rebuild no derived list, and a steady bridge sync
//! reads no cached CRDT bytes.

use std::{cell::RefCell, rc::Rc};

use affine_client::{DirectKind, EditorDocMode, HostKind, NavTarget, Origin, WorkspaceSession};
use affine_mobile::{
    MobileAppState, MobileDocRecord, MobileLocale, MobileShellView, MobileTab,
    MobileWorkspaceBridge, WorkStats, register_mobile_fonts, seed_showcase_state,
};
use affine_store::workspace_db::FolderRow;
use ui::{
    Application, Bounds, HeadlessPlatform, WindowBounds, WindowHandle, WindowOptions, point,
    prelude::*, px, size,
};
use ui_tokens::ThemeMode;

const SIZES: [usize; 3] = [10, 100, 1_000];
/// Rows one list can show in the `724`-pt Explorer viewport (`ceil(724 / 46) + 1`) plus two
/// overscan rows on each side.
const MAX_ROWS_PER_LIST: u64 = 17 + 4;

struct Shell {
    platform: Rc<HeadlessPlatform>,
    app: ui::ApplicationHandle,
    window: WindowHandle<MobileShellView>,
    headless: ui::HeadlessWindow,
}

impl Shell {
    fn launch(state: MobileAppState) -> Self {
        let platform = HeadlessPlatform::new(390, 844, 1.0);
        let slot: Rc<RefCell<Option<WindowHandle<MobileShellView>>>> = Rc::new(RefCell::new(None));
        let out = slot.clone();
        let state = RefCell::new(Some(state));
        let app = Application::with_platform(platform.clone()).run_embedded(move |cx| {
            register_mobile_fonts(cx).unwrap();
            let state = state.borrow_mut().take().unwrap();
            let window = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.0), px(0.0)),
                            size(px(390.0), px(844.0)),
                        ))),
                        ..WindowOptions::default()
                    },
                    |_, cx| cx.new(|cx| MobileShellView::new(state, cx)),
                )
                .unwrap();
            *out.borrow_mut() = Some(window);
        });
        let window = slot.borrow_mut().take().unwrap();
        let headless = platform.windows().into_iter().next().unwrap();
        Self {
            platform,
            app,
            window,
            headless,
        }
    }

    /// Change the state, then draw one frame.
    fn frame<R>(&self, f: impl FnOnce(&mut MobileAppState) -> R) -> R {
        let out = self
            .app
            .update(|cx| {
                self.window.update(cx, |view, _, cx| {
                    let out = f(view.state_mut());
                    cx.notify();
                    out
                })
            })
            .unwrap();
        self.platform.run_until_parked();
        self.headless.request_frame();
        out
    }

    fn stats(&self) -> WorkStats {
        self.frame(|s| s.work_stats())
    }
}

fn scale_state(n: usize) -> MobileAppState {
    let mut state = seed_showcase_state(MobileLocale::En, ThemeMode::Light, "2026-11-25");
    let ws = state.active_workspace_mut();
    ws.folder_rows.push(FolderRow {
        id: "f-scale".into(),
        parent_id: None,
        data: "Scale".into(),
        folder_type: "folder".into(),
        index: "Zz".into(),
    });
    for i in 0..n {
        ws.folder_rows.push(FolderRow {
            id: format!("l-scale-{i:05}"),
            parent_id: Some("f-scale".into()),
            data: format!("doc-scale-{i:05}"),
            folder_type: "doc".into(),
            index: format!("a{i:05}"),
        });
    }
    ws.folder_revision += 1;
    ws.docs_mut().extend((0..n).map(|i| MobileDocRecord {
        id: format!("doc-scale-{i:05}"),
        title: format!("Spec Document #{i:05}"),
        body_preview: String::new(),
        tags: Vec::new(),
        updated_at_ms: 1_764_000_000 + i as i64,
        is_favorite: i % 50 == 0,
        trashed: false,
        journal_date: None,
        clock: 1,
        outgoing_edges: Vec::new(),
        blocks: Vec::new(),
    }));
    state
}

#[test]
fn explorer_search_drawer_and_page_frames_mount_visible_rows_without_warm_rebuilds() {
    for n in SIZES {
        let shell = Shell::launch(scale_state(n));
        // (route, setup, list count, scrolls)
        let routes: [(&str, Box<dyn Fn(&mut MobileAppState)>, u64, bool); 5] = [
            (
                "explorer",
                Box::new(|s| s.switch_tab(MobileTab::Explorer, 0.0)),
                2,
                true,
            ),
            (
                "folder",
                Box::new(|s| {
                    s.navigate_target(
                        NavTarget::Folder("f-scale".into()),
                        Origin::Direct(DirectKind::AllDocs),
                    );
                }),
                1,
                true,
            ),
            (
                "search",
                Box::new(|s| {
                    s.switch_tab(MobileTab::Search, 0.0);
                    s.search_query = "Spec".into();
                }),
                0,
                false,
            ),
            (
                "drawer",
                Box::new(|s| {
                    s.switch_tab(MobileTab::Home, 0.0);
                    s.open_workspace_drawer(None, 0.0);
                    s.settle_animations(1_000.0);
                }),
                0,
                false,
            ),
            (
                "page",
                Box::new(|s| {
                    s.close_sheet(1_000.0);
                    s.settle_animations(2_000.0);
                    s.open_doc("doc-arch", Origin::Direct(DirectKind::Home));
                }),
                0,
                false,
            ),
        ];
        for (route, setup, lists, scrolls) in routes {
            shell.frame(|s| setup(s));
            let first = shell.stats();
            for _ in 0..12 {
                shell.frame(|s| {
                    if scrolls {
                        s.scroll_explorer_by(138.0, f32::MAX);
                    }
                });
                if lists > 0 {
                    let mounted = shell.stats().explorer_mounted_rows;
                    assert!(
                        mounted <= lists * MAX_ROWS_PER_LIST,
                        "{n} docs, {route}: {mounted} rows built"
                    );
                }
            }
            let warm = shell.stats();
            let rebuilds = |f: fn(&WorkStats) -> u64| f(&warm) - f(&first);
            for (what, count) in [
                ("index", rebuilds(|s| s.index_builds)),
                ("explorer", rebuilds(|s| s.explorer_builds)),
                ("search", rebuilds(|s| s.search_builds)),
                ("drawer", rebuilds(|s| s.drawer_builds)),
                ("breadcrumb", rebuilds(|s| s.breadcrumb_builds)),
            ] {
                assert_eq!(count, 0, "{n} docs, {route}: warm {what} rebuilds");
            }
        }
    }
}

#[test]
fn steady_bridge_sync_reads_no_cached_crdt_bytes_and_reports_no_change() {
    for n in SIZES {
        let session = WorkspaceSession::new(
            "ws-scale",
            "u-scale",
            4242,
            HostKind::Native,
            "local",
            "https://app.affine.pro",
            1_000,
        )
        .unwrap();
        let mut bridge = MobileWorkspaceBridge::new(session);
        let mut state = seed_showcase_state(MobileLocale::En, ThemeMode::Light, "2026-11-25");
        bridge.sync_into_state(&mut state, 1_000);
        let mut last = String::new();
        for i in 0..n {
            let (summary, _) = bridge
                .session_mut()
                .create_document(&format!("Scale {i:05}"), EditorDocMode::Page, None, 1_100)
                .unwrap();
            last = summary.id.as_str().to_string();
        }
        bridge.sync_into_state(&mut state, 2_000);
        bridge.open_document(&mut state, &last, 2_100).unwrap();
        bridge.sync_into_state(&mut state, 2_200);
        assert!(
            state
                .active_workspace()
                .doc_crdt_updates()
                .contains_key(&last)
        );
        let read_before = bridge.merged_crdt_bytes();
        for t in 0..5 {
            assert_eq!(bridge.sync_from_state(&state, 3_000 + t).unwrap(), 0);
            assert!(!bridge.sync_into_state(&mut state, 3_000 + t), "{n} docs");
        }
        assert_eq!(bridge.merged_crdt_bytes(), read_before, "{n} docs");
    }
}
