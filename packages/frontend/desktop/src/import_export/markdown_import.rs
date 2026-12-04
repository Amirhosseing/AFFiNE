use anyhow::{Result, ensure};
use blocksuite_editor::clipboard::{Slice, SliceBlock};
use blocksuite_playground_doc::read::MAX_BLOCK_DEPTH;

pub(super) fn parse(source: &str) -> Result<Slice> {
    let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<_> = normalized.split('\n').collect();
    Ok(Slice::new("", "", parse_blocks(&lines, 0)?))
}

fn parse_blocks(lines: &[&str], depth: usize) -> Result<Vec<SliceBlock>> {
    ensure!(
        depth + 2 < MAX_BLOCK_DEPTH,
        "The lists are nested too deeply."
    );
    let mut blocks = Vec::new();
    let mut remaining = lines;
    while let Some((line, tail)) = remaining.split_first() {
        let trimmed = line.trim_start_matches(' ');
        let indent = line.len() - trimmed.len();
        if let Some(fence) = Fence::parse(trimmed) {
            let end = tail.iter().position(|line| fence.closes(line));
            let code = tail[..end.unwrap_or(tail.len())]
                .iter()
                .map(|line| {
                    let available = line.len() - line.trim_start_matches(' ').len();
                    &line[available.min(indent)..]
                })
                .collect::<Vec<_>>()
                .join("\n");
            let mut block = SliceBlock::plain_block(&code, blocks.len());
            block.flavour = "affine:code".into();
            if !fence.language.is_empty() {
                block.props.insert("language".into(), fence.language.into());
            }
            blocks.push(block);
            remaining = end.map_or(&[][..], |end| &tail[end + 1..]);
        } else if is_list_item(trimmed)
            && let Some(mut list) = Slice::from_markdown(trimmed)
            && let Some(mut parent) = list.content.pop()
            && parent.flavour == "affine:list"
        {
            let end = tail
                .iter()
                .position(|line| {
                    !line.trim().is_empty()
                        && line.len() - line.trim_start_matches(' ').len() <= indent
                })
                .unwrap_or(tail.len());
            if tail[..end].iter().any(|line| !line.trim().is_empty()) {
                let child_indent = tail[..end]
                    .iter()
                    .filter(|line| !line.trim().is_empty())
                    .map(|line| line.len() - line.trim_start_matches(' ').len())
                    .min()
                    .unwrap_or(indent);
                let children: Vec<_> = tail[..end]
                    .iter()
                    .map(|line| {
                        let available = line.len() - line.trim_start_matches(' ').len();
                        &line[available.min(child_indent)..]
                    })
                    .collect();
                parent.children = parse_blocks(&children, depth + 1)?;
            }
            blocks.push(parent);
            remaining = &tail[end..];
        } else {
            let count = 1 + tail
                .iter()
                .take_while(|line| {
                    let line = line.trim_start_matches(' ');
                    !is_list_item(line) && Fence::parse(line).is_none()
                })
                .count();
            if let Some(parsed) = Slice::from_markdown(&remaining[..count].join("\n")) {
                blocks.extend(parsed.content);
            }
            remaining = &remaining[count..];
        }
    }
    Ok(blocks)
}

fn is_list_item(line: &str) -> bool {
    if matches!(line.as_bytes().get(..2), Some(b"- " | b"+ " | b"* ")) {
        return true;
    }
    line.split_once(". ")
        .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|byte| byte.is_ascii_digit()))
}

struct Fence<'a> {
    marker: u8,
    count: usize,
    language: &'a str,
}

impl<'a> Fence<'a> {
    fn parse(line: &'a str) -> Option<Self> {
        let marker = *line.as_bytes().first()?;
        if !matches!(marker, b'`' | b'~') {
            return None;
        }
        let count = line.bytes().take_while(|byte| *byte == marker).count();
        if count < 3 {
            return None;
        }
        let info = &line[count..];
        if marker == b'`' && info.contains('`') {
            return None;
        }
        let language = info.split_whitespace().next().unwrap_or_default();
        Some(Self {
            marker,
            count,
            language,
        })
    }

    fn closes(&self, line: &str) -> bool {
        let line = line.trim_start_matches(' ');
        let count = line.bytes().take_while(|byte| *byte == self.marker).count();
        count >= self.count && line[count..].trim().is_empty()
    }
}
