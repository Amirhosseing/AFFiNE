use ui::{AnyElement, Context, Pixels, Size, Window, div, prelude::*, px};

use super::{
    EdgelessTool, NavigatorMode, PresentationFrame, presentation_frames, presentation_mask,
};
use crate::{PlaygroundMode, PlaygroundView, theme::Palette};

#[derive(Default)]
pub(crate) struct Presentation {
    pub(super) frames: Vec<PresentationFrame>,
    pub(super) index: usize,
    revision: Option<u64>,
    viewport: Option<Size<Pixels>>,
    pub(super) mode: NavigatorMode,
    pub(super) black_background: bool,
    pub(super) hide_toolbar: bool,
    pub(super) menu: Option<Menu>,
    pub(super) frame_scroll_y: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Menu {
    Frames,
    Settings,
}

impl Presentation {
    pub(super) fn current(&self) -> Option<&PresentationFrame> {
        self.frames.get(self.index)
    }
}

impl PlaygroundView {
    /// Start or stop frame presentation in this Edgeless editor.
    pub fn toggle_presentation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode != PlaygroundMode::Edgeless || self.snapshot.is_none() {
            return;
        }
        self.editor_focus.focus(window, cx);
        if self.edgeless.authoring.tool == EdgelessTool::Present {
            self.stop_presentation(cx);
            return;
        }

        let selected = (self.edgeless.authoring.selection.len() == 1)
            .then(|| self.edgeless.authoring.selection.first().cloned())
            .flatten();
        self.finish_inline_targets(
            crate::overlays::InlineTargetEnd::CommitPreedit,
            Some(window),
            Some(cx),
        );
        self.edgeless_commit_inline_edit(window, cx);
        self.dismiss_all_database_authoring(None, cx);
        self.reset_canvas_tool_panels();
        self.doc_panel_tab = None;
        self.overlays.close_context_menu(self.now_ms(cx));
        self.edgeless.authoring.reset_transient();
        self.edgeless.authoring.selection.clear();
        self.edgeless.authoring.quick_connect_hover = None;
        self.edgeless_readonly_selection_target = None;
        self.edgeless.drag_pan_anchor = None;
        self.edgeless_camera_transition = None;
        self.edgeless_pan_fling = None;

        let state = &mut self.edgeless_presentation;
        state.index = 0;
        state.revision = None;
        state.viewport = None;
        state.menu = None;
        self.edgeless.authoring.tool = EdgelessTool::Present;
        self.sync_presentation_frames();
        let state = &mut self.edgeless_presentation;
        if let Some(index) =
            selected.and_then(|id| state.frames.iter().position(|frame| frame.id == id))
        {
            state.index = index;
        }
        self.center_presentation_frame(self.canvas_rect(window).1);
        if self.edgeless_presentation.frames.is_empty() {
            self.show_timed_context_toast(
                "The presentation requires at least 1 frame. You can firstly create a frame.",
                cx,
            );
        }
        cx.notify();
    }

    pub(crate) fn reset_presentation(&mut self) {
        if self.edgeless.authoring.tool == EdgelessTool::Present {
            self.edgeless.authoring.tool = if self.edgeless_readonly {
                EdgelessTool::Hand
            } else {
                EdgelessTool::Select
            };
        }
        let state = &mut self.edgeless_presentation;
        state.frames.clear();
        state.index = 0;
        state.revision = None;
        state.viewport = None;
        state.menu = None;
    }

    pub(super) fn stop_presentation(&mut self, cx: &mut Context<Self>) {
        self.reset_presentation();
        self.edgeless.authoring.reset_transient();
        self.edgeless.drag_pan_anchor = None;
        self.edgeless_pan_fling = None;
        cx.notify();
    }

    pub(super) fn dismiss_presentation(&mut self, cx: &mut Context<Self>) -> bool {
        if self.edgeless.authoring.tool != EdgelessTool::Present {
            return false;
        }
        if self.edgeless_presentation.menu.take().is_some() {
            cx.notify();
        } else {
            self.stop_presentation(cx);
        }
        true
    }

    pub(super) fn presentation_key_down(&mut self, key: &str, cx: &mut Context<Self>) {
        match key {
            "left" => self.step_presentation(false, cx),
            "right" => self.step_presentation(true, cx),
            "space" => self.edgeless.authoring.space_pan = true,
            _ => {}
        }
    }

