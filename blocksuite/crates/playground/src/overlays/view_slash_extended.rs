//! Extended desktop Slash `/` command executors (`Callout`, `InlineEquation`, `Align`,
//! `Style`, `Pdf`, `Embed`, `Date`, `DatabaseKanban`, `DatabaseCalendar`, `EdgelessFrame`,
//! `EdgelessMindMap`, and `Actions`: `MoveUp`/`MoveDown`/`Copy`/`Duplicate`/`Delete`).

use std::collections::BTreeMap;

use blocksuite_playground_doc::{
    DocError, DocResult,
    fractional_index::generate_key_between,
    read::{BlockContent, BlockNode},
    schema::{
        BlockSpec, DatabaseColumnSpec, DatabaseSpec, DatabaseViewSpec, MindmapNodeSpec,
        ParagraphType, SurfaceElementSpec,
    },
};
use serde_json::json;
use ui::{Context, Window};
use y_octo::{Any, SessionValue, TextAttributes, TextDeltaOp, TextInsert};

use crate::{
    PlaygroundView,
    block_flow::civil_from_days,
    editor_session::{DocPoint, DocumentSelection},
};

use super::*;

fn format_slash_date(
    utc_epoch_ms: i64,
    utc_offset_minutes: i32,
    kind: KeyboardToolbarDateKind,
) -> String {
    let local_ms = utc_epoch_ms.saturating_add(i64::from(utc_offset_minutes) * 60_000);
    let total_secs = local_ms.div_euclid(1_000);
    let days = total_secs.div_euclid(86_400);
    let sec_of_day = total_secs.rem_euclid(86_400);
    match kind {
        KeyboardToolbarDateKind::Today => {
            let (y, m, d) = civil_from_days(days);
            format!("{y:04}-{m:02}-{d:02}")
        }
        KeyboardToolbarDateKind::Tomorrow => {
            let (y, m, d) = civil_from_days(days + 1);
            format!("{y:04}-{m:02}-{d:02}")
        }
        KeyboardToolbarDateKind::Yesterday => {
            let (y, m, d) = civil_from_days(days - 1);
            format!("{y:04}-{m:02}-{d:02}")
        }
        KeyboardToolbarDateKind::Now => {
            let (y, m, d) = civil_from_days(days);
            let hh = sec_of_day / 3_600;
            let mm = (sec_of_day % 3_600) / 60;
            format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}")
        }
    }
}

fn kanban_database_spec() -> DatabaseSpec {
    DatabaseSpec {
        title: "Database".to_string(),
        columns: vec![DatabaseColumnSpec {
            id: "col-status".into(),
            column_type: "select".into(),
            name: "Status".into(),
            data: json!({
                "options": [
                    {"id": "opt-todo", "value": "To Do", "color": "var(--affine-tag-gray)"},
                    {"id": "opt-doing", "value": "In Progress", "color": "var(--affine-tag-blue)"},
                    {"id": "opt-done", "value": "Done", "color": "var(--affine-tag-green)"}
                ]
            }),
        }],
        views: vec![DatabaseViewSpec {
            id: "view-kanban".into(),
            name: "Kanban View".into(),
            mode: "kanban".into(),
            raw: json!({
                "columns": [
                    {"id": "title", "hide": false},
                    {"id": "col-status", "hide": false}
                ],
                "filter": {"type": "group", "op": "and", "conditions": []},
                "groupBy": {"type": "groupBy", "columnId": "col-status", "name": "select"},
                "header": {"titleColumn": "title", "iconColumn": "type"}
            }),
        }],
        cells: BTreeMap::new(),
    }
}

fn calendar_database_spec() -> DatabaseSpec {
    DatabaseSpec {
        title: "Database".to_string(),
        columns: vec![DatabaseColumnSpec {
            id: "col-date".into(),
            column_type: "date".into(),
            name: "Date".into(),
            data: json!({}),
        }],
        views: vec![DatabaseViewSpec {
            id: "view-calendar".into(),
            name: "Calendar View".into(),
            mode: "calendar".into(),
            raw: json!({
                "columns": [
                    {"id": "title", "hide": false},
                    {"id": "col-date", "hide": false}
                ],
                "filter": {"type": "group", "op": "and", "conditions": []},
                "date": {"startColumnId": "col-date"},
                "header": {"titleColumn": "title", "iconColumn": "type"}
            }),
        }],
        cells: BTreeMap::new(),
    }
}

