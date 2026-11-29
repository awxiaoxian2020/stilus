use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    Heading(u8),
    List,
    Quote,
    Code,
    Table,
    Rule,
    Html,
    Footnote,
    DefinitionList,
    Metadata,
    Math,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    pub source: String,
    pub range: Range<usize>,
}

pub fn parse_blocks(text: &str) -> Vec<Block> {
    let math_ranges = display_math_ranges(text);
    let mut blocks = Vec::new();
    let mut cursor = 0;
    for range in math_ranges {
        parse_markdown_segment(&text[cursor..range.start], cursor, &mut blocks);
        blocks.push(Block {
            kind: BlockKind::Math,
            source: text[range.clone()].to_owned(),
            range: range.clone(),
        });
        cursor = range.end;
    }
    parse_markdown_segment(&text[cursor..], cursor, &mut blocks);
    blocks
}

fn parse_markdown_segment(text: &str, offset: usize, blocks: &mut Vec<Block>) {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_GFM);
    options.insert(Options::ENABLE_SUPERSCRIPT);
    options.insert(Options::ENABLE_SUBSCRIPT);
    options.insert(Options::ENABLE_MATH);

    let mut current: Option<(BlockKind, usize)> = None;
    let mut list_depth = 0usize;
    let mut quote_depth = 0usize;

    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        match &event {
            Event::Start(tag) => {
                if matches!(tag, Tag::List(_)) {
                    list_depth += 1;
                } else if matches!(tag, Tag::BlockQuote(_)) {
                    quote_depth += 1;
                }
                if current.is_none() {
                    if let Some(kind) = block_start_kind(tag) {
                        current = Some((kind, range.start));
                    }
                }
            }
            Event::End(end) => {
                if matches!(end, TagEnd::List(_)) {
                    list_depth = list_depth.saturating_sub(1);
                } else if matches!(end, TagEnd::BlockQuote(_)) {
                    quote_depth = quote_depth.saturating_sub(1);
                }
                if let Some((kind, start)) = current {
                    let ends = match kind {
                        BlockKind::List => matches!(end, TagEnd::List(_)) && list_depth == 0,
                        BlockKind::Quote => {
                            matches!(end, TagEnd::BlockQuote(_)) && quote_depth == 0
                        }
                        _ => block_ends(kind, end),
                    };
                    if ends {
                        push_block(text, offset, blocks, kind, start..range.end);
                        current = None;
                    }
                }
            }
            Event::Rule => {
                if current.is_none() {
                    push_block(text, offset, blocks, BlockKind::Rule, range);
                }
            }
            Event::Html(_) if current.is_none() => {
                push_block(text, offset, blocks, BlockKind::Html, range);
            }
            _ => {}
        }
    }

    if let Some((kind, start)) = current {
        push_block(text, offset, blocks, kind, start..text.len());
    }
}

fn display_math_ranges(text: &str) -> Vec<Range<usize>> {
    let mut lines: Vec<(usize, usize, &str)> = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        let end = start + line.len();
        lines.push((start, end, line));
        start = end + 1;
    }

    let mut ranges = Vec::new();
    let mut in_fence = false;
    let mut index = 0;
    while index < lines.len() {
        let (line_start, _, line) = lines[index];
        if line.starts_with("```") || line.starts_with("~~~") {
            in_fence = !in_fence;
            index += 1;
            continue;
        }
        if in_fence {
            index += 1;
            continue;
        }

        if let Some(close_index) = display_math_close(&lines, index) {
            let block_end = lines[close_index].1;
            if is_display_math_block(&text[line_start..block_end]) {
                ranges.push(line_start..block_end);
                index = close_index + 1;
                continue;
            }
        }
        index += 1;
    }
    ranges
}

fn display_math_close(lines: &[(usize, usize, &str)], index: usize) -> Option<usize> {
    let line = lines[index].2;
    for (open, close) in [("$$", "$$"), ("\\[", "\\]")] {
        if !line.starts_with(open) {
            continue;
        }
        if line[open.len()..].trim_end().ends_with(close) {
            return Some(index);
        }
        if let Some(offset) = lines[index + 1..]
            .iter()
            .position(|(_, _, candidate)| candidate.trim_end().ends_with(close))
        {
            return Some(index + 1 + offset);
        }
    }
    None
}

fn is_display_math_block(source: &str) -> bool {
    let trimmed = source.trim();
    for (open, close) in [("$$", "$$"), ("\\[", "\\]")] {
        if let Some(inner) = trimmed
            .strip_prefix(open)
            .and_then(|rest| rest.strip_suffix(close))
        {
            if !inner.trim().is_empty() {
                return true;
            }
        }
    }
    false
}

