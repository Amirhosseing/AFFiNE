//! PlaygroundView glue for `blocksuite_editor::edgeless`.

mod commands;
mod commit;
mod connector_edit;
mod copy_cut;
mod element_toolbar;
mod gestures;
mod group_ops;
mod inline_edit;
mod paste;
pub(crate) mod paste_convert;
mod shape_picker;

pub use blocksuite_editor::edgeless::*;

pub(crate) use commands::find_surface_element;
use commands::{find_block, max_spatial_index};

impl EdgelessToolbarHost for crate::PlaygroundView {
    fn edgeless_active_tool(&self) -> EdgelessTool {
        self.edgeless.authoring.tool
    }

    fn edgeless_active_shape_type(&self) -> ShapePreset {
        self.edgeless.authoring.active_shape_type()
    }

    fn edgeless_toggle_shape_picker(
        &mut self,
        window: &mut ui::Window,
        cx: &mut ui::Context<Self>,
    ) {
        crate::PlaygroundView::edgeless_toggle_shape_picker(self, window, cx);
    }

    fn edgeless_select_tool(
        &mut self,
        tool: EdgelessTool,
        window: &mut ui::Window,
        cx: &mut ui::Context<Self>,
    ) {
        crate::PlaygroundView::edgeless_select_tool(self, tool, window, cx);
    }
}

impl crate::PlaygroundView {
    /// Transform window coordinates `(x, y)` into an inline-edited Edgeless Note/EdgelessText
    /// block's local flow coordinates `(flow_x, flow_y)` when `(x, y)` lies inside the card.
    pub(crate) fn edgeless_screen_to_spatial_flow(
        &self,
        x: f32,
        y: f32,
        editing_id: &str,
        is_note: bool,
    ) -> Option<(f32, f32)> {
        let info = self
            .edgeless
            .authoring
            .painted_items
            .iter()
            .find(|i| i.id == editing_id)?;
        let vp_origin = ui::point(ui::px(0.0), ui::px(crate::TOPBAR_HEIGHT));
        let world_pt = self
            .edgeless
            .camera
            .screen_to_world(ui::point(ui::px(x), ui::px(y)), vp_origin);
        let wx = f32::from(world_pt.x);
        let wy = f32::from(world_pt.y);
        if !point_in_rotated_rect(wx, wy, info.rect, info.rotate_deg) {
            return None;
        }
        let (cx_w, cy_w) = info.rect.center();
        let (lx, ly) = rotate_point_around(wx, wy, cx_w, cy_w, -info.rotate_deg);
        let pad = if is_note { NOTE_CARD_PADDING } else { 0.0 };
        let flow_x = (lx - info.rect.x) / info.scale - pad;
        let flow_y = (ly - info.rect.y) / info.scale - pad;
        Some((flow_x, flow_y))
    }
}

#[cfg(test)]
mod tests {
    use ui::AppContext;

    #[test]
    fn frame_one_zoom_badge_matches_fitted_camera_zoom() {
        let platform = ui::HeadlessPlatform::new(1280, 800, 1.0);
        let app = ui::Application::with_platform(platform.clone()).run_embedded(|cx| {
            crate::register_bundled_fonts(cx).unwrap();
        });
        let win = app
            .update(|cx| {
                cx.open_window(ui::WindowOptions::default(), |_window, cx| {
                    cx.new(|cx| {
                        crate::PlaygroundView::with_options(
                            crate::PlaygroundOptions {
                                mode: crate::PlaygroundMode::Edgeless,
                                ..Default::default()
                            },
                            cx,
                        )
                    })
                })
            })
            .unwrap();
        let hw = platform.windows().into_iter().next().unwrap();
        hw.request_frame();
        // Frame 1 must already display the fitted zoom percentage (not stale "100%").
        let snap = app
            .update(|cx| win.update(cx, |_, window, _| window.frame_snapshot().clone()))
            .unwrap();
        let badge = snap
            .elements
            .get("chrome.edgeless_zoom.reset")
            .expect("chrome.edgeless_zoom.reset missing on frame 1");
        let text = badge.text.as_deref().unwrap_or("");
        assert_ne!(
            text, "100%",
            "Frame 1 zoom badge must reflect fitted camera, got {text}"
        );
        assert!(text.ends_with('%'), "expected percentage badge, got {text}");
        assert!(
            snap.elements.contains_key("chrome.edgeless_toolbar"),
            "chrome.edgeless_toolbar must be mounted on Frame 1"
        );
    }