    fn sync_presentation_frames(&mut self) {
        let state = &mut self.edgeless_presentation;
        if state.revision == Some(self.doc_rev) {
            return;
        }
        let frames = self
            .snapshot
            .as_deref()
            .map(presentation_frames)
            .unwrap_or_default();
        let next = state
            .current()
            .and_then(|current| frames.iter().position(|frame| frame.id == current.id))
            .unwrap_or_else(|| state.index.min(frames.len().saturating_sub(1)));
        if state.current() != frames.get(next) {
            state.viewport = None;
        }
        state.index = next;
        state.frames = frames;
        state.revision = Some(self.doc_rev);
    }

    pub(crate) fn update_presentation_camera(&mut self, viewport: Size<Pixels>) {
        self.sync_presentation_frames();
        if self.edgeless_presentation.viewport != Some(viewport) {
            self.center_presentation_frame(viewport);
        }
    }

    pub(super) fn center_presentation_frame(&mut self, viewport: Size<Pixels>) {
        let state = &mut self.edgeless_presentation;
        if let Some(camera) = state
            .current()
            .and_then(|frame| state.mode.camera(frame.bounds?, viewport))
        {
            self.edgeless.camera = camera;
            self.edgeless.camera_initialized = true;
            self.edgeless_camera_transition = None;
            self.edgeless_pan_fling = None;
        }
        state.viewport = Some(viewport);
    }

    pub(super) fn step_presentation(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.sync_presentation_frames();
        let state = &self.edgeless_presentation;
        if state.frames.is_empty() {
            return;
        }
        let next = if forward {
            (state.index + 1 < state.frames.len()).then_some(state.index + 1)
        } else {
            state.index.checked_sub(1)
        };
        if let Some(index) = next {
            self.jump_to_presentation_frame(index, cx);
        } else {
            let message = if forward {
                "You have reached the last frame"
            } else {
                "You have reached the first frame"
            };
            self.show_timed_context_toast(message, cx);
            cx.notify();
        }
    }

    pub(super) fn select_presentation_frame(&mut self, id: &str, cx: &mut Context<Self>) {
        self.sync_presentation_frames();
        if let Some(index) = self
            .edgeless_presentation
            .frames
            .iter()
            .position(|frame| frame.id == id)
        {
            self.jump_to_presentation_frame(index, cx);
        }
    }

    fn jump_to_presentation_frame(&mut self, index: usize, cx: &mut Context<Self>) {
        self.sync_presentation_frames();
        if index < self.edgeless_presentation.frames.len() {
            self.edgeless_presentation.index = index;
            self.edgeless_presentation.menu = None;
            self.center_presentation_frame(self.canvas_rect_cached().1);
            cx.notify();
        }
    }

    pub(crate) fn close_presentation_menu(&mut self, cx: &mut Context<Self>) {
        if self.edgeless_presentation.menu.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn presentation_controls(
        &self,
        viewport: Size<Pixels>,
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<AnyElement>) {
        let state = &self.edgeless_presentation;
        let mask = state
            .black_background
            .then(|| state.current()?.bounds)
            .flatten();
        let masks = mask
            .into_iter()
            .flat_map(|frame| presentation_mask(frame, self.edgeless.camera, viewport))
            .filter(|rect| !rect.is_empty())
            .map(|rect| {
                div()
                    .absolute()
                    .left(px(rect.x))
                    .top(px(rect.y))
                    .w(px(rect.w))
                    .h(px(rect.h))
                    .bg(ui::black())
            });
        (
            div()
                .absolute()
                .inset_0()
                .children(masks)
                .into_any_element(),
            Some(self.presentation_toolbar(viewport, palette, cx)),
        )
    }
}

// Source: PresentationIcon in @blocksuite/icons 2.2.17.
pub const PRESENTATION_ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"><path fill="currentColor" fill-rule="evenodd" d="M3.174 3.952c0-.426.346-.772.772-.772h15.957a.772.772 0 0 1 0 1.544h-.368v9.853h.367a.772.772 0 0 1 0 1.545h-7.206v1.661l3.942 2.252a.772.772 0 1 1-.766 1.341l-3.176-1.815v1.487a.772.772 0 0 1-1.544 0v-1.421l-3.062 1.75a.772.772 0 1 1-.766-1.341l3.828-2.188v-1.726H3.946a.772.772 0 1 1 0-1.545h.368V4.724h-.368a.77.77 0 0 1-.772-.772m2.684.772h12.133v9.853H5.858zm3.42 4.357a.772.772 0 0 0-1.545 0v2.28a.772.772 0 0 0 1.544 0zm2.646-2.482c.427 0 .772.346.772.772v3.99a.772.772 0 0 1-1.544 0V7.37c0-.426.346-.772.772-.772m4.192 3.622a.772.772 0 0 0-1.545 0v1.14a.772.772 0 1 0 1.545 0z" clip-rule="evenodd"/></svg>"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HOME_PAGE_ID;
    use blocksuite_playground_doc::schema::BlockSpec;
    use ui::{KeyDownEvent, Keystroke};

