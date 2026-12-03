//! Center Peek shell for the live document preview.

use playground::PlaygroundView;
use ui::{
    App, AppContext, Context, Entity, FocusHandle, Hsla, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, StatefulInteractiveElement, Styled, WeakFocusHandle, Window, div,
    px, svg,
};

use crate::{
    CLOSE_ICON_SVG, DesktopFlexExt, DesktopPalette, SPLIT_ICON_SVG,
    editor_host::DesktopEditorHost,
    split_view::{DocViewMode, PaneId},
    state::DesktopAppState,
    workbench::{DesktopShellView, backdrop},
};

/// Actions that promote or dismiss [`PeekViewState`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeekAction {
    OpenInCurrentPane,
    OpenInSplitView,
    Close,
}

/// State machine for the centered document `PeekView` modal.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PeekViewState {
    pub doc_id: Option<String>,
    pub source_doc_id: Option<String>,
    pub mode: Option<DocViewMode>,
    pub scroll_y: f32,
    pub(crate) focus_pane: Option<PaneId>,
}

impl PeekViewState {
    pub fn is_open(&self) -> bool {
        self.doc_id.is_some()
    }

    pub fn open(&mut self, target_doc_id: impl Into<String>, source_doc_id: Option<String>) {
        self.open_with_mode(target_doc_id, source_doc_id, None);
    }

    pub fn open_with_mode(
        &mut self,
        target_doc_id: impl Into<String>,
        source_doc_id: Option<String>,
        mode: Option<DocViewMode>,
    ) {
        self.doc_id = Some(target_doc_id.into());
        self.source_doc_id = source_doc_id;
        self.mode = mode;
        self.scroll_y = 0.0;
        self.focus_pane = None;
    }

    pub fn close(&mut self) {
        self.doc_id = None;
        self.source_doc_id = None;
        self.mode = None;
        self.scroll_y = 0.0;
        self.focus_pane = None;
    }
}

pub(crate) struct PeekFocus {
    pub(crate) active_pane_focus: FocusHandle,
    pub(crate) editor_scope: FocusHandle,
    pub(crate) last_active_pane: Option<PaneId>,
    session: Option<PeekFocusSession>,
}

struct PeekFocusSession {
    workspace: String,
    target: Option<String>,
    source_pane: PaneId,
    source_doc: Option<String>,
    source_focus: Option<WeakFocusHandle>,
}

impl PeekFocus {
    pub(crate) fn new(cx: &mut App) -> Self {
        Self {
            active_pane_focus: cx.focus_handle(),
            editor_scope: cx.focus_handle(),
            last_active_pane: None,
            session: None,
        }
    }

    pub(crate) fn mount(
        &mut self,
        state: &mut DesktopAppState,
        host: &mut DesktopEditorHost,
        size: (f32, f32),
        window: &mut Window,
        cx: &mut Context<DesktopShellView>,
    ) -> Option<Entity<PlaygroundView>> {
        let doc_id = state.peek_view.doc_id.as_deref()?;
        let mode = state
            .peek_view
            .mode
            .or_else(|| state.openable_doc_mode(doc_id))?;
        let full_width = state.effective_page_full_width(doc_id);
        let workspace = &state.store.active_workspace().id;
        let source = state.split.active();
        if self
            .session
            .as_ref()
            .is_none_or(|session| &session.workspace != workspace)
        {
            let focused_pane = self
                .last_active_pane
                .filter(|_| self.active_pane_focus.contains_focused(window, cx));
            self.session = Some(PeekFocusSession {
                workspace: workspace.clone(),
                target: None,
                source_pane: source.id,
                source_doc: source.active_route().doc_id().map(ToOwned::to_owned),
                source_focus: window
                    .focused(cx)
                    .filter(|focus| {
                        focused_pane == Some(source.id) && focus != &self.active_pane_focus
                    })
                    .map(|focus| focus.downgrade()),
            });
            cancel_composition(
                host.pane_entity(focused_pane.unwrap_or(source.id)).as_ref(),
                window,
                cx,
            );
        }
        let session = self.session.as_mut()?;
        let changed = session.target.as_deref() != Some(doc_id);
        if changed {
            cancel_composition(host.peek_entity().as_ref(), window, cx);
        }
        let editor = host.ensure_peek_editor(
            doc_id,
            mode,
            state.theme,
            size.0,
            size.1,
            &mut state.store,
            cx,
        )?;
        if editor.read(cx).is_current_page_full_width() != full_width {
            editor.update(cx, |view, cx| {
                view.set_page_full_width(doc_id, full_width);
                cx.notify();
            });
        }
        if changed {
            focus_editor(&editor, window, cx);
            session.target = Some(doc_id.to_owned());
        }
        Some(editor)
    }

