//! Mindmap node interactions and toolbar commands.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use blocksuite_editor::surface::{WorldBounds, compute_mindmap_layout};
use blocksuite_playground_doc::{
    read::{
        BlockContent, MindmapLayoutType, MindmapNodeDetail, MindmapStyle, PageSnapshot,
        SurfaceElement, SurfaceElementKind, SurfaceMindmap, SurfaceShape,
    },
    schema::{MindmapNodeSpec, SurfaceElementSpec},
    session::PageDocSession,
};
use ui::Context;
use y_octo::{Any, SessionValue};

use crate::{MindmapDrag, PlaygroundView};

use super::{next_index_after, next_spatial_index};

const MINDMAP_DEFAULT_NODE_W: f64 = 140.0;
const MINDMAP_DEFAULT_NODE_H: f64 = 52.0;
const MINDMAP_MIN_NODE_W: f64 = 120.0;
const MINDMAP_MIN_NODE_H: f64 = 48.0;
const MINDMAP_AUTO_MAX_W: f64 = 320.0;

struct FoundMindmap<'a> {
    surface_id: &'a str,
    mindmap_id: &'a str,
    mindmap_locked: bool,
    mindmap: &'a SurfaceMindmap,
    node_rects: BTreeMap<String, [f64; 4]>,
    node_min_sizes: BTreeMap<String, (f64, f64)>,
}

#[derive(Default)]
pub(super) struct MindmapDeletePlan {
    /// Additional `(surface_id, element_id)` surface elements to delete (descendant shapes, or the
    /// entire `mindmap` + all its shapes when the root node is deleted).
    pub extra_surface_elements: Vec<(String, String)>,
    /// Selected surface element ids whose MindMap subtree deletion was refused because a
    /// cascading descendant is locked.
    pub refused_surface_elements: BTreeSet<String>,
    /// Incremental `(surface_id, mindmap_id, removed_node_ids)` removals on surviving `children` `Y.Map`s.
    pub mindmap_removals: Vec<(String, String, Vec<String>)>,
    /// Post-delete `(surface_id, node_id, xywh)` relayout updates for surviving MindMap nodes.
    pub relayout_xywh: Vec<(String, String, [f64; 4])>,
}

fn subtree_ids(
    mm: &SurfaceMindmap,
    mut nodes: BTreeSet<String>,
    can_visit: impl Fn(&str) -> bool,
) -> BTreeSet<String> {
    let mut by_parent = BTreeMap::<&str, Vec<&str>>::new();
    for (id, detail) in &mm.nodes {
        if let Some(parent) = detail.parent.as_deref().filter(|_| can_visit(id)) {
            by_parent.entry(parent).or_default().push(id);
        }
    }
    let mut pending: Vec<_> = nodes.iter().cloned().collect();
    while let Some(id) = pending.pop() {
        for &child in by_parent.get(id.as_str()).into_iter().flatten() {
            if nodes.insert(child.to_owned()) {
                pending.push(child.to_owned());
            }
        }
    }
    nodes
}

pub(super) fn page_group_parents(snapshot: &PageSnapshot) -> HashMap<&str, &SurfaceElement> {
    let mut group_parents = HashMap::new();
    for node in snapshot.root.iter().flat_map(|root| &root.children) {
        let BlockContent::Surface { elements, .. } = &node.content else {
            continue;
        };
        for group in elements {
            if let SurfaceElementKind::Group { children, .. } = &group.kind {
                group_parents.extend(children.iter().map(|id| (id.as_str(), group)));
            }
        }
    }
    group_parents
}