    #[test]
    fn presentation_uses_selected_frame_and_navigates_in_order_without_writes() {
        let (_, app, handle, hw) =
            super::super::edgeless_toolbar_tests::start_edgeless_toolbar_view();
        app.update(|cx| {
            handle
                .update(cx, |view, window, cx| {
                    view.edit_document(cx, |doc| {
                        let page = doc.workspace.page_mut(HOME_PAGE_ID).unwrap();
                        for (id, title, index, geometry) in [
                            ("later", "Later", Some("a1"), "[1200,0,600,400]"),
                            ("earlier", "Earlier", Some("Zz"), "[0,500,800,300]"),
                            (
                                "legacy-first",
                                "First legacy",
                                Some(""),
                                "[1000,500,600,400]",
                            ),
                            ("legacy-last", "Last legacy", None, "[1000,1000,600,400]"),
                        ] {
                            page.add_block(
                                id,
                                BlockSpec::Frame {
                                    title: title.into(),
                                    xywh: Some(geometry.into()),
                                    presentation_index: index.map(str::to_string),
                                },
                                Some("surf"),
                                None,
                                100,
                            )
                            .unwrap();
                            if index.is_none() {
                                page.set_block_prop(
                                    id,
                                    "prop:presentationIndex",
                                    y_octo::SessionValue::Any(y_octo::Any::Null),
                                    101,
                                )
                                .unwrap();
                            }
                        }
                    });
                    view.edgeless_set_selection(["later".to_string()], cx);
                    view.toggle_presentation(window, cx);
                    let revision = view.doc_rev;
                    let state = &view.edgeless_presentation;
                    let ids: Vec<_> = state.frames.iter().map(|frame| frame.id.as_str()).collect();
                    assert_eq!(
                        ids,
                        [
                            "earlier",
                            "frame-outer",
                            "later",
                            "frame-empty",
                            "legacy-first",
                            "legacy-last"
                        ]
                    );
                    assert_eq!(state.index, 2);
                    let (_, viewport) = view.canvas_rect(window);
                    assert_eq!(
                        view.edgeless_camera().viewport_center_world(viewport),
                        (1500.0, 200.0)
                    );
                    let key = |name| KeyDownEvent {
                        keystroke: Keystroke::parse(name).unwrap(),
                        is_held: false,
                        prefer_character_input: false,
                    };
                    for (name, index, toast) in [
                        ("right", 3, None),
                        ("right", 4, None),
                        ("right", 5, None),
                        ("right", 5, Some("You have reached the last frame")),
                        ("left", 4, None),
                        ("left", 3, None),
                        ("left", 2, None),
                        ("left", 1, None),
                        ("left", 0, None),
                        ("left", 0, Some("You have reached the first frame")),
                    ] {
                        assert!(view.edgeless_key_down(&key(name), window, cx));
                        let state = &view.edgeless_presentation;
                        assert_eq!(state.index, index);
                        if let Some(message) = toast {
                            assert_eq!(view.overlays.context_toast_message(), Some(message));
                        }
                        let bounds = state.current().unwrap().bounds.unwrap();
                        let (actual_x, actual_y) =
                            view.edgeless_camera().viewport_center_world(viewport);
                        let (x, y) = bounds.center();
                        assert!((actual_x - x).abs() < 0.001 && (actual_y - y).abs() < 0.001);
                    }
                    view.edgeless_presentation.menu = Some(Menu::Settings);
                    assert!(view.dismiss_transient_on_escape(&key("escape"), window, cx));
                    assert_eq!(view.edgeless.authoring.tool, EdgelessTool::Present);
                    assert!(view.edgeless_presentation.menu.is_none());
                    assert!(view.dismiss_transient_on_escape(&key("escape"), window, cx));
                    assert_eq!(view.edgeless.authoring.tool, EdgelessTool::Select);
                    assert_eq!(view.doc_rev, revision);
                })
                .unwrap();
        });
        hw.request_frame();
    }

