use crate::split_view::DocViewMode;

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
    let workspace = encode_link_component(&target.workspace);
    let doc = encode_link_component(&target.doc);
    let (mut url, separator) = match base {
        ShareUrlBase::Web(origin) => (
            format!("{origin}/desktop/?workspace={workspace}&doc={doc}"),
            '&',
        ),
        ShareUrlBase::Native(origin) => (format!("{origin}/workspace/{workspace}/{doc}"), '?'),
    };
    if let Some(mode) = mode {
        url.push(separator);
        url.push_str(match mode {
            DocViewMode::Page => "mode=page",
            DocViewMode::Edgeless => "mode=edgeless",
        });
    }
    url
}

fn encode_link_component(value: &str) -> String {
    use std::fmt::Write;
    let mut result = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            result.push(char::from(byte));
        } else {
            let _ = write!(result, "%{byte:02X}");
        }
    }
    result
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
