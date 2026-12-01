//! Reconciles active HTML code-block previews and HTML external embeds against DOM `#embed-layer`.

#[cfg(target_arch = "wasm32")]
impl crate::PlaygroundView {
    /// Reconcile every active HTML code preview and active `ExternalEmbedKind::Html` iframe
    /// against `#embed-layer` on every frame.
    pub(crate) fn reconcile_wasm_html_embeds(&self, viewport_width: f32, viewport_height: f32) {
        use std::cell::RefCell;

        use blocksuite_playground_doc::read::{BlockContent, ExternalEmbedKind};

        use crate::{
            PlaygroundMode,
            block_flow::{CODE_PADDING, CodePreviewKind, EmbedCardState},
            wasm_preview::{HtmlEmbedMount, reconcile_html_embeds},
        };

        if self.mode != PlaygroundMode::Page {
            reconcile_html_embeds(&[]);
            return;
        }
        let (Some(snap), Some(layout)) = (self.snapshot.as_ref(), self.flow_layout()) else {
            reconcile_html_embeds(&[]);
            return;
        };

        let geom = self.current_page_geometry(viewport_width);
        let origin = self.canvas_origin();
        let vp_left = f32::from(origin.x);
        let vp_top = f32::from(origin.y);
        let vp_bottom = vp_top + viewport_height;
        let mut mounts = Vec::new();

        let mut push_mount = |id: String,
                              html: String,
                              b: &crate::block_flow::FlowBlock,
                              pad_x: f32,
                              pad_y: f32,
                              header_h: f32| {
            let top = (vp_top + b.y + header_h - self.scroll_y).max(vp_top);
            let bot = (vp_top + b.y + b.body.height - pad_y - self.scroll_y).min(vp_bottom);
            let (w, h) = ((b.body.width - pad_x * 2.0).max(0.0), (bot - top).max(0.0));
            mounts.push(HtmlEmbedMount {
                id,
                html,
                x: vp_left + geom.column_x + b.x + pad_x,
                y: top,
                w,
                h,
                visible: !self.flow.embeds_shielded && w > 0.0 && h > 0.0,
            });
        };

        for b in &layout.blocks {
            let Some(node) = snap.block(&b.block_id) else {
                continue;
            };
            match &node.content {
                BlockContent::Code { language, text, .. }
                    if self.flow.code_preview_blocks.contains(&b.block_id)
                        && CodePreviewKind::from_language(language)
                            == Some(CodePreviewKind::Html) =>
                {
                    let (pad_x, pad_y) = CODE_PADDING;
                    push_mount(
                        format!("code-html-{}", b.block_id),
                        text.clone(),
                        b,
                        pad_x,
                        pad_y,
                        34.0,
                    );
                }
                BlockContent::ExternalEmbed {
                    kind: ExternalEmbedKind::Html,
                    html,
                    ..
                } if self.flow.embed_states.get(&b.block_id) == Some(&EmbedCardState::Active) => {
                    push_mount(
                        format!("ext-html-{}", b.block_id),
                        html.clone().unwrap_or_default(),
                        b,
                        14.0,
                        14.0,
                        48.0,
                    );
                }
                _ => {}
            }
        }
        thread_local! {
            static LAST_RECONCILED_JSON: RefCell<String> = const { RefCell::new(String::new()) };
        }
        let next_json = if mounts.is_empty() {
            "[]".to_string()
        } else {
            serde_json::to_string(&mounts).unwrap_or_else(|_| "[]".to_string())
        };
        let changed = LAST_RECONCILED_JSON.with(|slot| {
            let mut prev = slot.borrow_mut();
            if *prev == next_json {
                false
            } else {
                *prev = next_json;
                true
            }
        });
        if changed {
            reconcile_html_embeds(&mounts);
        }
    }
}
