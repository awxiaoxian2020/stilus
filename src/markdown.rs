use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DocStats {
    pub words: usize,
    pub chars: usize,
    pub lines: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    pub byte_offset: usize,
    pub content_offset: usize,
}

pub fn stats(text: &str) -> DocStats {
    let mut words = 0usize;
    let mut in_word = false;

    for ch in text.chars() {
        if is_cjk(ch) {
            words += 1;
            in_word = false;
        } else if ch.is_alphanumeric() {
            if !in_word {
                words += 1;
                in_word = true;
            }
        } else {
            in_word = false;
        }
    }

    let chars = text.chars().filter(|ch| !ch.is_whitespace()).count();
    let lines = if text.is_empty() {
        1
    } else {
        text.lines().count().max(1)
    };

    DocStats {
        words,
        chars,
        lines,
    }
}

pub fn headings(text: &str) -> Vec<Heading> {
    let mut result = Vec::new();
    let mut in_fence = false;
    let mut offset = 0usize;

    for line in text.split_inclusive('\n') {
        let content = line.strip_suffix('\n').unwrap_or(line);
        let trimmed = content.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
        } else if !in_fence {
            if let Some((level, prefix_len)) = heading_marker(trimmed) {
                let indent_len = content.len() - trimmed.len();
                let line_offset = offset + indent_len;
                result.push(Heading {
                    level,
                    text: trim_heading_title(&trimmed[prefix_len..]),
                    byte_offset: line_offset,
                    content_offset: line_offset + prefix_len,
                });
            }
        }
        offset += line.len();
    }

    result
}

pub fn find_matches(text: &str, query: &str, case_sensitive: bool) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }

    if case_sensitive {
        return text
            .match_indices(query)
            .map(|(start, matched)| start..start + matched.len())
            .collect();
    }

    let query_chars: Vec<char> = query.chars().collect();
    let text_chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut matches = Vec::new();
    let mut start = 0usize;

    while start + query_chars.len() <= text_chars.len() {
        let hit = query_chars.iter().enumerate().all(|(offset, query_char)| {
            let text_char = text_chars[start + offset].1;
            text_char == *query_char || text_char.to_lowercase().eq(query_char.to_lowercase())
        });

        if hit {
            let byte_start = text_chars[start].0;
            let end = start + query_chars.len();
            let byte_end = text_chars
                .get(end)
                .map(|(offset, _)| *offset)
                .unwrap_or(text.len());
            matches.push(byte_start..byte_end);
            start = end;
        } else {
            start += 1;
        }
    }

    matches
}

pub fn byte_to_char_index(text: &str, byte_index: usize) -> usize {
    let clamped = byte_index.min(text.len());
    text.char_indices()
        .take_while(|(offset, _)| *offset < clamped)
        .count()
}

pub fn replace_ranges(text: &str, ranges: &[Range<usize>], replacement: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for range in ranges {
        if range.start < cursor || range.end > text.len() {
            continue;
        }
        result.push_str(&text[cursor..range.start]);
        result.push_str(replacement);
        cursor = range.end;
    }
    result.push_str(&text[cursor..]);
    result
}

fn heading_marker(line: &str) -> Option<(u8, usize)> {
    let level = line.bytes().take_while(|byte| *byte == b'#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = &line[level..];
    if rest.is_empty() {
        Some((level as u8, level))
    } else if rest.starts_with(' ') {
        Some((level as u8, level + 1))
    } else {
        None
    }
}

fn trim_heading_title(raw: &str) -> String {
    let trimmed = raw.trim();
    let end = trimmed.trim_end();
    let hash_count = end.chars().rev().take_while(|ch| *ch == '#').count();
    if hash_count == 0 {
        return end.to_owned();
    }
    let without_hashes = &end[..end.len() - hash_count];
    let preceded_by_space = without_hashes
        .chars()
        .next_back()
        .is_some_and(char::is_whitespace);
    if without_hashes.is_empty() || preceded_by_space {
        without_hashes.trim_end().to_owned()
    } else {
        end.to_owned()
    }
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_mixed_chinese_and_english() {
        let stats = stats("你好，Stilus 2.0");
        assert_eq!(stats.words, 5);
        assert_eq!(stats.chars, 12);
        assert_eq!(stats.lines, 1);
    }

    #[test]
    fn counts_lines_and_empty_documents() {
        assert_eq!(
            stats(""),
            DocStats {
                words: 0,
                chars: 0,
                lines: 1
            }
        );
        let stats = stats("hello world\n\nfoo");
        assert_eq!(stats.words, 3);
        assert_eq!(stats.lines, 3);
    }

    #[test]
    fn extracts_headings_outside_code_fences() {
        let text = "intro\n\n## 二级 ##\n\n```md\n# 代码里的标题\n```\n\n### C# 标题\n";
        let headings = headings(text);
        assert_eq!(headings.len(), 2);
        assert_eq!(headings[0].level, 2);
        assert_eq!(headings[0].text, "二级");
        assert_eq!(headings[0].byte_offset, 7);
        assert_eq!(headings[0].content_offset, 10);
        assert_eq!(headings[1].level, 3);
        assert_eq!(headings[1].text, "C# 标题");
    }

    #[test]
    fn finds_matches_case_sensitively_and_insensitively() {
        let text = "Rust rust RUST 中文 Rust";
        assert_eq!(find_matches(text, "Rust", true).len(), 2);
        assert_eq!(find_matches(text, "rust", false).len(), 4);
        assert_eq!(find_matches(text, "中文", false), vec![15..21]);
        assert!(find_matches(text, "", false).is_empty());
    }

    #[test]
    fn converts_byte_offsets_to_character_indices() {
        let text = "你好a世界";
        assert_eq!(byte_to_char_index(text, 0), 0);
        assert_eq!(byte_to_char_index(text, 6), 2);
        assert_eq!(byte_to_char_index(text, 7), 3);
        assert_eq!(byte_to_char_index(text, usize::MAX), 5);
    }

    #[test]
    fn replaces_all_ranges_at_once() {
        assert_eq!(
            replace_ranges("one two one", &[0..3, 8..11], "1"),
            "1 two 1"
        );
        let chinese_range = 0..6usize;
        assert_eq!(
            replace_ranges("你好世界", std::slice::from_ref(&chinese_range), "Hi"),
            "Hi世界"
        );
        assert_eq!(replace_ranges("unchanged", &[], "x"), "unchanged");
    }
}