pub(super) fn eligible_mindmap_drag_nodes<'a>(
    snapshot: &'a PageSnapshot,
    group_parents: &HashMap<&str, &SurfaceElement>,
    drag: &MindmapDrag,
) -> Option<BTreeSet<&'a str>> {
    let surface = super::find_block(snapshot, &drag.surface_id)?;
    let BlockContent::Surface { elements, .. } = &surface.content else {
        return None;
    };
    let has_locked_ancestor_group = |id: &str| {
        let mut visited = BTreeSet::new();
        let mut parent = group_parents.get(id);
        while let Some(group) = parent.filter(|g| visited.insert(g.id.as_str())) {
            if group.locked_by_self {
                return true;
            }
            parent = group_parents.get(group.id.as_str());
        }
        false
    };
    let map = elements.iter().find(|el| el.id == drag.mindmap_id)?;
    if map.locked_by_self || has_locked_ancestor_group(&map.id) {
        return None;
    }
    let SurfaceElementKind::Mindmap(mindmap) = &map.kind else {
        return None;
    };
    let mut unlocked: BTreeSet<_> = elements
        .iter()
        .filter(|el| {
            matches!(el.kind, SurfaceElementKind::Shape(_))
                && mindmap.nodes.contains_key(&el.id)
                && !el.locked_by_self
                && !has_locked_ancestor_group(&el.id)
        })
        .map(|el| el.id.as_str())
        .collect();
    let roots = drag
        .roots
        .iter()
        .filter(|id| unlocked.contains(id.as_str()))
        .cloned()
        .collect();
    let moving = subtree_ids(mindmap, roots, |id| unlocked.contains(id));
    unlocked.retain(|id| {
        !moving.is_empty()
            && drag
                .members
                .get(*id)
                .is_some_and(|was_moving| !was_moving || moving.contains(*id))
    });
    Some(unlocked)
}

fn detail_to_spec(d: &MindmapNodeDetail) -> MindmapNodeSpec {
    MindmapNodeSpec {
        index: d.index.clone(),
        parent: d.parent.clone(),
        collapsed: d.collapsed,
    }
}

/// Compute minimum `(width, height)` for a MindMap node so single-line or wrapped labels
/// retain full vertical and horizontal padding without bottom clipping.
fn mindmap_node_min_size(shape: &SurfaceShape) -> (f64, f64) {
    let [py, px] = shape.padding;
    let font_size = shape.font_size.max(12.0);
    let line_h = (font_size * 1.4).ceil();
    let plain = shape.text.plain.trim();
    if plain.is_empty() {
        return (
            MINDMAP_MIN_NODE_W,
            (line_h + 2.0 * py + 4.0).max(MINDMAP_MIN_NODE_H),
        );
    }
    let measure_line = |line: &str| -> f64 {
        line.chars()
            .map(|c| {
                if c.is_ascii() {
                    font_size * 0.65
                } else {
                    font_size * 1.05
                }
            })
            .sum()
    };
    let max_line_w = plain.lines().map(measure_line).fold(0.0_f64, f64::max);
    let target_w = (max_line_w + 2.0 * px + 12.0)
        .clamp(MINDMAP_MIN_NODE_W, MINDMAP_AUTO_MAX_W)
        .max(shape.xywh[2]);
    let inner_w = (target_w - 2.0 * px).max(font_size);
    let wrapped_lines: usize = plain
        .lines()
        .map(|line| {
            let lw = measure_line(line);
            (lw / inner_w).ceil().max(1.0) as usize
        })
        .sum::<usize>()
        .max(1);
    let target_h = (wrapped_lines as f64 * line_h + 2.0 * py + 4.0).max(MINDMAP_MIN_NODE_H);
    (target_w, target_h)
}

fn collect_mindmap_geometry(
    elements: &[SurfaceElement],
    mm: &SurfaceMindmap,
) -> (BTreeMap<String, [f64; 4]>, BTreeMap<String, (f64, f64)>) {
    let mut node_rects = BTreeMap::new();
    let mut node_min_sizes = BTreeMap::new();
    for other in elements {
        if mm.nodes.contains_key(&other.id)
            && let SurfaceElementKind::Shape(s) = &other.kind
        {
            node_rects.insert(other.id.clone(), s.xywh);
            node_min_sizes.insert(other.id.clone(), mindmap_node_min_size(s));
        }
    }
    (node_rects, node_min_sizes)
}