fn block_is_empty_after_strip(node: &BlockNode, strip: Option<(u64, u64)>) -> bool {
    node.children.is_empty()
        && match &node.content {
            BlockContent::Paragraph { text, .. } => {
                let total = text.plain.encode_utf16().count() as u64;
                let stripped = strip.map_or(0, |(_, len)| len);
                total <= stripped
            }
            _ => false,
        }
}

fn edgeless_canvas_placement(
    root: &BlockNode,
) -> (Option<String>, Option<f64>, Option<String>, Option<String>) {
    let mut surface_id = None;
    let mut max_right: Option<f64> = None;
    let mut max_index: Option<String> = None;
    let mut max_pres: Option<String> = None;
    let mut record_xywh = |raw: &str| {
        if let Ok([x, _, w, _]) = serde_json::from_str::<[f64; 4]>(raw) {
            let right = x + w;
            max_right = Some(max_right.map_or(right, |p| p.max(right)));
        }
    };
    let mut record_idx = |idx: &str| {
        if blocksuite_playground_doc::fractional_index::validate_order_key(idx).is_ok()
            && max_index.as_deref().is_none_or(|p| idx > p)
        {
            max_index = Some(idx.to_string());
        }
    };
    for child in &root.children {
        if let Some(xywh) = child.props.get("prop:xywh").and_then(|v| v.as_str()) {
            record_xywh(xywh);
        }
        if let Some(idx) = child.props.get("prop:index").and_then(|v| v.as_str()) {
            record_idx(idx);
        }
        if let BlockContent::Surface { elements, .. } = &child.content {
            surface_id = Some(child.id.clone());
            for elem in elements {
                record_idx(&elem.index);
                if let Some(xywh) = elem.props.get("xywh").and_then(|v| v.as_str()) {
                    record_xywh(xywh);
                }
            }
            for sc in &child.children {
                if let Some(xywh) = sc.props.get("prop:xywh").and_then(|v| v.as_str()) {
                    record_xywh(xywh);
                }
                if let Some(idx) = sc.props.get("prop:index").and_then(|v| v.as_str()) {
                    record_idx(idx);
                }
                if let Some(pres) = sc
                    .props
                    .get("prop:presentationIndex")
                    .and_then(|v| v.as_str())
                    && max_pres.as_deref().is_none_or(|p| pres > p)
                {
                    max_pres = Some(pres.to_string());
                }
            }
        }
    }
    (surface_id, max_right, max_index, max_pres)
}

