//! In-place reconciliation of editable Markdown blocks with the existing `y-octo` block tree.
//!
//! The reconciler keeps block IDs stable. It matches equal blocks first, then reuses old blocks of
//! the same flavour, and creates or removes blocks only for the remainder.

use std::collections::{HashMap, HashSet, VecDeque};

use server_types::DomainError;

use super::{
  MarkdownBlock, array_child_ids, create_block_from_md, extract_editable_md_block, map_bool, map_str,
  replace_ytext_in_place, set_str, y_err,
};

/// Updates `block_id` to `md` and skips all writes when the block already renders as `md`.
pub(super) fn update_block_in_place(
  doc: &y_octo::Doc,
  blocks: &mut y_octo::Map,
  block_id: &str,
  md: &MarkdownBlock,
) -> Result<(), DomainError> {
  if extract_counted(blocks, block_id, &mut HashSet::new()).as_ref() == Some(md) {
    return Ok(());
  }
  apply_block_update_in_place(doc, blocks, block_id, md)
}
/// Writes `md` into `block_id`. Each field write is guarded, so equal fields stay untouched.
/// The caller must know that the block does not already render as `md`.
fn apply_block_update_in_place(
  doc: &y_octo::Doc,
  blocks: &mut y_octo::Map,
  block_id: &str,
  md: &MarkdownBlock,
) -> Result<(), DomainError> {
  let Some(y_octo::Value::Map(mut m)) = blocks.get(block_id) else {
    return Ok(());
  };
  match md {
    MarkdownBlock::Paragraph(kind, text) => {
      if map_str(&m, "prop:type").as_deref() != Some(*kind) {
        set_str(&mut m, "prop:type", *kind)?;
      }
      replace_ytext_in_place(doc, &mut m, "prop:text", text)?;
    }
    MarkdownBlock::List(kind, checked, text, children) => {
      if map_str(&m, "prop:type").as_deref() != Some(*kind) {
        set_str(&mut m, "prop:type", *kind)?;
      }
      if *kind == "todo" && map_bool(&m, "prop:checked") != checked.unwrap_or(false) {
        m.insert("prop:checked".to_owned(), y_octo::Any::from(checked.unwrap_or(false)))
          .map_err(y_err)?;
      }
      replace_ytext_in_place(doc, &mut m, "prop:text", text)?;
      let old_cids = array_child_ids(&m);
      let new_cids = reconcile_editable_sequence(doc, blocks, &old_cids, children)?;
      if old_cids != new_cids {
        set_children_array(doc, &mut m, &new_cids)?;
      }
    }
    MarkdownBlock::Code(language, text) => {
      if map_str(&m, "prop:language").as_deref() != Some(language.as_str()) {
        set_str(&mut m, "prop:language", language.clone())?;
      }
      replace_ytext_in_place(doc, &mut m, "prop:text", text)?;
    }
    MarkdownBlock::Divider => {}
    MarkdownBlock::Image(caption, _) => {
      if map_str(&m, "prop:caption").as_deref() != Some(caption.as_str()) {
        set_str(&mut m, "prop:caption", caption.clone())?;
      }
    }
  }
  Ok(())
}
fn remove_editable_subtree(blocks: &mut y_octo::Map, block_id: &str, depth: usize, visited: &mut HashSet<String>) {
  if depth > 64 || !visited.insert(block_id.to_owned()) {
    return;
  }
  if let Some(y_octo::Value::Map(m)) = blocks.get(block_id) {
    for cid in array_child_ids(&m) {
      remove_editable_subtree(blocks, &cid, depth + 1, visited);
    }
  }
  blocks.remove(block_id);
}
pub(super) fn set_children_array(
  doc: &y_octo::Doc,
  parent: &mut y_octo::Map,
  new_ids: &[String],
) -> Result<(), DomainError> {
  let mut arr = match parent.get("sys:children") {
    Some(y_octo::Value::Array(mut a)) => {
      if !a.is_empty() {
        a.remove(0, a.len()).map_err(y_err)?;
      }
      a
    }
    _ => {
      parent
        .insert("sys:children".to_owned(), doc.create_array().map_err(y_err)?)
        .map_err(y_err)?;
      let Some(y_octo::Value::Array(a)) = parent.get("sys:children") else {
        return Ok(());
      };
      a
    }
  };
  for id in new_ids {
    arr.insert(arr.len(), y_octo::Any::String(id.clone())).map_err(y_err)?;
  }
  Ok(())
}
/// Maps `new_blocks` onto `old_ids` and returns the new child ID sequence.
///
/// The work is `O(N)` in `old_ids.len() + new_blocks.len()`: each old block is extracted once,
/// and each new block does at most one hash probe per phase.
pub(super) fn reconcile_editable_sequence(
  doc: &y_octo::Doc,
  blocks: &mut y_octo::Map,
  old_ids: &[String],
  new_blocks: &[MarkdownBlock],
) -> Result<Vec<String>, DomainError> {
  if old_ids.is_empty() && new_blocks.is_empty() {
    return Ok(Vec::new());
  }
  work::tally(|w| w.sequences += 1);
  let mut used_old = vec![false; old_ids.len()];
  let mut assigned: Vec<Option<String>> = vec![None; new_blocks.len()];
  let mut exact_index: HashMap<MarkdownBlock, VecDeque<(usize, String)>> = HashMap::with_capacity(old_ids.len());
  let mut visited = HashSet::new();
  for (oi, oid) in old_ids.iter().enumerate() {
    visited.clear();
    if let Some(md) = extract_counted(blocks, oid, &mut visited) {
      exact_index.entry(md).or_default().push_back((oi, oid.clone()));
    }
  }
  for (ni, md) in new_blocks.iter().enumerate() {
    work::tally(|w| w.exact_probes += 1);
    if let Some(q) = exact_index.get_mut(md)
      && let Some((oi, oid)) = q.pop_front()
    {
      used_old[oi] = true;
      assigned[ni] = Some(oid);
    }
  }
  let mut flavour_index: HashMap<String, VecDeque<(usize, String)>> = HashMap::new();
  for (oi, oid) in old_ids.iter().enumerate() {
    if !used_old[oi]
      && let Some(y_octo::Value::Map(m)) = blocks.get(oid)
      && let Some(flavour) = map_str(&m, "sys:flavour")
    {
      flavour_index.entry(flavour).or_default().push_back((oi, oid.clone()));
    }
  }
  // An old block left over from the exact phase never renders as any unassigned new block: an equal
  // new block would have taken it there. So skip the equality check and apply the update directly.
  for (ni, md) in new_blocks.iter().enumerate() {
    if assigned[ni].is_some() {
      continue;
    }
    work::tally(|w| w.flavour_probes += 1);
    if let Some(q) = flavour_index.get_mut(md.flavour())
      && let Some((oi, oid)) = q.pop_front()
    {
      used_old[oi] = true;
      apply_block_update_in_place(doc, blocks, &oid, md)?;
      assigned[ni] = Some(oid);
    }
  }
  let mut result = Vec::with_capacity(new_blocks.len());
  for (ni, md) in new_blocks.iter().enumerate() {
    result.push(match assigned[ni].take() {
      Some(oid) => oid,
      None => create_block_from_md(doc, blocks, md)?,
    });
  }
  let mut rm_visited = HashSet::new();
  for (oi, oid) in old_ids.iter().enumerate() {
    if !used_old[oi] {
      remove_editable_subtree(blocks, oid, 0, &mut rm_visited);
    }
  }
  Ok(result)
}
fn extract_counted(blocks: &y_octo::Map, block_id: &str, visited: &mut HashSet<String>) -> Option<MarkdownBlock> {
  work::tally(|w| w.extract_calls += 1);
  extract_editable_md_block(blocks, block_id, 0, visited)
}

