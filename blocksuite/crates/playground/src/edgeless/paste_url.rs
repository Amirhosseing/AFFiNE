//! Place links on the canvas as surface-parented cards.

use crate::PlaygroundView;
use blocksuite_playground_doc::schema::BlockSpec;
use serde_json::{Map, Value};
use ui::{Context, Window};

pub(super) struct CanvasUrlCard {
    block: BlockSpec,
    params: Map<String, Value>,
}

fn decode_component(raw: &str) -> Option<String> {
    let mut bytes = raw.bytes();
    let mut out = Vec::with_capacity(raw.len());
    while let Some(byte) = bytes.next() {
        out.push(if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            (high * 16 + low) as u8
        } else {
            byte
        });
    }
    String::from_utf8(out).ok()
}

fn encode_component(raw: &str) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn reference_params(query: &str) -> Option<Map<String, Value>> {
    let mut params = Map::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, raw) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode_component(&key.replace('+', " "))?;
        let value = decode_component(&raw.replace('+', " "))?;
        if matches!(key.as_str(), "blockIds" | "elementIds") {
            let ids = params
                .entry(key)
                .or_insert_with(|| Value::Array(Vec::new()));
            ids.as_array_mut()?
                .extend(value.split(',').map(Value::from));
        } else {
            params.insert(key, Value::String(value));
        }
    }
    Some(params)
}

pub(crate) fn linked_card_url(room: &str, doc: &str, params: Option<&Value>) -> String {
    let mut url = format!(
        "https://app.affine.pro/workspace/{}/{}",
        encode_component(room),
        encode_component(doc)
    );
    let mut delimiter = '?';
    for (key, value) in params.and_then(Value::as_object).into_iter().flatten() {
        let value = match value {
            Value::String(s) => s.clone(),
            Value::Array(ids) => ids
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(","),
            _ => continue,
        };
        url.push(delimiter);
        url.push_str(&encode_component(key));
        url.push('=');
        url.push_str(&encode_component(&value));
        delimiter = '&';
    }
    url
}

pub(super) fn canvas_url_card(raw: &str, workspace: &str) -> Option<CanvasUrlCard> {
    let url = crate::clipboard::sanitize::sanitize_url(raw)?;
    if url.chars().any(char::is_whitespace) {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let path = rest.split('#').next()?;
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let parts = path.trim_end_matches('/').split('/').collect::<Vec<_>>();
    if let [host, "workspace", room, doc] = parts.as_slice()
        && !host.is_empty()
        && (scheme == "affine" || host.eq_ignore_ascii_case("app.affine.pro"))
        && decode_component(room).as_deref() == Some(workspace)
        && !doc.is_empty()
        && let Some(page_id) = decode_component(doc)
        && let Some(params) = reference_params(query)
    {
        return Some(CanvasUrlCard {
            block: BlockSpec::EmbedLinkedDoc {
                page_id,
                style: "horizontal".into(),
                caption: String::new(),
            },
            params,
        });
    }
    (matches!(scheme.as_str(), "https" | "http") && !parts.first()?.is_empty()).then_some(
        CanvasUrlCard {
            block: BlockSpec::Bookmark {
                url,
                title: None,
                description: None,
            },
            params: Map::new(),
        },
    )
}

impl PlaygroundView {
    pub(super) fn paste_canvas_url(
        &mut self,
        card: CanvasUrlCard,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (_, size) = self.canvas_rect(window);
        let (x, y) = self.edgeless.camera.viewport_center_world(size);
        let Some((w, h)) = crate::block_flow::embed_card_size("horizontal") else {
            return false;
        };
        let id = self.fresh_block_id();
        let now = self.now_ms(cx) as u64;
        let Some(index) = self
            .snapshot
            .as_deref()
            .and_then(|s| super::next_spatial_index(s).ok())
        else {
            return false;
        };
        let commit = self.page_mut().ok().and_then(|page| {
            page.structural_edit(now, |page| {
                let surface = page.ensure_surface_block(now)?;
                page.add_block(&id, card.block, Some(&surface), None, now)?;
                if !card.params.is_empty() {
                    let params = blocksuite_playground_doc::schema::json_to_session_value(
                        &Value::Object(card.params),
                    );
                    page.set_block_prop(&id, "prop:params", params, now)?;
                }
                page.set_block_xywh(
                    &id,
                    [
                        (x - w / 2.0).into(),
                        (y - h / 2.0).into(),
                        w.into(),
                        h.into(),
                    ],
                    now,
                )?;
                page.set_block_index(&id, &index, now)?;
                Ok(())
            })
            .ok()
            .flatten()
        });
        if let Some(commit) = commit {
            self.did_edgeless_doc_commit(commit, cx);
            self.edgeless_set_selection([id], cx);
            return true;
        }
        false
    }
}