    pub(crate) fn cover(&mut self, host: &DesktopEditorHost, window: &mut Window, cx: &mut App) {
        if self
            .session
            .as_mut()
            .and_then(|session| session.target.take())
            .is_some()
        {
            cancel_composition(host.peek_entity().as_ref(), window, cx);
        }
    }

    pub(crate) fn leave(
        &mut self,
        state: &mut DesktopAppState,
        host: &DesktopEditorHost,
        shell_focus: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        let destination = state.peek_view.focus_pane.take();
        let Some(session) = self.session.take() else {
            return;
        };
        cancel_composition(host.peek_entity().as_ref(), window, cx);
        let pane = state.split.panes.iter().find(|pane| {
            if let Some(id) = destination {
                pane.id == id
            } else {
                session.workspace == state.store.active_workspace().id
                    && pane.id == session.source_pane
                    && pane.active_route().doc_id() == session.source_doc.as_deref()
            }
        });
        if let Some(pane) = pane
            && let Some(doc_id) = pane.active_route().doc_id()
            && state.is_openable_doc(doc_id)
            && (destination.is_some() || !state.store.is_readonly_sqlite())
            && let Some(editor) = host.rendered_pane_entity(pane.id)
        {
            if destination.is_none()
                && state.split.active().id == pane.id
                && let Some(focus) = session.source_focus.and_then(|focus| focus.upgrade())
                && self.active_pane_focus.contains(&focus, window)
            {
                window.focus(&focus, cx);
                editor.update(cx, |_, cx| cx.notify());
            } else {
                focus_editor(&editor, window, cx);
            }
        } else {
            window.focus(shell_focus, cx);
        }
    }
}

fn cancel_composition(editor: Option<&Entity<PlaygroundView>>, window: &mut Window, cx: &mut App) {
    if let Some(editor) = editor {
        editor.update(cx, |view, cx| view.cancel_active_composition(window, cx));
    }
}

fn focus_editor(editor: &Entity<PlaygroundView>, window: &mut Window, cx: &mut App) {
    editor.update(cx, |view, cx| {
        if let Some(selection) = view.document_selection().cloned() {
            view.select_document_range(selection, window, cx);
        } else {
            view.focus_first_text_block(window, cx);
        }
    });
}

const CONTROL_SIZE: f32 = 32.0;
const CONTROL_GAP: f32 = 8.0;
const COMPACT_HEADER_HEIGHT: f32 = 48.0;

fn peek_modal_height(vh: f32) -> f32 {
    (vh * 0.90).min(900.0).round()
}

pub(crate) fn peek_body_size(vw: f32, vh: f32) -> (f32, f32) {
    let compact = vw < 640.0;
    let width = if compact {
        (vw - 32.0).max(0.0)
    } else {
        (vw * 0.90).min(1248.0)
    };
    let height = peek_modal_height(vh);
    let body_height = if compact {
        (height - COMPACT_HEADER_HEIGHT).max(0.0)
    } else {
        height
    };
    (width.round(), body_height)
}

fn peek_left(vw: f32, width: f32) -> f32 {
    let center = (vw - width) * 0.5;
    if vw < 640.0 {
        center.round()
    } else {
        center
            .min((vw - width - CONTROL_SIZE - 2.0 * CONTROL_GAP).max(0.0))
            .round()
    }
}

