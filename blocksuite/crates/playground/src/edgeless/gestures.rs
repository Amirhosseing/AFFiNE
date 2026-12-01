//! Pointer down/move gesture state machine for Edgeless selection, drag, resize, rotate, and tool creation.

use std::collections::BTreeSet;

use ui::{Context, MouseDownEvent, MouseMoveEvent, Window};

use crate::{PlaygroundView, editor_session::DocumentSelection};

use super::{
    EdgelessGesture, EdgelessTool, HandleKind, NOTE_CARD_PADDING, SpatialItemKind, normalized_rect,
    point_in_rotated_rect, rotate_point_around,
};

impl PlaygroundView {
    pub(crate) fn on_edgeless_left_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor_focus.focus(window, cx);
        if self.dismiss_edgeless_element_popovers() {
            cx.notify();
        }
        self.edgeless.authoring.hovered_note_slice = None;
        self.edgeless.authoring.quick_connect_hover = None;
        if self.doc_panel_tab.is_some() {
            self.doc_panel_tab = None;
            cx.notify();
        }
        let now_ms = self.now_ms(cx);
        self.overlays.close_context_menu(now_ms);
        let (vp_origin, vp_size) = self.canvas_rect(window);
        let world_pt = self
            .edgeless
            .camera
            .screen_to_world(event.position, vp_origin);
        let wx = f32::from(world_pt.x);
        let wy = f32::from(world_pt.y);

        // Mobile read-only Edgeless mode (`enable_mobile_edgeless_editing == false`), Hand tool,
        // or Space-hold pans smoothly with left/single-finger drag and makes zero CRDT edits.
        if self.edgeless_readonly
            || self.edgeless.authoring.tool == EdgelessTool::Hand
            || self.edgeless.authoring.space_pan
        {
            self.edgeless_camera_transition = None;
            self.edgeless_pan_fling = None;
            self.edgeless_commit_inline_edit(window, cx);
            self.edgeless.authoring.gesture = Some(EdgelessGesture::Pan {
                start_screen: event.position,
                last_screen: event.position,
                moved: false,
            });
            cx.notify();
            return;
        }

        // If currently inline-editing a Note/EdgelessText and clicking inside it, route to EditorSession.
        if let Some((editing_id, is_note)) = self.edgeless.authoring.editing_spatial_block() {
            let editing_id = editing_id.to_string();
            if let Some(info) = self
                .edgeless
                .authoring
                .painted_items
                .iter()
                .find(|i| i.id == editing_id)
                .cloned()
                && point_in_rotated_rect(wx, wy, info.rect, info.rotate_deg)
            {
                let (cx_w, cy_w) = info.rect.center();
                let (lx, ly) = rotate_point_around(wx, wy, cx_w, cy_w, -info.rotate_deg);
                let pad = if is_note { NOTE_CARD_PADDING } else { 0.0 };
                let flow_x = (lx - info.rect.x) / info.scale - pad;
                let flow_y = (ly - info.rect.y) / info.scale - pad;
                if let Some(layout) = self.edgeless.cached_block_layout(&editing_id, is_note)
                    && let Some(pt) = Self::hit_test_flow_layout(&layout, flow_x, flow_y)
                {
                    self.overlays.pointer_pressed(now_ms);
                    self.editor.slash_trigger = None;
                    let mut sel = DocumentSelection::caret(pt.clone());
                    if event.click_count >= 2 {
                        let s = self.block_text(&pt.block_id).unwrap_or("");
                        let range = if event.click_count == 2 {
                            crate::editor_session::word_range(s, pt.offset())
                        } else {
                            0..s.encode_utf16().count() as u64
                        };
                        sel.anchor =
                            crate::editor_session::DocPoint::new(&pt.block_id, range.start);
                        sel.focus = crate::editor_session::DocPoint::new(&pt.block_id, range.end);
                        self.editor.dragging = false;
                    } else if event.modifiers.shift
                        && let Some(old) = &self.editor.selection
                    {
                        sel.anchor = old.anchor.clone();
                        self.editor.dragging = true;
                    } else {
                        self.editor.dragging = true;
                    }
                    self.change_selection(sel, window, cx);
                    return;
                }
            }
        }