pub fn block_index_at(blocks: &[Block], byte_offset: usize) -> Option<usize> {
    blocks
        .iter()
        .rposition(|block| block.range.start <= byte_offset)
}

fn block_start_kind(tag: &Tag<'_>) -> Option<BlockKind> {
    match tag {
        Tag::Paragraph => Some(BlockKind::Paragraph),
        Tag::Heading { level, .. } => Some(BlockKind::Heading(*level as u8)),
        Tag::List(_) => Some(BlockKind::List),
        Tag::BlockQuote(_) => Some(BlockKind::Quote),
        Tag::CodeBlock(_) => Some(BlockKind::Code),
        Tag::Table(_) => Some(BlockKind::Table),
        Tag::HtmlBlock => Some(BlockKind::Html),
        Tag::FootnoteDefinition(_) => Some(BlockKind::Footnote),
        Tag::DefinitionList => Some(BlockKind::DefinitionList),
        Tag::MetadataBlock(_) => Some(BlockKind::Metadata),
        _ => None,
    }
}

fn block_ends(kind: BlockKind, end: &TagEnd) -> bool {
    match kind {
        BlockKind::Paragraph => matches!(end, TagEnd::Paragraph),
        BlockKind::Heading(_) => matches!(end, TagEnd::Heading(_)),
        BlockKind::List | BlockKind::Quote => false,
        BlockKind::Code => matches!(end, TagEnd::CodeBlock),
        BlockKind::Table => matches!(end, TagEnd::Table),
        BlockKind::Html => matches!(end, TagEnd::HtmlBlock),
        BlockKind::Footnote => matches!(end, TagEnd::FootnoteDefinition),
        BlockKind::DefinitionList => matches!(end, TagEnd::DefinitionList),
        BlockKind::Metadata => matches!(end, TagEnd::MetadataBlock(_)),
        BlockKind::Rule | BlockKind::Math => false,
    }
}

