use std::ops::Range;

use crate::editor::InlineFormat;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkdownCommand {
    Bold,
    Italic,
    Underline,
    Strike,
    InlineCode,
    InlineMath,
    Superscript,
    Subscript,
    Link,
    Image,
    Footnote,
    ClearFormat,
    Paragraph,
    Heading(u8),
    Quote,
    BulletList,
    OrderedList,
    TaskList,
    CodeBlock,
    MathBlock,
    Table,
    Rule,
}

impl MarkdownCommand {
    pub fn inline_format(self) -> Option<InlineFormat> {
        match self {
            Self::Bold => Some(InlineFormat::Bold),
            Self::Italic => Some(InlineFormat::Italic),
            Self::Underline => Some(InlineFormat::Underline),
            Self::Strike => Some(InlineFormat::Strike),
            Self::InlineCode => Some(InlineFormat::Code),
            Self::InlineMath => Some(InlineFormat::Math),
            Self::Superscript => Some(InlineFormat::Superscript),
            Self::Subscript => Some(InlineFormat::Subscript),
            _ => None,
        }
    }

    pub fn is_block(self) -> bool {
        matches!(
            self,
            Self::Paragraph
                | Self::Heading(_)
                | Self::Quote
                | Self::BulletList
                | Self::OrderedList
                | Self::TaskList
                | Self::CodeBlock
                | Self::MathBlock
                | Self::Table
                | Self::Rule
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionScope {
    Active,
    TableCell { row: usize, col: usize },
    Document,
}

#[derive(Clone, Debug)]
pub struct SelectionTarget {
    pub scope: SelectionScope,
    pub range: Range<usize>,
}

#[derive(Clone, Debug)]
pub struct TextEditResult {
    pub text: String,
    pub selection: Range<usize>,
}

pub fn apply_block_command(text: &str, command: MarkdownCommand) -> String {
    if !command.is_block() {
        return text.to_owned();
    }

    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    match command {
        MarkdownCommand::Paragraph => {
            let mut unwrapped = strip_code_or_math_fence(&lines);
            for line in &mut unwrapped {
                *line = strip_block_prefix(line);
            }
            return unwrapped.join("\n");
        }
        MarkdownCommand::Heading(level) => {
            let mut unwrapped = strip_code_or_math_fence(&lines);
            let index = unwrapped
                .iter()
                .position(|line| !line.trim().is_empty())
                .unwrap_or(0);
            let content = strip_block_prefix(&unwrapped[index]);
            let content = content.trim_start();
            unwrapped[index] =
                format!("{} {}", "#".repeat(usize::from(level).clamp(1, 6)), content);
            return unwrapped.join("\n");
        }
        MarkdownCommand::Quote => {
            toggle_quote(&mut lines);
        }
        MarkdownCommand::BulletList => {
            toggle_list(&mut lines, ListKind::Bullet);
        }
        MarkdownCommand::OrderedList => {
            toggle_list(&mut lines, ListKind::Ordered);
        }
        MarkdownCommand::TaskList => {
            toggle_list(&mut lines, ListKind::Task);
        }
        MarkdownCommand::CodeBlock => {
            return toggle_fence(text, "```");
        }
        MarkdownCommand::MathBlock => {
            return toggle_fence(text, "$$");
        }
        MarkdownCommand::Table | MarkdownCommand::Rule => {}
        _ => {}
    }
    lines.join("\n")
}

fn toggle_quote(lines: &mut [String]) {
    let non_empty: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(index, _)| index)
        .collect();
    if non_empty.is_empty() {
        return;
    }
    let all_quoted = non_empty
        .iter()
        .all(|index| lines[*index].trim_start().starts_with('>'));
    for index in non_empty {
        let line = &lines[index];
        if all_quoted {
            let trimmed = line.trim_start();
            let rest = trimmed[1..].strip_prefix(' ').unwrap_or(&trimmed[1..]);
            let indent = &line[..line.len() - trimmed.len()];
            lines[index] = format!("{indent}{rest}");
        } else {
            lines[index] = format!("> {}", line);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListKind {
    Bullet,
    Ordered,
    Task,
}

fn toggle_list(lines: &mut [String], kind: ListKind) {
    let indices: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(index, _)| index)
        .collect();
    if indices.is_empty() {
        return;
    }
    let all = indices
        .iter()
        .all(|index| list_kind_of(&lines[*index]) == Some(kind));
    let mut number = 0usize;
    for index in indices {
        let line = lines[index].clone();
        let trimmed = line.trim_start();
        let indent_len = line.len() - trimmed.len();
        let indent = &line[..indent_len];
        let content = strip_list_marker(trimmed);
        if all {
            lines[index] = format!("{indent}{content}");
        } else {
            let marker = match kind {
                ListKind::Bullet => "- ".to_owned(),
                ListKind::Ordered => {
                    number += 1;
                    format!("{number}. ")
                }
                ListKind::Task => "- [ ] ".to_owned(),
            };
            lines[index] = format!("{indent}{marker}{content}");
        }
    }
}

fn list_kind_of(line: &str) -> Option<ListKind> {
    let line = line.trim_start();
    if line.starts_with("- [ ] ") || line.starts_with("- [x] ") || line.starts_with("- [X] ") {
        return Some(ListKind::Task);
    }
    if line.starts_with("- ") || line.starts_with("* ") || line.starts_with("+ ") {
        return Some(ListKind::Bullet);
    }
    let digits = line
        .bytes()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digits > 0 {
        let rest = &line[digits..];
        if rest.starts_with(". ") || rest.starts_with(") ") {
            return Some(ListKind::Ordered);
        }
    }
    None
}

fn strip_list_marker(line: &str) -> String {
    let line = line.trim_start();
    if let Some(rest) = line
        .strip_prefix("- [ ] ")
        .or_else(|| line.strip_prefix("- [x] "))
        .or_else(|| line.strip_prefix("- [X] "))
    {
        return rest.to_owned();
    }
    if let Some(rest) = line
        .strip_prefix("- ")
        .or_else(|| line.strip_prefix("* "))
        .or_else(|| line.strip_prefix("+ "))
    {
        return rest.to_owned();
    }
    let digits = line
        .bytes()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digits > 0 {
        let rest = &line[digits..];
        if let Some(rest) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return rest.to_owned();
        }
    }
    line.to_owned()
}

fn strip_block_prefix(line: &str) -> String {
    let indent_len = line.len() - line.trim_start().len();
    let indent = &line[..indent_len];
    let mut content = line.trim_start();
    loop {
        if let Some(rest) = content.strip_prefix('>') {
            content = rest.strip_prefix(' ').unwrap_or(rest);
            continue;
        }
        let hashes = content.bytes().take_while(|byte| *byte == b'#').count();
        if (1..=6).contains(&hashes) {
            let rest = &content[hashes..];
            if let Some(rest) = rest.strip_prefix(' ') {
                content = rest;
                continue;
            }
        }
        let unmarked = strip_list_marker(content);
        if unmarked.len() < content.len() {
            content = content[content.len() - unmarked.len()..].trim_start();
            continue;
        }
        break;
    }
    format!("{indent}{content}")
}

fn strip_code_or_math_fence(lines: &[String]) -> Vec<String> {
    if lines.len() >= 2 {
        let first = lines[0].trim();
        let last = lines[lines.len() - 1].trim();
        if (first.starts_with("```") && last == "```") || (first == "$$" && last == "$$") {
            return lines[1..lines.len() - 1].to_vec();
        }
    }
    lines.to_vec()
}

fn toggle_fence(text: &str, fence: &str) -> String {
    let trimmed = text.trim_matches('\n');
    if trimmed == fence {
        return String::new();
    }
    if trimmed.starts_with(fence)
        && trimmed
            .lines()
            .last()
            .is_some_and(|line| line.trim() == fence)
    {
        let lines: Vec<&str> = trimmed.lines().collect();
        return lines[1..lines.len() - 1].join("\n");
    }
    format!("{fence}\n{trimmed}\n{fence}")
}

pub fn wrap_link(text: &str, range: Range<usize>, image: bool) -> Option<TextEditResult> {
    let start = range.start.min(text.len());
    let end = range.end.min(text.len());
    if start > end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
        return None;
    }
    let label = &text[start..end];
    let prefix = if image { "![" } else { "[" };
    let middle = "](";
    let url_start = start + prefix.len() + label.len() + middle.len();
    let mut new = String::with_capacity(text.len() + prefix.len() + middle.len() + 9);
    new.push_str(&text[..start]);
    new.push_str(prefix);
    new.push_str(label);
    new.push_str(middle);
    new.push_str("https://");
    new.push(')');
    new.push_str(&text[end..]);
    Some(TextEditResult {
        text: new,
        selection: url_start..url_start + "https://".len(),
    })
}

pub fn clear_inline_format(text: &str, range: Range<usize>) -> Option<TextEditResult> {
    let start = range.start.min(text.len());
    let end = range.end.min(text.len());
    if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
        return None;
    }
    let mut before = text[..start].to_owned();
    let mut selected = text[start..end].to_owned();
    let mut after = text[end..].to_owned();

    for (open, close) in [
        ("**", "**"),
        ("__", "__"),
        ("~~", "~~"),
        ("<u>", "</u>"),
        ("*", "*"),
        ("_", "_"),
    ] {
        if before.ends_with(open) && after.starts_with(close) {
            before.truncate(before.len() - open.len());
            after = after[close.len()..].to_owned();
        }
        selected = selected.replace(open, "").replace(close, "");
    }
    selected = selected.replace(['`', '$'], "");
    let new_start = before.len();
    let new_end = new_start + selected.len();
    before.push_str(&selected);
    before.push_str(&after);
    Some(TextEditResult {
        text: before,
        selection: new_start..new_end,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_headings_and_strips_them() {
        assert_eq!(
            apply_block_command("hello", MarkdownCommand::Heading(2)),
            "## hello"
        );
        assert_eq!(
            apply_block_command("## hello", MarkdownCommand::Paragraph),
            "hello"
        );
    }

    #[test]
    fn toggles_lists_and_quotes() {
        assert_eq!(
            apply_block_command("one\ntwo", MarkdownCommand::BulletList),
            "- one\n- two"
        );
        assert_eq!(
            apply_block_command("- one\n- two", MarkdownCommand::BulletList),
            "one\ntwo"
        );
        assert_eq!(
            apply_block_command("one\ntwo", MarkdownCommand::OrderedList),
            "1. one\n2. two"
        );
        assert_eq!(
            apply_block_command("one\ntwo", MarkdownCommand::Quote),
            "> one\n> two"
        );
        assert_eq!(
            apply_block_command("> one\n> two", MarkdownCommand::Quote),
            "one\ntwo"
        );
    }

    #[test]
    fn wraps_and_unwraps_code_and_math_blocks() {
        assert_eq!(
            apply_block_command("fn main() {}", MarkdownCommand::CodeBlock),
            "```\nfn main() {}\n```"
        );
        assert_eq!(
            apply_block_command("```\nfn main() {}\n```", MarkdownCommand::CodeBlock),
            "fn main() {}"
        );
        assert_eq!(
            apply_block_command("x^2", MarkdownCommand::MathBlock),
            "$$\nx^2\n$$"
        );
    }

    #[test]
    fn clears_inline_markers_around_and_inside_the_selection() {
        let result = clear_inline_format("a**bold**c", 3..7).expect("clear");
        assert_eq!(result.text, "aboldc");
        assert_eq!(&result.text[result.selection], "bold");
        let result = clear_inline_format("a<u>line</u>c", 4..8).expect("clear");
        assert_eq!(result.text, "alinec");
        assert_eq!(&result.text[result.selection], "line");
    }

    #[test]
    fn builds_link_and_image_templates() {
        let link = wrap_link("hello", 1..4, false).expect("link");
        assert_eq!(link.text, "h[ell](https://)o");
        assert_eq!(&link.text[link.selection.clone()], "https://");
        let image = wrap_link("hello", 1..4, true).expect("image");
        assert_eq!(image.text, "h![ell](https://)o");
    }
}