    #[test]
    fn legacy_indices_control_the_starting_camera_and_right_arrow() {
        let (_, app, handle, _) =
            super::super::edgeless_toolbar_tests::start_edgeless_toolbar_view();
        app.update(|cx| {
            handle
                .update(cx, |view, window, cx| {
                    view.edit_document(cx, |doc| {
                        let page = doc.workspace.page_mut(HOME_PAGE_ID).unwrap();
                        for id in ["frame-outer", "frame-empty"] {
                            page.delete_block_subtree("surf", id, 100).unwrap();
                        }
                        for (id, xywh, index) in [
                            ("A", "[1000,500,600,400]", "a2"),
                            ("B", "[0,0,200,200]", "a1"),
                        ] {
                            page.add_block(
                                id,
                                BlockSpec::Frame {
                                    title: id.into(),
                                    xywh: Some(xywh.into()),
                                    presentation_index: None,
                                },
                                Some("surf"),
                                None,
                                101,
                            )
                            .unwrap();
                            page.set_block_index(id, index, 102).unwrap();
                            page.set_block_prop(
                                id,
                                "prop:presentationIndex",
                                y_octo::SessionValue::Any(y_octo::Any::Null),
                                102,
                            )
                            .unwrap();
                        }
                        let snapshot = page.read_page_snapshot().unwrap();
                        let traversal: Vec<_> = snapshot
                            .root
                            .iter()
                            .flat_map(|root| root.walk())
                            .filter(|node| node.id == "A" || node.id == "B")
                            .map(|node| node.id.as_str())
                            .collect();
                        assert_eq!(traversal, ["A", "B"]);
                    });

                    view.toggle_presentation(window, cx);
                    let (_, viewport) = view.canvas_rect(window);
                    let right = KeyDownEvent {
                        keystroke: Keystroke::parse("right").unwrap(),
                        is_held: false,
                        prefer_character_input: false,
                    };
                    for (id, (x, y)) in [("B", (100.0, 100.0)), ("A", (1300.0, 700.0))] {
                        if id == "A" {
                            assert!(view.edgeless_key_down(&right, window, cx));
                        }
                        assert_eq!(view.edgeless_presentation.current().unwrap().id, id);
                        let (cx, cy) = view.edgeless_camera().viewport_center_world(viewport);
                        assert!((cx - x).abs() < 0.001 && (cy - y).abs() < 0.001);
                    }
                })
                .unwrap();
        });
    }

    #[test]
    fn readonly_empty_presentation_keeps_camera_and_exits_to_hand() {
        let (_, app, handle, _) =
            super::super::edgeless_toolbar_tests::start_edgeless_toolbar_view();
        app.update(|cx| {
            handle.update(cx, |view, window, cx| {
                view.edit_document(cx, |doc| {
                    let page = doc.workspace.page_mut(HOME_PAGE_ID).unwrap();
                    for id in ["frame-outer", "frame-empty"] {
                        page.delete_block_subtree("surf", id, 100).unwrap();
                    }
                });
                view.set_edgeless_readonly(true, window, cx);
                let camera = view.edgeless_camera();
                view.toggle_presentation(window, cx);
                assert!(view.edgeless_presentation.frames.is_empty());
                assert_eq!(view.overlays.context_toast_message(), Some(
                    "The presentation requires at least 1 frame. You can firstly create a frame."
                ));
                assert_eq!(view.edgeless_camera(), camera);
                assert_eq!(view.edgeless.authoring.tool, EdgelessTool::Present);
                view.toggle_presentation(window, cx);
                assert_eq!(view.edgeless.authoring.tool, EdgelessTool::Hand);
            }).unwrap();
        });
    }
}