        // If currently inline-editing a label (Shape/Connector/SurfaceText/Frame) and clicking
        // inside its overlay bounds, hit-test the laid-out RichParagraph and place the caret.
        if self.edgeless_point_in_label_editor(
            f32::from(event.position.x),
            f32::from(event.position.y),
            window,
        ) {
            if self
                .edgeless
                .authoring
                .label_editor()
                .is_some_and(|e| e.composing())
            {
                let _ = self.edgeless_label_edit(window, cx, super::EdgelessLabelEditor::unmark);
            }
            if let Ok(page) = self.page_mut() {
                let _ = page.stop_capturing();
            }
            let off = self
                .hit_label_editor_at(
                    f32::from(event.position.x),
                    f32::from(event.position.y),
                    window,
                )
                .map_or(0, |(off, _)| off);
            if let Some(ed_mut) = self.edgeless.authoring.label_editor_mut() {
                if event.click_count >= 3 {
                    ed_mut.select_all();
                } else if event.click_count == 2 {
                    let r = crate::editor_session::word_range(&ed_mut.input.text, off as u64);
                    ed_mut.select(r.start as usize..r.end as usize);
                } else if event.modifiers.shift {
                    ed_mut.input.move_caret(off, true);
                    ed_mut.preedit_anchors = None;
                    self.edgeless.authoring.gesture = Some(EdgelessGesture::SelectLabelText {
                        anchor_utf16: if ed_mut.input.reversed {
                            ed_mut.input.selection.end
                        } else {
                            ed_mut.input.selection.start
                        },
                    });
                } else {
                    ed_mut.select(off..off);
                    self.edgeless.authoring.gesture =
                        Some(EdgelessGesture::SelectLabelText { anchor_utf16: off });
                }
            }
            self.edgeless_update_label_anchors();
            window.notify_text_input_changed(&self.editor_focus);
            cx.notify();
            return;
        }

        // Clicking outside an active inline label/block edit commits and exits it.
        if self.edgeless.authoring.inline_edit.is_some() {
            self.edgeless_commit_inline_edit(window, cx);
        }

