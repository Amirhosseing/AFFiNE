//! What the desktop link hover of one view keeps between pointer moves and frames: the
//! transition that waits for its delay and the targets read from the text.

use crate::{PlaygroundView, block_flow::FlowRect, rich_text::DecorationKind};

use super::{LinkPopupTarget, matching_link_subranges, reference_at};

/// Desktop hover transition of the link popup that waits for its delay.
pub(super) enum LinkHoverTransition {
    /// The pointer rests on a link or reference: open the popup at the line segment under the
    /// pointer after the enter delay.
    Enter(LinkPopupTarget, FlowRect),
    /// The pointer left the link and the popup: close the popup after the leave delay.
    Leave,
}

/// The desktop link hover state of one view. The view drops it with itself, so two views
/// never share a target.
#[derive(Default)]
pub(crate) struct LinkHoverPending {
    pub(super) transition: Option<LinkHoverTransition>,
    /// The last target found under the pointer from the start of its decoration.
    pub(super) hover: Option<(LinkReadKey, LinkPopupTarget)>,
    /// The last open hover popup target that the text confirmed.
    pub(super) confirmed: Option<(LinkReadKey, LinkPopupTarget)>,
}

/// The text a link popup target was read from: one page of one loaded document at one
/// revision, read against one set of page titles and one read-only state.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct LinkReadKey {
    page_id: String,
    doc_epoch: u64,
    doc_rev: u64,
    page_rev: u64,
    env_rev: u64,
    readonly: bool,
}

/// The target of `slot` when it was read at `key`.
pub(super) fn kept<'a>(
    slot: &'a Option<(LinkReadKey, LinkPopupTarget)>,
    key: Option<&LinkReadKey>,
) -> Option<&'a LinkPopupTarget> {
    slot.as_ref()
        .filter(|(at, _)| Some(at) == key)
        .map(|(_, target)| target)
}

/// Whether `target` is what the text gives for a decoration of `kind` that starts at
/// `deco_start`: the link run that holds the start, or the reference that starts there.
pub(super) fn target_names_decoration(
    target: &LinkPopupTarget,
    block_id: &str,
    kind: &DecorationKind,
    deco_start: usize,
) -> bool {
    target.block_id() == block_id
        && match (target, kind) {
            (
                LinkPopupTarget::Link {
                    start_utf16,
                    end_utf16,
                    url,
                    ..
                },
                DecorationKind::Link(u),
            ) => url == u && (*start_utf16..*end_utf16).contains(&deco_start),
            (
                LinkPopupTarget::Reference {
                    utf16_offset,
                    page_id,
                    ..
                },
                DecorationKind::ReferenceChip(r),
            ) => *page_id == r.page_id && *utf16_offset == deco_start,
            _ => false,
        }
}

impl PlaygroundView {
    pub(super) fn link_read_key(&self) -> Option<LinkReadKey> {
        let page = self.page()?;
        Some(LinkReadKey {
            page_id: self.page_id.clone()?,
            doc_epoch: self.doc_epoch,
            doc_rev: self.doc_rev,
            page_rev: page.revision(),
            env_rev: self.env_rev,
            readonly: self.page_readonly,
        })
    }

    pub(super) fn link_hover_state(&mut self) -> &mut LinkHoverPending {
        self.link_hover_pending.get_or_insert_default()
    }

    /// Close an open hover popup whose target the text no longer holds, and bring its title
    /// and view choices in line with the text and the page titles. The text is read one time
    /// per revision.
    pub(super) fn confirm_hover_link_popup(&mut self, now_ms: f64) {
        let Some((target, anchor)) = self
            .overlays
            .link_popup()
            .filter(|p| p.from_hover)
            .map(|p| (p.target.clone(), p.anchor_world))
        else {
            return;
        };
        let key = self.link_read_key();
        let state = self.link_hover_pending.as_ref();
        if state.and_then(|state| kept(&state.confirmed, key.as_ref())) == Some(&target) {
            return;
        }
        let Some(current) = self.current_link_popup_target(&target) else {
            self.overlays.close_link_popup(now_ms);
            return;
        };
        // A rename of the target page or a move into a table changes the title or the view
        // choices of the open reference popup.
        if current != target {
            self.overlays
                .open_link_popup(current.clone(), anchor, true, now_ms);
        }
        if let Some(key) = key {
            self.link_hover_state().confirmed = Some((key, current));
        }
    }

    /// `target` as the text and the page titles give it now, or `None` when the text no longer
    /// holds it.
    fn current_link_popup_target(&self, target: &LinkPopupTarget) -> Option<LinkPopupTarget> {
        let (doc_text, _) = self.page()?.read_editable_text(target.block_id()).ok()?;
        match target {
            LinkPopupTarget::Link {
                start_utf16,
                end_utf16,
                url,
                ..
            } => (matching_link_subranges(&doc_text, *start_utf16, *end_utf16, url)
                == [(*start_utf16, *end_utf16)])
            .then(|| target.clone()),
            LinkPopupTarget::Reference {
                block_id,
                utf16_offset,
                page_id,
                title,
                ..
            } => {
                let (at, pid) = reference_at(&doc_text, *utf16_offset)?;
                if at != *utf16_offset || pid != *page_id {
                    return None;
                }
                let (can_convert, can_embed) =
                    self.reference_conversion_flags(block_id, page_id, &doc_text, at);
                Some(LinkPopupTarget::Reference {
                    block_id: block_id.clone(),
                    utf16_offset: at,
                    page_id: pid,
                    title: self.resolve_ref_title(page_id, title),
                    can_convert,
                    can_embed,
                })
            }
        }
    }
}
