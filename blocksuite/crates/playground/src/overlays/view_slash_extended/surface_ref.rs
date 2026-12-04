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

/// What a new frame or mind map is placed among: the surface block, the bounds of every
/// canvas element and edgeless block, the number of frames, and the largest canvas and
/// presentation indices.
#[derive(Default)]
struct CanvasPlacement {
    surface_id: Option<String>,
    bounds: Vec<[f64; 4]>,
    frame_count: usize,
    max_index: Option<String>,
    max_presentation_index: Option<String>,
}

impl CanvasPlacement {
    fn read(root: &BlockNode) -> Self {
        let mut placement = Self::default();
        for child in &root.children {
            placement.record_block(child);
            if let BlockContent::Surface { elements, .. } = &child.content {
                placement.surface_id = Some(child.id.clone());
                for element in elements {
                    placement.record_index(&element.index);
                    if !element.hidden {
                        placement.record_xywh(element.props.get("xywh").and_then(|v| v.as_str()));
                    }
                }
                for block in &child.children {
                    placement.record_block(block);
                    placement.frame_count += usize::from(block.flavour == "affine:frame");
                    if let Some(pres) = block
                        .props
                        .get("prop:presentationIndex")
                        .and_then(|v| v.as_str())
                        && placement
                            .max_presentation_index
                            .as_deref()
                            .is_none_or(|p| pres > p)
                    {
                        placement.max_presentation_index = Some(pres.to_string());
                    }
                }
            }
        }
        placement
    }

    fn record_block(&mut self, block: &BlockNode) {
        self.record_xywh(block.props.get("prop:xywh").and_then(|v| v.as_str()));
        if let Some(index) = block.props.get("prop:index").and_then(|v| v.as_str()) {
            self.record_index(index);
        }
    }

    fn record_xywh(&mut self, raw: Option<&str>) {
        if let Some(Ok(bound)) = raw.map(serde_json::from_str::<[f64; 4]>)
            && bound.iter().all(|v| v.is_finite())
        {
            self.bounds.push(bound);
        }
    }

    fn record_index(&mut self, index: &str) {
        if blocksuite_playground_doc::fractional_index::validate_order_key(index).is_ok()
            && self.max_index.as_deref().is_none_or(|p| index > p)
        {
            self.max_index = Some(index.to_string());
        }
    }

    /// `findSpace` of the `0.27.5` surface-ref Slash menu: while `bound` intersects canvas
    /// content (the open-interval test of `GridManager::search`), move it to `padding`
    /// past the right edge of the rightmost content it intersects.
    fn find_space(&self, mut bound: [f64; 4], padding: f64) -> [f64; 4] {
        let intersects = |[x, y, w, h]: &[f64; 4], [bx, by, bw, bh]: &[f64; 4]| {
            *x < bx + bw && x + w > *bx && *y < by + bh && y + h > *by
        };
        while let Some(right) = self
            .bounds
            .iter()
            .filter(|content| intersects(content, &bound))
            .map(|[x, _, w, _]| x + w)
            .reduce(f64::max)
        {
            bound[0] = right + padding;
        }
        bound
    }
}

/// A canvas target that the command makes before it references it.
#[derive(Clone)]
enum NewTarget {
    Frame {
        title: String,
        xywh: String,
        index: String,
        presentation_index: String,
    },
    MindMap {
        /// The `findSpace` bound of the mind map.
        bound: [f64; 4],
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
                title,
                xywh,
                index,
                presentation_index,
            } => {
                page.add_block(
                    target_id,
                    BlockSpec::Frame {
                        title: title.clone(),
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
                bound: [x, y, _, h],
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
                // The root and the three child nodes of the `0.27.5` `Mind Map` Slash item.
                let center_y = y + h / 2.0;
                let child_x = x + 145.0 + 300.0;
                let child_y = |i: f64| center_y - 35.0 / 2.0 + (i - 1.0) * 50.0;
                let [root_id, c1_id, c2_id, c3_id] = node_ids;
                for (id, xywh, label, seed) in [
                    (
                        root_id,
                        [*x, center_y - 50.0 / 2.0, 145.0, 50.0],
                        "Mind Map",
                        11,
                    ),
                    (c1_id, [child_x, child_y(0.0), 80.0, 35.0], "Text", 13),
                    (c2_id, [child_x, child_y(1.0), 80.0, 35.0], "Text", 17),
                    (c3_id, [child_x, child_y(2.0), 80.0, 35.0], "Text", 19),
                ] {
                    let [x, y, w, h] = xywh;
                    let xywh = format!("[{x},{y},{w},{h}]");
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
        let placement = CanvasPlacement::read(root);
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
        let (surface_id, create_surface) = match placement.surface_id.clone() {
            Some(id) => (id, false),
            None if existing.is_none() => (self.fresh_block_id(), true),
            None => (String::new(), false),
        };
        let new_target = match at.command {
            SlashCommand::EdgelessFrame => {
                let [x, y, w, h] = placement.find_space([0.0, 0.0, 1600.0, 900.0], 20.0);
                Some(NewTarget::Frame {
                    // `EdgelessFrameManager::_addFrameBlock`.
                    title: format!("Frame {}", placement.frame_count + 1),
                    xywh: format!("[{x},{y},{w},{h}]"),
                    index: key(placement.max_index.as_deref())?,
                    presentation_index: key(placement.max_presentation_index.as_deref())?,
                })
            }
            SlashCommand::EdgelessMindMap => Some(NewTarget::MindMap {
                bound: placement.find_space([0.0, 0.0, 200.0, 200.0], 150.0),
                last_index: placement.max_index.clone(),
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

#[cfg(test)]
mod tests {
    use super::CanvasPlacement;

    #[test]
    fn find_space_moves_past_intersecting_content_only() {
        let frame = [0.0, 0.0, 1600.0, 900.0];
        for (content, padding, expected_x) in [
            (vec![], 20.0, 0.0),
            // Content below, left of, or touching the bound does not intersect it.
            (vec![[0.0, 1500.0, 400.0, 300.0]], 20.0, 0.0),
            (vec![[-2000.0, 0.0, 400.0, 300.0]], 20.0, 0.0),
            (vec![[1600.0, 0.0, 400.0, 300.0]], 20.0, 0.0),
            (vec![[0.0, 900.0, 400.0, 300.0]], 20.0, 0.0),
            (vec![[100.0, 100.0, 400.0, 300.0]], 20.0, 520.0),
            // The rightmost intersecting content wins, and the search repeats.
            (
                vec![[100.0, 100.0, 400.0, 300.0], [300.0, 0.0, 100.0, 100.0]],
                20.0,
                520.0,
            ),
            (
                vec![[100.0, 100.0, 400.0, 300.0], [1000.0, 800.0, 1000.0, 50.0]],
                20.0,
                2020.0,
            ),
            (vec![[100.0, 100.0, 400.0, 300.0]], 150.0, 650.0),
        ] {
            let placement = CanvasPlacement {
                bounds: content.clone(),
                ..CanvasPlacement::default()
            };
            assert_eq!(
                placement.find_space(frame, padding),
                [expected_x, 0.0, 1600.0, 900.0],
                "{content:?} padding {padding}"
            );
        }
    }
}
