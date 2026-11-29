use std::sync::Arc;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    pub superscript: bool,
    pub subscript: bool,
    pub code: bool,
    pub link: bool,
    pub link_url: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text { text: String, style: Style },
    Math { latex: String, display: bool },
    Image { src: String, alt: String },
    Checkbox { checked: bool },
    Footnote(String),
    HardBreak,
}

#[derive(Clone, Debug)]
pub enum Block {
    Paragraph(Vec<Inline>),
    Heading(u8, Vec<Inline>),
    List {
        ordered: bool,
        start: u64,
        items: Vec<ListItem>,
    },
    Quote(Vec<Block>),
    Code {
        text: String,
        language: String,
    },
    Table {
        aligns: Vec<Alignment>,
        header: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
    Rule,
    Html(String),
}

#[derive(Clone, Debug, Default)]
pub struct ListItem {
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug)]
enum Start {
    Paragraph,
    Heading(u8),
    List { ordered: bool, start: u64 },
    Item,
    Quote,
    Code(String),
    Table(Vec<Alignment>),
    TableHead,
    TableRow,
    TableCell,
    Emphasis,
    Strong,
    Strikethrough,
    Superscript,
    Subscript,
    Link(String),
    Image(String),
    Footnote(String),
    Metadata,
    HtmlBlock,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Paragraph,
    Heading,
    List,
    Item,
    Quote,
    Code,
    Table,
    TableHead,
    TableRow,
    TableCell,
    Emphasis,
    Strong,
    Strikethrough,
    Superscript,
    Subscript,
    Link,
    Image,
    Footnote,
    Metadata,
    HtmlBlock,
    Other,
}

#[derive(Clone, Debug)]
enum Ev {
    Start(Start),
    End(End),
    Text(String),
    Code(String),
    Html(String),
    InlineHtml(String),
    InlineMath(String),
    DisplayMath(String),
    SoftBreak,
    HardBreak,
    Rule,
    TaskMarker(bool),
    FootnoteRef(String),
}

pub fn parse(source: &str) -> Vec<Block> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_GFM);
    options.insert(Options::ENABLE_SUPERSCRIPT);
    options.insert(Options::ENABLE_SUBSCRIPT);
    options.insert(Options::ENABLE_MATH);

    let events: Vec<Ev> = Parser::new_ext(source, options).map(own_event).collect();
    let mut cursor = 0;
    let mut blocks = Vec::new();
    parse_blocks(&events, &mut cursor, &mut blocks, 0);
    blocks
}

fn own_event(event: Event<'_>) -> Ev {
    match event {
        Event::Start(tag) => Ev::Start(own_start(tag)),
        Event::End(tag) => Ev::End(own_end(tag)),
        Event::Text(text) => Ev::Text(text.into_string()),
        Event::Code(text) => Ev::Code(text.into_string()),
        Event::Html(text) => Ev::Html(text.into_string()),
        Event::InlineHtml(text) => Ev::InlineHtml(text.into_string()),
        Event::InlineMath(text) => Ev::InlineMath(text.into_string()),
        Event::DisplayMath(text) => Ev::DisplayMath(text.into_string()),
        Event::SoftBreak => Ev::SoftBreak,
        Event::HardBreak => Ev::HardBreak,
        Event::Rule => Ev::Rule,
        Event::TaskListMarker(checked) => Ev::TaskMarker(checked),
        Event::FootnoteReference(name) => Ev::FootnoteRef(name.into_string()),
    }
}

fn own_start(tag: Tag<'_>) -> Start {
    match tag {
        Tag::Paragraph => Start::Paragraph,
        Tag::Heading { level, .. } => Start::Heading(level as u8),
        Tag::List(start) => Start::List {
            ordered: start.is_some(),
            start: start.unwrap_or(1),
        },
        Tag::Item => Start::Item,
        Tag::BlockQuote(_) => Start::Quote,
        Tag::CodeBlock(kind) => Start::Code(match kind {
            CodeBlockKind::Fenced(info) => info
                .split([' ', ','])
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned(),
            CodeBlockKind::Indented => String::new(),
        }),
        Tag::Table(aligns) => Start::Table(aligns),
        Tag::TableHead => Start::TableHead,
        Tag::TableRow => Start::TableRow,
        Tag::TableCell => Start::TableCell,
        Tag::Emphasis => Start::Emphasis,
        Tag::Strong => Start::Strong,
        Tag::Strikethrough => Start::Strikethrough,
        Tag::Superscript => Start::Superscript,
        Tag::Subscript => Start::Subscript,
        Tag::Link { dest_url, .. } => Start::Link(dest_url.into_string()),
        Tag::Image { dest_url, .. } => Start::Image(dest_url.into_string()),
        Tag::FootnoteDefinition(name) => Start::Footnote(name.into_string()),
        Tag::MetadataBlock(_) => Start::Metadata,
        Tag::HtmlBlock => Start::HtmlBlock,
        _ => Start::Other,
    }
}

