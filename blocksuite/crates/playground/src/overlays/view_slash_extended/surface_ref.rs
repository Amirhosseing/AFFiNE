//! `Edgeless Element` Slash commands: `Frame` and `Mind Map` make a new canvas target, and
//! `Frame: <title>` / `Group: <title>` reuse an existing one; each inserts an
//! `affine:surface-ref` block after the command's block (`0.27.5` `surface-ref`
//! `slash-menu.ts`, `insertSurfaceRefBlockCommand` with `removeEmptyLine`).

use blocksuite_playground_doc::{
    DocError, DocResult,
    fractional_index::generate_key_between,
    read::{BlockContent, BlockNode, PageSnapshot},
    schema::{BlockSpec, ListType, MindmapNodeSpec, SurfaceElementSpec},
    session::PageDocSession,
};
use ui::{Context, Window};

use crate::PlaygroundView;

use super::{SlashCommand, slash_surface_refs};

/// Where a surface-ref Slash command runs.
pub(super) struct SurfaceRefSlash<'a> {
    pub(super) command: SlashCommand,
    pub(super) block_id: &'a str,
    pub(super) parent_id: &'a str,
    pub(super) slot: usize,
    /// The typed `/filter` to remove, as `(offset, length)`.
    pub(super) strip: Option<(u64, u64)>,
    /// Whether the block has no text left once `strip` is removed.
    pub(super) remaining_empty: bool,
}

/// The surface block, the right edge of the canvas content, and the largest canvas and
/// presentation indices, for placing a new frame or mind map to the right of everything.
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

/// A canvas target that the command makes before it references it.
#[derive(Clone)]
enum NewTarget {
    Frame {
        xywh: String,
        index: String,
        presentation_index: String,
    },
    MindMap {
        origin_x: f64,
        last_index: Option<String>,
        /// The root shape and the three branch shapes.
        node_ids: [String; 4],
    },
}

