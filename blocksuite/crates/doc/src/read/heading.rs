use super::{BlockContent, BlockNode};

impl BlockNode {
    /// Heading level (`1..=6`) when this block is an `affine:paragraph` heading (`H1`–`H6`).
    pub fn heading_level(&self) -> Option<u8> {
        match &self.content {
            BlockContent::Paragraph { kind, .. } => kind.heading_level(),
            _ => None,
        }
    }
}

/// Child index immediately after `parent.children[slot]`, skipping any siblings hidden under
/// `parent.children[slot]` when it is a collapsed heading (`H1`–`H6` with `collapsed == true`).
pub fn slot_after_collapsed_heading(parent: &BlockNode, slot: usize) -> usize {
    let mut index = slot + 1;
    let Some(node) = parent.children.get(slot) else {
        return index;
    };
    let BlockContent::Paragraph {
        kind,
        collapsed: true,
        ..
    } = &node.content
    else {
        return index;
    };
    let Some(level) = kind.heading_level() else {
        return index;
    };
    while let Some(sib) = parent.children.get(index) {
        if sib.heading_level().is_some_and(|next| next <= level) {
            break;
        }
        index += 1;
    }
    index
}
