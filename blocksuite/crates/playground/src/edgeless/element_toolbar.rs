//! PlaygroundView implementation of the Edgeless floating `Element Toolbar`:
//! single-undo-step property updates and common actions across selected Shape / Note /
//! Connector / Text / Frame items.

use blocksuite_playground_doc::read::{
    BlockContent, NoteDisplayMode, StrokeStyle, SurfaceElementKind,
};
use ui::{Context, Window};
use y_octo::{AHashMap, Any, SessionValue};

use crate::PlaygroundView;

use super::{
    DragItemInitial, EdgelessElementAction, EdgelessElementToolbarHost, ElementColorSlot,
    ShapePreset, SpatialItemKind,
};

fn stroke_style_wire(style: StrokeStyle) -> &'static str {
    match style {
        StrokeStyle::Solid => "solid",
        StrokeStyle::Dash => "dash",
        StrokeStyle::None => "none",
    }
}

fn shape_preset_wire(preset: ShapePreset) -> (&'static str, f64) {
    match preset {
        ShapePreset::Rect => ("rect", 0.0),
        ShapePreset::Ellipse => ("ellipse", 0.0),
        ShapePreset::Diamond => ("diamond", 0.0),
        ShapePreset::Triangle => ("triangle", 0.0),
        ShapePreset::RoundedRect => ("rect", 0.1),
    }
}

impl EdgelessElementToolbarHost for PlaygroundView {
    fn edgeless_element_action(
        &mut self,
        action: EdgelessElementAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_edgeless_element_action(action, cx);
    }
}

