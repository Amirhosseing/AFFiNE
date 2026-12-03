//! Workspace-scoped links to a block in a document.

use std::fmt::Write as _;

use crate::{PlaygroundView, rich_text::InlineReference};

/// Percent-encode every byte outside the RFC 3986 unreserved set.
pub(crate) fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Decode `%HH` escapes. A `%` without two hex digits stays as it is, as in URL decoding.
fn percent_decode(value: &str) -> Vec<u8> {
    let digit = |b: Option<&u8>| b.and_then(|b| char::from(*b).to_digit(16));
    let mut bytes = Vec::with_capacity(value.len());
    let mut rest = value.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        rest = tail;
        if byte == b'%'
            && let (Some(hi), Some(lo)) = (digit(tail.first()), digit(tail.get(1)))
        {
            bytes.push(((hi << 4) | lo) as u8);
            rest = &tail[2..];
        } else {
            bytes.push(byte);
        }
    }
    bytes
}

/// The parts of an `http` or `https` URL that a block link reads, as the WHATWG URL
/// parser serializes them: the browser's `URL` on the Web and the `url` crate elsewhere.
struct HttpUrl {
    origin: String,
    path: String,
    query: String,
    has_fragment: bool,
}

impl HttpUrl {
    #[cfg(target_family = "wasm")]
    fn parse(raw: &str) -> Option<Self> {
        let url = web_sys::Url::new(raw).ok()?;
        if !matches!(url.protocol().as_str(), "http:" | "https:") {
            return None;
        }
        let query = url.search();
        Some(Self {
            origin: url.origin(),
            path: url.pathname(),
            query: query.strip_prefix('?').unwrap_or(&query).to_owned(),
            has_fragment: url.href().contains('#'),
        })
    }

    #[cfg(not(target_family = "wasm"))]
    fn parse(raw: &str) -> Option<Self> {
        let url = url::Url::parse(raw).ok()?;
        if !matches!(url.scheme(), "http" | "https") {
            return None;
        }
        Some(Self {
            origin: url.origin().ascii_serialization(),
            path: url.path().to_owned(),
            query: url.query().unwrap_or_default().to_owned(),
            has_fragment: url.fragment().is_some(),
        })
    }
}