fn own_end(tag: TagEnd) -> End {
    match tag {
        TagEnd::Paragraph => End::Paragraph,
        TagEnd::Heading(_) => End::Heading,
        TagEnd::List(_) => End::List,
        TagEnd::Item => End::Item,
        TagEnd::BlockQuote(_) => End::Quote,
        TagEnd::CodeBlock => End::Code,
        TagEnd::Table => End::Table,
        TagEnd::TableHead => End::TableHead,
        TagEnd::TableRow => End::TableRow,
        TagEnd::TableCell => End::TableCell,
        TagEnd::Emphasis => End::Emphasis,
        TagEnd::Strong => End::Strong,
        TagEnd::Strikethrough => End::Strikethrough,
        TagEnd::Superscript => End::Superscript,
        TagEnd::Subscript => End::Subscript,
        TagEnd::Link => End::Link,
        TagEnd::Image => End::Image,
        TagEnd::FootnoteDefinition => End::Footnote,
        TagEnd::MetadataBlock(_) => End::Metadata,
        TagEnd::HtmlBlock => End::HtmlBlock,
        _ => End::Other,
    }
}

fn parse_blocks(events: &[Ev], cursor: &mut usize, blocks: &mut Vec<Block>, depth: usize) {
    if depth > 64 {
        *cursor += 1;
        return;
    }
    while *cursor < events.len() {
        match &events[*cursor] {
            Ev::End(_) => return,
            Ev::Start(Start::Paragraph) => {
                *cursor += 1;
                let inlines = parse_inlines(events, cursor, End::Paragraph, false);
                blocks.push(Block::Paragraph(inlines));
            }
            Ev::Start(Start::Heading(level)) => {
                let level = (*level).clamp(1, 6);
                *cursor += 1;
                let inlines = parse_inlines(events, cursor, End::Heading, false);
                blocks.push(Block::Heading(level, inlines));
            }
            Ev::Start(Start::List { ordered, start }) => {
                let ordered = *ordered;
                let start = *start;
                *cursor += 1;
                let mut items = Vec::new();
                while *cursor < events.len() {
                    match &events[*cursor] {
                        Ev::Start(Start::Item) => {
                            *cursor += 1;
                            let mut item = ListItem::default();
                            if events.get(*cursor).is_some_and(is_inline_event) {
                                let inlines = parse_inlines(events, cursor, End::Item, true);
                                if !inlines.is_empty() {
                                    item.blocks.push(Block::Paragraph(inlines));
                                }
                            }
                            let item_done = matches!(
                                events.get(*cursor),
                                None | Some(Ev::End(End::Item))
                                    | Some(Ev::End(End::List))
                                    | Some(Ev::Start(Start::Item))
                            );
                            if !item_done {
                                parse_blocks(events, cursor, &mut item.blocks, depth + 1);
                            }
                            if matches!(events.get(*cursor), Some(Ev::End(End::Item))) {
                                *cursor += 1;
                            }
                            items.push(item);
                        }
                        Ev::End(End::List) => {
                            *cursor += 1;
                            break;
                        }
                        _ => *cursor += 1,
                    }
                }
                blocks.push(Block::List {
                    ordered,
                    start,
                    items,
                });
            }
            Ev::Start(Start::Quote) => {
                *cursor += 1;
                let mut inner = Vec::new();
                parse_blocks(events, cursor, &mut inner, depth + 1);
                if matches!(events.get(*cursor), Some(Ev::End(End::Quote))) {
                    *cursor += 1;
                }
                blocks.push(Block::Quote(inner));
            }
            Ev::Start(Start::Code(language)) => {
                let language = language.clone();
                *cursor += 1;
                let mut text = String::new();
                while *cursor < events.len() {
                    match &events[*cursor] {
                        Ev::Text(t) | Ev::Code(t) => text.push_str(t),
                        Ev::End(End::Code) => {
                            *cursor += 1;
                            break;
                        }
                        _ => {}
                    }
                    *cursor += 1;
                }
                blocks.push(Block::Code { text, language });
            }
            Ev::Start(Start::Table(aligns)) => {
                let aligns = aligns.clone();
                *cursor += 1;
                let mut header = Vec::new();
                let mut rows = Vec::new();
                while *cursor < events.len() {
                    match &events[*cursor] {
                        Ev::Start(Start::TableHead) => {
                            *cursor += 1;
                            while *cursor < events.len() {
                                match &events[*cursor] {
                                    Ev::Start(Start::TableCell) => {
                                        *cursor += 1;
                                        header.push(parse_inlines(
                                            events,
                                            cursor,
                                            End::TableCell,
                                            false,
                                        ));
                                    }
                                    Ev::Start(Start::TableRow) => {
                                        header.extend(parse_table_row(events, cursor));
                                    }
                                    Ev::End(End::TableHead) => {
                                        *cursor += 1;
                                        break;
                                    }
                                    _ => *cursor += 1,
                                }
                            }
                        }
                        Ev::Start(Start::TableRow) => {
                            rows.push(parse_table_row(events, cursor));
                        }
                        Ev::End(End::Table) => {
                            *cursor += 1;
                            break;
                        }
                        _ => *cursor += 1,
                    }
                }
                blocks.push(Block::Table {
                    aligns,
                    header,
                    rows,
                });
            }
            Ev::Start(Start::Footnote(name)) => {
                let name = name.clone();
                *cursor += 1;
                let mut inner = Vec::new();
                parse_blocks(events, cursor, &mut inner, depth + 1);
                if matches!(events.get(*cursor), Some(Ev::End(End::Footnote))) {
                    *cursor += 1;
                }
                blocks.push(Block::Paragraph(vec![Inline::Text {
                    text: format!("{name}."),
                    style: Style::default(),
                }]));
                blocks.extend(inner);
            }
            Ev::Start(Start::Metadata) => {
                *cursor += 1;
                while *cursor < events.len() {
                    if matches!(events[*cursor], Ev::End(End::Metadata)) {
                        *cursor += 1;
                        break;
                    }
                    *cursor += 1;
                }
            }
            Ev::Start(Start::HtmlBlock) => {
                *cursor += 1;
                let mut text = String::new();
                while *cursor < events.len() {
                    match &events[*cursor] {
                        Ev::Html(t) | Ev::Text(t) => text.push_str(t),
                        Ev::End(End::HtmlBlock) => {
                            *cursor += 1;
                            break;
                        }
                        _ => {}
                    }
                    *cursor += 1;
                }
                if !text.trim().is_empty() {
                    blocks.push(Block::Html(text));
                }
            }
            Ev::Rule => {
                *cursor += 1;
                blocks.push(Block::Rule);
            }
            Ev::Html(text) if !text.trim().is_empty() => {
                let text = text.clone();
                *cursor += 1;
                blocks.push(Block::Html(text));
            }
            Ev::Text(_)
            | Ev::Code(_)
            | Ev::InlineMath(_)
            | Ev::DisplayMath(_)
            | Ev::SoftBreak
            | Ev::HardBreak
            | Ev::TaskMarker(_)
            | Ev::FootnoteRef(_) => {
                let inlines = parse_inlines(events, cursor, End::Other, true);
                if !inlines.is_empty() {
                    blocks.push(Block::Paragraph(inlines));
                }
            }
            _ => *cursor += 1,
        }
    }
}