pub(crate) fn render_peek_view_modal(
    peek_entity: Option<Entity<PlaygroundView>>,
    editor_scope: FocusHandle,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement {
    ui::ViewElement::new(PeekModal {
        editor: peek_entity,
        editor_scope,
        palette,
        shell: cx.entity(),
    })
}

struct PeekModal {
    editor: Option<Entity<PlaygroundView>>,
    editor_scope: FocusHandle,
    palette: DesktopPalette,
    shell: Entity<DesktopShellView>,
}

impl RenderOnce for PeekModal {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let theme = self.shell.read(app).state.theme;
        let viewport = window.viewport_size();
        let vw = f32::from(viewport.width);
        let vh = f32::from(viewport.height);
        let compact = vw < 640.0;
        let (width, body_height) = peek_body_size(vw, vh);
        let height = peek_modal_height(vh);
        let header_height = height - body_height;
        let left = peek_left(vw, width);
        let top = ((vh - height) * 0.5).round();
        let palette = self.palette;
        let tokens = crate::theme_tokens_for(theme);
        let button_bg = crate::theme_color(
            tokens,
            "--affine-v2-centerPeek-buttonBackground",
            tokens.background_primary,
        );

        let body = if let Some(editor) = self.editor {
            div()
                .track_focus(&self.editor_scope)
                .w_full()
                .h_full()
                .bg(palette.bg_canvas)
                .capture_any_mouse_down(crate::editor_host::open_inline_reference(
                    editor.clone(),
                    None,
                    self.shell.downgrade(),
                ))
                .child(editor)
                .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .justify_center()
                .w_full()
                .h_full()
                .text_size(px(14.0))
                .text_color(palette.text_muted)
                .child("Document not found")
                .into_any_element()
        };

        let close = control(
            &self.shell,
            "desktop.peek.close",
            "Close",
            CLOSE_ICON_SVG,
            PeekAction::Close,
            palette,
            button_bg,
        );
        let expand = control(
            &self.shell,
            "desktop.peek.open_current",
            "Expand to full page",
            ui_tokens::icons::EXPAND_FULL.svg.as_bytes(),
            PeekAction::OpenInCurrentPane,
            palette,
            button_bg,
        );
        let mut controls = div().flex().gap(px(CONTROL_GAP));
        let controls = if compact {
            controls.style().justify_content = Some(ui::JustifyContent::FlexEnd);
            controls
                .h(px(header_height))
                .flex_shrink(0.0)
                .items_center()
                .px(px(CONTROL_GAP))
                .child(expand)
                .child(close)
        } else {
            controls = controls.flex_col().child(close).child(expand);
            controls.child(control(
                &self.shell,
                "desktop.peek.open_split",
                "Open in split view",
                SPLIT_ICON_SVG,
                PeekAction::OpenInSplitView,
                palette,
                button_bg,
            ))
        };

        let (header, rail) = if compact {
            (Some(controls.into_any_element()), None)
        } else {
            (None, Some(controls.into_any_element()))
        };
        let shell = self.shell;
        div()
            .absolute()
            .inset_0()
            .child(backdrop(
                "desktop.peek.backdrop",
                palette,
                move |_, _, app| {
                    shell.update(app, |shell, cx| {
                        shell.sync_editors(cx);
                        shell.state.apply_peek_action(PeekAction::Close);
                        cx.notify();
                    });
                },
            ))
            .child(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .id("desktop.peek.modal")
                    .snapshot("desktop.peek.modal", Some("desktop.shell.root"))
                    .w(px(width))
                    .h(px(height))
                    .occlude()
                    .on_click(|_, _, app| app.stop_propagation())
                    .rounded(px(12.0))
                    .child(
                        div()
                            .id("desktop.peek.card")
                            .snapshot("desktop.peek.card", Some("desktop.peek.modal"))
                            .rounded(px(12.0))
                            .overflow_hidden()
                            .bg(crate::rgba_to_hsla(tokens.background_overlay_panel))
                            .w_full()
                            .h_full()
                            .flex()
                            .flex_col()
                            .children(header)
                            .child(
                                div()
                                    .h(px(body_height))
                                    .w_full()
                                    .overflow_hidden()
                                    .child(body),
                            ),
                    ),
            )
            .children(rail.map(|rail| {
                div()
                    .absolute()
                    .left(px(left + width + CONTROL_GAP))
                    .top(px(top + CONTROL_GAP))
                    .child(rail)
            }))
    }
}

fn control(
    shell: &Entity<DesktopShellView>,
    id: &'static str,
    label: &'static str,
    icon: &'static [u8],
    action: PeekAction,
    palette: DesktopPalette,
    background: Hsla,
) -> impl IntoElement + use<> {
    let shell = shell.clone();
    let mut button = div()
        .id(id)
        .snapshot(id, Some("desktop.peek.modal"))
        .w(px(CONTROL_SIZE))
        .h(px(CONTROL_SIZE))
        .rounded(px(8.0))
        .bg(background)
        .cursor_pointer()
        .hover(move |style| style.bg(palette.bg_surface))
        .flex()
        .items_center()
        .justify_center()
        .on_click(move |_, _, app| {
            app.stop_propagation();
            shell.update(app, |shell, cx| {
                shell.sync_editors(cx);
                shell.state.apply_peek_action(action);
                cx.notify();
            });
        })
        .child(
            svg()
                .data(icon)
                .size(px(20.0))
                .text_color(palette.text_secondary),
        );
    button
        .interactivity()
        .tooltip(move |_, app| app.new(|_| ControlTooltip(label, palette)).into());
    button
}

