use playground::{BlockLink, ParsedBlockLink};
use ui::Context;

use crate::{
    split_view::DocViewMode,
    workbench::{BlockReveal, DesktopShellView, PendingBlockLink},
};

use super::DocTarget;

#[derive(Clone, Copy)]
pub(super) enum ShareUrlBase<'a> {
    Web(&'a str),
    Native(&'a str),
}

pub(super) fn build_share_doc_url(
    base: ShareUrlBase<'_>,
    target: &DocTarget,
    mode: Option<DocViewMode>,
) -> String {
    let (origin, web) = match base {
        ShareUrlBase::Web(origin) => (origin, true),
        ShareUrlBase::Native(origin) => (origin, false),
    };
    let mode = mode.map(|mode| match mode {
        DocViewMode::Page => "page",
        DocViewMode::Edgeless => "edgeless",
    });
    playground::BlockLink::document_url(
        origin,
        &target.workspace,
        &target.doc,
        mode,
        &[] as &[&str],
        &[] as &[&str],
        web,
    )
}

impl DesktopShellView {
    pub(crate) fn queue_block_reveal(
        &mut self,
        workspace_id: String,
        doc_id: String,
        reveal: BlockReveal,
    ) {
        self.pending_block = Some(PendingBlockLink {
            workspace_id,
            doc_id,
            reveal,
        });
    }

    pub(crate) fn open_block_link(&mut self, target: BlockLink, cx: &mut Context<Self>) -> bool {
        self.open_link_target(
            target.origin,
            target.workspace_id,
            target.doc_id,
            BlockReveal::Outline(target.block_id),
            cx,
        )
    }

    pub(crate) fn open_document_block_link(
        &mut self,
        target: ParsedBlockLink,
        cx: &mut Context<Self>,
    ) -> bool {
        match target {
            ParsedBlockLink::Page { link, block_ids } => self.open_link_target(
                link.origin,
                link.workspace_id,
                link.doc_id,
                BlockReveal::Page(block_ids),
                cx,
            ),
            ParsedBlockLink::Edgeless {
                origin,
                workspace_id,
                doc_id,
                block_ids,
                element_ids,
            } => self.open_link_target(
                origin,
                workspace_id,
                doc_id,
                BlockReveal::Edgeless {
                    block_ids,
                    element_ids,
                },
                cx,
            ),
        }
    }

    fn open_link_target(
        &mut self,
        origin: String,
        workspace_id: String,
        doc_id: String,
        reveal: BlockReveal,
        cx: &mut Context<Self>,
    ) -> bool {
        let store = &mut self.state.store;
        let Some(index) = store.workspaces.iter().position(|ws| ws.id == workspace_id) else {
            return false;
        };
        if origin
            != self
                .editor_host
                .workspace_origins
                .get(&workspace_id)
                .cloned()
                .unwrap_or_else(playground::default_block_link_origin)
        {
            return false;
        }
        let previous = store.active_workspace_idx;
        self.sync_editors(cx);
        self.state.switch_workspace(index);
        if self.state.store.active_workspace_idx != index
            || !self.state.is_openable_doc(&doc_id)
            || self.state.store.ensure_doc_hydrated(&doc_id) != Ok(true)
        {
            self.state.switch_workspace(previous);
            return false;
        }
        #[cfg(not(target_family = "wasm"))]
        if previous != index && self.disconnect_workspace().is_err() {
            self.state.switch_workspace(previous);
            return false;
        }
        self.state.peek_view.close();
        let mode = match reveal {
            BlockReveal::Edgeless { .. } => DocViewMode::Edgeless,
            BlockReveal::Page(_) | BlockReveal::Outline(_) => DocViewMode::Page,
        };
        if self.state.split.active().active_route().doc_id() == Some(doc_id.as_str()) {
            self.state.split.active_mut().set_mode(mode);
        } else {
            self.state
                .open_doc_in_active_pane_with_mode(&doc_id, Some(mode));
        }
        self.queue_block_reveal(workspace_id, doc_id, reveal);
        cx.notify();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_url_encodes_workspace_and_document_on_both_hosts() {
        let target = DocTarget {
            workspace: "a/b &".into(),
            doc: "文?#+%".into(),
            pane: 1,
            tab: 1,
        };
        for (base, path, separator) in [
            (
                ShareUrlBase::Web("https://example.com"),
                "/desktop/?workspace=a%2Fb%20%26&doc=%E6%96%87%3F%23%2B%25",
                '&',
            ),
            (
                ShareUrlBase::Native("https://example.com"),
                "/workspace/a%2Fb%20%26/%E6%96%87%3F%23%2B%25",
                '?',
            ),
        ] {
            for (mode, suffix) in [
                (None, String::new()),
                (Some(DocViewMode::Page), format!("{separator}mode=page")),
                (
                    Some(DocViewMode::Edgeless),
                    format!("{separator}mode=edgeless"),
                ),
            ] {
                assert_eq!(
                    build_share_doc_url(base, &target, mode),
                    format!("https://example.com{path}{suffix}")
                );
            }
        }
    }
}