/// Preserve the visible layout when node origins still coincide on the wire.
fn initial_drag_layout(
    elements: &[SurfaceElement],
    mm: &SurfaceMindmap,
    visible: &HashMap<&str, super::WorldRect>,
) -> BTreeMap<String, super::WorldRect> {
    let raw: BTreeMap<_, _> = elements
        .iter()
        .filter(|el| mm.nodes.contains_key(&el.id))
        .filter_map(|el| {
            let SurfaceElementKind::Shape(shape) = &el.kind else {
                return None;
            };
            let bounds = WorldBounds {
                xywh: shape.xywh,
                rotate: el.rotate,
            };
            Some((el.id.clone(), bounds))
        })
        .collect();
    if !blocksuite_editor::surface::mindmap::needs_auto_layout(mm, &raw) {
        return BTreeMap::new();
    }
    let mut expanded = mm.clone();
    for node in expanded.nodes.values_mut() {
        node.collapsed = false;
    }
    let layout = compute_mindmap_layout(&expanded, &raw);
    let mut rects = BTreeMap::new();
    for (id, b) in &layout {
        let [mut x, mut y, w, h] = b.xywh.map(|v| v as f32);
        let mut ancestor = Some(id.as_str());
        for _ in 0..mm.nodes.len() {
            let Some(parent) = ancestor else { break };
            if let (Some(rect), Some(base)) = (visible.get(parent), layout.get(parent)) {
                x += rect.x - base.xywh[0] as f32;
                y += rect.y - base.xywh[1] as f32;
                break;
            }
            ancestor = mm.nodes.get(parent).and_then(|n| n.parent.as_deref());
        }
        rects.insert(id.clone(), super::WorldRect::new(x, y, w, h));
    }
    rects
}

fn find_mindmap_containing<'a>(
    snapshot: &'a PageSnapshot,
    node_id: &str,
) -> Option<FoundMindmap<'a>> {
    for node in snapshot.root.as_ref()?.walk() {
        let BlockContent::Surface { elements, .. } = &node.content else {
            continue;
        };
        for el in elements {
            let SurfaceElementKind::Mindmap(mm) = &el.kind else {
                continue;
            };
            if mm.nodes.contains_key(node_id) {
                let (node_rects, node_min_sizes) = collect_mindmap_geometry(elements, mm);
                return Some(FoundMindmap {
                    surface_id: node.id.as_str(),
                    mindmap_id: el.id.as_str(),
                    mindmap_locked: el.locked_by_self,
                    mindmap: mm,
                    node_rects,
                    node_min_sizes,
                });
            }
        }
    }
    None
}

fn compute_relayout_xywh(
    mm: &SurfaceMindmap,
    rects: &BTreeMap<String, [f64; 4]>,
    min_sizes: &BTreeMap<String, (f64, f64)>,
) -> Vec<(String, [f64; 4])> {
    let mut live_mm = mm.clone();
    live_mm.nodes.retain(|id, _| rects.contains_key(id));
    let initial_bounds: BTreeMap<String, WorldBounds> = live_mm
        .nodes
        .keys()
        .filter_map(|id| {
            let [x, y, w, h] = rects.get(id).copied()?;
            let (min_w, min_h) = min_sizes
                .get(id)
                .copied()
                .unwrap_or((MINDMAP_MIN_NODE_W, MINDMAP_MIN_NODE_H));
            Some((
                id.clone(),
                WorldBounds {
                    xywh: [x, y, w.max(min_w), h.max(min_h)],
                    rotate: 0.0,
                },
            ))
        })
        .collect();
    compute_mindmap_layout(&live_mm, &initial_bounds)
        .into_iter()
        .filter(|(id, _)| rects.contains_key(id))
        .map(|(id, b)| (id, b.xywh))
        .collect()
}