pub fn default_block_link_origin() -> String {
    #[cfg(target_family = "wasm")]
    if let Some(origin) = web_sys::window().and_then(|w| w.location().origin().ok())
        && (origin.starts_with("https://") || origin.starts_with("http://"))
    {
        return origin;
    }
    "https://app.affine.pro".into()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockLink {
    pub origin: String,
    pub workspace_id: String,
    pub doc_id: String,
    /// The first block of the link.
    pub block_id: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ParsedBlockLink {
    /// A Page link. `link` opens at the first of the ordered `block_ids`.
    Page {
        link: BlockLink,
        block_ids: Vec<String>,
    },
    Edgeless {
        origin: String,
        workspace_id: String,
        doc_id: String,
        block_ids: Vec<String>,
        element_ids: Vec<String>,
    },
}

pub(crate) fn workspace_doc_url(origin: &str, workspace_id: &str, doc_id: &str) -> String {
    format!(
        "{}/workspace/{}/{}",
        origin.trim_end_matches('/'),
        percent_encode(workspace_id),
        percent_encode(doc_id)
    )
}

impl BlockLink {
    pub fn server_origin(base_url: &str) -> Option<String> {
        HttpUrl::parse(base_url).map(|url| url.origin)
    }

    pub(crate) fn workspace_origin(origin: Option<&str>) -> String {
        origin
            .and_then(Self::server_origin)
            .unwrap_or_else(default_block_link_origin)
    }

    pub(crate) fn url(origin: &str, workspace_id: &str, doc_id: &str, block_id: &str) -> String {
        Self::page_selection_url(Some(origin), workspace_id, doc_id, &[block_id])
    }

    pub(crate) fn page_selection_url(
        origin: Option<&str>,
        workspace_id: &str,
        doc_id: &str,
        block_ids: &[impl AsRef<str>],
    ) -> String {
        Self::doc_url(origin, workspace_id, doc_id, None, block_ids, &[""; 0])
    }

    pub(crate) fn edgeless_selection_url(
        origin: Option<&str>,
        workspace_id: &str,
        doc_id: &str,
        block_ids: &[&str],
        element_ids: &[&str],
    ) -> String {
        let mode = Some("edgeless");
        Self::doc_url(origin, workspace_id, doc_id, mode, block_ids, element_ids)
    }

    /// The document URL with the non-empty `mode`, `blockIds` and `elementIds` parameters
    /// (`0.27.5` `generateDocUrl`).
    fn doc_url(
        origin: Option<&str>,
        workspace_id: &str,
        doc_id: &str,
        mode: Option<&str>,
        block_ids: &[impl AsRef<str>],
        element_ids: &[impl AsRef<str>],
    ) -> String {
        fn join(ids: &[impl AsRef<str>]) -> String {
            let ids: Vec<&str> = ids.iter().map(AsRef::as_ref).collect();
            ids.into_iter()
                .filter(|id| !id.is_empty())
                .collect::<Vec<_>>()
                .join(",")
        }
        let origin = origin.map_or_else(default_block_link_origin, str::to_owned);
        let mut url = workspace_doc_url(&origin, workspace_id, doc_id);
        let params = [
            ("mode", mode.unwrap_or_default().to_owned()),
            ("blockIds", join(block_ids)),
            ("elementIds", join(element_ids)),
        ];
        let mut separator = '?';
        for (key, value) in params.iter().filter(|(_, value)| !value.is_empty()) {
            let _ = write!(url, "{separator}{key}={}", percent_encode(value));
            separator = '&';
        }
        url
    }

    pub(crate) fn parse(raw: &str) -> Option<ParsedBlockLink> {
        let url = HttpUrl::parse(raw)?;
        if url.has_fragment {
            return None;
        }
        let segment = |s: &str| String::from_utf8(percent_decode(s)).ok();
        let mut path = url.path.strip_prefix('/')?.split('/');
        if path.next()? != "workspace" {
            return None;
        }
        let workspace_id = segment(path.next()?)?;
        let doc_id = segment(path.next()?)?;
        if path.next().is_some() || workspace_id.is_empty() || doc_id.is_empty() {
            return None;
        }
        // Read `application/x-www-form-urlencoded` pairs as `URLSearchParams` does.
        let form =
            |s: &str| String::from_utf8_lossy(&percent_decode(&s.replace('+', " "))).into_owned();
        let mut mode = None;
        let mut block_ids = None;
        let mut element_ids = None;
        for pair in url.query.split('&').filter(|pair| !pair.is_empty()) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let value = form(value);
            match form(key).as_str() {
                "mode" if mode.as_ref().is_none_or(|mode| mode == &value) => mode = Some(value),
                "blockIds" if block_ids.is_none() && !value.is_empty() => block_ids = Some(value),
                "elementIds" if element_ids.is_none() && !value.is_empty() => {
                    element_ids = Some(value);
                }
                _ => return None,
            }
        }
        match mode.as_deref() {
            Some("edgeless") if block_ids.is_some() || element_ids.is_some() => {
                let ids = |value: Option<String>| {
                    value
                        .iter()
                        .flat_map(|value| value.split(','))
                        .filter(|id| !id.is_empty())
                        .map(str::to_owned)
                        .collect()
                };
                Some(ParsedBlockLink::Edgeless {
                    origin: url.origin,
                    workspace_id,
                    doc_id,
                    block_ids: ids(block_ids),
                    element_ids: ids(element_ids),
                })
            }
            None | Some("page") if element_ids.is_none() => {
                let block_ids: Vec<String> = block_ids?.split(',').map(str::to_owned).collect();
                if block_ids.iter().any(String::is_empty) {
                    return None;
                }
                let link = Self {
                    origin: url.origin,
                    workspace_id,
                    doc_id,
                    block_id: block_ids[0].clone(),
                };
                Some(ParsedBlockLink::Page { link, block_ids })
            }
            _ => None,
        }
    }
}

type SingleBlockLinkHandler = Box<dyn Fn(BlockLink, &str, &mut ui::App)>;
type PageBlockLinkHandler = Box<dyn Fn(BlockLink, Vec<String>, &str, &mut ui::App)>;

#[derive(Default)]
pub(crate) struct OpenBlockLink {
    single: Option<SingleBlockLinkHandler>,
    page: Option<PageBlockLinkHandler>,
    last_external_url: Option<String>,
}

impl PlaygroundView {
    pub fn set_block_link_origin(&mut self, origin: Option<&str>) {
        let origin = origin.map(|origin| origin.trim_end_matches('/'));
        if self.block_link_origin.as_deref() != origin {
            self.block_link_origin = origin.map(str::to_owned);
        }
    }

    pub fn set_block_link_handler(
        &mut self,
        handler: impl Fn(BlockLink, &str, &mut ui::App) + 'static,
    ) {
        self.open_block_link.get_or_insert_default().single = Some(Box::new(handler));
    }

    /// Handle Page block links with the full ordered `blockIds` list before falling back to
    /// [`Self::set_block_link_handler`].
    pub fn set_page_block_link_handler(
        &mut self,
        handler: impl Fn(BlockLink, Vec<String>, &str, &mut ui::App) + 'static,
    ) {
        self.open_block_link.get_or_insert_default().page = Some(Box::new(handler));
    }

    /// The last URL passed to the platform external opener from [`Self::open_editor_url`].
    pub fn last_external_opened_url(&self) -> Option<&str> {
        self.open_block_link
            .as_ref()
            .and_then(|handlers| handlers.last_external_url.as_deref())
    }

    /// Validate and open an editor link.
    pub(crate) fn open_editor_url(&mut self, url: String, cx: &mut ui::Context<Self>) {
        let Some(url) =
            crate::clipboard::sanitize::sanitize_url(&url).filter(|url| !url.starts_with('#'))
        else {
            return;
        };
        let handled = if let Some(handlers) = &self.open_block_link
            && let Some(ParsedBlockLink::Page { link, block_ids }) = BlockLink::parse(&url)
        {
            if let Some(open) = &handlers.page {
                open(link, block_ids, &url, cx);
                true
            } else if let Some(open) = &handlers.single {
                open(link, &url, cx);
                true
            } else {
                false
            }
        } else {
            false
        };
        if !handled {
            self.open_block_link
                .get_or_insert_default()
                .last_external_url = Some(url.clone());
            cx.open_url(&url);
        }
        self.last_opened_link_url = Some(url);
    }

    /// Title and URL of the Markdown link for an inline `@reference`: its alias, else the
    /// title of its page, and the page URL with the reference's parameters.
    pub(crate) fn reference_markdown_link(&self, reference: &InlineReference) -> (String, String) {
        let title = match reference.title.as_deref() {
            Some(alias) if !alias.is_empty() => alias.to_owned(),
            _ => self.resolve_ref_title(&reference.page_id, ""),
        };
        let params = reference.params.clone().unwrap_or_default();
        let url = BlockLink::doc_url(
            self.block_link_origin.as_deref(),
            self.document().workspace.room(),
            &reference.page_id,
            params.mode.as_deref(),
            params.block_ids.as_slice(),
            params.element_ids.as_slice(),
        );
        (title, url)
    }

    pub fn reveal_linked_block(&mut self, id: String, cx: &mut ui::Context<Self>) {
        self.editor.reveal = false;
        self.reading_anchor = Some((id, 24.0));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(origin: &str, workspace_id: &str, doc_id: &str, block_id: &str) -> BlockLink {
        BlockLink {
            origin: origin.into(),
            workspace_id: workspace_id.into(),
            doc_id: doc_id.into(),
            block_id: block_id.into(),
        }
    }

    #[test]
    fn block_links_round_trip_literal_path_and_query_characters() {
        for (target, encoded) in [
            (
                link("https://h.test:8080", "team /研", "doc:%2F", "src#+&="),
                "https://h.test:8080/workspace/team%20%2F%E7%A0%94/doc%3A%252F?blockIds=src%23%2B%26%3D",
            ),
            (
                link("https://h.test", "a/b", "d", "line /甲&+"),
                "https://h.test/workspace/a%2Fb/d?blockIds=line%20%2F%E7%94%B2%26%2B",
            ),
            (
                link("http://[::1]:8080", "w", "d", "part.one_~-"),
                "http://[::1]:8080/workspace/w/d?blockIds=part.one_~-",
            ),
        ] {
            let raw = BlockLink::url(
                &format!("{}/", target.origin),
                &target.workspace_id,
                &target.doc_id,
                &target.block_id,
            );
            assert_eq!(raw, encoded);
            let block_ids = vec![target.block_id.clone()];
            assert_eq!(
                BlockLink::parse(&raw),
                Some(ParsedBlockLink::Page {
                    link: target,
                    block_ids
                })
            );
        }
    }

    #[test]
    fn page_selection_links_keep_ordered_block_ids_and_open_the_first() {
        for (ids, query) in [
            (&["b 2", "a/1"][..], "b%202%2Ca%2F1"),
            (&["first", "second", "third"][..], "first%2Csecond%2Cthird"),
        ] {
            let url = BlockLink::page_selection_url(Some("https://h"), "w", "d", ids);
            assert_eq!(url, format!("https://h/workspace/w/d?blockIds={query}"));
            assert_eq!(
                BlockLink::parse(&url),
                Some(ParsedBlockLink::Page {
                    link: link("https://h", "w", "d", ids[0]),
                    block_ids: ids.iter().map(|id| id.to_string()).collect(),
                })
            );
        }
    }

    #[test]
    fn edgeless_selection_links_round_trip_encoded_ids() {
        let url = BlockLink::edgeless_selection_url(
            Some("https://docs.example.test/"),
            "team /研",
            "doc:%2F",
            &["note#+&=", "frame 1"],
            &["shape/甲", "shape%2F"],
        );
        assert_eq!(
            url,
            "https://docs.example.test/workspace/team%20%2F%E7%A0%94/doc%3A%252F?mode=edgeless&blockIds=note%23%2B%26%3D%2Cframe%201&elementIds=shape%2F%E7%94%B2%2Cshape%252F"
        );
        assert_eq!(
            BlockLink::parse(&url),
            Some(ParsedBlockLink::Edgeless {
                origin: "https://docs.example.test".into(),
                workspace_id: "team /研".into(),
                doc_id: "doc:%2F".into(),
                block_ids: vec!["note#+&=".into(), "frame 1".into()],
                element_ids: vec!["shape/甲".into(), "shape%2F".into()],
            })
        );
    }

    #[test]
    fn block_links_follow_whatwg_origin_path_and_query_rules() {
        for (raw, origin, workspace_id, block_id) in [
            (
                "https://h/workspace/w/d?blockIds=code%26example",
                "https://h",
                "w",
                "code&example",
            ),
            (
                "https://h/workspace/w/d?mode=page&blockIds=code-1",
                "https://h",
                "w",
                "code-1",
            ),
            (
                "https://h/workspace/w/d?blockIds=code%2F1&mode=page",
                "https://h",
                "w",
                "code/1",
            ),
            (
                "HTTPS://H.TEST:443/workspace/w/d?blockIds=b",
                "https://h.test",
                "w",
                "b",
            ),
            ("http://h:80/workspace/w/d?blockIds=b", "http://h", "w", "b"),
            (
                "https://h:443/workspace/w/d?blockIds=b",
                "https://h",
                "w",
                "b",
            ),
            (
                "http://h:443/workspace/w/d?blockIds=b",
                "http://h:443",
                "w",
                "b",
            ),
            ("https://h:/workspace/w/d?blockIds=b", "https://h", "w", "b"),
            (
                "http://[::1]:8080/workspace/w/d?blockIds=b",
                "http://[::1]:8080",
                "w",
                "b",
            ),
            (
                "https://[0:0::1]:443/workspace/w/d?blockIds=b",
                "https://[::1]",
                "w",
                "b",
            ),
            (
                "https://\u{e4}.test/workspace/w/d?blockIds=b",
                "https://xn--4ca.test",
                "w",
                "b",
            ),
            (
                "https://h/x/../workspace/./w/d?blockIds=b",
                "https://h",
                "w",
                "b",
            ),
            (
                "https://h/workspace/x/%2E%2e/w/%2e/d?blockIds=b",
                "https://h",
                "w",
                "b",
            ),
            (
                "https://h/workspace/a%2Fb/d?blockIds=b",
                "https://h",
                "a/b",
                "b",
            ),
            (
                "https://h/workspace/a b/d?blockIds=b",
                "https://h",
                "a b",
                "b",
            ),
            (
                "https://h/workspace/a%zz/d?blockIds=b",
                "https://h",
                "a%zz",
                "b",
            ),
            (
                "https://h/workspace/a+b/d?blockIds=a+b%2B",
                "https://h",
                "a+b",
                "a b+",
            ),
            (
                "https://h/workspace/w/d?blockIds=%FF",
                "https://h",
                "w",
                "\u{fffd}",
            ),
            (
                "https://h/workspace/w/d?blockIds=b&&mode=page&",
                "https://h",
                "w",
                "b",
            ),
        ] {
            assert_eq!(
                BlockLink::parse(raw),
                Some(ParsedBlockLink::Page {
                    link: link(origin, workspace_id, "d", block_id),
                    block_ids: vec![block_id.into()],
                }),
                "{raw}"
            );
        }
    }

    #[test]
    fn other_urls_are_not_block_links() {
        for raw in [
            "file:///workspace/a/b?blockIds=c",
            "javascript://host/workspace/w/d?blockIds=b",
            "https://app.affine.pro/workspace/a/b",
            "https://app.affine.pro/workspace/a/b?",
            "https://app.affine.pro/workspace/a/b/extra?blockIds=c",
            "https://host/workspace/w/d/?blockIds=b",
            "https://host//workspace/w/d?blockIds=b",
            "https://host/workspace/w/d/.?blockIds=b",
            "https://host/workspace/w/d/x/..?blockIds=b",
            "https://host/workspace/w/%2e%2e?blockIds=b",
            "https://host/workspace/%E7%94/d?blockIds=b",
            "https://host/workspace/w/d?blockIds=a%2C%2Cb",
            "https://host/workspace/w/d?blockIds=%2Ca",
            "https://host/workspace/w/d?blockIds=a,",
            "https://host/workspace/w/d?blockIds=,",
            "https://host/workspace/w/d?blockIds=b#",
            "https://host/workspace/w/d?blockIds=b&tab=1",
            "https://host:65536/workspace/w/d?blockIds=b",
            "https://[::1/workspace/w/d?blockIds=b",
        ] {
            assert_eq!(BlockLink::parse(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn server_origins_serialize_like_block_link_origins() {
        for (base_url, origin) in [
            ("https://app.affine.pro/", Some("https://app.affine.pro")),
            (
                "HTTP://Example.TEST:80/api/v1?x=1",
                Some("http://example.test"),
            ),
            ("https://[2001:0db8::1]:443", Some("https://[2001:db8::1]")),
            (
                "https://example.test:3010#top",
                Some("https://example.test:3010"),
            ),
            ("ftp://example.test", None),
            ("example.test", None),
        ] {
            assert_eq!(
                BlockLink::server_origin(base_url).as_deref(),
                origin,
                "{base_url}"
            );
        }
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn hosts_store_trimmed_origins_and_complex_share_urls_bypass_the_handler() {
        use ui::AppContext;

        let platform = ui::HeadlessPlatform::new(800, 600, 1.0);
        ui::Application::with_platform(platform).run_embedded(|cx| {
            let editor = cx.new(PlaygroundView::new);
            editor.update(cx, |view, cx| {
                view.set_block_link_origin(Some("https://docs.example.test//"));
                assert_eq!(
                    view.block_link_origin.as_deref(),
                    Some("https://docs.example.test")
                );
                view.set_block_link_handler(|_, url, _| panic!("unexpected workspace link {url}"));
                for query in [
                    "mode=edgeless&blockIds=note-1&elementIds=shape-1",
                    "blockIds=note-1&mode=edgeless",
                    "elementIds=shape-1&blockIds=note-1",
                    "blockIds=a&blockIds=b",
                    "blockIds=",
                    "mode=page",
                    "blockIds=a&xywh=1",
                    "blockIds=a#section",
                    "blockIds=a#",
                ] {
                    let url = format!("https://docs.example.test/workspace/w/d?{query}");
                    view.open_editor_url(url.clone(), cx);
                    assert_eq!(view.last_opened_link_url.as_ref(), Some(&url));
                    assert_eq!(view.last_external_opened_url(), Some(url.as_str()));
                }
            });
        });
    }
}