struct ControlTooltip(&'static str, DesktopPalette);

impl ui::Render for ControlTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(4.0))
            .bg(self.1.bg_elevated)
            .text_color(self.1.text_primary)
            .text_size(px(12.0))
            .child(self.0)
    }
}

#[cfg(test)]
mod tests {
    use anyhow::{Context as _, Result};
    use ui::{
        Application, ApplicationHandle, Background, Bounds, HeadlessPlatform, HeadlessWindow,
        WindowBounds, WindowHandle, WindowOptions, point, size,
    };
    use ui_tokens::ThemeMode;

    use crate::{DesktopAppState, register_desktop_fonts};

    use super::*;

    #[test]
    fn peek_body_size_accounts_for_compact_header_and_desktop_limits() {
        for (vw, vh, expected) in [
            (639.0, 800.0, (607.0, 672.0)),
            (640.0, 800.0, (576.0, 720.0)),
            (390.0, 40.0, (358.0, 0.0)),
            (1920.0, 1200.0, (1248.0, 900.0)),
        ] {
            assert_eq!(peek_body_size(vw, vh), expected);
        }
    }

    fn open_peek(
        width: u32,
        height: u32,
        theme: ThemeMode,
    ) -> Result<(
        ApplicationHandle,
        WindowHandle<DesktopShellView>,
        HeadlessWindow,
    )> {
        open_shell(width, height, theme, |state| {
            state.open_peek_view("doc-sync")
        })
    }

    fn open_shell(
        width: u32,
        height: u32,
        theme: ThemeMode,
        setup: impl FnOnce(&mut DesktopAppState),
    ) -> Result<(
        ApplicationHandle,
        WindowHandle<DesktopShellView>,
        HeadlessWindow,
    )> {
        let platform = HeadlessPlatform::new(width, height, 1.0);
        let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
        let handle = app.update(|cx| {
            register_desktop_fonts(cx)?;
            let mut state = DesktopAppState::seed_showcase(theme, "2026-12-02");
            setup(&mut state);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.0), px(0.0)),
                        size(px(width as f32), px(height as f32)),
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
            .context("get the headless window")?;
        window.request_frame();
        Ok((app, handle, window))
    }

    type PeekFrame = (image::RgbaImage, Vec<ui::harness::SnapshotRect>);

    /// Renders the shell and returns the frame with the bounds of `ids` that it shows.
    fn render(
        (width, height): (u32, u32),
        theme: ThemeMode,
        setup: impl FnOnce(&mut DesktopAppState),
        ids: &[&str],
    ) -> Result<PeekFrame> {
        let (app, handle, _) = open_shell(width, height, theme, setup)?;
        app.update(|cx| {
            handle.update(cx, |_, window, _| {
                let elements = &window.frame_snapshot().elements;
                let bounds = ids
                    .iter()
                    .map(|id| elements.get(*id).map(|element| element.bounds))
                    .collect::<Option<Vec<_>>>()
                    .context("the peek view elements")?;
                Ok((window.render_to_image()?, bounds))
            })
        })?
    }

    fn pixel(image: &image::RgbaImage, x: f32, y: f32) -> [u8; 4] {
        image.get_pixel(x as u32, y as u32).0
    }