    #[test]
    fn edgeless_edge_resize_outer_corner_rotate_and_hover_cursor() {
        use ui::{
            CursorStyle, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput,
            point, px,
        };

        let platform = ui::HeadlessPlatform::new(1280, 800, 1.0);
        let app = ui::Application::with_platform(platform.clone()).run_embedded(|cx| {
            crate::register_bundled_fonts(cx).unwrap();
        });
        let win = app
            .update(|cx| {
                cx.open_window(ui::WindowOptions::default(), |_window, cx| {
                    cx.new(|cx| {
                        crate::PlaygroundView::with_options(
                            crate::PlaygroundOptions {
                                mode: crate::PlaygroundMode::Edgeless,
                                ..Default::default()
                            },
                            cx,
                        )
                    })
                })
            })
            .unwrap();
        let hw = platform.windows().into_iter().next().unwrap();
        // Set a deterministic 1.0x camera with pan (0, 0) and select shape "collect" [818, 522, 150, 82].
        app.update(|cx| {
            win.update(cx, |v, _w, cx| {
                v.set_edgeless_camera(0.0, 0.0, 1.0, cx);
                v.edgeless_set_selection(["collect".to_string()], cx);
            })
        })
        .unwrap();
        hw.request_frame();

        let topbar = crate::TOPBAR_HEIGHT;
        // Hover at 30% along the top edge of "collect": x = 818 + 45 = 863, y = topbar + 522.
        hw.dispatch_input(PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(863.0), px(topbar + 522.0)),
            pressed_button: None,
            modifiers: ui::Modifiers::default(),
        }));
        platform.run_until_parked();
        let hover_top = app
            .update(|cx| win.update(cx, |v, _, _| v.edgeless.authoring.hover_cursor))
            .unwrap();
        assert_eq!(hover_top, Some(CursorStyle::ResizeUpDown));

        // Drag east edge at 30% from top (x = 968, y = topbar + 546) rightward by +40px -> width grows 150 -> 190.
        hw.dispatch_input(PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: point(px(968.0), px(topbar + 546.0)),
            modifiers: ui::Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }));
        hw.dispatch_input(PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(1008.0), px(topbar + 546.0)),
            pressed_button: Some(MouseButton::Left),
            modifiers: ui::Modifiers::default(),
        }));
        hw.dispatch_input(PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: point(px(1008.0), px(topbar + 546.0)),
            modifiers: ui::Modifiers::default(),
            click_count: 1,
        }));
        platform.run_until_parked();
        hw.request_frame();
        let resized_w = app
            .update(|cx| {
                win.update(cx, |v, _, _| {
                    v.edgeless.authoring.single_selected().unwrap().rect.w
                })
            })
            .unwrap();
        assert!(
            (resized_w - 190.0).abs() < 1.0,
            "expected width ~190, got {resized_w}"
        );

        // Hover 8px outside NW corner (810, topbar + 514) -> OpenHand rotation cursor, then drag to rotate.
        hw.dispatch_input(PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(810.0), px(topbar + 514.0)),
            pressed_button: None,
            modifiers: ui::Modifiers::default(),
        }));
        platform.run_until_parked();
        let hover_rot = app
            .update(|cx| win.update(cx, |v, _, _| v.edgeless.authoring.hover_cursor))
            .unwrap();
        assert_eq!(hover_rot, Some(CursorStyle::OpenHand));

        hw.dispatch_input(PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: point(px(810.0), px(topbar + 514.0)),
            modifiers: ui::Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }));
        hw.dispatch_input(PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(913.0), px(topbar + 460.0)),
            pressed_button: Some(MouseButton::Left),
            modifiers: ui::Modifiers::default(),
        }));
        hw.dispatch_input(PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: point(px(913.0), px(topbar + 460.0)),
            modifiers: ui::Modifiers::default(),
            click_count: 1,
        }));
        platform.run_until_parked();
        hw.request_frame();
        let rotated_deg = app
            .update(|cx| {
                win.update(cx, |v, _, _| {
                    v.edgeless.authoring.single_selected().unwrap().rotate_deg
                })
            })
            .unwrap();
        assert!(
            rotated_deg.abs() > 10.0,
            "expected outer-corner drag to rotate, got {rotated_deg}"
        );
    }
}
