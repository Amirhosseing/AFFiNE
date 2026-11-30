//! Modal touch-gesture routing for `database_record_sheet`, `image_lightbox`, and text-input
//! modal overlays so underlying `Page` / `Edgeless` surfaces never scroll behind an open modal.

use ui::{Context, InertialDecay, TouchGesture, Window};

use crate::{PlaygroundView, overlays::OverlayEvent};

use super::{FLING_FRICTION, FLING_MIN_VELOCITY, TouchStrokeOwner};

impl PlaygroundView {
    pub(crate) fn has_live_modal_touch_overlay(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.database_record_sheet.is_some() {
            if self.record_sheet_geometry(window).is_some() {
                return true;
            }
            self.database_record_sheet = None;
            cx.notify();
        }
        self.overlays.image_lightbox().is_some()
            || self.overlays.bookmark_prompt().is_some()
            || self.overlays.equation_editor().is_some()
            || self.overlays.link_field().is_some()
    }

    pub(super) fn handle_modal_touch_gestures(
        &mut self,
        sheet_geom: Option<(f32, f32, f32, f32, f32)>,
        now_ms: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_flings();
        for gesture in window.take_touch_gestures() {
            if self.overlays.image_lightbox().is_some() {
                self.handle_lightbox_touch_gesture(gesture, window, cx);
                continue;
            }
            match gesture {
                TouchGesture::PanStart { origin, .. } => {
                    self.active_touch_owner = TouchStrokeOwner::ModalOverlay;
                    if let Some((sheet_left, sheet_top, sheet_w, _, _)) = sheet_geom {
                        let (x, y) = (f32::from(origin.x), f32::from(origin.y));
                        if let Some(s) = self.database_record_sheet.as_mut() {
                            s.scroll_fling = None;
                            let in_sheet_x = x >= sheet_left && x <= sheet_left + sheet_w;
                            if in_sheet_x && y >= sheet_top && y <= sheet_top + 68.0 {
                                s.grabber_drag_start_y.get_or_insert(y);
                                s.touch_body_drag = false;
                            } else if in_sheet_x && y > sheet_top + 68.0 {
                                s.grabber_drag_start_y = None;
                                s.touch_body_drag = true;
                            } else {
                                s.grabber_drag_start_y = None;
                                s.touch_body_drag = false;
                            }
                        }
                    }
                }
                TouchGesture::Tap { position, count: 1 } => {
                    if let Some((sheet_left, sheet_top, sheet_w, _, _)) = sheet_geom {
                        let (x, y) = (f32::from(position.x), f32::from(position.y));
                        let outside = y < sheet_top || x < sheet_left || x > sheet_left + sheet_w;
                        if outside {
                            self.close_database_record_sheet(cx);
                        }
                    }
                }
                TouchGesture::PanUpdate { position, .. } => {
                    let y = f32::from(position.y);
                    let start_y = self
                        .database_record_sheet
                        .as_ref()
                        .and_then(|s| s.grabber_drag_start_y);
                    if let Some(y0) = start_y
                        && y - y0 >= 56.0
                    {
                        self.close_database_record_sheet(cx);
                    }
                }
                TouchGesture::PanEnd {
                    position,
                    velocity,
                    cancelled,
                    ..
                } => {
                    self.touch_scroll_axis_lock = None;
                    let y = f32::from(position.y);
                    let vy = f32::from(velocity.y);
                    let header_start = self
                        .database_record_sheet
                        .as_mut()
                        .and_then(|s| s.grabber_drag_start_y.take());
                    let was_body = self
                        .database_record_sheet
                        .as_mut()
                        .is_some_and(|s| std::mem::take(&mut s.touch_body_drag));
                    if let Some(y0) = header_start {
                        if !cancelled && y - y0 >= 56.0 {
                            self.close_database_record_sheet(cx);
                        }
                    } else if was_body
                        && !cancelled
                        && vy.abs() >= FLING_MIN_VELOCITY
                        && let Some((_, _, _, _, max_scroll)) = sheet_geom
                        && max_scroll > 0.0
                        && let Some(s) = self.database_record_sheet.as_mut()
                    {
                        s.scroll_fling = Some(InertialDecay::new(
                            f64::from(s.scroll_y),
                            -f64::from(vy),
                            FLING_FRICTION,
                            now_ms,
                        ));
                        window.request_animation_frame();
                    }
                }
                _ => {}
            }
        }
        if window.active_touch_count() == 0 {
            if self.active_touch_owner == TouchStrokeOwner::ImageResize
                && self.image_resize_drag.is_some()
            {
                self.cancel_image_resize_drag();
                cx.notify();
            }
            self.touch_long_press_anchor = None;
            self.touch_scroll_axis_lock = None;
            self.active_touch_owner = TouchStrokeOwner::None;
        }
    }

    fn handle_lightbox_touch_gesture(
        &mut self,
        gesture: TouchGesture,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match gesture {
            TouchGesture::PanStart { origin, .. } => {
                self.active_touch_owner = TouchStrokeOwner::ModalOverlay;
                self.dispatch_overlay(
                    OverlayEvent::ImageLightboxDragStart {
                        x: f32::from(origin.x),
                        y: f32::from(origin.y),
                    },
                    window,
                    cx,
                );
            }
            TouchGesture::PanUpdate { position, .. } => {
                self.dispatch_overlay(
                    OverlayEvent::ImageLightboxDragMove {
                        x: f32::from(position.x),
                        y: f32::from(position.y),
                    },
                    window,
                    cx,
                );
            }
            TouchGesture::PanEnd { .. } => {
                self.touch_scroll_axis_lock = None;
                self.dispatch_overlay(OverlayEvent::ImageLightboxDragEnd, window, cx);
            }
            TouchGesture::PinchStart { .. } => {
                self.active_touch_owner = TouchStrokeOwner::ModalOverlay;
                self.dispatch_overlay(OverlayEvent::ImageLightboxDragEnd, window, cx);
            }
            TouchGesture::PinchUpdate { scale_delta, .. } => {
                if let Some(zoom) = self.overlays.image_lightbox().map(|lb| lb.zoom) {
                    let step = ((scale_delta.clamp(0.2, 5.0) - 1.0) * zoom).clamp(-0.5, 0.5);
                    if step.abs() > 0.001 {
                        self.dispatch_overlay(OverlayEvent::ImageLightboxZoom(step), window, cx);
                    }
                }
            }
            _ => {}
        }
    }
}
