use playground::{BlockLink, ParsedBlockLink};
use ui::{Context, Modifiers};

use crate::{
    peek_view::PeekSelection,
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

    /// Open `block_id` of `doc_id` in the active workspace with the link modifiers: `Shift`
    /// opens Peek View, `Cmd`/`Ctrl` a new tab, and a plain click the active pane. Panes and
    /// new tabs open in Page mode and select the block.
    pub(crate) fn open_doc_block(
        &mut self,
        doc_id: &str,
        block_id: &str,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        if !self.state.is_openable_doc(doc_id)
            || self.state.store.ensure_doc_hydrated(doc_id) != Ok(true)
        {
            return;
        }
        let workspace_id = self.state.store.active_workspace().id.clone();
        let reveal = BlockReveal::Page(vec![block_id.to_owned()]);
        self.sync_editors(cx);
        if modifiers.shift {
            self.state
                .open_peek_view_with_mode(doc_id, Some(DocViewMode::Page));
            if self.state.peek_view.doc_id.as_deref() == Some(doc_id) {
                self.state.peek_view.pending_selection = Some(PeekSelection {
                    block_ids: vec![block_id.to_owned()],
                    element_ids: Vec::new(),
                });
            }
        } else if modifiers.platform || modifiers.control {
            #[cfg(target_arch = "wasm32")]
            if self.state.web_chrome {
                let url = BlockLink::document_url(
                    "",
                    &workspace_id,
                    doc_id,
                    Some("page"),
                    &[block_id],
                    &[] as &[&str],
                    true,
                );
                self.save_local_workspaces();
                crate::wasm_entry::open_document_tab(&url, "_blank", "noopener");
                return;
            }
            self.state.peek_view.close();
            self.state.open_header_doc_in_new_tab(doc_id);
            self.state.split.active_mut().set_mode(DocViewMode::Page);
            self.queue_block_reveal(workspace_id, doc_id.to_owned(), reveal);
        } else {
            self.state.peek_view.close();
            if self.state.split.active().active_route().doc_id() == Some(doc_id) {
                self.state.split.active_mut().set_mode(DocViewMode::Page);
            } else {
                self.state
                    .open_doc_in_active_pane_with_mode(doc_id, Some(DocViewMode::Page));
            }
            self.queue_block_reveal(workspace_id, doc_id.to_owned(), reveal);
        }
        cx.notify();
    }

    /// Open the URL of a database `link` cell: a document link of this workspace in the active
    /// pane, as `0.27.5` `resolveLinkToDoc` does, and any other URL in the browser. A path
    /// resolves against the workspace origin, and a full URL of another origin stays external.
    pub(crate) fn open_cell_link(&mut self, url: &str, cx: &mut Context<Self>) {
        let workspace_id = self.state.store.active_workspace().id.clone();
        let origin = self.workspace_link_origin(&workspace_id);
        let Some(url) = absolute_cell_url(url, &origin) else {
            return;
        };
        if let Some(target) = BlockLink::parse(&url)
            && self.open_document_block_link(target, cx)
        {
            return;
        }
        if let Some((doc_id, mode)) = workspace_doc_of(&url, &origin, &workspace_id)
            && self.state.is_openable_doc(&doc_id)
            && self.state.store.ensure_doc_hydrated(&doc_id) == Ok(true)
        {
            self.sync_editors(cx);
            self.state.peek_view.close();
            self.state.open_doc_in_active_pane_with_mode(&doc_id, mode);
            cx.notify();
            return;
        }
        cx.open_url(&url);
    }

    /// The origin of the block and document links of a workspace.
    fn workspace_link_origin(&self, workspace_id: &str) -> String {
        self.editor_host
            .workspace_origins
            .get(workspace_id)
            .cloned()
            .unwrap_or_else(playground::default_block_link_origin)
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
        let Some(index) = (self.state.store.workspaces.iter()).position(|ws| ws.id == workspace_id)
        else {
            return false;
        };
        if origin != self.workspace_link_origin(&workspace_id) {
            return false;
        }
        let previous = self.state.store.active_workspace_idx;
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

/// The full URL of a `link` cell value: a path joins `origin`, a value without a scheme gets
/// `https://`, and any other value stays as it is. Only `http`, `https`, and `mailto` URLs
/// are returned.
fn absolute_cell_url(url: &str, origin: &str) -> Option<String> {
    let url = url.trim();
    let mailto = url
        .get(..7)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("mailto:"));
    let absolute = if url.starts_with('/') && !url.starts_with("//") {
        format!("{}{url}", origin.trim_end_matches('/'))
    } else if url.contains("://") || mailto {
        url.to_owned()
    } else {
        format!("https://{}", url.trim_start_matches('/'))
    };
    (mailto || BlockLink::server_origin(&absolute).is_some()).then_some(absolute)
}

/// The document and the optional `mode` of a `/workspace/<workspace>/<doc>` URL or a Web
/// Desktop `?workspace=&doc=` URL at `origin` without block parameters, when it is in
/// `workspace_id`.
fn workspace_doc_of(
    url: &str,
    origin: &str,
    workspace_id: &str,
) -> Option<(String, Option<DocViewMode>)> {
    if BlockLink::server_origin(url)? != origin.trim_end_matches('/') {
        return None;
    }
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = &rest[rest.find('/')?..];
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let decode = |part: &str| {
        let bytes = part.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            let byte = bytes[index];
            let escaped = (byte == b'%')
                .then(|| part.get(index + 1..index + 3))
                .flatten()
                .and_then(|hex| u8::from_str_radix(hex, 16).ok());
            match escaped {
                Some(value) => {
                    out.push(value);
                    index += 3;
                }
                None => {
                    out.push(byte);
                    index += 1;
                }
            }
        }
        String::from_utf8(out).ok()
    };
    let desktop = matches!(path, "/desktop/" | "/desktop");
    let (mut workspace, mut doc, mut mode) = (None, None, None);
    if let Some(tail) = path.strip_prefix("/workspace/") {
        let (id, page) = tail.trim_end_matches('/').split_once('/')?;
        if page.contains('/') {
            return None;
        }
        (workspace, doc) = (decode(id), decode(page));
    } else if !desktop {
        return None;
    }
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        match pair.split_once('=')? {
            ("workspace", value) if desktop => workspace = decode(value),
            ("doc", value) if desktop => doc = decode(value),
            ("mode", "page") => mode = Some(DocViewMode::Page),
            ("mode", "edgeless") => mode = Some(DocViewMode::Edgeless),
            _ => return None,
        }
    }
    let doc = doc.filter(|doc| !doc.is_empty())?;
    (workspace? == workspace_id).then_some((doc, mode))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_links_open_safe_schemes_and_documents_of_the_workspace_origin_only() {
        const ORIGIN: &str = "https://app.affine.pro";
        for (value, url, doc) in [
            (
                "https://app.affine.pro/workspace/ws-1/doc-a",
                "https://app.affine.pro/workspace/ws-1/doc-a",
                Some(("doc-a", None)),
            ),
            (
                "/workspace/ws-1/doc-a",
                "https://app.affine.pro/workspace/ws-1/doc-a",
                Some(("doc-a", None)),
            ),
            (
                "https://app.affine.pro/workspace/ws-1/%E6%96%87",
                "https://app.affine.pro/workspace/ws-1/%E6%96%87",
                Some(("文", None)),
            ),
            (
                "/desktop/?workspace=ws-1&doc=doc-b&mode=page",
                "https://app.affine.pro/desktop/?workspace=ws-1&doc=doc-b&mode=page",
                Some(("doc-b", Some(DocViewMode::Page))),
            ),
            (
                "https://app.affine.pro/workspace/ws-1/doc-a?mode=edgeless",
                "https://app.affine.pro/workspace/ws-1/doc-a?mode=edgeless",
                Some(("doc-a", Some(DocViewMode::Edgeless))),
            ),
            (
                "/desktop?doc=doc-b&mode=edgeless&workspace=ws-1",
                "https://app.affine.pro/desktop?doc=doc-b&mode=edgeless&workspace=ws-1",
                Some(("doc-b", Some(DocViewMode::Edgeless))),
            ),
            (
                "/workspace/ws-1/doc-a?mode=slides",
                "https://app.affine.pro/workspace/ws-1/doc-a?mode=slides",
                None,
            ),
            (
                "/workspace/ws-1/doc-a?doc=doc-b",
                "https://app.affine.pro/workspace/ws-1/doc-a?doc=doc-b",
                None,
            ),
            (
                "https://example.org/workspace/ws-1/doc-a",
                "https://example.org/workspace/ws-1/doc-a",
                None,
            ),
            (
                "https://example.org/desktop/?workspace=ws-1&doc=doc-b",
                "https://example.org/desktop/?workspace=ws-1&doc=doc-b",
                None,
            ),
            (
                "https://app.affine.pro/workspace/ws-2/doc-a",
                "https://app.affine.pro/workspace/ws-2/doc-a",
                None,
            ),
            (
                "https://app.affine.pro/workspace/ws-1/doc-a?blockIds=b",
                "https://app.affine.pro/workspace/ws-1/doc-a?blockIds=b",
                None,
            ),
            (
                "//example.org/workspace/ws-1/doc-a",
                "https://example.org/workspace/ws-1/doc-a",
                None,
            ),
            ("affine.pro", "https://affine.pro", None),
            ("mailto:a@example.com", "mailto:a@example.com", None),
            ("MAILTO:a@example.com", "MAILTO:a@example.com", None),
            ("HTTPS://example.org/a", "HTTPS://example.org/a", None),
            ("localhost:3000/a", "https://localhost:3000/a", None),
        ] {
            let absolute = absolute_cell_url(value, ORIGIN);
            assert_eq!(absolute.as_deref(), Some(url), "{value}");
            let absolute = absolute.unwrap_or_default();
            assert_eq!(
                workspace_doc_of(&absolute, ORIGIN, "ws-1"),
                doc.map(|(doc, mode)| (doc.to_owned(), mode)),
                "{value}"
            );
        }
        for value in [
            "javascript:alert(1)",
            "JavaScript://example.org/%0Aalert(1)",
            "data:text/html,<script>alert(1)</script>",
            "file:///etc/passwd",
            "vbscript:msgbox(1)",
            "ftp://example.org/a",
        ] {
            assert_eq!(absolute_cell_url(value, ORIGIN), None, "{value}");
        }
    }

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