fn push_block(
    text: &str,
    offset: usize,
    blocks: &mut Vec<Block>,
    kind: BlockKind,
    range: Range<usize>,
) {
    let mut start = range.start.min(text.len());
    let mut end = range.end.min(text.len());
    while end > start && text.as_bytes()[end - 1] == b'\n' {
        end -= 1;
    }
    while start < end && text.as_bytes()[start] == b'\n' {
        start += 1;
    }
    if start >= end {
        return;
    }
    blocks.push(Block {
        kind,
        source: text[start..end].to_owned(),
        range: offset + start..offset + end,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_block_kinds_with_source_ranges() {
        let text = "# 标题\n\n第一段 **粗体**\n\n- one\n- two\n\n> 引用\n\n```rust\nfn main() {}\n```\n\n---\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n";
        let blocks = parse_blocks(text);
        let kinds: Vec<BlockKind> = blocks.iter().map(|block| block.kind).collect();
        assert_eq!(
            kinds,
            vec![
                BlockKind::Heading(1),
                BlockKind::Paragraph,
                BlockKind::List,
                BlockKind::Quote,
                BlockKind::Code,
                BlockKind::Rule,
                BlockKind::Table,
            ]
        );
        assert_eq!(blocks[0].source, "# 标题");
        assert!(blocks[1].source.contains("**粗体**"));
        assert!(blocks[2].source.contains("- one"));
        assert!(blocks[3].source.starts_with(">"));
        assert!(blocks[4].source.starts_with("```rust"));
        assert_eq!(blocks[5].source, "---");
        for block in &blocks {
            assert_eq!(&text[block.range.clone()], block.source);
            assert!(!block.source.ends_with('\n'));
        }
    }

    #[test]
    fn nested_structures_stay_in_one_block() {
        let text = "- first\n  - nested\n  - nested two\n- second\n\n> quote\n> paragraph\n\n```md\n# not a block\n```\n";
        let blocks = parse_blocks(text);
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0].kind, BlockKind::List);
        assert!(blocks[0].source.contains("- nested"));
        assert_eq!(blocks[1].kind, BlockKind::Quote);
        assert_eq!(blocks[2].kind, BlockKind::Code);
        assert!(!blocks
            .iter()
            .any(|block| block.kind == BlockKind::Heading(1)));
    }

    #[test]
    fn parses_task_lists_and_setext_headings() {
        let text = "- [ ] todo\n- [x] done\n\n标题\n===\n";
        let blocks = parse_blocks(text);
        assert_eq!(blocks[0].kind, BlockKind::List);
        assert_eq!(blocks[1].kind, BlockKind::Heading(1));
        assert_eq!(blocks[1].source, "标题\n===");
    }

    #[test]
    fn outer_list_keeps_items_after_nested_list() {
        let text = "1. 一\n2. 二\n   - 子\n3. 三\n\n> 引用\n> > 嵌套引用\n> 结尾\n";
        let blocks = parse_blocks(text);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].kind, BlockKind::List);
        assert!(blocks[0].source.contains("3. 三"));
        assert_eq!(blocks[1].kind, BlockKind::Quote);
        assert!(blocks[1].source.contains("结尾"));
    }

    #[test]
    fn paragraph_between_lists_splits_into_three_blocks() {
        let blocks = parse_blocks("- one\n\nnew\n\n- three");
        let kinds: Vec<BlockKind> = blocks.iter().map(|block| block.kind).collect();
        assert_eq!(
            kinds,
            vec![BlockKind::List, BlockKind::Paragraph, BlockKind::List]
        );
    }

    #[test]
    fn empty_text_has_no_blocks() {
        assert!(parse_blocks("").is_empty());
        assert!(parse_blocks("\n\n").is_empty());
    }

    #[test]
    fn display_math_blocks_stay_together() {
        let text = "$$\n\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}\n=\n\\begin{pmatrix} x \\\\ y \\end{pmatrix}\n$$";
        let blocks = parse_blocks(text);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].kind, BlockKind::Math);
        assert!(blocks[0].source.starts_with("$$"));
        assert!(blocks[0].source.ends_with("$$"));
        assert!(blocks[0].source.contains("\n=\n"));
        assert_eq!(&text[blocks[0].range.clone()], blocks[0].source);
    }

    #[test]
    fn detects_display_math_outside_code_fences() {
        let text =
            "```\n$$\nnot math\n$$\n```\n\n$$\nx + y\n$$\n\nInline $a+b$ stays in a paragraph.";
        let blocks = parse_blocks(text);
        let kinds: Vec<BlockKind> = blocks.iter().map(|block| block.kind).collect();
        assert_eq!(
            kinds,
            vec![BlockKind::Code, BlockKind::Math, BlockKind::Paragraph]
        );
        assert!(blocks[1].source.starts_with("$$"));
        assert!(blocks[2].source.contains("$a+b$"));

        let single = parse_blocks("$$\nx\n$$");
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].kind, BlockKind::Math);

        let same_line = parse_blocks("$$x^2$$");
        assert_eq!(same_line.len(), 1);
        assert_eq!(same_line[0].kind, BlockKind::Math);

        let bracket = parse_blocks("\\[\nx^2\n\\]");
        assert_eq!(bracket.len(), 1);
        assert_eq!(bracket[0].kind, BlockKind::Math);
    }

    #[test]
    fn parses_hostile_text_without_panicking() {
        let samples = vec![
            "\0#\0".to_owned(),
            "#\r\n\r\n- \0\n- \u{1}".to_owned(),
            "\u{feff}# BOM heading".to_owned(),
            "\u{202e}reordered **\u{202c}text**".to_owned(),
            "👨‍👩‍👧‍👦 e\u{301}\n\n- [x] ✅".to_owned(),
            "```\nunclosed fence\n\n# not a heading".to_owned(),
            "| a | b |\n| - | - |\n| \u{0} | 🧪 |".to_owned(),
            "#".repeat(2000),
            ">".repeat(2000),
            "\r\n\r\n\r".to_owned(),
            "text\u{2028}separator\u{2029}".to_owned(),
            "**[]()![](`~~ > - #".to_owned(),
        ];
        for sample in &samples {
            let blocks = parse_blocks(sample);
            for block in blocks {
                assert!(sample.is_char_boundary(block.range.start));
                assert!(sample.is_char_boundary(block.range.end));
                assert_eq!(&sample[block.range.clone()], block.source);
            }
        }
    }

    #[test]
    fn finds_block_for_offset() {
        let text = "one\n\ntwo three\n";
        let blocks = parse_blocks(text);
        assert_eq!(block_index_at(&blocks, 0), Some(0));
        assert_eq!(block_index_at(&blocks, 3), Some(0));
        assert_eq!(block_index_at(&blocks, 5), Some(1));
        assert_eq!(block_index_at(&blocks, text.len()), Some(1));
    }
}
