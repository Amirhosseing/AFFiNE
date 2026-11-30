//! Selection and format caches keyed by one document revision and one `FlowLayout` instance.

use blocksuite_playground_doc::read::TextAlign as BlockAlign;

use super::toolbar::MarkState;
use crate::{
    block_flow::{FlowLayout, FlowRect},
    editor_session::DocumentSelection,
};

/// Identity key for caches derived from one document revision and one `FlowLayout` instance.
#[derive(Clone, Debug, Default)]
pub struct LayoutCacheKey {
    pub doc_rev: u64,
    pub layout: std::rc::Weak<FlowLayout>,
}

impl LayoutCacheKey {
    pub fn new(doc_rev: u64, layout: &std::rc::Rc<FlowLayout>) -> Self {
        Self {
            doc_rev,
            layout: std::rc::Rc::downgrade(layout),
        }
    }

    pub fn matches(&self, doc_rev: u64, layout: &std::rc::Rc<FlowLayout>) -> bool {
        self.doc_rev == doc_rev && std::ptr::eq(self.layout.as_ptr(), std::rc::Rc::as_ptr(layout))
    }
}

/// Marks, alignment, and optional single-block selected text of one editor selection at one revision.
#[derive(Clone, Debug)]
pub struct FormatCache {
    pub key: LayoutCacheKey,
    pub selection: DocumentSelection,
    pub value: Option<(MarkState, Option<BlockAlign>, Option<ui::SharedString>)>,
}

/// Cached world-space visual selection rectangles for whole-block `block_selection`.
#[derive(Clone, Debug, Default)]
pub struct BlockSelectionRectsCache {
    pub key: LayoutCacheKey,
    pub selected_ids: Vec<String>,
    pub rects: Vec<FlowRect>,
}

/// Cached formatting metadata and world-space anchor for whole-block `block_selection`.
#[derive(Clone, Debug)]
pub struct BlockFormatCache {
    pub key: LayoutCacheKey,
    pub selected_ids: Vec<String>,
    pub value: Option<(FlowRect, MarkState, Option<BlockAlign>)>,
}
