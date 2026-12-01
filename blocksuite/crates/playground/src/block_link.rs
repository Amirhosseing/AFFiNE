//! Workspace-scoped links to a block in a document.

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use url::Url;

use crate::PlaygroundView;

const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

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
    pub block_id: String,
}

impl BlockLink {
    pub fn server_origin(base_url: &str) -> Option<String> {
        let url = Url::parse(base_url).ok()?;
        matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
    }

    pub(crate) fn url(origin: &str, workspace_id: &str, doc_id: &str, block_id: &str) -> String {
        format!(
            "{}/workspace/{}/{}?blockIds={}",
            origin,
            utf8_percent_encode(workspace_id, COMPONENT),
            utf8_percent_encode(doc_id, COMPONENT),
            utf8_percent_encode(block_id, COMPONENT)
        )
    }

    fn parse(raw: &str) -> Option<Self> {
        let url = Url::parse(raw).ok()?;
        if !matches!(url.scheme(), "http" | "https") || url.fragment().is_some() {
            return None;
        }
        let mut path = url.path_segments()?;
        if path.next()? != "workspace" {
            return None;
        }
        let workspace_id = percent_decode_str(path.next()?)
            .decode_utf8()
            .ok()?
            .into_owned();
        let doc_id = percent_decode_str(path.next()?)
            .decode_utf8()
            .ok()?
            .into_owned();
        if path.next().is_some() || workspace_id.is_empty() || doc_id.is_empty() {
            return None;
        }
        let mut block_id = None;
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "mode" if value == "page" => {}
                "blockIds" if block_id.is_none() && !value.is_empty() && !value.contains(',') => {
                    block_id = Some(value.into_owned());
                }
                _ => return None,
            }
        }
        Some(Self {
            origin: url.origin().ascii_serialization(),
            workspace_id,
            doc_id,
            block_id: block_id?,
        })
    }
}

pub(crate) type OpenBlockLink = Box<dyn Fn(BlockLink, &str, &mut ui::App)>;

impl PlaygroundView {
    pub fn set_block_link_origin(&mut self, origin: Option<&str>) {
        if self.block_link_origin.as_deref() != origin {
            self.block_link_origin = origin.map(str::to_owned);
        }
    }

    pub fn set_block_link_handler(
        &mut self,
        handler: impl Fn(BlockLink, &str, &mut ui::App) + 'static,
    ) {
        self.open_block_link = Some(Box::new(handler));
    }

    /// Open a link that the editor has validated for navigation.
    pub(crate) fn open_editor_url(&mut self, url: String, cx: &mut ui::Context<Self>) {
        if let Some(open) = &self.open_block_link
            && let Some(target) = BlockLink::parse(&url)
        {
            open(target, &url, cx);
        } else {
            cx.open_url(&url);
        }
        self.last_opened_link_url = Some(url);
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

    #[test]
    fn block_links_round_trip_literal_path_and_query_characters() {
        let target = BlockLink {
            origin: "https://docs.example.test:8080".into(),
            workspace_id: "team /研".into(),
            doc_id: "doc:%2F".into(),
            block_id: "src#+&=".into(),
        };
        let raw = BlockLink::url(
            &target.origin,
            &target.workspace_id,
            &target.doc_id,
            &target.block_id,
        );
        assert_eq!(BlockLink::parse(&raw), Some(target));
        for raw in [
            "file:///workspace/a/b?blockIds=c",
            "https://app.affine.pro/workspace/a/b",
            "https://app.affine.pro/workspace/a/b/extra?blockIds=c",
        ] {
            assert_eq!(BlockLink::parse(raw), None);
        }
    }

    #[test]
    fn single_page_block_links_resolve_workspace_document_and_block() {
        for (query, block_id) in [
            ("blockIds=code%26example", "code&example"),
            ("mode=page&blockIds=code-1", "code-1"),
            ("blockIds=code%2F1&mode=page", "code/1"),
        ] {
            let url = format!("https://docs.example.test/workspace/w/d?{query}");
            assert_eq!(
                BlockLink::parse(&url),
                Some(BlockLink {
                    origin: "https://docs.example.test".into(),
                    workspace_id: "w".into(),
                    doc_id: "d".into(),
                    block_id: block_id.into(),
                })
            );
        }
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn complex_share_urls_bypass_the_workspace_handler() {
        use ui::AppContext;

        let platform = ui::HeadlessPlatform::new(800, 600, 1.0);
        ui::Application::with_platform(platform).run_embedded(|cx| {
            let editor = cx.new(PlaygroundView::new);
            editor.update(cx, |view, cx| {
                view.set_block_link_handler(|_, url, _| panic!("unexpected workspace link {url}"));
                for query in [
                    "mode=edgeless&blockIds=note-1&elementIds=shape-1",
                    "blockIds=note-1&mode=edgeless",
                    "elementIds=shape-1&blockIds=note-1",
                    "blockIds=a,b",
                    "blockIds=a%2Cb",
                    "blockIds=a&blockIds=b",
                    "blockIds=",
                    "mode=page",
                    "blockIds=a&xywh=1",
                    "blockIds=a#section",
                    "blockIds=a#",
                ] {
                    let url = format!("https://docs.example.test/workspace/w/d?{query}");
                    assert_eq!(BlockLink::parse(&url), None, "{url}");
                    view.open_editor_url(url.clone(), cx);
                    assert_eq!(view.last_opened_link_url.as_ref(), Some(&url));
                }
            });
        });
    }
}
