//! PlaygroundView glue for the `overlay.embed_toolbar` actions on linked-doc, synced-doc, and
//! external embed blocks, including the `Inline` / `Card` / `Embed` view conversions.

use blocksuite_editor::clipboard::sanitize::sanitize_url;
use blocksuite_playground_doc::{
    read::{BlockContent, BlockNode},
    schema::{BlockSpec, ParagraphType},
};
use ui::{Context, Window};
use y_octo::{Any, SessionValue, TextAttributes};

use crate::{PlaygroundView, edgeless::paste_convert::json_to_any};

use super::{BlockMenuAction, DocEdit, EmbedToolbarAction, OverlayEvent, find_parent};

/// The block that replaces an embed block when its view changes.
struct ViewConversion {
    spec: BlockSpec,
    /// Properties that `spec` does not carry, written after the block is added.
    props: Vec<(&'static str, Any)>,
    /// Inline mark that covers the whole text of a paragraph target.
    mark: Option<(&'static str, Any)>,
}

/// The conversion `action` applies to `node`, or `None` when the block does not support it.
fn view_conversion(node: &BlockNode, action: EmbedToolbarAction) -> Option<ViewConversion> {
    let params = node.props.get("prop:params").map(json_to_any);
    let doc_props = || -> Vec<(&'static str, Any)> {
        params.iter().map(|p| ("prop:params", p.clone())).collect()
    };
    match (&node.content, action) {
        (
            BlockContent::EmbedLinkedDoc {
                page_id, caption, ..
            },
            EmbedToolbarAction::ConvertToEmbed,
        ) => Some(ViewConversion {
            spec: BlockSpec::EmbedSyncedDoc {
                page_id: page_id.clone(),
                caption: caption.clone(),
            },
            props: doc_props(),
            mark: None,
        }),
        (BlockContent::EmbedSyncedDoc { page_id, caption }, EmbedToolbarAction::ConvertToCard) => {
            Some(ViewConversion {
                spec: BlockSpec::EmbedLinkedDoc {
                    page_id: page_id.clone(),
                    style: "horizontal".to_string(),
                    caption: caption.clone(),
                },
                props: doc_props(),
                mark: None,
            })
        }
        (
            BlockContent::EmbedLinkedDoc { page_id, .. }
            | BlockContent::EmbedSyncedDoc { page_id, .. },
            EmbedToolbarAction::ConvertToInline,
        ) => {
            let mut reference = vec![
                ("type".to_string(), Any::String("LinkedPage".to_string())),
                ("pageId".to_string(), Any::String(page_id.clone())),
            ];
            reference.extend(params.map(|p| ("params".to_string(), p)));
            Some(ViewConversion {
                spec: BlockSpec::Paragraph {
                    paragraph_type: ParagraphType::Text,
                    text: " ".to_string(),
                },
                props: Vec::new(),
                mark: Some((
                    "reference",
                    Any::Object(Box::new(reference.into_iter().collect())),
                )),
            })
        }
        (
            BlockContent::ExternalEmbed {
                url,
                title,
                description,
                caption,
                ..
            },
            EmbedToolbarAction::ConvertToCard | EmbedToolbarAction::ConvertToInline,
        ) => {
            let url = sanitize_url(url).filter(|u| !u.starts_with('#'))?;
            if action == EmbedToolbarAction::ConvertToCard {
                return Some(ViewConversion {
                    spec: BlockSpec::Bookmark {
                        url,
                        title: title.clone(),
                        description: description.clone(),
                    },
                    props: (!caption.is_empty())
                        .then(|| ("prop:caption", Any::String(caption.clone())))
                        .into_iter()
                        .collect(),
                    mark: None,
                });
            }
            let label = title
                .clone()
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| url.clone());
            Some(ViewConversion {
                spec: BlockSpec::Paragraph {
                    paragraph_type: ParagraphType::Text,
                    text: label,
                },
                props: Vec::new(),
                mark: Some(("link", Any::String(url))),
            })
        }
        _ => None,
    }
}

impl PlaygroundView {
    pub(super) fn run_embed_toolbar_action(
        &mut self,
        block_id: &str,
        action: EmbedToolbarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(node) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.block(block_id))
            .cloned()
        else {
            return;
        };
        match action {
            EmbedToolbarAction::ToggleOpenMenu => {
                self.overlays.toggle_embed_open_menu(block_id);
                cx.notify();
            }
            EmbedToolbarAction::OpenViewMenu => {
                self.overlays.open_embed_view_menu(block_id);
                cx.notify();
            }
            EmbedToolbarAction::Open => match &node.content {
                BlockContent::EmbedLinkedDoc { page_id, .. }
                | BlockContent::EmbedSyncedDoc { page_id, .. } => {
                    self.overlays.close_block_submenu();
                    let req = super::open_doc_request_from_json_params(
                        page_id.clone(),
                        super::ReferenceOpenMode::ActiveView,
                        node.props.get("prop:params"),
                    );
                    self.dispatch_open_doc_request(req, window, cx);
                }
                BlockContent::ExternalEmbed { url, .. } => {
                    if let Some(clean) = sanitize_url(url).filter(|u| !u.starts_with('#')) {
                        self.last_opened_link_url = Some(clean.clone());
                        cx.open_url(&clean);
                        cx.notify();
                    }
                }
                _ => {}
            },
            EmbedToolbarAction::OpenInNewTab
            | EmbedToolbarAction::OpenInSplitView
            | EmbedToolbarAction::OpenInCenterPeek => {
                let open_mode = match action {
                    EmbedToolbarAction::OpenInNewTab => {
                        if self.is_touch_host() {
                            return;
                        }
                        super::ReferenceOpenMode::NewTab
                    }
                    EmbedToolbarAction::OpenInSplitView => {
                        if self.is_touch_host() || f32::from(window.viewport_size().width) < 640.0 {
                            return;
                        }
                        super::ReferenceOpenMode::SplitView
                    }
                    EmbedToolbarAction::OpenInCenterPeek => {
                        if self.is_touch_host() {
                            return;
                        }
                        super::ReferenceOpenMode::CenterPeek
                    }
                    _ => return,
                };
                if let BlockContent::EmbedLinkedDoc { page_id, .. }
                | BlockContent::EmbedSyncedDoc { page_id, .. } = &node.content
                {
                    self.overlays.close_block_submenu();
                    let req = super::open_doc_request_from_json_params(
                        page_id.clone(),
                        open_mode,
                        node.props.get("prop:params"),
                    );
                    self.dispatch_open_doc_request(req, window, cx);
                }
            }
            EmbedToolbarAction::Caption => {
                if !self.page_readonly {
                    self.dispatch_overlay_event(
                        OverlayEvent::EditCaption {
                            block_id: block_id.to_string(),
                        },
                        window,
                        cx,
                    );
                }
            }
            EmbedToolbarAction::SetStyle(style) => {
                if self.page_readonly {
                    return;
                }
                let _ = self.run_overlay_edit(
                    DocEdit::SetProp {
                        block_id: block_id.to_string(),
                        key: "prop:style",
                        value: Any::String(style.wire_value().to_string()),
                    },
                    window,
                    cx,
                );
            }
            EmbedToolbarAction::Copy => {
                let _ = self.execute_block_menu_action(block_id, BlockMenuAction::Copy, window, cx);
            }
            EmbedToolbarAction::Duplicate => {
                let _ = self.execute_block_menu_action(
                    block_id,
                    BlockMenuAction::Duplicate,
                    window,
                    cx,
                );
            }
            EmbedToolbarAction::Delete => {
                let _ =
                    self.execute_block_menu_action(block_id, BlockMenuAction::Delete, window, cx);
            }
            EmbedToolbarAction::ConvertToInline
            | EmbedToolbarAction::ConvertToCard
            | EmbedToolbarAction::ConvertToEmbed => {
                if !self.page_readonly
                    && let Some(conversion) = view_conversion(&node, action)
                {
                    self.replace_embed_block(block_id, conversion, window, cx);
                }
            }
        }
    }

