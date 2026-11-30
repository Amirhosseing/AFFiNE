//! WebAssembly `#[wasm_bindgen]` CRDT exports served directly from the main `playground`
//! bundle, eliminating any redundant standalone `crdt-codec.wasm`.

use std::collections::BTreeSet;

use blocksuite_playground_doc::{
    client_id_from_seed, crdt_v1,
    read::{BlockContent, BlockNode, NoteDisplayMode},
    schema::{BlockSpec, ParagraphType},
    session::PageDocSession,
    validate_client_id,
};
use serde::Serialize;
use wasm_bindgen::{JsCast, prelude::*};

fn collect_byte_frames(frames: &js_sys::Array) -> Result<Vec<Vec<u8>>, JsValue> {
    let len = frames.length();
    let mut out = Vec::with_capacity(len as usize);
    for idx in 0..len {
        let item = frames.get(idx);
        let view = item.dyn_into::<js_sys::Uint8Array>().map_err(|_| {
            JsValue::from_str(&format!("CRDT frame at index {idx} must be a Uint8Array"))
        })?;
        out.push(view.to_vec());
    }
    Ok(out)
}

/// Merge an array of Yjs v1 binary `Uint8Array` updates into a single `Uint8Array`.
#[wasm_bindgen]
pub fn merge_updates_v1(frames: js_sys::Array) -> Result<js_sys::Uint8Array, JsValue> {
    let owned = collect_byte_frames(&frames)?;
    let slices: Vec<&[u8]> = owned.iter().map(Vec::as_slice).collect();
    let merged = crdt_v1::merge_crdt_updates_v1(&slices)
        .map_err(|err| JsValue::from_str(&err.to_string()))?;
    Ok(js_sys::Uint8Array::from(merged.as_slice()))
}