fn parse_table_row(events: &[Ev], cursor: &mut usize) -> Vec<Vec<Inline>> {
    let mut cells = Vec::new();
    *cursor += 1;
    while *cursor < events.len() {
        match &events[*cursor] {
            Ev::Start(Start::TableCell) => {
                *cursor += 1;
                cells.push(parse_inlines(events, cursor, End::TableCell, false));
            }
            Ev::End(End::TableRow) => {
                *cursor += 1;
                break;
            }
            _ => *cursor += 1,
        }
    }
    cells
}

fn is_inline_event(event: &Ev) -> bool {
    matches!(
        event,
        Ev::Text(_)
            | Ev::Code(_)
            | Ev::Html(_)
            | Ev::InlineHtml(_)
            | Ev::InlineMath(_)
            | Ev::DisplayMath(_)
            | Ev::SoftBreak
            | Ev::HardBreak
            | Ev::TaskMarker(_)
            | Ev::FootnoteRef(_)
            | Ev::Start(Start::Emphasis)
            | Ev::Start(Start::Strong)
            | Ev::Start(Start::Strikethrough)
            | Ev::Start(Start::Superscript)
            | Ev::Start(Start::Subscript)
            | Ev::Start(Start::Link(_))
            | Ev::Start(Start::Image(_))
    )
}