    /// Replace `block_id` with the block of `conversion` at the same place in one undo step,
    /// and select the new block.
    fn replace_embed_block(
        &mut self,
        block_id: &str,
        conversion: ViewConversion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((parent_id, slot)) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.root.as_ref())
            .and_then(|root| find_parent(root, block_id))
            .map(|(parent, slot)| (parent.id.clone(), slot as u64))
        else {
            return;
        };
        let fresh = self.fresh_block_id();
        let now = self.now_ms(cx) as u64;
        let before = self.selection_snapshot();
        let Ok(page) = self.page_mut() else {
            return;
        };
        let ViewConversion { spec, props, mark } = conversion;
        let text_len = match &spec {
            BlockSpec::Paragraph { text, .. } => text.encode_utf16().count() as u64,
            _ => 0,
        };
        let result = page.structural_edit(now, |page| {
            page.add_block(&fresh, spec, Some(&parent_id), Some(slot + 1), now)?;
            for (key, value) in props {
                page.set_block_prop(&fresh, key, SessionValue::Any(value), now)?;
            }
            if let Some((name, value)) = mark {
                page.format_text(
                    &fresh,
                    "prop:text",
                    0,
                    text_len,
                    TextAttributes::from([(name.to_string(), value)]),
                    now,
                )?;
            }
            page.delete_block_subtree(&parent_id, block_id, now)?;
            Ok(())
        });
        let commit = match result {
            Ok(commit) => commit,
            Err(error) => {
                eprintln!("embed view conversion: {error}");
                return;
            }
        };
        if commit.is_none() {
            return;
        }
        if let Some(before) = before {
            let _ = page.set_undo_selection_snapshot(before);
        }
        self.editor.last_typing = None;
        self.did_edit(commit, None, window, cx);
        self.set_block_selection(vec![fresh], false, window, cx);
    }
}
