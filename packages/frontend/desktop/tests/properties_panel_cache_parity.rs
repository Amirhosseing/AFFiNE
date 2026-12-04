//! Web `0.27.5` name column of built-in and custom property rows in the inspector, and
//! inspector rows that follow property, trash, and link edits.

use affine_desktop::{
    DesktopAppState, DesktopRoute, DesktopShellView, DocInspectorTab, register_desktop_fonts,
};
use anyhow::{Context as _, Result};
use ui::{
    AppContext, Application, ApplicationHandle, Bounds, HeadlessPlatform, HeadlessWindow,
    SnapshotRect, WindowBounds, WindowHandle, WindowOptions, point, px, size,
};
use ui_tokens::ThemeMode;

const DOC: &str = "doc-sync";
/// Web `propertyNameContainer` width and `propertyRoot` gap.
const NAME_WIDTH: f32 = 160.0;
const ROW_GAP: f32 = 4.0;

struct Shell {
    app: ApplicationHandle,
    handle: WindowHandle<DesktopShellView>,
    window: HeadlessWindow,
}

impl Shell {
    fn new(state: DesktopAppState) -> Result<Self> {
        let platform = HeadlessPlatform::new(1280, 800, 1.0);
        let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
        let handle = app.update(|cx| {
            register_desktop_fonts(cx)?;
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.0), px(0.0)),
                        size(px(1280.0), px(800.0)),
                    ))),
                    ..WindowOptions::default()
                },
                |_, cx| cx.new(|cx| DesktopShellView::new(state, cx)),
            )
        })?;
        let window = platform
            .windows()
            .into_iter()
            .next()
            .context("desktop window")?;
        window.request_frame();
        Ok(Self {
            app,
            handle,
            window,
        })
    }

    fn edit<T>(&self, edit: impl FnOnce(&mut DesktopAppState) -> T) -> Result<T> {
        let out = self.app.update(|cx| {
            self.handle.update(cx, |view, _, cx| {
                let out = edit(view.state_mut());
                cx.notify();
                out
            })
        })?;
        self.window.request_frame();
        Ok(out)
    }

    fn bounds(&self, id: &str) -> Result<Option<SnapshotRect>> {
        self.app.update(|cx| {
            self.handle.update(cx, |_, window, _| {
                window
                    .frame_snapshot()
                    .elements
                    .get(id)
                    .map(|element| element.bounds)
            })
        })
    }
}

fn state(theme: ThemeMode) -> (DesktopAppState, [String; 2]) {
    let mut state = DesktopAppState::seed_showcase(theme, "2026-12-04");
    let ids =
        [("Estimate", "number", "3"), ("Status", "text", "Ready")].map(|(name, kind, value)| {
            let id = state
                .store
                .create_custom_property(DOC, name, kind)
                .expect("new property");
            assert!(state.store.set_custom_property_value(DOC, &id, value));
            id
        });
    state.navigate_active_pane(DesktopRoute::Doc(DOC.into()));
    state.inspector_tab = Some(DocInspectorTab::Info);
    (state, ids)
}

#[test]
fn builtin_and_custom_property_rows_share_the_web_name_column() -> Result<()> {
    for theme in [ThemeMode::Light, ThemeMode::Dark] {
        let (state, ids) = state(theme);
        let shell = Shell::new(state)?;
        let row = shell
            .bounds("desktop.inspector.builtin.updatedAt")?
            .context("updated row")?;
        for id in &ids {
            let label = format!("{theme:?} {id}");
            let name = shell
                .bounds(&format!("desktop.inspector.custom.{id}.name"))?
                .context("custom name")?;
            let value = shell
                .bounds(&format!("desktop.inspector.custom.{id}.value"))?
                .context("custom value")?;
            assert_eq!((name.x, name.width), (row.x, NAME_WIDTH), "{label}: name");
            assert_eq!(value.x, row.x + NAME_WIDTH + ROW_GAP, "{label}: value");
            assert!(value.x + value.width <= row.x + row.width, "{label}: width");
        }
    }
    Ok(())
}

#[test]
fn inspector_rows_follow_property_trash_and_link_edits() -> Result<()> {
    let (state, _) = state(ThemeMode::Light);
    let shell = Shell::new(state)?;
    let shown = |id: &str| shell.bounds(id).map(|bounds| bounds.is_some());
    let backlink = "desktop.inspector.backlink.doc-arch";
    assert!(shown(backlink)?, "seeded backlink");

    let added = shell.edit(|state| {
        state
            .store
            .create_custom_property(DOC, "Owner", "text")
            .expect("new property")
    })?;
    assert!(shown(&format!("desktop.inspector.custom.{added}.name"))?);

    assert!(shell.edit(|state| state.store.trash_doc("doc-arch", 1_764_301_000))?);
    assert!(!shown(backlink)?, "trashed backlink");
    assert!(shell.edit(|state| state.store.restore_doc("doc-arch", 1_764_301_001))?);
    assert!(shown(backlink)?, "restored backlink");

    let source = shell.edit(|state| {
        let id = state.store.create_doc(
            "Linked note",
            affine_store::directory::DocMode::Page,
            None,
            1_764_301_002,
        );
        let entry = state.store.docs.get_mut(&id).expect("new doc");
        entry.meta.outgoing_refs.push(DOC.into());
        state.store.trash_doc(&id, 1_764_301_003);
        state.store.restore_doc(&id, 1_764_301_004);
        id
    })?;
    assert!(
        shown(&format!("desktop.inspector.backlink.{source}"))?,
        "new link"
    );
    Ok(())
}