/// Plan subtree deletions and relayouts for unlocked items.
pub(super) fn plan_mindmap_deletes(
    snapshot: &PageSnapshot,
    deleting_surface_ids: &BTreeSet<String>,
) -> MindmapDeletePlan {
    let mut plan = MindmapDeletePlan::default();
    for node in snapshot.root.iter().flat_map(|root| root.walk()) {
        let BlockContent::Surface { elements, .. } = &node.content else {
            continue;
        };
        let locked_ids: BTreeSet<&str> = elements
            .iter()
            .filter(|e| e.locked_by_self)
            .map(|e| e.id.as_str())
            .collect();
        let existing_ids: BTreeSet<&str> = elements.iter().map(|e| e.id.as_str()).collect();
        for el in elements {
            let SurfaceElementKind::Mindmap(mm) = &el.kind else {
                continue;
            };
            let hit_nodes: BTreeSet<String> = mm
                .nodes
                .keys()
                .filter(|nid| deleting_surface_ids.contains(*nid))
                .cloned()
                .collect();
            let deleting_mm_itself = deleting_surface_ids.contains(&el.id);
            if hit_nodes.is_empty() && !deleting_mm_itself {
                continue;
            }
            if el.locked_by_self {
                plan.refused_surface_elements.extend(hit_nodes);
                continue;
            }
            let root_id = mm
                .nodes
                .iter()
                .filter(|(_, d)| {
                    d.parent
                        .as_deref()
                        .is_none_or(|p| !mm.nodes.contains_key(p))
                })
                .min_by(|(id_a, d_a), (id_b, d_b)| {
                    d_a.index.cmp(&d_b.index).then_with(|| id_a.cmp(id_b))
                })
                .map(|(id, _)| id.clone());

            let delete_entire =
                deleting_mm_itself || root_id.as_ref().is_some_and(|r| hit_nodes.contains(r));
            if delete_entire {
                if mm.nodes.keys().any(|nid| locked_ids.contains(nid.as_str())) {
                    if deleting_mm_itself {
                        plan.refused_surface_elements.insert(el.id.clone());
                    }
                    plan.refused_surface_elements.extend(hit_nodes);
                    continue;
                }
                if !deleting_mm_itself {
                    plan.extra_surface_elements
                        .push((node.id.clone(), el.id.clone()));
                }
                for nid in mm.nodes.keys() {
                    if !deleting_surface_ids.contains(nid) && existing_ids.contains(nid.as_str()) {
                        plan.extra_surface_elements
                            .push((node.id.clone(), nid.clone()));
                    }
                }
                continue;
            }

            let cascade = subtree_ids(mm, hit_nodes.clone(), |_| true);
            if cascade.iter().any(|nid| locked_ids.contains(nid.as_str())) {
                plan.refused_surface_elements.extend(hit_nodes);
                continue;
            }
            for nid in &cascade {
                if !deleting_surface_ids.contains(nid) && existing_ids.contains(nid.as_str()) {
                    plan.extra_surface_elements
                        .push((node.id.clone(), nid.clone()));
                }
            }
            plan.mindmap_removals.push((
                node.id.clone(),
                el.id.clone(),
                cascade.iter().cloned().collect(),
            ));

            let mut updated_mm = mm.clone();
            updated_mm.nodes.retain(|nid, _| !cascade.contains(nid));
            if !updated_mm.nodes.is_empty() {
                let (rects, min_sizes) = collect_mindmap_geometry(elements, &updated_mm);
                for (nid, xywh) in compute_relayout_xywh(&updated_mm, &rects, &min_sizes) {
                    plan.relayout_xywh.push((node.id.clone(), nid, xywh));
                }
            }
        }
    }
    plan
}

impl PlaygroundView {
    fn selected_unlocked_mindmap(&self) -> Option<(&str, FoundMindmap<'_>)> {
        if self.is_edgeless_write_readonly() {
            return None;
        }
        let selected = self
            .edgeless
            .authoring
            .single_selected()
            .filter(|item| !item.locked)?;
        let found = find_mindmap_containing(self.snapshot.as_deref()?, &selected.id)?;
        (!found.mindmap_locked).then_some((&selected.id, found))
    }