/// Extract sorted, deduplicated live `meta.pages -> spaces` subdoc GUIDs from an array of
/// Yjs v1 root document `Uint8Array` updates.
#[wasm_bindgen]
pub fn extract_subdoc_ids(frames: js_sys::Array) -> Result<js_sys::Array, JsValue> {
    let owned = collect_byte_frames(&frames)?;
    let slices: Vec<&[u8]> = owned.iter().map(Vec::as_slice).collect();
    let guids = crdt_v1::extract_subdoc_guids_from_root_updates(&slices)
        .map_err(|err| JsValue::from_str(&err.to_string()))?;
    let out = js_sys::Array::new_with_length(guids.len() as u32);
    for (idx, guid) in guids.into_iter().enumerate() {
        out.set(idx as u32, JsValue::from_str(&guid));
    }
    Ok(out)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SnapshotBlockDto {
    id: String,
    flavour: String,
    text: String,
    depth: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LocalDocSnapshotDto {
    doc_id: String,
    title: String,
    paragraphs: Vec<String>,
    blocks: Vec<SnapshotBlockDto>,
}

fn is_visible_page_note(node: &BlockNode) -> bool {
    matches!(
        &node.content,
        BlockContent::Note {
            display_mode,
            hidden,
            ..
        } if !*hidden && *display_mode != NoteDisplayMode::EdgelessOnly
    )
}

fn node_plain_text(node: &BlockNode) -> Option<&str> {
    match &node.content {
        BlockContent::Paragraph { text, .. }
        | BlockContent::List { text, .. }
        | BlockContent::Callout { text, .. } => Some(text.plain.as_str()),
        BlockContent::Code { text, .. } => Some(text.as_str()),
        _ => None,
    }
}

fn collect_note_children(
    node: &BlockNode,
    depth: usize,
    visited: &mut BTreeSet<String>,
    paragraphs: &mut Vec<String>,
    blocks: &mut Vec<SnapshotBlockDto>,
) {
    for child in &node.children {
        if !visited.insert(child.id.clone()) {
            continue;
        }
        if let Some(text) = node_plain_text(child) {
            paragraphs.push(text.to_string());
            blocks.push(SnapshotBlockDto {
                id: child.id.clone(),
                flavour: child.flavour.clone(),
                text: text.to_string(),
                depth,
            });
        }
        collect_note_children(child, depth + 1, visited, paragraphs, blocks);
    }
}

fn collect_all_block_ids(node: &BlockNode, ids: &mut BTreeSet<String>) {
    ids.insert(node.id.clone());
    for child in &node.children {
        collect_all_block_ids(child, ids);
    }
}

/// Live WebAssembly BlockSuite document session backed by `PageDocSession` (`y-octo`).
/// Hydrates Yjs V1 frames from IndexedDB, produces typed `PageSnapshot` views for canvas
/// rendering, and emits incremental Yjs V1 deltas for local edits.
#[wasm_bindgen]
pub struct WasmLocalDocSession {
    doc_id: String,
    session: PageDocSession,
    edit_seq: u64,
}

#[wasm_bindgen]
impl WasmLocalDocSession {
    #[wasm_bindgen(constructor)]
    pub fn new(doc_id: String, client_id: f64) -> Result<WasmLocalDocSession, JsValue> {
        let resolved_client = if client_id.is_finite() && client_id >= 1.0 {
            validate_client_id(client_id as u64)
                .unwrap_or_else(|_| client_id_from_seed(client_id.to_bits()))
        } else {
            client_id_from_seed(1)
        };
        let session = PageDocSession::new(doc_id.clone(), resolved_client)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        Ok(Self {
            doc_id,
            session,
            edit_seq: 0,
        })
    }

    pub fn apply_update_v1(&mut self, bytes: &[u8]) -> Result<(), JsValue> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.session
            .apply_remote_update_v1(bytes)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        Ok(())
    }

    pub fn read_snapshot_json(&self) -> Result<String, JsValue> {
        let snapshot = self
            .session
            .read_page_snapshot()
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        let mut title = String::new();
        let mut paragraphs = Vec::new();
        let mut blocks = Vec::new();
        let mut visited = BTreeSet::new();

        let mut page_roots: Vec<&BlockNode> = Vec::new();
        if let Some(root) = snapshot.root.as_ref() {
            page_roots.push(root);
        }
        for node in &snapshot.detached {
            if matches!(node.content, BlockContent::Page { .. }) {
                page_roots.push(node);
            }
        }
        for page in page_roots {
            if title.is_empty()
                && let BlockContent::Page { title: page_title } = &page.content
            {
                title = page_title.plain.clone();
            }
            for child in &page.children {
                if is_visible_page_note(child) && visited.insert(child.id.clone()) {
                    collect_note_children(child, 0, &mut visited, &mut paragraphs, &mut blocks);
                }
            }
        }

        serde_json::to_string(&LocalDocSnapshotDto {
            doc_id: self.doc_id.clone(),
            title,
            paragraphs,
            blocks,
        })
        .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn append_paragraph(
        &mut self,
        text: String,
        now_ms: f64,
    ) -> Result<js_sys::Uint8Array, JsValue> {
        let ts = if now_ms.is_finite() && now_ms > 0.0 {
            now_ms as u64
        } else {
            1
        };
        let prev_sv = self
            .session
            .encode_state_vector_v1()
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        let snapshot = self
            .session
            .read_page_snapshot()
            .map_err(|err| JsValue::from_str(&err.to_string()))?;

        let mut existing_ids = BTreeSet::new();
        if let Some(root) = snapshot.root.as_ref() {
            collect_all_block_ids(root, &mut existing_ids);
        }
        for node in &snapshot.detached {
            collect_all_block_ids(node, &mut existing_ids);
        }

        let mut target_note_id: Option<String> = None;
        if let Some(root) = snapshot.root.as_ref() {
            for child in &root.children {
                if is_visible_page_note(child) {
                    target_note_id = Some(child.id.clone());
                }
            }
        }

        let Some(note_id) = target_note_id else {
            return Err(JsValue::from_str(&format!(
                "Document '{}' has no initialized page note block",
                self.doc_id
            )));
        };

        self.edit_seq += 1;
        let mut para_id = format!(
            "para-native-{}-{ts}-{}",
            self.session.client_id(),
            self.edit_seq
        );
        while existing_ids.contains(&para_id) {
            self.edit_seq += 1;
            para_id = format!(
                "para-native-{}-{ts}-{}",
                self.session.client_id(),
                self.edit_seq
            );
        }

        self.session
            .add_block(
                para_id,
                BlockSpec::Paragraph {
                    paragraph_type: ParagraphType::Text,
                    text,
                },
                Some(&note_id),
                None,
                ts,
            )
            .map_err(|err| JsValue::from_str(&err.to_string()))?;

        let delta = self
            .session
            .encode_diff_v1(&prev_sv)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        Ok(js_sys::Uint8Array::from(delta.as_slice()))
    }

    /// Initializes an empty `WasmLocalDocSession` with the canonical BlockSuite page tree
    /// (`affine:page` + `affine:surface` + `affine:note` + initial `affine:paragraph`) and
    /// returns the incremental Yjs v1 update bytes. Rejects already-initialized documents.
    pub fn initialize_page(
        &mut self,
        title: String,
        first_paragraph: String,
        now_ms: f64,
    ) -> Result<js_sys::Uint8Array, JsValue> {
        let snap = self
            .session
            .read_page_snapshot()
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        if snap.root.is_some() || !snap.detached.is_empty() {
            return Err(JsValue::from_str(
                "Document session is already initialized with existing blocks",
            ));
        }
        let prev_sv = self
            .session
            .encode_state_vector_v1()
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        let ts = if now_ms.is_finite() && now_ms > 0.0 {
            now_ms as u64
        } else {
            1
        };
        let doc_id = self.doc_id.clone();
        let page_id = format!("page:{doc_id}");
        let surface_id = format!("surface:{doc_id}");
        let note_id = format!("note:{doc_id}");
        let para_id = format!("para:{doc_id}:0");
        self.session
            .add_block(page_id.clone(), BlockSpec::Page { title }, None, None, ts)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        self.session
            .add_block(surface_id, BlockSpec::Surface, Some(&page_id), None, ts)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        self.session
            .add_block(
                note_id.clone(),
                BlockSpec::Note { xywh: None },
                Some(&page_id),
                None,
                ts,
            )
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        self.session
            .add_block(
                para_id,
                BlockSpec::Paragraph {
                    paragraph_type: ParagraphType::Text,
                    text: first_paragraph,
                },
                Some(&note_id),
                None,
                ts,
            )
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        let delta = self
            .session
            .encode_diff_v1(&prev_sv)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        Ok(js_sys::Uint8Array::from(delta.as_slice()))
    }
}