/// Deterministic work counters for the reconciler. Non-test builds compile them out.
mod work {
  #[cfg_attr(not(test), allow(dead_code))]
  #[derive(Clone, Copy, Debug, Default)]
  pub(super) struct Work {
    pub sequences: usize,
    pub extract_calls: usize,
    pub exact_probes: usize,
    pub flavour_probes: usize,
  }
  #[cfg(test)]
  thread_local! {
    static WORK: std::cell::Cell<Work> = const {
      std::cell::Cell::new(Work { sequences: 0, extract_calls: 0, exact_probes: 0, flavour_probes: 0 })
    };
  }
  #[cfg(test)]
  pub(super) fn tally(f: impl FnOnce(&mut Work)) {
    WORK.with(|c| {
      let mut w = c.get();
      f(&mut w);
      c.set(w);
    });
  }
  #[cfg(not(test))]
  #[inline(always)]
  pub(super) fn tally(_: impl FnOnce(&mut Work)) {}
  /// Returns the counters of this thread and resets them.
  #[cfg(test)]
  pub(super) fn take() -> Work {
    WORK.with(std::cell::Cell::take)
  }
}

#[cfg(test)]
mod tests {
  use super::super::{array_child_ids, build_yjs_doc_binary, mutate_doc_body_delta, ytext_str};
  use super::work;