    pub(crate) fn edgeless_set_mindmap_layout(
        &mut self,
        layout_type: MindmapLayoutType,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((_, found)) = self.selected_unlocked_mindmap() else {
            return false;
        };
        let surface_id = found.surface_id.to_string();
        let mindmap_id = found.mindmap_id.to_string();
        let mut updated_mm = found.mindmap.clone();
        updated_mm.layout_type = layout_type;
        let relayout = compute_relayout_xywh(&updated_mm, &found.node_rects, &found.node_min_sizes);
        let now_ms = self.now_ms(cx) as u64;
        let commit = self.page_mut().ok().and_then(|page| {
            page.structural_edit(now_ms, move |page| {
                page.set_surface_element_field(
                    &surface_id,
                    &mindmap_id,
                    "layoutType",
                    SessionValue::Any(Any::Float64((layout_type as i32 as f64).into())),
                    now_ms,
                )?;
                for (nid, xywh) in &relayout {
                    page.set_surface_element_field(
                        &surface_id,
                        nid,
                        "xywh",
                        SessionValue::Any(Any::String(PageDocSession::format_xywh(*xywh))),
                        now_ms,
                    )?;
                }
                Ok(())
            })
            .map_err(|err| eprintln!("mindmap structural_edit: {err}"))
            .ok()
            .flatten()
        });
        if let Some(commit) = commit {
            self.did_edgeless_doc_commit(commit, cx);
            return true;
        }
        false
    }

    pub(crate) fn edgeless_set_mindmap_style(
        &mut self,
        style: MindmapStyle,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((_, found)) = self.selected_unlocked_mindmap() else {
            return false;
        };
        let surface_id = found.surface_id.to_string();
        let mindmap_id = found.mindmap_id.to_string();
        let now_ms = self.now_ms(cx) as u64;
        let commit = self.page_mut().ok().and_then(|page| {
            page.structural_edit(now_ms, move |page| {
                page.set_surface_element_field(
                    &surface_id,
                    &mindmap_id,
                    "style",
                    SessionValue::Any(Any::Float64((style as i32 as f64).into())),
                    now_ms,
                )?;
                Ok(())
            })
            .map_err(|err| eprintln!("mindmap structural_edit: {err}"))
            .ok()
            .flatten()
        });
        if let Some(commit) = commit {
            self.did_edgeless_doc_commit(commit, cx);
            return true;
        }
        false
    }

    pub(super) fn collect_move_initials(&mut self) -> Vec<super::DragItemInitial> {
        self.edgeless.authoring.stationary_mindmap_nodes.clear();
        self.mindmap_drags.clear();
        let mut items = self.collect_drag_initials();
        let authoring = &mut self.edgeless.authoring;
        if !authoring
            .painted_items
            .iter()
            .any(|item| item.in_mindmap && authoring.selection.contains(&item.id))
        {
            return items;
        }
        let Some(snapshot) = self.snapshot.as_deref() else {
            return items;
        };
        let mut known: BTreeSet<_> = items.iter().map(|item| item.id.clone()).collect();
        let visible: HashMap<_, _> = authoring
            .painted_items
            .iter()
            .rev()
            .map(|i| (i.id.as_str(), i.rect))
            .collect();
        for node in snapshot.root.iter().flat_map(|root| root.walk()) {
            let BlockContent::Surface { elements, .. } = &node.content else {
                continue;
            };
            for el in elements {
                let SurfaceElementKind::Mindmap(mm) = &el.kind else {
                    continue;
                };
                let roots = mm
                    .nodes
                    .keys()
                    .filter(|id| known.contains(*id))
                    .cloned()
                    .collect::<BTreeSet<_>>();
                if roots.is_empty() {
                    continue;
                }
                let moving = subtree_ids(mm, roots.clone(), |_| true);
                if el.locked_by_self
                    || elements
                        .iter()
                        .any(|n| moving.contains(&n.id) && n.locked_by_self)
                {
                    items.retain(|n| !moving.contains(&n.id));
                    continue;
                }
                let layout = initial_drag_layout(elements, mm, &visible);
                for el in elements {
                    if !moving.contains(&el.id)
                        && let Some(rect) = layout.get(&el.id)
                    {
                        authoring.stationary_mindmap_nodes.push((
                            node.id.clone(),
                            el.id.clone(),
                            *rect,
                            el.props.get("xywh").cloned(),
                        ));
                    }
                }
                for child in elements.iter().filter(|n| moving.contains(&n.id)) {
                    let SurfaceElementKind::Shape(shape) = &child.kind else {
                        continue;
                    };
                    if !known.insert(child.id.clone()) {
                        continue;
                    }
                    let [x, y, w, h] = shape.xywh.map(|v| v as f32);
                    let rect = visible
                        .get(child.id.as_str())
                        .copied()
                        .or_else(|| layout.get(&child.id).copied())
                        .unwrap_or(super::WorldRect::new(x, y, w, h));
                    items.push(super::DragItemInitial {
                        id: child.id.clone(),
                        kind: super::SpatialItemKind::Shape,
                        surface_id: Some(node.id.clone()),
                        rect,
                        rotate_deg: child.rotate as f32,
                        points: None,
                        connector_source: None,
                        connector_target: None,
                        connector_label_xywh: None,
                    });
                }
                self.mindmap_drags.push(MindmapDrag {
                    surface_id: node.id.clone(),
                    mindmap_id: el.id.clone(),
                    roots,
                    members: mm
                        .nodes
                        .keys()
                        .map(|id| (id.clone(), moving.contains(id)))
                        .collect(),
                });
            }
        }
        items
    }