impl PlaygroundView {
    /// Apply one floating `Element Toolbar` action across the current Edgeless selection
    /// in a single atomic, undoable `structural_edit` transaction.
    pub fn apply_edgeless_element_action(
        &mut self,
        action: EdgelessElementAction,
        cx: &mut Context<Self>,
    ) {
        if self.edgeless_readonly {
            return;
        }
        match action {
            EdgelessElementAction::ToggleColorPicker(slot) => {
                let same = self
                    .edgeless_element_color_picker
                    .as_ref()
                    .is_some_and(|(s, sel)| {
                        *s == slot && *sel == self.edgeless.authoring.selection
                    });
                self.edgeless_element_color_picker = if same {
                    None
                } else {
                    Some((slot, self.edgeless.authoring.selection.clone()))
                };
                cx.notify();
                return;
            }
            EdgelessElementAction::BringForward => {
                self.edgeless_element_color_picker = None;
                self.edgeless_reorder_selection(true, cx);
                return;
            }
            EdgelessElementAction::SendBackward => {
                self.edgeless_element_color_picker = None;
                self.edgeless_reorder_selection(false, cx);
                return;
            }
            EdgelessElementAction::Delete => {
                self.edgeless_element_color_picker = None;
                self.edgeless_delete_selection(cx);
                return;
            }
            EdgelessElementAction::Duplicate => {
                self.edgeless_element_color_picker = None;
                let initial: Vec<DragItemInitial> = self
                    .edgeless
                    .authoring
                    .painted_items
                    .iter()
                    .filter(|i| self.edgeless.authoring.selection.contains(&i.id))
                    .map(|i| DragItemInitial {
                        id: i.id.clone(),
                        kind: i.kind,
                        surface_id: i.surface_id.clone(),
                        rect: i.rect,
                        rotate_deg: i.rotate_deg,
                        points: None,
                        connector_source: None,
                        connector_target: None,
                        connector_label_xywh: None,
                    })
                    .collect();
                if !initial.is_empty() {
                    self.edgeless_clone_items_by_delta(&initial, 24.0, 24.0, cx);
                }
                return;
            }
            _ => {}
        }

        if matches!(
            action,
            EdgelessElementAction::SetFillColor(_) | EdgelessElementAction::SetStrokeColor(_)
        ) {
            self.edgeless_element_color_picker = None;
        }
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let selected: Vec<(String, SpatialItemKind, Option<String>)> = self
            .edgeless
            .authoring
            .painted_items
            .iter()
            .filter(|i| self.edgeless.authoring.selection.contains(&i.id))
            .map(|i| (i.id.clone(), i.kind, i.surface_id.clone()))
            .collect();
        if selected.is_empty() {
            return;
        }
        let summary = super::summarize_element_toolbar(
            &snapshot,
            &self.edgeless.authoring,
            self.theme,
            &self.theme.palette(),
        );
        let next_scribbled = !summary.as_ref().is_some_and(|s| s.scribbled);
        let next_note_mode = if summary.as_ref().is_some_and(|s| s.note_in_page) {
            NoteDisplayMode::EdgelessOnly.as_str()
        } else {
            NoteDisplayMode::Both.as_str()
        };

        // Pre-read connector label styles for font-size updates (preserving existing fields).
        let mut connector_label_styles: Vec<(String, Any)> = Vec::new();
        if let EdgelessElementAction::SetFontSize(fs) = &action
            && let Some(root) = snapshot.root.as_ref()
        {
            for node in root.walk() {
                if let BlockContent::Surface { elements, .. } = &node.content {
                    for el in elements {
                        if !self.edgeless.authoring.selection.contains(&el.id) {
                            continue;
                        }
                        if let SurfaceElementKind::Connector(conn) = &el.kind {
                            let mut map = AHashMap::default();
                            let color_any = match &conn.label_style.color {
                                blocksuite_playground_doc::read::ColorValue::Single(s) => {
                                    Any::String(s.clone())
                                }
                                blocksuite_playground_doc::read::ColorValue::Themed {
                                    light,
                                    dark,
                                } => {
                                    let mut c = AHashMap::default();
                                    c.insert("light".into(), Any::String(light.clone()));
                                    c.insert("dark".into(), Any::String(dark.clone()));
                                    Any::Object(Box::new(c))
                                }
                            };
                            map.insert("color".into(), color_any);
                            map.insert("fontSize".into(), Any::Float64((*fs).into()));
                            map.insert(
                                "fontFamily".into(),
                                Any::String(conn.label_style.font_family.clone()),
                            );
                            map.insert(
                                "fontWeight".into(),
                                Any::String(conn.label_style.font_weight.clone()),
                            );
                            map.insert(
                                "fontStyle".into(),
                                Any::String(conn.label_style.font_style.clone()),
                            );
                            map.insert(
                                "textAlign".into(),
                                Any::String(conn.label_style.text_align.as_str().into()),
                            );
                            connector_label_styles
                                .push((el.id.clone(), Any::Object(Box::new(map))));
                        }
                    }
                }
            }
        }

        let now_ms = self.now_ms(cx) as u64;
        let Ok(page) = self.page_mut() else {
            return;
        };
        let commit_res = page.structural_edit(now_ms, move |page| {
            for (id, kind, surface_id) in &selected {
                match (&action, kind) {
                    (EdgelessElementAction::SetFillColor(token), SpatialItemKind::Shape) => {
                        if let Some(sid) = surface_id {
                            let transparent = token.eq_ignore_ascii_case("transparent");
                            page.set_surface_element_field(
                                sid,
                                id,
                                "filled",
                                SessionValue::Any(if transparent { Any::False } else { Any::True }),
                                now_ms,
                            )?;
                            page.set_surface_element_field(
                                sid,
                                id,
                                "fillColor",
                                SessionValue::Any(Any::String(token.clone())),
                                now_ms,
                            )?;
                        }
                    }
                    (EdgelessElementAction::SetFillColor(token), SpatialItemKind::Note) => {
                        let note_token = token.strip_prefix("--affine-palette-shape-").map_or_else(
                            || token.clone(),
                            |hue| format!("--affine-v2-edgeless-note-{hue}"),
                        );
                        page.set_block_prop(
                            id,
                            "prop:background",
                            SessionValue::Any(Any::String(note_token)),
                            now_ms,
                        )?;
                    }
                    (EdgelessElementAction::SetFillColor(token), SpatialItemKind::Frame) => {
                        page.set_block_prop(
                            id,
                            "prop:background",
                            SessionValue::Any(Any::String(token.clone())),
                            now_ms,
                        )?;
                    }
                    (EdgelessElementAction::SetStrokeColor(token), SpatialItemKind::Shape) => {
                        if let Some(sid) = surface_id {
                            page.set_surface_element_field(
                                sid,
                                id,
                                "strokeColor",
                                SessionValue::Any(Any::String(token.clone())),
                                now_ms,
                            )?;
                        }
                    }
                    (EdgelessElementAction::SetStrokeColor(token), SpatialItemKind::Connector) => {
                        if let Some(sid) = surface_id {
                            page.set_surface_element_field(
                                sid,
                                id,
                                "stroke",
                                SessionValue::Any(Any::String(token.clone())),
                                now_ms,
                            )?;
                        }
                    }
                    (
                        EdgelessElementAction::SetStrokeColor(token),
                        SpatialItemKind::SurfaceText
                        | SpatialItemKind::Brush
                        | SpatialItemKind::Highlighter,
                    ) => {
                        if let Some(sid) = surface_id {
                            page.set_surface_element_field(
                                sid,
                                id,
                                "color",
                                SessionValue::Any(Any::String(token.clone())),
                                now_ms,
                            )?;
                        }
                    }
                    (
                        EdgelessElementAction::SetStrokeColor(token),
                        SpatialItemKind::EdgelessText,
                    ) => {
                        page.set_block_prop(
                            id,
                            "prop:color",
                            SessionValue::Any(Any::String(token.clone())),
                            now_ms,
                        )?;
                    }
                    (
                        EdgelessElementAction::SetStrokeStyle(style),
                        SpatialItemKind::Shape | SpatialItemKind::Connector,
                    ) => {
                        if let Some(sid) = surface_id {
                            page.set_surface_element_field(
                                sid,
                                id,
                                "strokeStyle",
                                SessionValue::Any(Any::String(stroke_style_wire(*style).into())),
                                now_ms,
                            )?;
                        }
                    }
                    (
                        EdgelessElementAction::SetStrokeWidth(width),
                        SpatialItemKind::Shape | SpatialItemKind::Connector,
                    ) => {
                        if let Some(sid) = surface_id {
                            page.set_surface_element_field(
                                sid,
                                id,
                                "strokeWidth",
                                SessionValue::Any(Any::Float64((*width).into())),
                                now_ms,
                            )?;
                        }
                    }
                    (
                        EdgelessElementAction::SetStrokeWidth(width),
                        SpatialItemKind::Brush | SpatialItemKind::Highlighter,
                    ) => {
                        if let Some(sid) = surface_id {
                            page.set_surface_element_field(
                                sid,
                                id,
                                "lineWidth",
                                SessionValue::Any(Any::Float64((*width).into())),
                                now_ms,
                            )?;
                        }
                    }
                    (EdgelessElementAction::ToggleRoughStyle, SpatialItemKind::Shape) => {
                        if let Some(sid) = surface_id {
                            let style = if next_scribbled {
                                "Scribbled"
                            } else {
                                "General"
                            };
                            page.set_surface_element_field(
                                sid,
                                id,
                                "shapeStyle",
                                SessionValue::Any(Any::String(style.into())),
                                now_ms,
                            )?;
                        }
                    }
                    (EdgelessElementAction::ToggleRoughStyle, SpatialItemKind::Connector) => {
                        if let Some(sid) = surface_id {
                            page.set_surface_element_field(
                                sid,
                                id,
                                "rough",
                                SessionValue::Any(if next_scribbled {
                                    Any::True
                                } else {
                                    Any::False
                                }),
                                now_ms,
                            )?;
                        }
                    }
                    (EdgelessElementAction::SetShapeType(preset), SpatialItemKind::Shape) => {
                        if let Some(sid) = surface_id {
                            let (shape_type, radius) = shape_preset_wire(*preset);
                            page.set_surface_element_field(
                                sid,
                                id,
                                "shapeType",
                                SessionValue::Any(Any::String(shape_type.into())),
                                now_ms,
                            )?;
                            page.set_surface_element_field(
                                sid,
                                id,
                                "radius",
                                SessionValue::Any(Any::Float64(radius.into())),
                                now_ms,
                            )?;
                        }
                    }
                    (EdgelessElementAction::ToggleNoteDisplayMode, SpatialItemKind::Note) => {
                        page.set_block_prop(
                            id,
                            "prop:displayMode",
                            SessionValue::Any(Any::String(next_note_mode.into())),
                            now_ms,
                        )?;
                    }
                    (
                        EdgelessElementAction::SetFontSize(fs),
                        SpatialItemKind::Shape | SpatialItemKind::SurfaceText,
                    ) => {
                        if let Some(sid) = surface_id {
                            page.set_surface_element_field(
                                sid,
                                id,
                                "fontSize",
                                SessionValue::Any(Any::Float64((*fs).into())),
                                now_ms,
                            )?;
                        }
                    }
                    (EdgelessElementAction::SetFontSize(_), SpatialItemKind::Connector) => {
                        if let Some(sid) = surface_id
                            && let Some((_, style_any)) =
                                connector_label_styles.iter().find(|(cid, _)| cid == id)
                        {
                            page.set_surface_element_field(
                                sid,
                                id,
                                "labelStyle",
                                SessionValue::Any(style_any.clone()),
                                now_ms,
                            )?;
                        }
                    }
                    (EdgelessElementAction::SetFontSize(fs), SpatialItemKind::EdgelessText) => {
                        page.set_block_prop(
                            id,
                            "prop:fontSize",
                            SessionValue::Any(Any::Float64((*fs).into())),
                            now_ms,
                        )?;
                    }
                    _ => {}
                }
            }
            Ok(())
        });
        if let Ok(Some(commit)) = commit_res {
            self.did_edgeless_doc_commit(commit, cx);
        }
    }

    /// Currently open Edgeless element toolbar color picker slot, if any.
    pub fn edgeless_element_color_picker(&self) -> Option<ElementColorSlot> {
        self.edgeless_element_color_picker
            .as_ref()
            .filter(|(_, sel)| *sel == self.edgeless.authoring.selection)
            .map(|(slot, _)| *slot)
    }
}