  fn list_markdown(word: &str, n: usize) -> String {
    (0..n).map(|i| format!("- {word} {i}")).collect::<Vec<_>>().join("\n")
  }

  fn note_items(update: &[u8]) -> Vec<(String, String)> {
    let doc = y_octo::Doc::try_from_binary_v1(update).expect("decode doc");
    let blocks = doc.get_or_create_map("blocks").expect("blocks map");
    let Some(y_octo::Value::Map(note)) = blocks.get("note:0") else {
      panic!("note:0 is missing");
    };
    array_child_ids(&note)
      .into_iter()
      .map(|id| {
        let Some(y_octo::Value::Map(m)) = blocks.get(&id) else {
          panic!("block {id} is missing");
        };
        let text = ytext_str(&m, "prop:text");
        (id, text)
      })
      .collect()
  }

  /// Linear-scan matching compares each new block with each old block in both phases: `2 * N(N+1)/2`.
  /// For `N = 2000` that is 4,002,000 comparisons.
  fn linear_scan_compares(n: usize) -> usize {
    n * (n + 1)
  }

  #[test]
  fn flat_list_rewrite_reuses_blocks_with_linear_deterministic_work() {
    let mut total_ops = Vec::new();
    for n in [500, 2000] {
      let base = build_yjs_doc_binary("Perf", &list_markdown("Old", n)).expect("build doc");
      let old_ids: Vec<String> = note_items(&base).into_iter().map(|(id, _)| id).collect();
      assert_eq!(old_ids.len(), n);
      work::take();
      let delta = mutate_doc_body_delta(&base, &list_markdown("New", n)).expect("rewrite list");
      let w = work::take();
      let merged = y_octo::merge_updates_v1(vec![base, delta])
        .expect("merge delta")
        .encode_v1()
        .expect("encode merged doc");
      let items = note_items(&merged);
      let ids: Vec<&String> = items.iter().map(|(id, _)| id).collect();
      assert_eq!(
        ids,
        old_ids.iter().collect::<Vec<_>>(),
        "n={n}: every list block is reused in place"
      );
      for (i, (_, text)) in items.iter().enumerate() {
        assert_eq!(text, &format!("New {i}"), "n={n}: item {i}");
      }
      // Each old block is extracted once. Leaf items with no children do not start a nested sequence.
      assert_eq!(w.extract_calls, n, "n={n}: {w:?}");
      assert_eq!(w.sequences, 1, "n={n}: {w:?}");
      assert_eq!((w.exact_probes, w.flavour_probes), (n, n), "n={n}: {w:?}");
      total_ops.push(w.extract_calls + w.exact_probes + w.flavour_probes);
    }
    let (ops_500, ops_2000) = (total_ops[0], total_ops[1]);
    assert!(
      ops_2000 <= 5 * ops_500,
      "work grows faster than O(N): {ops_500} -> {ops_2000}"
    );
    // The same gate rejects quadratic work: 4,002,000 > 5 * 250,500.
    assert!(linear_scan_compares(2000) > 5 * linear_scan_compares(500));
  }
}