fn parse_inlines(events: &[Ev], cursor: &mut usize, stop: End, stop_at_block: bool) -> Vec<Inline> {
    let mut inlines = Vec::new();
    let mut style = Style::default();
    let mut stack: Vec<Style> = Vec::new();

    while *cursor < events.len() {
        match &events[*cursor] {
            Ev::End(end) => {
                if *end == stop || (stop == End::Other && *end != End::Other) {
                    *cursor += 1;
                    break;
                }
                if matches!(
                    end,
                    End::Emphasis
                        | End::Strong
                        | End::Strikethrough
                        | End::Superscript
                        | End::Subscript
                        | End::Link
                ) {
                    if let Some(previous) = stack.pop() {
                        style = previous;
                    }
                    *cursor += 1;
                    continue;
                }
                *cursor += 1;
            }
            Ev::Start(Start::Emphasis) => {
                stack.push(style.clone());
                style.italic = true;
                *cursor += 1;
            }
            Ev::Start(Start::Strong) => {
                stack.push(style.clone());
                style.bold = true;
                *cursor += 1;
            }
            Ev::Start(Start::Strikethrough) => {
                stack.push(style.clone());
                style.strike = true;
                *cursor += 1;
            }
            Ev::Start(Start::Superscript) => {
                stack.push(style.clone());
                style.superscript = true;
                *cursor += 1;
            }
            Ev::Start(Start::Subscript) => {
                stack.push(style.clone());
                style.subscript = true;
                *cursor += 1;
            }
            Ev::Start(Start::Link(url)) => {
                stack.push(style.clone());
                style.link = true;
                style.link_url = Some(Arc::from(url.as_str()));
                *cursor += 1;
            }
            Ev::Start(Start::Image(src)) => {
                let src = src.clone();
                *cursor += 1;
                let mut alt = String::new();
                while *cursor < events.len() {
                    match &events[*cursor] {
                        Ev::Text(t) | Ev::Code(t) => alt.push_str(t),
                        Ev::SoftBreak | Ev::HardBreak => alt.push(' '),
                        Ev::End(End::Image) => {
                            *cursor += 1;
                            break;
                        }
                        _ => {}
                    }
                    *cursor += 1;
                }
                inlines.push(Inline::Image { src, alt });
            }
            Ev::Text(text) => {
                push_text(&mut inlines, text, &style);
                *cursor += 1;
            }
            Ev::Code(text) => {
                let mut code = style.clone();
                code.code = true;
                push_text(&mut inlines, text, &code);
                *cursor += 1;
            }
            Ev::InlineMath(latex) => {
                inlines.push(Inline::Math {
                    latex: latex.clone(),
                    display: false,
                });
                *cursor += 1;
            }
            Ev::DisplayMath(latex) => {
                inlines.push(Inline::Math {
                    latex: latex.clone(),
                    display: true,
                });
                *cursor += 1;
            }
            Ev::SoftBreak => {
                push_text(&mut inlines, " ", &style);
                *cursor += 1;
            }
            Ev::HardBreak => {
                inlines.push(Inline::HardBreak);
                *cursor += 1;
            }
            Ev::TaskMarker(checked) => {
                inlines.push(Inline::Checkbox { checked: *checked });
                *cursor += 1;
            }
            Ev::FootnoteRef(name) => {
                inlines.push(Inline::Footnote(name.clone()));
                *cursor += 1;
            }
            Ev::Html(text) => {
                push_text(&mut inlines, text, &style);
                *cursor += 1;
            }
            Ev::InlineHtml(tag) => {
                let tag = tag.trim();
                if tag.eq_ignore_ascii_case("<u>") {
                    style.underline = true;
                } else if tag.eq_ignore_ascii_case("</u>") {
                    style.underline = false;
                } else if tag.eq_ignore_ascii_case("<sup>") {
                    style.superscript = true;
                } else if tag.eq_ignore_ascii_case("</sup>") {
                    style.superscript = false;
                } else if tag.eq_ignore_ascii_case("<sub>") {
                    style.subscript = true;
                } else if tag.eq_ignore_ascii_case("</sub>") {
                    style.subscript = false;
                }
                *cursor += 1;
            }
            Ev::Start(_) => {
                if stop_at_block {
                    break;
                }
                *cursor += 1;
            }
            Ev::Rule => {
                *cursor += 1;
                break;
            }
        }
    }

    inlines
}