impl PlaygroundView {
    fn strip_slash_trigger(
        &mut self,
        block_id: &str,
        strip: Option<(u64, u64)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DocResult {
        let Some((slash, len)) = strip else {
            return Ok(());
        };
        let before = self.selection_snapshot();
        let now = self.now_ms(cx) as u64;
        let page = self.page_mut()?;
        page.stop_capturing()?;
        let commit = page.remove_text(block_id, "prop:text", slash, len, now)?;
        if commit.is_some()
            && let Some(before) = before
        {
            page.set_undo_selection_snapshot(before)?;
        }
        page.stop_capturing()?;
        self.editor.selection = Some(DocumentSelection::caret(DocPoint::new(block_id, slash)));
        self.editor.last_typing = None;
        self.did_edit(commit, Some(block_id), window, cx);
        Ok(())
    }

    /// Execute an extended Slash command as a single undoable step.
    pub(super) fn run_extended_slash_command(
        &mut self,
        block_id: &str,
        command: SlashCommand,
        typed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DocResult {
        let readonly = (self.mode == crate::PlaygroundMode::Page && self.page_readonly)
            || (self.mode == crate::PlaygroundMode::Edgeless && self.edgeless_readonly);
        if readonly && command != SlashCommand::Copy {
            return Ok(());
        }
        let snapshot = self
            .snapshot
            .clone()
            .ok_or_else(|| DocError::InvalidState("missing page".into()))?;
        let (parent, slot) = snapshot
            .root
            .as_ref()
            .and_then(|root| find_parent(root, block_id))
            .ok_or_else(|| DocError::BlockNotFound(block_id.to_string()))?;
        let node = &parent.children[slot];
        let parent_id = parent.id.as_str();

        let trigger = self.editor.slash_trigger.take();
        let strip = if typed {
            let found = trigger
                .filter(|(trigger, _)| trigger == block_id)
                .and_then(|(_, position)| self.typed_slash(block_id, &position));
            let Some((slash, caret, _)) = found else {
                return Ok(());
            };
            Some((slash, caret - slash))
        } else {
            None
        };
        let offset = strip.map(|(slash, _)| slash).unwrap_or_else(|| {
            self.editor
                .selection
                .as_ref()
                .filter(|s| s.focus.block_id == block_id)
                .map_or(0, |s| s.focus.offset())
        });
        let remaining_empty = block_is_empty_after_strip(node, strip);

        match command {
            SlashCommand::Callout => {
                let callout_id = self.fresh_block_id();
                let child_id = self.fresh_block_id();
                let before = self.selection_snapshot();
                let now = self.now_ms(cx) as u64;
                let page = self.page_mut()?;
                let commit = page.structural_edit(now, |page| {
                    if let Some((slash, len)) = strip {
                        page.remove_text(block_id, "prop:text", slash, len, now)?;
                    }
                    page.add_block(
                        &callout_id,
                        BlockSpec::Callout {
                            icon: "\u{1F4A1}".to_string(),
                            background_color: None,
                        },
                        Some(parent_id),
                        Some(slot as u64 + 1),
                        now,
                    )?;
                    page.add_block(
                        &child_id,
                        BlockSpec::Paragraph {
                            paragraph_type: ParagraphType::Text,
                            text: String::new(),
                        },
                        Some(&callout_id),
                        Some(0),
                        now,
                    )?;
                    if remaining_empty {
                        page.delete_block_subtree(parent_id, block_id, now)?;
                    }
                    Ok(())
                })?;
                if commit.is_some()
                    && let Some(before) = before
                {
                    page.set_undo_selection_snapshot(before)?;
                }
                self.editor.selection = Some(DocumentSelection::caret(DocPoint::new(&child_id, 0)));
                self.editor.last_typing = None;
                self.did_edit(commit, None, window, cx);
                Ok(())
            }
            SlashCommand::InlineEquation => {
                let now = self.now_ms(cx) as u64;
                let before = self.selection_snapshot();
                let delete_len = strip.map_or(0, |(_, len)| len);
                let mut delta = Vec::new();
                if offset > 0 {
                    delta.push(TextDeltaOp::Retain {
                        retain: offset,
                        format: None,
                    });
                }
                if delete_len > 0 {
                    delta.push(TextDeltaOp::Delete { delete: delete_len });
                }
                delta.push(TextDeltaOp::Insert {
                    insert: TextInsert::Text(" ".into()),
                    format: Some(TextAttributes::from([(
                        "latex".to_string(),
                        Any::String(String::new()),
                    )])),
                });
                let page = self.page_mut()?;
                page.stop_capturing()?;
                let commit = page.apply_text_delta(block_id, "prop:text", &delta, now)?;
                if commit.is_some()
                    && let Some(before) = before
                {
                    page.set_undo_selection_snapshot(before)?;
                }
                self.editor.selection = Some(DocumentSelection::caret(DocPoint::new(
                    block_id,
                    offset + 1,
                )));
                self.editor.last_typing = None;
                self.did_edit(commit, Some(block_id), window, cx);
                self.dispatch_overlay(
                    OverlayEvent::OpenEquationEditor {
                        target: EquationTarget::Inline {
                            block_id: block_id.to_string(),
                            utf16_offset: offset,
                        },
                        initial: String::new(),
                    },
                    window,
                    cx,
                );
                Ok(())
            }
            SlashCommand::Align(align) => {
                let before = self.selection_snapshot();
                let now = self.now_ms(cx) as u64;
                let page = self.page_mut()?;
                let commit = page.structural_edit(now, |page| {
                    if let Some((slash, len)) = strip {
                        page.remove_text(block_id, "prop:text", slash, len, now)?;
                    }
                    page.set_block_prop(
                        block_id,
                        "prop:textAlign",
                        SessionValue::Any(Any::String(align.as_str().to_string())),
                        now,
                    )?;
                    Ok(())
                })?;
                if commit.is_some()
                    && let Some(before) = before
                {
                    page.set_undo_selection_snapshot(before)?;
                }
                self.editor.selection =
                    Some(DocumentSelection::caret(DocPoint::new(block_id, offset)));
                self.editor.last_typing = None;
                self.did_edit(commit, None, window, cx);
                Ok(())
            }
            SlashCommand::Style(mark) => {
                self.strip_slash_trigger(block_id, strip, window, cx)?;
                self.format_mark(mark, window, cx)
            }
            SlashCommand::Pdf => self.run_media_slash_command(
                block_id,
                node,
                SlashCommand::Attachment,
                strip,
                window,
                cx,
            ),
            SlashCommand::Embed(kind) => {
                self.strip_slash_trigger(block_id, strip, window, cx)?;
                let now_ms = self.now_ms(cx);
                self.overlays.open_embed_prompt_with(
                    block_id.to_string(),
                    kind,
                    remaining_empty,
                    now_ms,
                );
                cx.notify();
                Ok(())
            }
            SlashCommand::Date(kind) => {
                let (utc_ms, tz_offset_min) = self.local_calendar_now(cx);
                let formatted = format_slash_date(utc_ms, tz_offset_min, kind);
                let inserted_len = formatted.encode_utf16().count() as u64;
                let delete_len = strip.map_or(0, |(_, len)| len);
                let mut delta = Vec::new();
                if offset > 0 {
                    delta.push(TextDeltaOp::Retain {
                        retain: offset,
                        format: None,
                    });
                }
                if delete_len > 0 {
                    delta.push(TextDeltaOp::Delete { delete: delete_len });
                }
                delta.push(TextDeltaOp::Insert {
                    insert: TextInsert::Text(formatted),
                    format: None,
                });
                let now = self.now_ms(cx) as u64;
                let before = self.selection_snapshot();
                let page = self.page_mut()?;
                page.stop_capturing()?;
                let commit = page.apply_text_delta(block_id, "prop:text", &delta, now)?;
                if commit.is_some()
                    && let Some(before) = before
                {
                    page.set_undo_selection_snapshot(before)?;
                }
                self.editor.selection = Some(DocumentSelection::caret(DocPoint::new(
                    block_id,
                    offset + inserted_len,
                )));
                self.editor.last_typing = None;
                self.did_edit(commit, Some(block_id), window, cx);
                Ok(())
            }
            SlashCommand::DatabaseKanban | SlashCommand::DatabaseCalendar => {
                if self.database_readonly {
                    self.show_database_readonly_toast_once(cx);
                    return Ok(());
                }
                let db_id = self.fresh_block_id();
                let row_id = self.fresh_block_id();
                let spec = if command == SlashCommand::DatabaseKanban {
                    BlockSpec::Database(kanban_database_spec())
                } else {
                    BlockSpec::Database(calendar_database_spec())
                };
                let before = self.selection_snapshot();
                let now = self.now_ms(cx) as u64;
                let page = self.page_mut()?;
                let commit = page.structural_edit(now, |page| {
                    if let Some((slash, len)) = strip {
                        page.remove_text(block_id, "prop:text", slash, len, now)?;
                    }
                    page.add_block(&db_id, spec, Some(parent_id), Some(slot as u64 + 1), now)?;
                    page.add_block(
                        &row_id,
                        BlockSpec::Paragraph {
                            paragraph_type: ParagraphType::Text,
                            text: String::new(),
                        },
                        Some(&db_id),
                        Some(0),
                        now,
                    )?;
                    if remaining_empty {
                        page.delete_block_subtree(parent_id, block_id, now)?;
                    }
                    Ok(())
                })?;
                if commit.is_some()
                    && let Some(before) = before
                {
                    page.set_undo_selection_snapshot(before)?;
                }
                if remaining_empty {
                    self.editor.selection = None;
                }
                self.editor.last_typing = None;
                self.did_edit(commit, None, window, cx);
                Ok(())
            }
            SlashCommand::EdgelessFrame | SlashCommand::EdgelessMindMap => {
                let ref_block_id = self.fresh_block_id();
                let target_id = self.fresh_block_id();
                let root_node = snapshot
                    .root
                    .as_ref()
                    .ok_or_else(|| DocError::InvalidState("missing root".into()))?;
                let root_id = root_node.id.clone();
                let (existing_surface_id, max_right, max_spatial_idx, max_pres_idx) =
                    edgeless_canvas_placement(root_node);
                let new_surface_id = existing_surface_id.is_none().then(|| self.fresh_block_id());
                let is_frame = command == SlashCommand::EdgelessFrame;
                let origin_x = max_right.map_or(0.0, |r| (r + 100.0).round());
                let frame_xywh = format!("[{origin_x},0,1600,900]");
                let frame_index = is_frame
                    .then(|| {
                        generate_key_between(max_spatial_idx.as_deref(), None)
                            .map_err(DocError::InvalidState)
                    })
                    .transpose()?;
                let frame_pres_idx = is_frame
                    .then(|| {
                        generate_key_between(max_pres_idx.as_deref(), None)
                            .map_err(DocError::InvalidState)
                    })
                    .transpose()?;
                let mm_node_ids = (!is_frame).then(|| {
                    [
                        self.fresh_block_id(),
                        self.fresh_block_id(),
                        self.fresh_block_id(),
                        self.fresh_block_id(),
                    ]
                });
                let before = self.selection_snapshot();
                let now = self.now_ms(cx) as u64;
                let page = self.page_mut()?;
                let commit = page.structural_edit(now, |page| {
                    if let Some((slash, len)) = strip {
                        page.remove_text(block_id, "prop:text", slash, len, now)?;
                    }
                    let surface_id = match &existing_surface_id {
                        Some(sid) => sid.clone(),
                        None => {
                            let sid = new_surface_id.clone().expect("allocated surface id");
                            page.add_block(&sid, BlockSpec::Surface, Some(&root_id), Some(0), now)?;
                            sid
                        }
                    };
                    let mut last_idx = max_spatial_idx.clone();
                    if is_frame {
                        page.add_block(
                            &target_id,
                            BlockSpec::Frame {
                                title: "Frame".to_string(),
                                xywh: Some(frame_xywh.clone()),
                                presentation_index: frame_pres_idx.clone(),
                            },
                            Some(&surface_id),
                            None,
                            now,
                        )?;
                        if let Some(ref f_idx) = frame_index {
                            page.set_block_index(&target_id, f_idx, now)?;
                        }
                    } else if let Some([root_nid, c1_id, c2_id, c3_id]) = &mm_node_ids {
                        let mut next_idx = || -> Result<String, DocError> {
                            let k = generate_key_between(last_idx.as_deref(), None)
                                .map_err(DocError::InvalidState)?;
                            last_idx = Some(k.clone());
                            Ok(k)
                        };
                        let branch_x = origin_x + 240.0;
                        for (nid, xywh, label, seed) in [
                            (
                                root_nid.as_str(),
                                format!("[{origin_x},0,148,52]"),
                                "Mind Map",
                                11,
                            ),
                            (
                                c1_id.as_str(),
                                format!("[{branch_x},-80,132,44]"),
                                "Branch 1",
                                13,
                            ),
                            (
                                c2_id.as_str(),
                                format!("[{branch_x},4,132,44]"),
                                "Branch 2",
                                17,
                            ),
                            (
                                c3_id.as_str(),
                                format!("[{branch_x},88,132,44]"),
                                "Branch 3",
                                19,
                            ),
                        ] {
                            let idx = next_idx()?;
                            page.add_surface_element(
                                &surface_id,
                                nid,
                                &idx,
                                SurfaceElementSpec::Shape {
                                    shape_type: "rect".to_string(),
                                    xywh,
                                    seed,
                                    filled: true,
                                    text: Some(label.to_string()),
                                },
                                now,
                            )?;
                        }
                        let k0 =
                            generate_key_between(None, None).map_err(DocError::InvalidState)?;
                        let k1 = generate_key_between(Some(&k0), None)
                            .map_err(DocError::InvalidState)?;
                        let k2 = generate_key_between(Some(&k1), None)
                            .map_err(DocError::InvalidState)?;
                        let mm_node = |id: &String, index: String, parent: Option<&String>| {
                            (
                                id.clone(),
                                MindmapNodeSpec {
                                    index,
                                    parent: parent.cloned(),
                                    collapsed: false,
                                },
                            )
                        };
                        let mm_idx = next_idx()?;
                        page.add_surface_element(
                            &surface_id,
                            &target_id,
                            &mm_idx,
                            SurfaceElementSpec::Mindmap {
                                seed: 23,
                                layout_type: 0,
                                style: 1,
                                children: vec![
                                    mm_node(root_nid, k0.clone(), None),
                                    mm_node(c1_id, k0, Some(root_nid)),
                                    mm_node(c2_id, k1, Some(root_nid)),
                                    mm_node(c3_id, k2, Some(root_nid)),
                                ],
                            },
                            now,
                        )?;
                    }
                    page.add_block(
                        &ref_block_id,
                        BlockSpec::SurfaceRef {
                            reference: target_id.clone(),
                            ref_flavour: if is_frame {
                                "affine:frame".to_string()
                            } else {
                                "mindmap".to_string()
                            },
                            caption: String::new(),
                        },
                        Some(parent_id),
                        Some(slot as u64 + 1),
                        now,
                    )?;
                    if remaining_empty {
                        page.delete_block_subtree(parent_id, block_id, now)?;
                    }
                    Ok(())
                })?;
                if commit.is_some()
                    && let Some(before) = before
                {
                    page.set_undo_selection_snapshot(before)?;
                }
                if remaining_empty {
                    self.editor.selection = None;
                }
                self.editor.last_typing = None;
                self.did_edit(commit, None, window, cx);
                Ok(())
            }
            SlashCommand::MoveUp | SlashCommand::MoveDown => {
                let ids = self.resolve_multi_drag_ids(block_id);
                let preserve_caret = self.editor.block_selection.is_empty();
                let strip_arg = strip.map(|(s, len)| (block_id, s, len));
                let _ = self.move_blocks_by_ids_with_strip(
                    &ids,
                    preserve_caret,
                    command == SlashCommand::MoveUp,
                    strip_arg,
                    window,
                    cx,
                )?;
                Ok(())
            }
            SlashCommand::Duplicate => {
                let ids = self.resolve_multi_drag_ids(block_id);
                let anchor_id = ids.last().map(String::as_str).unwrap_or(block_id);
                let Some(root) = snapshot.root.as_ref() else {
                    return Ok(());
                };
                let Some((dup_parent, dup_slot)) = find_parent(root, anchor_id) else {
                    return Ok(());
                };
                let insert_slot = blocksuite_playground_doc::read::slot_after_collapsed_heading(
                    dup_parent, dup_slot,
                );
                if let Some(slice) = self.slice_for_block_ids(&ids) {
                    let strip_arg = strip.map(|(s, len)| (block_id, s, len));
                    self.duplicate_slice_after_block_with_strip(
                        &dup_parent.id,
                        insert_slot,
                        &slice,
                        strip_arg,
                        window,
                        cx,
                    )?;
                    if let Some((slash, _)) = strip {
                        self.editor.selection =
                            Some(DocumentSelection::caret(DocPoint::new(block_id, slash)));
                    }
                }
                Ok(())
            }
            SlashCommand::Copy | SlashCommand::Delete => {
                if command == SlashCommand::Copy && !readonly {
                    self.strip_slash_trigger(block_id, strip, window, cx)?;
                }
                let action = if command == SlashCommand::Copy {
                    BlockMenuAction::Copy
                } else {
                    BlockMenuAction::Delete
                };
                self.execute_block_menu_action(block_id, action, window, cx)
            }
            _ => Ok(()),
        }
    }

    /// Insert a validated external embed block (`iframe`/`youtube`/`github`/`figma`/`loom`)
    /// below `block_id` as one undoable step.
    pub(super) fn insert_embed_after_block(
        &mut self,
        block_id: &str,
        kind: SlashEmbedKind,
        url: String,
        remove_empty_block: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DocResult {
        if (self.mode == crate::PlaygroundMode::Page && self.page_readonly)
            || (self.mode == crate::PlaygroundMode::Edgeless && self.edgeless_readonly)
        {
            return Ok(());
        }
        let snapshot = self
            .snapshot
            .clone()
            .ok_or_else(|| DocError::InvalidState("missing page".into()))?;
        let (parent, slot) = snapshot
            .root
            .as_ref()
            .and_then(|root| find_parent(root, block_id))
            .ok_or_else(|| DocError::BlockNotFound(block_id.to_string()))?;
        let parent_id = parent.id.as_str();
        let fresh = self.fresh_block_id();
        let before = self.selection_snapshot();
        let now = self.now_ms(cx) as u64;
        let page = self.page_mut()?;
        let commit = page.structural_edit(now, |page| {
            page.add_block(
                &fresh,
                BlockSpec::ExternalEmbed {
                    kind: kind.to_external_embed_kind(),
                    url,
                    title: None,
                    description: None,
                    html: None,
                    caption: String::new(),
                },
                Some(parent_id),
                Some(slot as u64 + 1),
                now,
            )?;
            if remove_empty_block {
                page.delete_block_subtree(parent_id, block_id, now)?;
            }
            Ok(())
        })?;
        if commit.is_some()
            && let Some(before) = before
        {
            page.set_undo_selection_snapshot(before)?;
        }
        if remove_empty_block {
            self.editor.selection = None;
        }
        self.editor.last_typing = None;
        self.did_edit(commit, None, window, cx);
        Ok(())
    }
}
