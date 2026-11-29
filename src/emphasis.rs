use std::ops::Range;

const CJK_PUNCTUATION: &str = "，。；：？！、（）【】《》〈〉「」『』〔〕〖〗〘〚〛〙‘’“”…—–～·";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub range: Range<usize>,
    pub open: Range<usize>,
    pub close: Range<usize>,
    pub fix_open: bool,
    pub fix_close: bool,
}

pub fn scan(text: &str) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut in_fence = false;
    let mut line_start = 0usize;

    for line in text.split_inclusive('\n') {
        let content = line.strip_suffix('\n').unwrap_or(line);
        let trimmed = content.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            line_start += line.len();
            continue;
        }
        if !in_fence {
            scan_line(text, content, line_start, &mut issues);
        }
        line_start += line.len();
    }

    issues
}

fn scan_line(text: &str, line: &str, line_start: usize, issues: &mut Vec<Issue>) {
    let mut markers = Vec::new();
    let mut index = 0usize;
    let mut in_code = false;

    while index < line.len() {
        if line[index..].starts_with('`') {
            in_code = !in_code;
            index += 1;
            continue;
        }
        if in_code {
            index += next_char_len(line, index);
            continue;
        }
        if line[index..].starts_with("**")
            && !is_escaped(line, index)
            && line.as_bytes().get(index + 2) != Some(&b'*')
            && (index == 0 || line.as_bytes()[index - 1] != b'*')
        {
            markers.push(line_start + index..line_start + index + 2);
            index += 2;
            continue;
        }
        index += next_char_len(line, index);
    }

    for pair in markers.chunks_exact(2) {
        let open = pair[0].clone();
        let close = pair[1].clone();
        if close.start <= open.end {
            continue;
        }
        let before_open = text[..open.start].chars().next_back();
        let after_open = text[open.end..].chars().next();
        let before_close = text[..close.start].chars().next_back();
        let after_close = text[close.end..].chars().next();

        let can_open = left_flanking(after_open, before_open);
        let can_close = right_flanking(before_close, after_close);
        let fix_open = !can_open
            && after_open.is_some_and(is_cjk_punctuation)
            && before_open.is_some_and(|c| !c.is_whitespace() && !is_punctuation(c));
        let fix_close = !can_close
            && before_close.is_some_and(is_cjk_punctuation)
            && after_close.is_some_and(|c| !c.is_whitespace() && !is_punctuation(c));

        if fix_open || fix_close {
            issues.push(Issue {
                range: open.start..close.end,
                open,
                close,
                fix_open,
                fix_close,
            });
        }
    }
}

pub fn line_bounds(text: &str, byte: usize) -> Range<usize> {
    let byte = byte.min(text.len());
    let start = text[..byte].rfind('\n').map_or(0, |index| index + 1);
    let end = text[byte..]
        .find('\n')
        .map_or(text.len(), |index| byte + index);
    start..end
}

pub fn fix(text: &mut String, issues: &[Issue]) -> usize {
    let mut positions = Vec::new();
    let mut fixed = 0usize;
    for issue in issues {
        if issue.fix_open {
            positions.push(issue.open.start);
        }
        if issue.fix_close {
            positions.push(issue.close.end);
        }
        if issue.fix_open || issue.fix_close {
            fixed += 1;
        }
    }
    positions.sort_unstable();
    positions.dedup();
    for position in positions.into_iter().rev() {
        text.insert(position, ' ');
    }
    fixed
}

pub(crate) fn can_open(marker: char, before: Option<char>, after: Option<char>) -> bool {
    let left = left_flanking(after, before);
    if marker == '_' {
        let right = right_flanking(before, after);
        left && (!right || before.is_some_and(is_punctuation))
    } else {
        left
    }
}

pub(crate) fn can_close(marker: char, before: Option<char>, after: Option<char>) -> bool {
    let right = right_flanking(before, after);
    if marker == '_' {
        let left = left_flanking(after, before);
        right && (!left || after.is_some_and(is_punctuation))
    } else {
        right
    }
}

fn left_flanking(after: Option<char>, before: Option<char>) -> bool {
    let Some(after) = after else {
        return false;
    };
    if after.is_whitespace() {
        return false;
    }
    if !is_punctuation(after) {
        return true;
    }
    before.is_none_or(|c| c.is_whitespace() || is_punctuation(c))
}

fn right_flanking(before: Option<char>, after: Option<char>) -> bool {
    let Some(before) = before else {
        return false;
    };
    if before.is_whitespace() {
        return false;
    }
    if !is_punctuation(before) {
        return true;
    }
    after.is_none_or(|c| c.is_whitespace() || is_punctuation(c))
}

fn is_cjk_punctuation(c: char) -> bool {
    CJK_PUNCTUATION.contains(c)
}

fn is_punctuation(c: char) -> bool {
    c.is_ascii_punctuation() || is_cjk_punctuation(c)
}

fn is_escaped(line: &str, index: usize) -> bool {
    let mut backslashes = 0usize;
    let mut cursor = index;
    while cursor > 0 && line.as_bytes()[cursor - 1] == b'\\' {
        backslashes += 1;
        cursor -= 1;
    }
    backslashes % 2 == 1
}

fn next_char_len(text: &str, index: usize) -> usize {
    text[index..].chars().next().map_or(1, char::len_utf8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_both_broken_boundaries() {
        let text = "这是**（重点）**内容";
        let issues = scan(text);
        assert_eq!(issues.len(), 1);
        assert!(issues[0].fix_open);
        assert!(issues[0].fix_close);
        assert_eq!(&text[issues[0].range.clone()], "**（重点）**");
    }

    #[test]
    fn finds_a_broken_closing_boundary() {
        let text = "**加粗（注释）**后文";
        let issues = scan(text);
        assert_eq!(issues.len(), 1);
        assert!(!issues[0].fix_open);
        assert!(issues[0].fix_close);
    }

    #[test]
    fn ignores_valid_spans_and_punctuation_outside_markers() {
        for text in [
            "中文**加粗**中文",
            "**加粗（注释）**。后文",
            "**加粗（注释）** 后文",
            "**加粗**（注释）后文",
            "这是 **（重点）** 内容",
        ] {
            assert!(scan(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn ignores_code_and_escaped_markers() {
        for text in [
            "`**加粗（注释）**`后文",
            "```\n**加粗（注释）**后文\n```",
            r"\*\*加粗（注释）\*\*后文",
        ] {
            assert!(scan(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn finds_the_line_containing_an_issue() {
        let text = "第一行\n这是**（重点）**内容\n第三行";
        let issue = &scan(text)[0];
        let line = line_bounds(text, issue.range.start);
        assert_eq!(&text[line], "这是**（重点）**内容");
    }

    #[test]
    fn fixes_by_inserting_spaces_only_where_needed() {
        let mut text = "这是**（重点）**内容；**加粗（注释）**后文".to_owned();
        let issues = scan(&text);
        assert_eq!(issues.len(), 2);
        assert_eq!(fix(&mut text, &issues), 2);
        assert_eq!(text, "这是 **（重点）** 内容；**加粗（注释）** 后文");
        assert!(scan(&text).is_empty());
    }
}
