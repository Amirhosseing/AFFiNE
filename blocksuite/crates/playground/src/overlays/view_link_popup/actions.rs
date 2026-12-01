//! Action handlers for the non-focus-stealing `link-popup` / `reference-popup` capsule:
//! `Open`, `Edit`, `EditAlias`, `Copy`, `ConvertToCard`, `ConvertToEmbed`, and `Unlink`,
//! matching BlockSuite `0.27.5` `link/configs/toolbar.ts` and `reference/configs/toolbar.ts`.

use blocksuite_playground_doc::schema::BlockSpec;
use ui::{ClipboardItem, Context, Window};
use y_octo::{Any, SessionValue, TextAttributes};

use crate::{
    PlaygroundView,
    editor_session::{DocPoint, DocumentSelection},
};

use super::{
    LinkPopupAction, LinkPopupTarget, OverlayEvent, bounding_rect, card_embed_kind_for_url,
    embed_view_kind_for_url, find_parent, matching_link_subranges, reference_at,
    reference_object_at, sanitize_external_url,
};

fn slice_utf16_range(text: &str, start: usize, end: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let s = start.min(units.len());
    let e = end.min(units.len());
    if s >= e {
        String::new()
    } else {
        String::from_utf16_lossy(&units[s..e])
    }
}

impl PlaygroundView {
    /// Handle actions emitted by the lightweight link / `@reference` capsule.
    pub(in crate::overlays) fn handle_link_popup_event(
        &mut self,
        event: &OverlayEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let OverlayEvent::LinkPopupAction(action) = event else {
            return false;
        };
        let Some(target) = self.overlays.link_popup().map(|p| p.target.clone()) else {
            return true;
        };
        let now_ms = self.now_ms(cx);
        match (action, target) {
            (LinkPopupAction::Open, LinkPopupTarget::Link { url, .. }) => {
                self.overlays.close_link_popup(now_ms);
                if let Some(clean) = sanitize_external_url(&url) {
                    self.last_opened_link_url = Some(clean.clone());
                    cx.open_url(&clean);
                }
                cx.notify();
            }
            (LinkPopupAction::Open, LinkPopupTarget::Reference { page_id, .. }) => {
                self.overlays.close_link_popup(now_ms);
                self.open_linked_doc(&page_id, Some(window), cx);
            }
            (
                LinkPopupAction::Edit,
                LinkPopupTarget::Link {
                    block_id,
                    start_utf16,
                    end_utf16,
                    url,
                },
            ) => {
                self.overlays.close_link_popup(now_ms);
                if self.page_readonly {
                    return true;
                }
                let live_spans = self
                    .page()
                    .and_then(|p| p.read_editable_text(&block_id).ok())
                    .map(|(doc_text, _)| {
                        matching_link_subranges(&doc_text, start_utf16, end_utf16, &url)
                    })
                    .unwrap_or_default();
                let caret_off = self
                    .editor
                    .selection
                    .as_ref()
                    .filter(|s| s.focus.block_id == block_id)
                    .map(|s| s.focus.offset() as usize);
                let Some((live_start, live_end)) = caret_off
                    .and_then(|off| {
                        live_spans
                            .iter()
                            .copied()
                            .find(|(s, e)| off >= *s && off <= *e)
                    })
                    .or_else(|| live_spans.first().copied())
                else {
                    cx.notify();
                    return true;
                };
                self.select_document_range(
                    DocumentSelection {
                        anchor: DocPoint::new(&block_id, live_start as u64),
                        focus: DocPoint::new(&block_id, live_end as u64),
                    },
                    window,
                    cx,
                );
                if let Some(layout) = self.flow_layout() {
                    if let Some(mut fmt) = self.selection_format(&layout) {
                        fmt.marks.link = Some(url);
                        self.overlays.open_link_field(&fmt, now_ms);
                    } else if let Some(anchor_world) = bounding_rect(&self.selection_rects(&layout))
                    {
                        let fmt = super::SelectionFormat {
                            anchor_world,
                            marks: super::MarkState {
                                link: Some(url),
                                ..Default::default()
                            },
                            align: None,
                            selected_text: None,
                            current_turn_into_id: None,
                            can_create_table: false,
                        };
                        self.overlays
                            .open_link_field_for_block(&fmt, Some(block_id), now_ms);
                    }
                }
                cx.notify();
            }
            (
                LinkPopupAction::EditAlias,
                LinkPopupTarget::Reference {
                    block_id,
                    utf16_offset,
                    page_id,
                    title,
                    ..
                },
            ) => {
                self.overlays.close_link_popup(now_ms);
                if self.page_readonly {
                    return true;
                }
                self.overlays.open_reference_alias_prompt(
                    block_id,
                    utf16_offset,
                    page_id,
                    title,
                    now_ms,
                );
                cx.notify();
            }
            (LinkPopupAction::Copy, LinkPopupTarget::Link { url, .. }) => {
                cx.write_to_clipboard(ClipboardItem::new_string(url));
                self.show_timed_context_toast("Link copied", cx);
                cx.notify();
            }
            (LinkPopupAction::Copy, LinkPopupTarget::Reference { page_id, .. }) => {
                cx.write_to_clipboard(ClipboardItem::new_string(format!("affine://doc/{page_id}")));
                self.show_timed_context_toast("Link copied", cx);
                cx.notify();
            }
            (
                LinkPopupAction::ConvertToCard | LinkPopupAction::ConvertToEmbed,
                LinkPopupTarget::Link {
                    block_id,
                    start_utf16,
                    end_utf16,
                    url,
                },
            ) => {
                self.overlays.close_link_popup(now_ms);
                if self.page_readonly {
                    return true;
                }
                let Some(clean_url) = sanitize_external_url(&url) else {
                    cx.notify();
                    return true;
                };
                let Some(snapshot) = self.snapshot.clone() else {
                    return true;
                };
                let Some((parent, slot)) = snapshot
                    .root
                    .as_ref()
                    .and_then(|root| find_parent(root, &block_id))
                else {
                    return true;
                };
                let has_children = !parent.children[slot].children.is_empty();
                let Some((doc_text, _)) = self
                    .page()
                    .and_then(|p| p.read_editable_text(&block_id).ok())
                else {
                    return true;
                };
                let live_spans = matching_link_subranges(&doc_text, start_utf16, end_utf16, &url);
                if live_spans.is_empty() {
                    cx.notify();
                    return true;
                }
                let total_utf16 = doc_text.plain.encode_utf16().count();
                let spans_entire_block =
                    !has_children && live_spans.len() == 1 && live_spans[0] == (0, total_utf16);
                let link_label: String = live_spans
                    .iter()
                    .map(|&(s, e)| slice_utf16_range(&doc_text.plain, s, e))
                    .collect();
                let title_opt =
                    (!link_label.is_empty() && link_label != clean_url && link_label != url)
                        .then_some(link_label);

                let spec = if *action == LinkPopupAction::ConvertToEmbed {
                    let Some(kind) = embed_view_kind_for_url(&clean_url) else {
                        cx.notify();
                        return true;
                    };
                    BlockSpec::ExternalEmbed {
                        kind,
                        url: clean_url,
                        title: None,
                        description: None,
                        html: None,
                        caption: String::new(),
                    }
                } else if let Some(card_kind) = card_embed_kind_for_url(&clean_url) {
                    BlockSpec::ExternalEmbed {
                        kind: card_kind,
                        url: clean_url,
                        title: title_opt,
                        description: None,
                        html: None,
                        caption: String::new(),
                    }
                } else {
                    BlockSpec::Bookmark {
                        url: clean_url,
                        title: title_opt,
                        description: None,
                    }
                };
                let prop_key = self.editable_prop_for_block(&block_id);
                let parent_id = parent.id.clone();
                let new_id = self.fresh_block_id();
                let before = self.selection_snapshot();
                let now = now_ms as u64;
                if let Ok(page) = self.page_mut()
                    && let Ok(commit) = page.structural_edit(now, |page| {
                        page.add_block(
                            &new_id,
                            spec,
                            Some(&parent_id),
                            Some(slot as u64 + 1),
                            now,
                        )?;
                        if spans_entire_block {
                            page.delete_block_subtree(&parent_id, &block_id, now)?;
                        } else {
                            for (seg_start, seg_end) in &live_spans {
                                let seg_len = seg_end.saturating_sub(*seg_start) as u64;
                                if seg_len > 0 {
                                    page.format_text(
                                        &block_id,
                                        prop_key,
                                        *seg_start as u64,
                                        seg_len,
                                        TextAttributes::from([("link".to_string(), Any::Null)]),
                                        now,
                                    )?;
                                }
                            }
                        }
                        Ok(())
                    })
                {
                    if commit.is_some() {
                        if let Some(before) = before {
                            let _ = page.set_undo_selection_snapshot(before);
                        }
                        self.editor.last_typing = None;
                        self.did_edit(commit, None, window, cx);
                        self.set_block_selection(vec![new_id], false, window, cx);
                    }
                }
            }
            (
                LinkPopupAction::ConvertToCard | LinkPopupAction::ConvertToEmbed,
                LinkPopupTarget::Reference {
                    block_id,
                    utf16_offset,
                    page_id,
                    ..
                },
            ) => {
                self.overlays.close_link_popup(now_ms);
                if self.page_readonly {
                    return true;
                }
                let Some((doc_text, _)) = self
                    .page()
                    .and_then(|p| p.read_editable_text(&block_id).ok())
                else {
                    cx.notify();
                    return true;
                };
                let Some(ref_obj) = reference_object_at(&doc_text, utf16_offset, &page_id) else {
                    cx.notify();
                    return true;
                };
                let (can_convert, can_embed) =
                    self.reference_conversion_flags(&block_id, &page_id, &doc_text, utf16_offset);
                let is_embed = *action == LinkPopupAction::ConvertToEmbed;
                if !can_convert || (is_embed && !can_embed) {
                    cx.notify();
                    return true;
                }
                let Some(snapshot) = self.snapshot.clone() else {
                    return true;
                };
                let Some((parent, slot)) = snapshot
                    .root
                    .as_ref()
                    .and_then(|root| find_parent(root, &block_id))
                else {
                    return true;
                };
                let has_children = !parent.children[slot].children.is_empty();
                let total_utf16 = doc_text.plain.encode_utf16().count();
                let spans_entire_block = !has_children && total_utf16 == 1 && utf16_offset == 0;
                let alias_title = ref_obj.get("title").and_then(|v| match v {
                    Any::String(s) if !s.is_empty() => Some(s.clone()),
                    _ => None,
                });
                let doc_title =
                    self.resolve_ref_title(&page_id, alias_title.as_deref().unwrap_or(""));
                let ref_description = ref_obj.get("description").cloned();
                let ref_params = ref_obj.get("params").cloned();

                let prop_key = self.editable_prop_for_block(&block_id);
                let parent_id = parent.id.clone();
                let new_id = self.fresh_block_id();
                let spec = if is_embed {
                    BlockSpec::EmbedSyncedDoc {
                        page_id: page_id.clone(),
                        caption: String::new(),
                    }
                } else {
                    BlockSpec::EmbedLinkedDoc {
                        page_id: page_id.clone(),
                        style: "horizontal".to_string(),
                        caption: String::new(),
                    }
                };
                let before = self.selection_snapshot();
                let now = now_ms as u64;
                if let Ok(page) = self.page_mut()
                    && let Ok(commit) = page.structural_edit(now, |page| {
                        page.add_block(
                            &new_id,
                            spec,
                            Some(&parent_id),
                            Some(slot as u64 + 1),
                            now,
                        )?;
                        if let Some(params_val) = ref_params {
                            page.set_block_prop(
                                &new_id,
                                "prop:params",
                                SessionValue::Any(params_val),
                                now,
                            )?;
                        }
                        if !is_embed {
                            if let Some(t) = alias_title {
                                page.set_block_prop(
                                    &new_id,
                                    "prop:title",
                                    SessionValue::Any(Any::String(t)),
                                    now,
                                )?;
                            }
                            if let Some(desc_val) = ref_description {
                                page.set_block_prop(
                                    &new_id,
                                    "prop:description",
                                    SessionValue::Any(desc_val),
                                    now,
                                )?;
                            }
                        }
                        if spans_entire_block {
                            page.delete_block_subtree(&parent_id, &block_id, now)?;
                        } else {
                            page.remove_text(&block_id, prop_key, utf16_offset as u64, 1, now)?;
                            if !doc_title.is_empty() {
                                page.insert_text(
                                    &block_id,
                                    prop_key,
                                    utf16_offset as u64,
                                    &doc_title,
                                    now,
                                )?;
                            }
                        }
                        Ok(())
                    })
                {
                    if commit.is_some() {
                        if let Some(before) = before {
                            let _ = page.set_undo_selection_snapshot(before);
                        }
                        self.editor.last_typing = None;
                        self.did_edit(commit, None, window, cx);
                        self.set_block_selection(vec![new_id], false, window, cx);
                    }
                }
            }
            (
                LinkPopupAction::Unlink,
                LinkPopupTarget::Link {
                    block_id,
                    start_utf16,
                    end_utf16,
                    url,
                },
            ) => {
                self.overlays.close_link_popup(now_ms);
                if self.page_readonly {
                    return true;
                }
                let live_spans = self
                    .page()
                    .and_then(|p| p.read_editable_text(&block_id).ok())
                    .map(|(doc_text, _)| {
                        matching_link_subranges(&doc_text, start_utf16, end_utf16, &url)
                    })
                    .unwrap_or_default();
                if live_spans.is_empty() {
                    cx.notify();
                    return true;
                }
                let prop_key = self.editable_prop_for_block(&block_id);
                let before = self.selection_snapshot();
                let now = now_ms as u64;
                if let Ok(page) = self.page_mut()
                    && let Ok(commit) = page.structural_edit(now, |page| {
                        for (seg_start, seg_end) in &live_spans {
                            let seg_len = seg_end.saturating_sub(*seg_start) as u64;
                            if seg_len > 0 {
                                page.format_text(
                                    &block_id,
                                    prop_key,
                                    *seg_start as u64,
                                    seg_len,
                                    TextAttributes::from([("link".to_string(), Any::Null)]),
                                    now,
                                )?;
                            }
                        }
                        Ok(())
                    })
                {
                    if commit.is_some()
                        && let Some(before) = before
                    {
                        let _ = page.set_undo_selection_snapshot(before);
                    }
                    self.editor.last_typing = None;
                    self.did_edit(commit, Some(&block_id), window, cx);
                }
            }
            (
                LinkPopupAction::Unlink,
                LinkPopupTarget::Reference {
                    block_id,
                    utf16_offset,
                    page_id,
                    ..
                },
            ) => {
                self.overlays.close_link_popup(now_ms);
                if self.page_readonly {
                    return true;
                }
                let still_matches = self
                    .page()
                    .and_then(|p| p.read_editable_text(&block_id).ok())
                    .is_some_and(|(doc_text, _)| {
                        reference_at(&doc_text, utf16_offset).as_ref()
                            == Some(&(utf16_offset, page_id.clone()))
                    });
                if !still_matches {
                    cx.notify();
                    return true;
                }
                let prop_key = self.editable_prop_for_block(&block_id);
                let before = self.selection_snapshot();
                let now = now_ms as u64;
                if let Ok(page) = self.page_mut()
                    && let Ok(commit) = page.structural_edit(now, |page| {
                        page.remove_text(&block_id, prop_key, utf16_offset as u64, 1, now)?;
                        Ok(())
                    })
                {
                    if commit.is_some()
                        && let Some(before) = before
                    {
                        let _ = page.set_undo_selection_snapshot(before);
                    }
                    self.editor.selection = Some(DocumentSelection::caret(DocPoint::new(
                        &block_id,
                        utf16_offset as u64,
                    )));
                    self.editor.last_typing = None;
                    self.did_edit(commit, Some(&block_id), window, cx);
                }
            }
            (LinkPopupAction::Edit, LinkPopupTarget::Reference { .. })
            | (LinkPopupAction::EditAlias, LinkPopupTarget::Link { .. }) => {}
        }
        true
    }
}