        match self.edgeless.authoring.tool {
            EdgelessTool::Select => {
                if let Some(id) =
                    self.edgeless
                        .authoring
                        .hit_mindmap_button(wx, wy, self.edgeless.camera.zoom)
                {
                    self.edgeless_set_selection([id], cx);
                    self.edgeless_toggle_mindmap_collapse(cx);
                    return;
                }
                // 0. Check quick-connect arrows on a single selected unlocked Shape or Note.
                if self.edgeless.authoring.inline_edit.is_none()
                    && let Some(single) = self.edgeless.authoring.single_selected().cloned()
                    && let Some(dir) = super::hit_test_auto_complete_arrow(
                        &single,
                        event.position,
                        vp_origin,
                        self.edgeless.camera,
                    )
                {
                    if single.kind == SpatialItemKind::Note {
                        let _ = self.edgeless_quick_connect_note_click(&single.id, dir, cx);
                        cx.notify();
                        return;
                    }
                    if let Some(surface_id) = single.surface_id.clone() {
                        let src_world = dir.source_world_anchor(single.rect, single.rotate_deg);
                        self.edgeless.authoring.gesture = Some(EdgelessGesture::QuickConnect {
                            source_id: single.id,
                            source_surface_id: surface_id,
                            direction: dir,
                            source_world: src_world,
                            start_screen: event.position,
                            current_world: (wx, wy),
                            target_id: None,
                            target_port: None,
                            target_world: None,
                            dragged: false,
                        });
                        cx.notify();
                        return;
                    }
                }
                // 1. Check active selection handles first.
                let vp_w = f32::from(vp_size.width).max(1.0);
                let vp_h = f32::from(vp_size.height).max(1.0);
                if let Some(handle) = self.edgeless.authoring.hit_test_handles(
                    event.position,
                    vp_origin,
                    vp_w,
                    vp_h,
                    self.edgeless.camera,
                ) {
                    match handle {
                        HandleKind::ConnectorStart | HandleKind::ConnectorEnd => {
                            if self.begin_connector_endpoint_drag(handle, wx, wy, cx) {
                                return;
                            }
                        }
                        HandleKind::Rotate => {
                            if let Some(single) = self.edgeless.authoring.single_selected().cloned()
                            {
                                let center = single.rect.center();
                                let start_angle = ((wy - center.1) as f64)
                                    .atan2((wx - center.0) as f64)
                                    .to_degrees();
                                self.edgeless.authoring.gesture =
                                    Some(EdgelessGesture::RotateSelection {
                                        id: single.id,
                                        surface_id: single.surface_id,
                                        is_block: single.kind.is_block(),
                                        center_world: center,
                                        start_angle,
                                        initial_rotate: single.rotate_deg as f64,
                                        current_rotate: single.rotate_deg as f64,
                                    });
                                cx.notify();
                                return;
                            }
                        }
                        HandleKind::DragHandle => {
                            let initial = self.collect_move_initials();
                            if !initial.is_empty() {
                                self.edgeless.authoring.gesture =
                                    Some(EdgelessGesture::DragSelection {
                                        start_world: (wx, wy),
                                        current_world: (wx, wy),
                                        initial,
                                        shift: event.modifiers.shift,
                                        alt_clone: event.modifiers.alt,
                                        pending_dblclick: None,
                                    });
                                cx.notify();
                                return;
                            }
                        }
                        _ => {
                            if let Some(initial_box) = self.edgeless.authoring.selection_world_box()
                            {
                                let initial = self.collect_drag_initials();
                                let rotate_deg = if initial.len() == 1 {
                                    initial[0].rotate_deg
                                } else {
                                    0.0
                                };
                                self.edgeless.authoring.gesture =
                                    Some(EdgelessGesture::ResizeSelection {
                                        handle,
                                        start_world: (wx, wy),
                                        current_world: (wx, wy),
                                        initial_box,
                                        initial,
                                        shift: event.modifiers.shift,
                                        rotate_deg,
                                    });
                                cx.notify();
                                return;
                            }
                        }
                    }
                }

                // 2. Top-to-bottom reverse paint-order hit-test.
                if let Some(hit) = self
                    .edgeless
                    .authoring
                    .hit_test_world(wx, wy, self.edgeless.camera.zoom)
                    .cloned()
                {
                    // Clicking a member of a Group selects the outermost Group first (unless
                    // double-clicking into it or the Group is already selected).
                    let select_id = if let Some(gid) = &hit.parent_group_id
                        && event.click_count < 2
                        && !self.edgeless.authoring.selection.contains(gid)
                        && !self.edgeless.authoring.selection.contains(&hit.id)
                    {
                        gid.clone()
                    } else {
                        hit.id.clone()
                    };
                    let edit_selected = !hit.locked
                        && matches!(
                            hit.kind,
                            SpatialItemKind::Note | SpatialItemKind::EdgelessText
                        )
                        && self
                            .edgeless
                            .authoring
                            .single_selected()
                            .is_some_and(|i| i.id == hit.id);
                    if event.modifiers.shift {
                        if !self.edgeless.authoring.selection.remove(&select_id) {
                            self.edgeless.authoring.selection.insert(select_id.clone());
                        }
                    } else if !self.edgeless.authoring.selection.contains(&select_id) {
                        self.edgeless.authoring.selection.clear();
                        self.edgeless.authoring.selection.insert(select_id.clone());
                    }
                    let pending_dblclick = if (event.click_count >= 2 || edit_selected)
                        && !event.modifiers.shift
                        && !event.modifiers.alt
                    {
                        Some((hit.id.clone(), (wx, wy)))
                    } else {
                        None
                    };
                    let initial = if event.modifiers.alt {
                        self.collect_drag_initials()
                    } else {
                        self.collect_move_initials()
                    };
                    if !initial.is_empty() || pending_dblclick.is_some() {
                        self.edgeless.authoring.gesture = Some(EdgelessGesture::DragSelection {
                            start_world: (wx, wy),
                            current_world: (wx, wy),
                            initial,
                            shift: event.modifiers.shift,
                            alt_clone: event.modifiers.alt,
                            pending_dblclick,
                        });
                    }
                    cx.notify();
                } else {
                    // Empty canvas: clear selection and start marquee box.
                    if !event.modifiers.shift {
                        self.edgeless.authoring.selection.clear();
                    }
                    self.edgeless.authoring.gesture = Some(EdgelessGesture::Marquee {
                        start_world: (wx, wy),
                        current_world: (wx, wy),
                    });
                    cx.notify();
                }
            }
            EdgelessTool::Shape(shape_type) => {
                self.edgeless.authoring.gesture = Some(EdgelessGesture::CreateShape {
                    shape_type,
                    start_world: (wx, wy),
                    current_world: (wx, wy),
                    shift: event.modifiers.shift,
                });
                cx.notify();
            }
            EdgelessTool::Frame => {
                self.edgeless.authoring.gesture = Some(EdgelessGesture::CreateFrame {
                    start_world: (wx, wy),
                    current_world: (wx, wy),
                });
                cx.notify();
            }
            EdgelessTool::Note => {
                self.edgeless.authoring.gesture = Some(EdgelessGesture::CreateNote {
                    start_world: (wx, wy),
                    current_world: (wx, wy),
                });
                cx.notify();
            }
            EdgelessTool::Connector => {
                let snapped = self.edgeless.authoring.snap_connector_port(
                    wx,
                    wy,
                    self.edgeless.camera.zoom,
                    None,
                );
                let (source_id, source_port, source_world) = match snapped {
                    Some((id, port, pt)) => (Some(id), Some(port), pt),
                    None => (None, None, (wx, wy)),
                };
                self.edgeless.authoring.gesture = Some(EdgelessGesture::CreateConnector {
                    mode: self.edgeless.authoring.connector_mode,
                    source_id,
                    source_port,
                    source_world,
                    current_world: (wx, wy),
                    target_id: None,
                    target_port: None,
                    target_world: None,
                });
                cx.notify();
            }
            EdgelessTool::Brush | EdgelessTool::Highlighter => {
                let highlighter = self.edgeless.authoring.tool == EdgelessTool::Highlighter;
                self.edgeless.authoring.gesture = Some(EdgelessGesture::DrawStroke {
                    highlighter,
                    points_world: vec![(wx as f64, wy as f64)],
                });
                cx.notify();
            }
            EdgelessTool::Text => {
                self.create_edgeless_text_at(wx, wy, window, cx);
            }
            EdgelessTool::Hand => {}
        }
    }

    pub(crate) fn on_edgeless_pointer_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Middle-button pan continues to work as before.
        if let Some(prev) = self.edgeless.drag_pan_anchor {
            let dx = f32::from(event.position.x) - f32::from(prev.x);
            let dy = f32::from(event.position.y) - f32::from(prev.y);
            self.edgeless.camera.pan_by_screen_delta(dx, dy);
            self.edgeless.drag_pan_anchor = Some(event.position);
            self.edgeless.camera_initialized = true;
            cx.notify();
            return;
        }

        // Drag-selecting text inside an inline-edited Edgeless Note or EdgelessText block.
        if self.editor.dragging
            && let Some((editing_id, is_note)) = self.edgeless.authoring.editing_spatial_block()
        {
            let editing_id = editing_id.to_string();
            if let Some(info) = self
                .edgeless
                .authoring
                .painted_items
                .iter()
                .find(|i| i.id == editing_id)
                .cloned()
                && let Some(layout) = self.edgeless.cached_block_layout(&editing_id, is_note)
            {
                let (vp_origin, _) = self.canvas_rect(window);
                let world_pt = self
                    .edgeless
                    .camera
                    .screen_to_world(event.position, vp_origin);
                let (cx_w, cy_w) = info.rect.center();
                let (lx, ly) = rotate_point_around(
                    f32::from(world_pt.x),
                    f32::from(world_pt.y),
                    cx_w,
                    cy_w,
                    -info.rotate_deg,
                );
                let pad = if is_note { NOTE_CARD_PADDING } else { 0.0 };
                let flow_x = (lx - info.rect.x) / info.scale - pad;
                let flow_y = (ly - info.rect.y) / info.scale - pad;
                if let Some(pt) = Self::hit_test_flow_layout(&layout, flow_x, flow_y)
                    && let Some(old) = self.editor.selection.clone()
                {
                    let next = DocumentSelection {
                        anchor: old.anchor,
                        focus: pt,
                    };
                    self.change_selection(next, window, cx);
                }
            }
            return;
        }

        // Drag-selecting text inside an active EdgelessLabelEditor (Shape / Connector / Frame / SurfaceText).
        if let Some(EdgelessGesture::SelectLabelText { anchor_utf16 }) =
            self.edgeless.authoring.gesture
        {
            if let Some((off, _)) = self.hit_label_editor_at(
                f32::from(event.position.x),
                f32::from(event.position.y),
                window,
            ) && let Some(ed_mut) = self.edgeless.authoring.label_editor_mut()
            {
                ed_mut.select_directional(anchor_utf16, off);
                self.edgeless_update_label_anchors();
                window.notify_text_input_changed(&self.editor_focus);
                cx.notify();
            }
            return;
        }

        let (vp_origin, vp_size) = self.canvas_rect(window);
        let world_pt = self
            .edgeless
            .camera
            .screen_to_world(event.position, vp_origin);
        let wx = f32::from(world_pt.x);
        let wy = f32::from(world_pt.y);
        let shift = event.modifiers.shift;
        let zoom = self.edgeless.camera.zoom;

        let conn_snap = match &self.edgeless.authoring.gesture {
            Some(EdgelessGesture::CreateConnector { source_id, .. }) => self
                .edgeless
                .authoring
                .snap_connector_port(wx, wy, zoom, source_id.as_deref()),
            Some(EdgelessGesture::DragConnectorEndpoint { fixed_id, .. }) => self
                .edgeless
                .authoring
                .snap_connector_port(wx, wy, zoom, fixed_id.as_deref()),
            Some(EdgelessGesture::QuickConnect { source_id, .. }) => self
                .edgeless
                .authoring
                .snap_connector_port(wx, wy, zoom, Some(source_id.as_str())),
            _ => None,
        };

        let drag_snap = if let Some(EdgelessGesture::DragSelection {
            start_world,
            initial,
            ..
        }) = &self.edgeless.authoring.gesture
        {
            let (raw_dx, raw_dy) = if shift {
                super::constrain_shift_drag(*start_world, (wx, wy))
            } else {
                (wx - start_world.0, wy - start_world.1)
            };
            Some(super::compute_drag_selection_snap_delta(
                &self.edgeless.authoring.painted_items,
                initial,
                raw_dx,
                raw_dy,
                zoom,
            ))
        } else {
            None
        };

        match self.edgeless.authoring.gesture.as_mut() {
            Some(EdgelessGesture::QuickConnect {
                start_screen,
                current_world,
                target_id,
                target_port,
                target_world,
                dragged,
                ..
            }) => {
                let dx = f32::from(event.position.x) - f32::from(start_screen.x);
                let dy = f32::from(event.position.y) - f32::from(start_screen.y);
                if dx.hypot(dy) >= 5.0 {
                    *dragged = true;
                }
                *current_world = (wx, wy);
                if let Some((tid, tport, tw)) = conn_snap {
                    *target_id = Some(tid);
                    *target_port = Some(tport);
                    *target_world = Some(tw);
                } else {
                    *target_id = None;
                    *target_port = None;
                    *target_world = None;
                }
                cx.notify();
            }
            Some(EdgelessGesture::Pan {
                start_screen,
                last_screen,
                moved,
            }) => {
                let dx = f32::from(event.position.x) - f32::from(last_screen.x);
                let dy = f32::from(event.position.y) - f32::from(last_screen.y);
                let total_dx = f32::from(event.position.x) - f32::from(start_screen.x);
                let total_dy = f32::from(event.position.y) - f32::from(start_screen.y);
                if total_dx.hypot(total_dy) > 4.0 {
                    *moved = true;
                }
                self.edgeless.camera.pan_by_screen_delta(dx, dy);
                *last_screen = event.position;
                self.edgeless.camera_initialized = true;
                cx.notify();
            }
            Some(EdgelessGesture::Marquee {
                start_world,
                current_world,
            }) => {
                *current_world = (wx, wy);
                let marquee = normalized_rect(*start_world, *current_world);
                let hits: BTreeSet<String> = self
                    .edgeless
                    .authoring
                    .painted_items
                    .iter()
                    .filter(|item| {
                        if item.kind == SpatialItemKind::Frame && !item.frame_children.is_empty() {
                            marquee.contains_rect(item.rect)
                        } else if item.kind == SpatialItemKind::Group {
                            false
                        } else {
                            item.rect.intersects(marquee)
                        }
                    })
                    .map(|item| item.id.clone())
                    .collect();
                self.edgeless.authoring.selection = hits;
                cx.notify();
            }
            Some(EdgelessGesture::DragSelection {
                current_world,
                shift: g_shift,
                start_world,
                pending_dblclick,
                ..
            }) => {
                if pending_dblclick.is_some()
                    && (wx - start_world.0).hypot(wy - start_world.1) * zoom > 3.0
                {
                    *pending_dblclick = None;
                }
                let (sdx, sdy) = drag_snap.unwrap_or((0.0, 0.0));
                *current_world = (wx + sdx, wy + sdy);
                *g_shift = shift;
                cx.notify();
            }
            Some(EdgelessGesture::ResizeSelection {
                current_world,
                shift: g_shift,
                ..
            })
            | Some(EdgelessGesture::CreateShape {
                current_world,
                shift: g_shift,
                ..
            }) => {
                *current_world = (wx, wy);
                *g_shift = shift;
                cx.notify();
            }
            Some(EdgelessGesture::CreateFrame { current_world, .. })
            | Some(EdgelessGesture::CreateNote { current_world, .. }) => {
                *current_world = (wx, wy);
                cx.notify();
            }
            Some(EdgelessGesture::RotateSelection {
                center_world,
                start_angle,
                initial_rotate,
                current_rotate,
                ..
            }) => {
                let angle = ((wy - center_world.1) as f64)
                    .atan2((wx - center_world.0) as f64)
                    .to_degrees();
                let mut next = (*initial_rotate + (angle - *start_angle)).rem_euclid(360.0);
                if shift {
                    next = (next / 15.0).round() * 15.0;
                }
                *current_rotate = next;
                cx.notify();
            }
            Some(EdgelessGesture::CreateConnector {
                current_world,
                target_id,
                target_port,
                target_world,
                ..
            }) => {
                *current_world = (wx, wy);
                if let Some((tid, port, pt)) = conn_snap {
                    *target_id = Some(tid);
                    *target_port = Some(port);
                    *target_world = Some(pt);
                } else {
                    *target_id = None;
                    *target_port = None;
                    *target_world = None;
                }
                cx.notify();
            }
            Some(EdgelessGesture::DragConnectorEndpoint {
                current_world,
                snap_id,
                snap_port,
                snap_world,
                ..
            }) => {
                *current_world = (wx, wy);
                if let Some((tid, port, pt)) = conn_snap {
                    *snap_id = Some(tid);
                    *snap_port = Some(port);
                    *snap_world = Some(pt);
                } else {
                    *snap_id = None;
                    *snap_port = None;
                    *snap_world = None;
                }
                cx.notify();
            }
            Some(EdgelessGesture::DrawStroke { points_world, .. }) => {
                let should_push = points_world
                    .last()
                    .is_none_or(|&(lx, ly)| ((wx as f64 - lx).hypot(wy as f64 - ly)) >= 2.0);
                if should_push {
                    points_world.push((wx as f64, wy as f64));
                    cx.notify();
                }
            }
            Some(EdgelessGesture::SelectLabelText { .. }) | None => {}
        }

        let vp_w = f32::from(vp_size.width).max(1.0);
        let vp_h = f32::from(vp_size.height).max(1.0);
        let over_toolbar = self.edgeless.authoring.gesture.is_none()
            && self
                .edgeless
                .authoring
                .point_in_toolbar(event.position, vp_origin);
        let hovered = (!over_toolbar
            && !self.is_edgeless_write_readonly()
            && self.edgeless.authoring.gesture.is_none())
        .then(|| {
            self.edgeless
                .authoring
                .hit_mindmap_button(wx, wy, zoom)
                .or_else(|| {
                    self.edgeless
                        .authoring
                        .hit_test_world(wx, wy, zoom)
                        .filter(|item| {
                            item.in_mindmap
                                || item.kind == SpatialItemKind::Group
                                || item.parent_group_id.is_some()
                        })
                        .map(|item| item.id.clone())
                })
        })
        .flatten();
        if self.edgeless.authoring.hovered_item != hovered {
            self.edgeless.authoring.hovered_item = hovered;
            cx.notify();
        }
        self.update_quick_connect_hover(over_toolbar, event.position, vp_origin, cx);

        let next_slice_hover = if !over_toolbar
            && !self.is_edgeless_write_readonly()
            && self.edgeless.authoring.gesture.is_none()
            && self.edgeless.authoring.inline_edit.is_none()
            && let Some(snap) = self.snapshot.as_deref()
            && let Some(single) = self.edgeless.authoring.single_selected()
            && single.kind == SpatialItemKind::Note
            && !single.locked
            && let Some(layout) = self.edgeless.cached_block_layout(&single.id, true)
        {
            super::hit_test_note_slice_gap(
                snap,
                single,
                &layout,
                event.position,
                vp_origin,
                self.edgeless.camera,
                vp_w,
            )
            .map(|idx| (single.id.clone(), idx))
        } else {
            None
        };
        if self.edgeless.authoring.hovered_note_slice != next_slice_hover {
            self.edgeless.authoring.hovered_note_slice = next_slice_hover;
            cx.notify();
        }

        let next_cursor = self.edgeless.authoring.cursor_for_pointer(
            event.position,
            vp_origin,
            vp_w,
            vp_h,
            self.edgeless.camera,
            self.edgeless_readonly,
        );
        if self.edgeless.authoring.hover_cursor != next_cursor {
            self.edgeless.authoring.hover_cursor = next_cursor;
            cx.notify();
        }
    }
}