    pub(crate) fn edgeless_toggle_mindmap_collapse(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((selected, found)) = self.selected_unlocked_mindmap() else {
            return false;
        };
        let Some(existing) = found.mindmap.nodes.get(selected) else {
            return false;
        };
        let mut updated = existing.clone();
        updated.collapsed = !updated.collapsed;
        let surface_id = found.surface_id.to_string();
        let mindmap_id = found.mindmap_id.to_string();
        let upserts = vec![(selected.to_owned(), detail_to_spec(&updated))];
        let now_ms = self.now_ms(cx) as u64;
        let commit = self.page_mut().ok().and_then(|page| {
            page.structural_edit(now_ms, move |page| {
                page.apply_mindmap_children_delta(&surface_id, &mindmap_id, &upserts, &[])?;
                Ok(())
            })
            .map_err(|err| eprintln!("mindmap structural_edit: {err}"))
            .ok()
            .flatten()
        });
        if let Some(commit) = commit {
            self.did_edgeless_doc_commit(commit, cx);
            return true;
        }
        false
    }

    /// Add a child or sibling and lay out the tree in one undo step.
    pub(crate) fn edgeless_add_mindmap_node(
        &mut self,
        add_child: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(selected) = self.edgeless.authoring.single_selected().cloned() else {
            return false;
        };
        if selected.locked || self.is_edgeless_write_readonly() {
            return false;
        }
        let Some(snapshot) = self.snapshot.clone() else {
            return false;
        };
        let Some(found) =
            find_mindmap_containing(&snapshot, &selected.id).filter(|m| !m.mindmap_locked)
        else {
            return false;
        };
        let parent_id = if add_child {
            selected.id.clone()
        } else {
            match found
                .mindmap
                .nodes
                .get(&selected.id)
                .and_then(|d| d.parent.clone())
            {
                Some(p) if found.mindmap.nodes.contains_key(&p) => p,
                _ => return false, // Root has no sibling; Enter on root is a no-op.
            }
        };
        let sibling_max_idx = found
            .mindmap
            .nodes
            .values()
            .filter(|d| d.parent.as_deref() == Some(parent_id.as_str()))
            .map(|d| d.index.as_str())
            .max();
        let Ok(node_child_idx) = next_index_after(sibling_max_idx) else {
            return false;
        };
        let Ok(spatial_idx) = next_spatial_index(&snapshot) else {
            return false;
        };
        let Some(cid) = self.page().map(|p| p.client_id()) else {
            return false;
        };
        let new_id = self.edgeless.authoring.next_id("mmnode", cid);
        let seed = ((cid as i32).wrapping_mul(31)
            ^ (self.edgeless.authoring.next_id_seq as i32 + 43).wrapping_mul(37))
            | 1;

        let mut updated_mm = found.mindmap.clone();
        let mut child_upserts: Vec<(String, MindmapNodeSpec)> = Vec::new();
        if let Some(p) = updated_mm.nodes.get_mut(&parent_id)
            && p.collapsed
        {
            p.collapsed = false;
            child_upserts.push((parent_id.clone(), detail_to_spec(p)));
        }
        let new_detail = MindmapNodeDetail {
            index: node_child_idx,
            parent: Some(parent_id),
            collapsed: false,
        };
        child_upserts.push((new_id.clone(), detail_to_spec(&new_detail)));
        updated_mm.nodes.insert(new_id.clone(), new_detail);

        let mut rects = found.node_rects.clone();
        rects.insert(
            new_id.clone(),
            [0.0, 0.0, MINDMAP_DEFAULT_NODE_W, MINDMAP_DEFAULT_NODE_H],
        );
        let relayout = compute_relayout_xywh(&updated_mm, &rects, &found.node_min_sizes);
        let new_xywh = relayout
            .iter()
            .find(|(id, _)| id == &new_id)
            .map(|(_, xywh)| *xywh)
            .unwrap_or([
                selected.rect.right() as f64 + 110.0,
                selected.rect.y as f64,
                MINDMAP_DEFAULT_NODE_W,
                MINDMAP_DEFAULT_NODE_H,
            ]);

        let surface_id = found.surface_id.to_string();
        let mindmap_id = found.mindmap_id.to_string();
        let new_id_clone = new_id.clone();
        let now_ms = self.now_ms(cx) as u64;
        let commit = self.page_mut().ok().and_then(|page| {
            page.structural_edit(now_ms, move |page| {
                page.add_surface_element(
                    &surface_id,
                    new_id_clone.clone(),
                    &spatial_idx,
                    SurfaceElementSpec::Shape {
                        shape_type: "rect".into(),
                        xywh: PageDocSession::format_xywh(new_xywh),
                        seed,
                        filled: true,
                        text: Some("Node".into()),
                    },
                    now_ms,
                )?;
                page.set_surface_element_field(
                    &surface_id,
                    &new_id_clone,
                    "radius",
                    SessionValue::Any(Any::Float64(0.1.into())),
                    now_ms,
                )?;
                page.apply_mindmap_children_delta(&surface_id, &mindmap_id, &child_upserts, &[])?;
                for (nid, xywh) in &relayout {
                    if nid != &new_id_clone {
                        page.set_surface_element_field(
                            &surface_id,
                            nid,
                            "xywh",
                            SessionValue::Any(Any::String(PageDocSession::format_xywh(*xywh))),
                            now_ms,
                        )?;
                    }
                }
                Ok(())
            })
            .map_err(|err| eprintln!("mindmap structural_edit: {err}"))
            .ok()
            .flatten()
        });
        if let Some(commit) = commit {
            self.did_edgeless_doc_commit(commit, cx);
            self.edgeless.authoring.selection.clear();
            self.edgeless.authoring.selection.insert(new_id.clone());
            if let Some((sid, el)) = self
                .snapshot
                .as_deref()
                .and_then(|s| super::find_surface_element(s, &new_id))
                && let SurfaceElementKind::Shape(shape) = &el.kind
            {
                let [x, y, w, h] = new_xywh.map(|v| v as f32);
                let mut editor = super::EdgelessLabelEditor::new(
                    super::LabelTarget::Shape {
                        surface_id: sid.to_owned(),
                        id: new_id,
                    },
                    shape.text.plain.clone(),
                    super::WorldRect::new(x, y, w, h),
                    el.rotate as f32,
                    false,
                )
                .with_shape_style(super::inline_edit::shape_label_style(shape));
                editor.select_all();
                self.edgeless.authoring.inline_edit =
                    Some(super::EdgelessInlineEdit::Label(editor));
                self.edgeless_update_label_anchors();
            }
            self.dismiss_edgeless_element_popovers();
            return true;
        }
        false
    }
}