impl NewTarget {
    fn write(
        &self,
        page: &mut PageDocSession,
        surface_id: &str,
        target_id: &str,
        now: u64,
    ) -> DocResult {
        match self {
            Self::Frame {
                xywh,
                index,
                presentation_index,
            } => {
                page.add_block(
                    target_id,
                    BlockSpec::Frame {
                        title: "Frame".to_string(),
                        xywh: Some(xywh.clone()),
                        presentation_index: Some(presentation_index.clone()),
                    },
                    Some(surface_id),
                    None,
                    now,
                )?;
                page.set_block_index(target_id, index, now)?;
            }
            Self::MindMap {
                origin_x,
                last_index,
                node_ids,
            } => {
                let mut last_index = last_index.clone();
                let mut next_index = || -> DocResult<String> {
                    let key = generate_key_between(last_index.as_deref(), None)
                        .map_err(DocError::InvalidState)?;
                    last_index = Some(key.clone());
                    Ok(key)
                };
                let branch_x = origin_x + 240.0;
                let [root_id, c1_id, c2_id, c3_id] = node_ids;
                for (id, xywh, label, seed) in [
                    (root_id, format!("[{origin_x},0,148,52]"), "Mind Map", 11),
                    (c1_id, format!("[{branch_x},-80,132,44]"), "Branch 1", 13),
                    (c2_id, format!("[{branch_x},4,132,44]"), "Branch 2", 17),
                    (c3_id, format!("[{branch_x},88,132,44]"), "Branch 3", 19),
                ] {
                    let index = next_index()?;
                    page.add_surface_element(
                        surface_id,
                        id,
                        &index,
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
                let k0 = generate_key_between(None, None).map_err(DocError::InvalidState)?;
                let k1 = generate_key_between(Some(&k0), None).map_err(DocError::InvalidState)?;
                let k2 = generate_key_between(Some(&k1), None).map_err(DocError::InvalidState)?;
                let node = |id: &String, index: String, parent: Option<&String>| {
                    (
                        id.clone(),
                        MindmapNodeSpec {
                            index,
                            parent: parent.cloned(),
                            collapsed: false,
                        },
                    )
                };
                let index = next_index()?;
                page.add_surface_element(
                    surface_id,
                    target_id,
                    &index,
                    SurfaceElementSpec::Mindmap {
                        seed: 23,
                        layout_type: 0,
                        style: 1,
                        children: vec![
                            node(root_id, k0.clone(), None),
                            node(c1_id, k0, Some(root_id)),
                            node(c2_id, k1, Some(root_id)),
                            node(c3_id, k2, Some(root_id)),
                        ],
                    },
                    now,
                )?;
            }
        }
        Ok(())
    }
}

impl PlaygroundView {
    /// Insert the `affine:surface-ref` block of a surface-ref Slash command as one undo step:
    /// remove the typed `/filter`, make the new frame or mind map (and the surface block when
    /// the document has none), insert the reference after the block, and remove the block
    /// when it has no text left. The reference then becomes the only block selection.
    pub(super) fn insert_surface_ref_slash(
        &mut self,
        at: SurfaceRefSlash<'_>,
        snapshot: &PageSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DocResult {
        let root = snapshot
            .root
            .as_ref()
            .ok_or_else(|| DocError::InvalidState("missing root".into()))?;
        let (surface, max_right, max_index, max_pres) = edgeless_canvas_placement(root);
        let origin_x = max_right.map_or(0.0, |r| (r + 100.0).round());
        let key =
            |key: Option<&str>| generate_key_between(key, None).map_err(DocError::InvalidState);
        let ref_block_id = self.fresh_block_id();
        let existing = match at.command {
            SlashCommand::SurfaceRef(_) => {
                let Some(target) = slash_surface_refs(snapshot)
                    .into_iter()
                    .find(|target| target.command() == at.command)
                else {
                    return Ok(());
                };
                Some(target)
            }
            SlashCommand::EdgelessFrame | SlashCommand::EdgelessMindMap => None,
            _ => return Ok(()),
        };
        let (reference, ref_flavour) = match &existing {
            Some(target) => (target.reference.clone(), target.ref_flavour),
            None if at.command == SlashCommand::EdgelessFrame => {
                (self.fresh_block_id(), "affine:frame")
            }
            None => (self.fresh_block_id(), "mindmap"),
        };
        let (surface_id, create_surface) = match surface {
            Some(id) => (id, false),
            None if existing.is_none() => (self.fresh_block_id(), true),
            None => (String::new(), false),
        };
        let new_target = match at.command {
            SlashCommand::EdgelessFrame => Some(NewTarget::Frame {
                xywh: format!("[{origin_x},0,1600,900]"),
                index: key(max_index.as_deref())?,
                presentation_index: key(max_pres.as_deref())?,
            }),
            SlashCommand::EdgelessMindMap => Some(NewTarget::MindMap {
                origin_x,
                last_index: max_index,
                node_ids: [
                    self.fresh_block_id(),
                    self.fresh_block_id(),
                    self.fresh_block_id(),
                    self.fresh_block_id(),
                ],
            }),
            _ => None,
        };
        let root_id = root.id.as_str();
        let removes_numbered = at.remaining_empty
            && matches!(
                snapshot.block(at.block_id).map(|node| &node.content),
                Some(BlockContent::List {
                    kind: ListType::Numbered,
                    ..
                })
            );
        let before = self.selection_snapshot();
        let now = self.now_ms(cx) as u64;
        let page = self.page_mut()?;
        let commit = page.structural_edit(now, |page| {
            if let Some((slash, len)) = at.strip {
                page.remove_text(at.block_id, "prop:text", slash, len, now)?;
            }
            if create_surface {
                page.add_block(&surface_id, BlockSpec::Surface, Some(root_id), Some(0), now)?;
            }
            if let Some(target) = &new_target {
                target.write(page, &surface_id, &reference, now)?;
            }
            page.add_block(
                &ref_block_id,
                BlockSpec::SurfaceRef {
                    reference: reference.clone(),
                    ref_flavour: ref_flavour.to_string(),
                    caption: String::new(),
                },
                Some(at.parent_id),
                Some(at.slot as u64 + 1),
                now,
            )?;
            if at.remaining_empty {
                page.delete_block_subtree(at.parent_id, at.block_id, now)?;
                // A numbered run after the reference starts again at 1.
                if removes_numbered {
                    page.correct_numbered_order_from(at.parent_id, at.slot + 1, 1)?;
                }
            }
            Ok(())
        })?;
        if commit.is_some()
            && let Some(before) = before
        {
            page.set_undo_selection_snapshot(before)?;
        }
        let inserted = commit.is_some();
        self.did_edit(commit, None, window, cx);
        // `insertSurfaceRefAndSelect`: the new reference becomes the only block selection.
        if inserted {
            self.set_block_selection(vec![ref_block_id], false, window, cx);
        }
        Ok(())
    }
}