fn push_text(inlines: &mut Vec<Inline>, text: &str, style: &Style) {
    if text.is_empty() {
        return;
    }
    if let Some(Inline::Text {
        text: previous,
        style: previous_style,
    }) = inlines.last_mut()
    {
        if previous_style == style {
            previous.push_str(text);
            return;
        }
    }
    inlines.push(Inline::Text {
        text: text.to_owned(),
        style: style.clone(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_blocks_and_inline_styles() {
        let blocks = parse("# 标题\n\n正文 **粗体** 和 *斜体*、`代码` 与 [链接](https://example.com)。\n\n- 一\n- 二\n  - 嵌套\n\n> 引用\n\n```rust\nfn main() {}\n```\n");
        assert_eq!(blocks.len(), 5);
        assert!(matches!(blocks[0], Block::Heading(1, _)));
        let Block::Paragraph(inlines) = &blocks[1] else {
            panic!("paragraph expected");
        };
        assert!(inlines.iter().any(|inline| matches!(
            inline,
            Inline::Text { style, .. } if style.bold
        )));
        assert!(inlines.iter().any(|inline| matches!(
            inline,
            Inline::Text { style, .. } if style.italic
        )));
        assert!(inlines.iter().any(|inline| matches!(
            inline,
            Inline::Text { style, .. } if style.code
        )));
        assert!(inlines.iter().any(|inline| matches!(
            inline,
            Inline::Text { style, .. } if style.link
        )));
        assert!(inlines.iter().any(|inline| matches!(
            inline,
            Inline::Text { style, .. } if style.link_url.as_deref() == Some("https://example.com")
        )));
        let Block::List { ordered, items, .. } = &blocks[2] else {
            panic!("list expected");
        };
        assert!(!ordered);
        assert_eq!(items.len(), 2);
        assert!(matches!(items[1].blocks.last(), Some(Block::List { .. })));
        assert!(matches!(blocks[3], Block::Quote(_)));
        let Block::Code { language, .. } = &blocks[4] else {
            panic!("code block expected");
        };
        assert_eq!(language, "rust");
    }

    #[test]
    fn parses_superscript_and_subscript() {
        let blocks = parse("H<sup>2</sup>O 与 CO<sub>2</sub>");
        let Block::Paragraph(inlines) = &blocks[0] else {
            panic!("paragraph expected");
        };
        assert!(inlines.iter().any(|inline| matches!(
            inline,
            Inline::Text { text, style } if text == "2" && style.superscript
        )));
        assert!(inlines.iter().any(|inline| matches!(
            inline,
            Inline::Text { text, style } if text == "2" && style.subscript
        )));
    }

    #[test]
    fn parses_underline_html() {
        let blocks = parse("中文 <u>下划线</u> 文本");
        let Block::Paragraph(inlines) = &blocks[0] else {
            panic!("paragraph expected");
        };
        assert!(inlines.iter().any(|inline| matches!(
            inline,
            Inline::Text { text, style } if text.contains("下划线") && style.underline
        )));
        assert!(!inlines.iter().any(|inline| matches!(
            inline,
            Inline::Text { text, .. } if text.contains("<u>") || text.contains("</u>")
        )));
    }

    #[test]
    fn parses_tables_tasks_and_math() {
        let blocks = parse(
            "| 名称 | 数值 |\n| :--- | ---: |\n| $x$ | **1** |\n\n- [x] 完成\n- [ ] 待办\n\n行内 $a+b$ 与块级\n\n$$\n\\frac{1}{2}\n$$\n",
        );
        let Block::Table {
            aligns,
            header,
            rows,
        } = &blocks[0]
        else {
            panic!("table expected");
        };
        assert_eq!(aligns.len(), 2);
        assert_eq!(header.len(), 2);
        assert_eq!(rows.len(), 1);
        assert!(matches!(rows[0][0][0], Inline::Math { .. }));

        let Block::List { items, .. } = &blocks[1] else {
            panic!("task list expected");
        };
        assert!(items[0].blocks.iter().any(|block| matches!(
            block,
            Block::Paragraph(inlines) if matches!(inlines.first(), Some(Inline::Checkbox { checked: true }))
        )));

        assert!(matches!(blocks[2], Block::Paragraph(_)));
        assert!(matches!(blocks[3], Block::Paragraph(_)));
    }

    #[test]
    fn handles_hostile_input_without_panicking() {
        let hashes = "#".repeat(500);
        let samples = [
            "",
            "\0#\0",
            "# 标题**未闭合",
            "```\n未闭合代码",
            "| a |\n| - |\n| \u{0} |",
            "$\\frac{1}{",
            "![](missing.png)",
            "> > > 深层引用",
            hashes.as_str(),
        ];
        for sample in samples {
            let _ = parse(sample);
        }
    }
}