    #[test]
    fn peek_view_paints_theme_backdrop_card_and_control_tokens() -> Result<()> {
        for (theme, scrim_alpha, card_rgb, button_rgb) in [
            (
                ThemeMode::Light,
                178.0 / 255.0,
                [251, 251, 252],
                [255, 255, 255],
            ),
            (ThemeMode::Dark, 133.0 / 255.0, [30, 30, 30], [37, 37, 37]),
        ] {
            let (app, handle, _) = open_peek(1440, 900, theme)?;
            app.update(|cx| {
                handle.update(cx, |_, window, _| {
                    let frame = window.frame_snapshot();
                    let card = frame.elements["desktop.peek.card"].bounds;
                    assert_eq!(card, frame.elements["desktop.peek.modal"].bounds);
                    let backdrop = Background::from(ui::hsla(0.0, 0.0, 0.0, scrim_alpha));
                    let viewport =
                        Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()).scale(1.0);
                    assert!(
                        window
                            .rendered_scene()
                            .quads
                            .iter()
                            .any(|quad| quad.bounds == viewport && quad.background == backdrop),
                        "{theme:?}: missing the modal backdrop"
                    );
                })
            })?;
            // The compact header shows the card background beside the controls.
            let ids = [
                "desktop.peek.card",
                "desktop.peek.close",
                "desktop.peek.open_current",
            ];
            let (image, bounds) = render(
                (390, 844),
                theme,
                |state| state.open_peek_view("doc-sync"),
                &ids,
            )?;
            let card = bounds[0];
            assert_eq!(
                pixel(&image, card.x + 24.0, card.y + 24.0),
                [card_rgb[0], card_rgb[1], card_rgb[2], 255],
                "{theme:?}: the card must use the overlay panel background"
            );
            for (id, control) in ids.iter().zip(&bounds).skip(1) {
                assert_eq!(
                    pixel(&image, control.x + 3.0, control.y + control.height * 0.5),
                    [button_rgb[0], button_rgb[1], button_rgb[2], 255],
                    "{theme:?}: {id} must use the center peek button background"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn peek_view_leaves_pixels_outside_the_card_at_the_bare_backdrop() -> Result<()> {
        for (theme, scrim_alpha) in [(ThemeMode::Light, 178.0), (ThemeMode::Dark, 133.0)] {
            let (shell, _) = render((1440, 900), theme, |_| {}, &[])?;
            let (peek, bounds) = render(
                (1440, 900),
                theme,
                |state| state.open_peek_view("doc-sync"),
                &["desktop.peek.card", "desktop.peek.open_split"],
            )?;
            let (card, rail) = (bounds[0], bounds[1]);
            // The card controls sit outside the card, so skip their column.
            let rail_left = rail.x - CONTROL_GAP;
            let changed = peek
                .enumerate_pixels()
                .filter(|&(x, y, pixel)| {
                    let (fx, fy) = (x as f32, y as f32);
                    let inside_card = fx >= card.x
                        && fx < card.x + card.width
                        && fy >= card.y
                        && fy < card.y + card.height;
                    !inside_card
                        && fx < rail_left
                        && pixel.0[..3].iter().zip(&shell.get_pixel(x, y).0[..3]).any(
                            |(&actual, &base)| {
                                let expected = f32::from(base) * (1.0 - scrim_alpha / 255.0);
                                (f32::from(actual) - expected.round()).abs() > 1.0
                            },
                        )
                })
                .count();
            assert_eq!(changed, 0, "{theme:?}: the card paints outside its bounds");
        }
        Ok(())
    }

    #[test]
    fn peek_view_backdrop_dismisses_only_outside_the_preview() -> Result<()> {
        for (width, height) in [(1280, 800), (640, 800), (390, 844)] {
            let (app, handle, window) = open_peek(width, height, ThemeMode::Light)?;
            app.update(|cx| {
                handle.update(cx, |shell, window, _| {
                    assert!(shell.state.peek_view.is_open());
                    let frame = window.frame_snapshot();
                    let modal = frame.elements["desktop.peek.modal"].bounds;
                    let close = frame.elements["desktop.peek.close"].bounds;
                    assert_eq!(close.width, 32.0);
                    assert!(close.x + close.width <= width as f32);
                    if width >= 640 {
                        assert!(close.x >= modal.x + modal.width + CONTROL_GAP);
                        assert!(frame.elements.contains_key("desktop.peek.open_split"));
                    } else {
                        assert!(close.x < modal.x + modal.width);
                        assert!(!frame.elements.contains_key("desktop.peek.open_split"));
                    }
                })
            })?;

            window.simulate_click(point(px(width as f32 / 2.0), px(height as f32 / 2.0)));
            app.update(|cx| {
                handle.update(cx, |shell, _, _| assert!(shell.state.peek_view.is_open()))
            })?;
            window.simulate_click(point(px(4.0), px(4.0)));
            window.request_frame();
            app.update(|cx| {
                handle.update(cx, |shell, window, _| {
                    assert!(!shell.state.peek_view.is_open());
                    assert!(
                        !window
                            .frame_snapshot()
                            .elements
                            .contains_key("desktop.peek.modal")
                    );
                })
            })?;
        }
        Ok(())
    }
}
