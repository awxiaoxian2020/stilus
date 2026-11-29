use std::fmt::Write as _;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use pulldown_cmark::{BlockQuoteKind, Event, Options, Parser, Tag, TagEnd};

const SONG_FONT: &str = "font-family:'Times New Roman',SimSun,'Songti SC','宋体',serif;\
     mso-fareast-font-family:SimSun;";
const HEI_FONT: &str = "font-family:'Times New Roman',SimHei,'Heiti SC','黑体',sans-serif;\
     mso-fareast-font-family:SimHei;";
const BODY_STYLE: &str = "font-family:'Times New Roman',SimSun,'Songti SC','宋体',serif;\
     mso-fareast-font-family:SimSun;font-size:12pt;line-height:1.5;color:#000000;\
     text-autospace:none;mso-text-autospace:none;";
const PARAGRAPH_STYLE: &str = "margin:0;line-height:1.5;text-indent:2em;\
     mso-char-indent-count:2.0;text-align:left;\
     text-autospace:none;mso-text-autospace:none;";
const LIST_PARAGRAPH_STYLE: &str = "margin:0;line-height:1.5;text-indent:0;\
     text-align:left;text-autospace:none;mso-text-autospace:none;";
const QUOTE_PARAGRAPH_STYLE: &str = "margin:0;line-height:1.5;text-indent:0;\
     text-align:left;text-autospace:none;mso-text-autospace:none;";
const TABLE_PARAGRAPH_STYLE: &str = "margin:0;line-height:1.0;";
const STRONG_STYLE: &str = "font-weight:700;color:#000000;";
const LINK_STYLE: &str = "color:#0969da;text-decoration:none;";
const STRIKE_STYLE: &str = "color:#000000;text-decoration:line-through;";
const INLINE_CODE_STYLE: &str = "font-family:Consolas,'Courier New',SimSun,monospace;\
     font-size:10.5pt;color:#000000;background-color:#f2f2f2;padding:1pt 3pt;";
const CODE_BLOCK_STYLE: &str = "font-family:Consolas,'Courier New','SimSun',monospace;\
     font-size:9.5pt;line-height:1.3;color:#000000;background-color:#f7f7f7;\
     border:0.75pt solid #bfbfbf;mso-border-alt:solid #bfbfbf .75pt;\
     padding:8pt 10pt;margin:0 0 10pt 0;width:100%;box-sizing:border-box;\
     page-break-inside:avoid;white-space:pre-wrap;";
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_IMAGE_PIXELS: u64 = 40_000_000;
const MAX_IMAGE_WIDTH: f32 = 620.0;
const ATOM: char = '\u{FFFC}';
const RULE_STYLE: &str = "border:none;border-top:1px solid #d8dee4;margin:12pt 0;";

pub fn copy_to_word(markdown: &str, doc_path: Option<&Path>) -> Result<(), String> {
    if markdown.trim().is_empty() {
        return Err(crate::tr!("文档为空，没有可复制的内容", "The document is empty").to_owned());
    }
    let html = render_html(markdown, doc_path);
    let plain = plain_text(markdown);
    let mut clipboard = arboard::Clipboard::new()
        .map_err(|err| crate::tf!("无法访问剪贴板：{}", "Could not access clipboard: {}", err))?;
    clipboard
        .set_html(html, Some(plain))
        .map_err(|err| crate::tf!("复制到 Word 失败：{}", "Could not copy for Word: {}", err))
}

pub fn export(markdown: &str, doc_path: Option<&Path>, output: &Path) -> Result<(), String> {
    let package = build_docx_package(markdown, doc_path);
    crate::workspace::write_bytes_atomic(output, &package)
}

fn build_docx_package(markdown: &str, doc_path: Option<&Path>) -> Vec<u8> {
    let fragment = render_html(markdown, doc_path);
    let html = format!(
        "<!DOCTYPE html><html><head><meta http-equiv=\"content-type\" \
         content=\"text/html; charset=utf-8\"></head><body>{fragment}</body></html>"
    );

    const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Default Extension="html" ContentType="text/html"/>
<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
<Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/>
</Types>"#;
    const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;
    const DOCUMENT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="htmlChunk" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/aFChunk" Target="afchunk.html"/>
<Relationship Id="styles1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
<Relationship Id="footer1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/>
</Relationships>"#;
    const DOCUMENT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<w:body>
<w:altChunk r:id="htmlChunk"/>
<w:sectPr>
<w:footerReference w:type="default" r:id="footer1"/>
<w:pgSz w:w="11906" w:h="16838"/>
<w:pgMar w:top="1440" w:right="1701" w:bottom="1440" w:left="1701" w:header="851" w:footer="992" w:gutter="0"/>
</w:sectPr>
</w:body>
</w:document>"#;
    const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:docDefaults>
<w:rPrDefault><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="SimSun"/><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr></w:rPrDefault>
<w:pPrDefault><w:pPr><w:autoSpaceDE w:val="0"/><w:autoSpaceDN w:val="0"/><w:spacing w:before="0" w:after="0"/></w:pPr></w:pPrDefault>
</w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal">
<w:name w:val="Normal"/>
<w:pPr><w:autoSpaceDE w:val="0"/><w:autoSpaceDN w:val="0"/><w:spacing w:before="0" w:after="0"/></w:pPr>
<w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="SimSun"/><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr>
</w:style>
</w:styles>"#;
    const FOOTER: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:p><w:pPr><w:jc w:val="center"/><w:spacing w:before="0" w:after="0"/></w:pPr><w:fldSimple w:instr=" PAGE "><w:r><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="SimSun"/><w:sz w:val="21"/><w:szCs w:val="21"/></w:rPr><w:t>1</w:t></w:r></w:fldSimple></w:p>
</w:ftr>"#;

    let mut zip = ZipWriter::default();
    zip.add("[Content_Types].xml", CONTENT_TYPES.as_bytes());
    zip.add("_rels/.rels", ROOT_RELS.as_bytes());
    zip.add("word/_rels/document.xml.rels", DOCUMENT_RELS.as_bytes());
    zip.add("word/document.xml", DOCUMENT.as_bytes());
    zip.add("word/styles.xml", STYLES.as_bytes());
    zip.add("word/footer1.xml", FOOTER.as_bytes());
    zip.add("word/afchunk.html", html.as_bytes());
    zip.finish()
}

#[derive(Default)]
pub(crate) struct ZipWriter {
    data: Vec<u8>,
    entries: Vec<(String, u32, u32, u32)>,
}

impl ZipWriter {
    pub(crate) fn add(&mut self, name: &str, contents: &[u8]) {
        let offset = self.data.len() as u32;
        let crc = crc32fast::hash(contents);
        let size = contents.len() as u32;
        push_u32(&mut self.data, 0x0403_4b50);
        push_u16(&mut self.data, 20);
        push_u16(&mut self.data, 0x0800);
        push_u16(&mut self.data, 0);
        push_u16(&mut self.data, 0);
        push_u16(&mut self.data, 0);
        push_u32(&mut self.data, crc);
        push_u32(&mut self.data, size);
        push_u32(&mut self.data, size);
        push_u16(&mut self.data, name.len() as u16);
        push_u16(&mut self.data, 0);
        self.data.extend_from_slice(name.as_bytes());
        self.data.extend_from_slice(contents);
        self.entries.push((name.to_owned(), crc, size, offset));
    }

    pub(crate) fn finish(mut self) -> Vec<u8> {
        let directory_offset = self.data.len() as u32;
        for (name, crc, size, offset) in &self.entries {
            push_u32(&mut self.data, 0x0201_4b50);
            push_u16(&mut self.data, 20);
            push_u16(&mut self.data, 20);
            push_u16(&mut self.data, 0x0800);
            push_u16(&mut self.data, 0);
            push_u16(&mut self.data, 0);
            push_u16(&mut self.data, 0);
            push_u32(&mut self.data, *crc);
            push_u32(&mut self.data, *size);
            push_u32(&mut self.data, *size);
            push_u16(&mut self.data, name.len() as u16);
            push_u16(&mut self.data, 0);
            push_u16(&mut self.data, 0);
            push_u16(&mut self.data, 0);
            push_u16(&mut self.data, 0);
            push_u32(&mut self.data, 0);
            push_u32(&mut self.data, *offset);
            self.data.extend_from_slice(name.as_bytes());
        }
        let directory_size = self.data.len() as u32 - directory_offset;
        push_u32(&mut self.data, 0x0605_4b50);
        push_u16(&mut self.data, 0);
        push_u16(&mut self.data, 0);
        push_u16(&mut self.data, self.entries.len() as u16);
        push_u16(&mut self.data, self.entries.len() as u16);
        push_u32(&mut self.data, directory_size);
        push_u32(&mut self.data, directory_offset);
        push_u16(&mut self.data, 0);
        self.data
    }
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

pub fn render_html(markdown: &str, doc_path: Option<&Path>) -> String {
    let mut renderer = Renderer::new(doc_path);
    renderer.render(markdown);
    format!(
        "<div style=\"{BODY_STYLE}\">{}</div>",
        renderer.out.trim_end()
    )
}

fn plain_text(markdown: &str) -> String {
    let mut out = String::new();
    let mut code_block = false;
    let mut image_alt = None::<String>;
    let mut needs_newline = false;

    for event in Parser::new_ext(markdown, options()) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                code_block = true;
            }
            Event::End(TagEnd::CodeBlock) => {
                code_block = false;
                if !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            Event::Start(Tag::Image { .. }) => image_alt = Some(String::new()),
            Event::End(TagEnd::Image) => {
                if let Some(alt) = image_alt.take() {
                    out.push_str(&alt);
                }
            }
            Event::Text(text) | Event::Code(text) if code_block => out.push_str(&text),
            Event::Text(text) if image_alt.is_some() => {
                if let Some(alt) = &mut image_alt {
                    alt.push_str(&text);
                }
            }
            Event::Code(text) => out.push_str(&text),
            Event::Text(text) | Event::Html(text) => {
                if !out.is_empty() && needs_newline {
                    out.push('\n');
                    needs_newline = false;
                }
                out.push_str(&text);
            }
            Event::InlineHtml(text) if is_rendered_inline_tag(&text) => {}
            Event::InlineHtml(text) => {
                if !out.is_empty() && needs_newline {
                    out.push('\n');
                    needs_newline = false;
                }
                out.push_str(&text);
            }
            Event::SoftBreak | Event::HardBreak => out.push('\n'),
            Event::Rule => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("---\n");
            }
            Event::TaskListMarker(checked) => {
                out.push_str(if checked { "[x] " } else { "[ ] " });
            }
            Event::InlineMath(latex) | Event::DisplayMath(latex) => {
                out.push('$');
                out.push_str(&latex);
                out.push('$');
            }
            Event::FootnoteReference(name) => {
                out.push('[');
                out.push_str(&name);
                out.push(']');
            }
            Event::Start(Tag::Item) => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("- ");
            }
            Event::End(TagEnd::Paragraph)
            | Event::End(TagEnd::Heading(_))
            | Event::End(TagEnd::TableRow) => {
                needs_newline = true;
            }
            Event::Start(Tag::Paragraph) if !out.is_empty() && !out.ends_with('\n') => {
                out.push('\n');
            }
            Event::Start(Tag::Heading { .. }) => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            Event::Start(Tag::Table(_)) | Event::Start(Tag::FootnoteDefinition(_)) => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            Event::End(TagEnd::TableCell) => out.push('\t'),
            _ => {}
        }
    }

    out.trim().to_owned()
}

fn options() -> Options {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_GFM);
    options.insert(Options::ENABLE_SUPERSCRIPT);
    options.insert(Options::ENABLE_SUBSCRIPT);
    options.insert(Options::ENABLE_MATH);
    options
}

struct TableState {
    columns: usize,
    in_head: bool,
    body_open: bool,
}

struct ImageState {
    src: String,
    title: String,
    alt: String,
}

struct Renderer {
    out: String,
    doc_dir: Option<PathBuf>,
    quote_depth: usize,
    list_depth: usize,
    code_block: Option<String>,
    table: Option<TableState>,
    image: Option<ImageState>,
    footnote: usize,
    metadata: bool,
    last_visible: Option<char>,
    pending_space: bool,
}

impl Renderer {
    fn new(doc_path: Option<&Path>) -> Self {
        Self {
            out: String::new(),
            doc_dir: doc_path.and_then(Path::parent).map(Path::to_path_buf),
            quote_depth: 0,
            list_depth: 0,
            code_block: None,
            table: None,
            image: None,
            footnote: 0,
            metadata: false,
            last_visible: None,
            pending_space: false,
        }
    }

    fn render(&mut self, markdown: &str) {
        for event in Parser::new_ext(markdown, options()) {
            self.event(event);
        }
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => {
                if self.metadata {
                    return;
                }
                if let Some(code) = &mut self.code_block {
                    code.push_str(&text);
                } else if let Some(image) = &mut self.image {
                    image.alt.push_str(&text);
                } else {
                    self.push_visible_text(&text);
                }
            }
            Event::Code(code) => self.push_inline_code(&code),
            Event::InlineHtml(html) => {
                let tag = html.trim();
                if tag.eq_ignore_ascii_case("<u>") {
                    self.out
                        .push_str("<u style=\"text-decoration:underline;\">");
                } else if tag.eq_ignore_ascii_case("</u>") {
                    self.out.push_str("</u>");
                } else if tag.eq_ignore_ascii_case("<sup>") {
                    self.out.push_str("<sup>");
                } else if tag.eq_ignore_ascii_case("</sup>") {
                    self.out.push_str("</sup>");
                } else if tag.eq_ignore_ascii_case("<sub>") {
                    self.out.push_str("<sub>");
                } else if tag.eq_ignore_ascii_case("</sub>") {
                    self.out.push_str("</sub>");
                } else if !self.metadata {
                    self.push_visible_text(&html);
                }
            }
            Event::Html(html) => {
                if !self.metadata {
                    self.push_visible_text(&html);
                }
            }
            Event::SoftBreak => self.pending_space = true,
            Event::HardBreak => {
                self.out.push_str("<br>");
                self.reset_flow();
            }
            Event::Rule => {
                self.reset_flow();
                let _ = write!(self.out, "<hr style=\"{RULE_STYLE}\">");
            }
            Event::TaskListMarker(checked) => {
                let mark = if checked { "☑" } else { "☐" };
                self.resolve_pending(ATOM);
                let _ = write!(
                    self.out,
                    "<span style=\"font-family:'Segoe UI Symbol','Apple Symbols',sans-serif;\
                     font-size:11pt;color:#57606a;\">{mark} </span>"
                );
                self.last_visible = Some(ATOM);
            }
            Event::InlineMath(latex) => self.push_formula(&latex, false),
            Event::DisplayMath(latex) => self.push_formula(&latex, true),
            Event::FootnoteReference(name) => {
                let _ = write!(
                    self.out,
                    "<sup style=\"font-size:8pt;color:#0969da;\">{}</sup>",
                    escape(&name)
                );
            }
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                self.reset_flow();
                let _ = write!(self.out, "<p style=\"{}\">", self.paragraph_style());
            }
            Tag::Heading { level, .. } => {
                self.reset_flow();
                let level = (level as u8).clamp(1, 6);
                let (size, space, font, weight, align) = match level {
                    1 => (16.0, 16.0, HEI_FONT, "700", "center"),
                    2 => (12.0, 6.0, HEI_FONT, "400", "left"),
                    3 => (12.0, 6.0, SONG_FONT, "700", "left"),
                    _ => (12.0, 6.0, SONG_FONT, "400", "left"),
                };
                let _ = write!(
                    self.out,
                    "<h{level} style=\"margin:{space}pt 0 {space}pt 0;line-height:1;\
                     font-size:{size}pt;{font}font-weight:{weight};\
                     text-align:{align};color:#000000;\">"
                );
            }
            Tag::BlockQuote(kind) => self.open_quote(kind),
            Tag::CodeBlock(_) => {
                self.reset_flow();
                self.code_block = Some(String::new());
            }
            Tag::List(start) => {
                self.reset_flow();
                self.list_depth += 1;
                match start {
                    Some(start) => {
                        let _ = write!(
                            self.out,
                            "<ol start=\"{start}\" style=\"margin:0;padding-left:24pt;\">"
                        );
                    }
                    None => {
                        self.out
                            .push_str("<ul style=\"margin:0;padding-left:24pt;\">");
                    }
                }
            }
            Tag::Item => {
                self.reset_flow();
                self.out
                    .push_str("<li style=\"margin:0;line-height:1.5;\">");
            }
            Tag::FootnoteDefinition(name) => {
                self.reset_flow();
                self.footnote += 1;
                let _ = write!(
                    self.out,
                    "<div style=\"font-size:9pt;color:#57606a;margin:0 0 4pt 0;\">\
                     <sup style=\"color:#0969da;font-weight:700;\">{}</sup> ",
                    escape(&name)
                );
            }
            Tag::Table(aligns) => {
                self.reset_flow();
                let columns = aligns.len().max(1);
                let width = 100 / columns;
                let _ = write!(
                    self.out,
                    "<table align=\"center\" width=\"100%\" border=\"0\" cellspacing=\"0\" \
                     cellpadding=\"0\" style=\"border-collapse:collapse;width:100%;\
                     margin:0 0 12pt 0;table-layout:fixed;\
                     border-top:1.5pt solid #1f2328;border-bottom:1.5pt solid #1f2328;\
                     border-left:none;border-right:none;\
                     mso-border-top-alt:solid #1f2328 1.5pt;\
                     mso-border-bottom-alt:solid #1f2328 1.5pt;\"><colgroup>"
                );
                for _ in 0..columns {
                    let _ = write!(self.out, "<col style=\"width:{width}%;\">");
                }
                self.out.push_str("</colgroup>");
                self.table = Some(TableState {
                    columns,
                    in_head: false,
                    body_open: false,
                });
            }
            Tag::TableHead => {
                self.reset_flow();
                self.out.push_str("<thead><tr>");
                if let Some(table) = &mut self.table {
                    table.in_head = true;
                }
            }
            Tag::TableRow => {
                self.reset_flow();
                if let Some(table) = &mut self.table {
                    if !table.body_open {
                        self.out.push_str("<tbody>");
                        table.body_open = true;
                    }
                }
                self.out.push_str("<tr>");
            }
            Tag::TableCell => {
                self.reset_flow();
                let table = self.table.as_ref();
                let is_head = table.is_some_and(|table| table.in_head);
                let columns = table.map(|table| table.columns).unwrap_or(1);
                let width = 100 / columns;
                let tag = if is_head { "th" } else { "td" };
                let border_top = if is_head {
                    "border-top:1.5pt solid #1f2328;\
                     mso-border-top-alt:solid #1f2328 1.5pt;"
                } else {
                    "border-top:none;"
                };
                let border_bottom = if is_head {
                    "border-bottom:0.75pt solid #1f2328;\
                     mso-border-bottom-alt:solid #1f2328 .75pt;"
                } else {
                    "border-bottom:none;"
                };
                let weight = if is_head { "font-weight:700;" } else { "" };
                let _ = write!(
                    self.out,
                    "<{tag} width=\"{width}%\" align=\"center\" valign=\"middle\" \
                     style=\"{border_top}{border_bottom}\
                     border-left:none;border-right:none;padding:5pt 8pt;\
                     vertical-align:middle;text-align:center;line-height:1.0;{weight}\">"
                );
            }
            Tag::Emphasis => self.out.push_str("<em>"),
            Tag::Strong => {
                let _ = write!(self.out, "<strong style=\"{STRONG_STYLE}\">");
            }
            Tag::Strikethrough => {
                let _ = write!(self.out, "<s style=\"{STRIKE_STYLE}\">");
            }
            Tag::Superscript => self.out.push_str("<sup>"),
            Tag::Subscript => self.out.push_str("<sub>"),
            Tag::Link {
                dest_url, title, ..
            } => {
                let _ = write!(
                    self.out,
                    "<a href=\"{}\" title=\"{}\" style=\"{LINK_STYLE}\">",
                    escape_attr(&dest_url),
                    escape_attr(&title)
                );
            }
            Tag::Image {
                dest_url, title, ..
            } => {
                self.image = Some(ImageState {
                    src: dest_url.into_string(),
                    title: title.into_string(),
                    alt: String::new(),
                });
            }
            Tag::HtmlBlock => {}
            Tag::MetadataBlock(_) => self.metadata = true,
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => {
                self.reset_flow();
                self.out.push_str("</p>");
            }
            TagEnd::Heading(level) => {
                self.reset_flow();
                let level = (level as u8).clamp(1, 6);
                let _ = write!(self.out, "</h{level}>");
            }
            TagEnd::BlockQuote(_) => {
                self.reset_flow();
                self.out.push_str(
                    "</td></tr></table>\
                     <p style=\"margin:0;font-size:6pt;line-height:6pt;\">&nbsp;</p>",
                );
                self.quote_depth = self.quote_depth.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                self.reset_flow();
                if let Some(code) = self.code_block.take() {
                    let _ = write!(
                        self.out,
                        "<pre style=\"{CODE_BLOCK_STYLE}\"><code \
                         style=\"font-family:inherit;font-size:inherit;\">{}</code></pre>",
                        escape(code.trim_end_matches('\n'))
                    );
                }
            }
            TagEnd::List(ordered) => {
                self.reset_flow();
                self.list_depth = self.list_depth.saturating_sub(1);
                self.out.push_str(if ordered { "</ol>" } else { "</ul>" });
            }
            TagEnd::Item => {
                self.reset_flow();
                self.out.push_str("</li>");
            }
            TagEnd::FootnoteDefinition => {
                self.reset_flow();
                self.footnote = self.footnote.saturating_sub(1);
                self.out.push_str("</div>");
            }
            TagEnd::Table => {
                self.reset_flow();
                if let Some(table) = self.table.take() {
                    if table.body_open {
                        self.out.push_str("</tbody>");
                    }
                }
                self.out.push_str("</table>");
            }
            TagEnd::TableHead => {
                self.reset_flow();
                self.out.push_str("</tr></thead>");
                if let Some(table) = &mut self.table {
                    table.in_head = false;
                }
            }
            TagEnd::TableRow => {
                self.reset_flow();
                self.out.push_str("</tr>");
            }
            TagEnd::TableCell => {
                self.reset_flow();
                let is_head = self
                    .table
                    .as_ref()
                    .map(|table| table.in_head)
                    .unwrap_or(false);
                self.out.push_str(if is_head { "</th>" } else { "</td>" });
            }
            TagEnd::Emphasis => self.out.push_str("</em>"),
            TagEnd::Strong => self.out.push_str("</strong>"),
            TagEnd::Strikethrough => self.out.push_str("</s>"),
            TagEnd::Superscript => self.out.push_str("</sup>"),
            TagEnd::Subscript => self.out.push_str("</sub>"),
            TagEnd::Link => self.out.push_str("</a>"),
            TagEnd::Image => {
                if let Some(image) = self.image.take() {
                    self.push_image(image);
                }
            }
            TagEnd::MetadataBlock(_) => self.metadata = false,
            _ => {}
        }
    }

    fn open_quote(&mut self, kind: Option<BlockQuoteKind>) {
        self.reset_flow();
        self.quote_depth += 1;
        let (color, title, body_color) = match kind {
            Some(BlockQuoteKind::Note) => ("#0969da", Some(crate::tr!("注意", "Note")), "#24292f"),
            Some(BlockQuoteKind::Tip) => ("#1f883d", Some(crate::tr!("提示", "Tip")), "#24292f"),
            Some(BlockQuoteKind::Important) => {
                ("#8250df", Some(crate::tr!("重要", "Important")), "#24292f")
            }
            Some(BlockQuoteKind::Warning) => {
                ("#9a6700", Some(crate::tr!("警告", "Warning")), "#24292f")
            }
            Some(BlockQuoteKind::Caution) => {
                ("#cf222e", Some(crate::tr!("谨慎", "Caution")), "#24292f")
            }
            None => ("#d0d7de", None, "#000000"),
        };
        let _ = write!(
            self.out,
            "<table width=\"100%\" style=\"border-collapse:collapse;width:100%;margin:0;\
             mso-table-lspace:0pt;mso-table-rspace:0pt;\"><tr>\
             <td style=\"width:3pt;background-color:{color};padding:0;border:none;\"></td>\
             <td style=\"padding:2pt 0 2pt 10pt;border:none;vertical-align:top;color:{body_color};\">"
        );
        if let Some(title) = title {
            let _ = write!(
                self.out,
                "<p style=\"margin:0 0 4pt 0;font-size:12pt;line-height:1;\
                 font-weight:700;color:{color};\">{title}</p>"
            );
        }
    }

    fn paragraph_style(&self) -> &'static str {
        if self.table.is_some() {
            TABLE_PARAGRAPH_STYLE
        } else if self.list_depth > 0 {
            LIST_PARAGRAPH_STYLE
        } else if self.quote_depth > 0 {
            QUOTE_PARAGRAPH_STYLE
        } else {
            PARAGRAPH_STYLE
        }
    }

    fn reset_flow(&mut self) {
        self.last_visible = None;
        self.pending_space = false;
    }

    fn resolve_pending(&mut self, next: char) {
        if self.pending_space {
            let keep = self
                .last_visible
                .is_some_and(|previous| !should_remove_space(previous, next));
            if keep {
                self.out.push(' ');
            }
            self.pending_space = false;
        }
    }

    fn push_visible_text(&mut self, text: &str) {
        for ch in text.chars() {
            if ch.is_whitespace() {
                self.pending_space = true;
            } else {
                self.push_visible_char(ch);
            }
        }
    }

    fn push_visible_char(&mut self, ch: char) {
        self.resolve_pending(ch);
        match ch {
            '&' => self.out.push_str("&amp;"),
            '<' => self.out.push_str("&lt;"),
            '>' => self.out.push_str("&gt;"),
            _ => self.out.push(ch),
        }
        self.last_visible = Some(ch);
    }

    fn push_inline_code(&mut self, code: &str) {
        let first = code.chars().find(|ch| !ch.is_whitespace());
        let last = code.chars().rev().find(|ch| !ch.is_whitespace());
        self.resolve_pending(first.unwrap_or(ATOM));
        let _ = write!(
            self.out,
            "<code style=\"{INLINE_CODE_STYLE}\">{}</code>",
            escape(code)
        );
        self.last_visible = Some(last.unwrap_or(ATOM));
    }

    fn push_formula(&mut self, latex: &str, display: bool) {
        self.resolve_pending(ATOM);
        let image = crate::math::render_word_png(latex, display).ok();
        if let Some((png, width, height)) = image {
            let data = base64_encode(&png);
            let (width, height) = fit_image(width as f32 / 2.0, height as f32 / 2.0);
            if display {
                let _ = write!(
                    self.out,
                    "<div style=\"text-align:center;margin:0 0 8pt 0;\">\
                     <img src=\"data:image/png;base64,{data}\" width=\"{width}\" height=\"{height}\" \
                     alt=\"{}\" style=\"max-width:100%;height:auto;\"></div>",
                    escape_attr(latex)
                );
            } else {
                let _ = write!(
                    self.out,
                    "<img src=\"data:image/png;base64,{data}\" width=\"{width}\" height=\"{height}\" \
                     alt=\"{}\" style=\"vertical-align:middle;\">",
                    escape_attr(latex)
                );
            }
        } else if display {
            let _ = write!(
                self.out,
                "<div style=\"text-align:center;margin:0 0 8pt 0;\
                 font-family:'Cambria Math','STIX Two Math',serif;\
                 font-style:italic;\">{}</div>",
                escape(latex)
            );
        } else {
            let _ = write!(
                self.out,
                "<span style=\"font-family:'Cambria Math','STIX Two Math',serif;\
                 font-style:italic;\">{}</span>",
                escape(latex)
            );
        }
        self.last_visible = Some(ATOM);
    }

    fn push_image(&mut self, image: ImageState) {
        self.resolve_pending(ATOM);
        let resolved = self.resolve_image(&image.src);
        let embedded = resolved
            .as_deref()
            .and_then(embed_local_image)
            .or_else(|| is_remote_image(&image.src).then(|| (image.src.clone(), None)));
        if let Some((src, dimensions)) = embedded {
            let size = dimensions
                .map(|(width, height)| {
                    let (width, height) = fit_image(width as f32, height as f32);
                    format!(" width=\"{width}\" height=\"{height}\"")
                })
                .unwrap_or_default();
            let _ = write!(
                self.out,
                "<img src=\"{}\" alt=\"{}\" title=\"{}\"{size} \
                 style=\"max-width:100%;height:auto;\">",
                escape_attr(&src),
                escape_attr(&image.alt),
                escape_attr(&image.title)
            );
        } else {
            let label = if image.alt.trim().is_empty() {
                String::from("[图片]")
            } else {
                format!("[图片：{}]", image.alt)
            };
            let _ = write!(
                self.out,
                "<span style=\"color:#57606a;\">{}</span>",
                escape(&label)
            );
        }
        self.last_visible = Some(ATOM);
    }

    fn resolve_image(&self, src: &str) -> Option<PathBuf> {
        if is_remote_image(src) || src.starts_with("data:") || src.starts_with("file://") {
            return None;
        }
        let path = Path::new(src);
        let resolved = if path.is_absolute() {
            path.to_path_buf()
        } else if let Some(dir) = &self.doc_dir {
            dir.join(path)
        } else {
            path.to_path_buf()
        };
        resolved.is_file().then_some(resolved)
    }
}

fn is_han(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3005 | 0x3007 | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F
            | 0x30000..=0x3134F
    )
}

fn should_remove_space(previous: char, next: char) -> bool {
    if previous == ATOM || next == ATOM {
        return true;
    }
    if !previous.is_ascii() && !next.is_ascii() {
        return true;
    }
    (is_han(previous) && next.is_ascii()) || (previous.is_ascii() && is_han(next))
}

fn is_remote_image(src: &str) -> bool {
    src.starts_with("http://") || src.starts_with("https://")
}

fn embed_local_image(path: &Path) -> Option<(String, Option<(u32, u32)>)> {
    if fs::metadata(path).ok()?.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let source_dimensions = image::image_dimensions(path).ok();
    if source_dimensions
        .is_some_and(|(width, height)| u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS)
    {
        return None;
    }
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let (mime, data, dimensions) = match extension.as_str() {
        "png" => ("image/png", bytes, source_dimensions),
        "jpg" | "jpeg" => ("image/jpeg", bytes, source_dimensions),
        "gif" => ("image/gif", bytes, source_dimensions),
        _ => {
            let image = image::load_from_memory(&bytes).ok()?;
            let dimensions = Some((image.width(), image.height()));
            let mut png = Vec::new();
            image
                .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
                .ok()?;
            ("image/png", png, dimensions)
        }
    };
    Some((
        format!("data:{mime};base64,{}", base64_encode(&data)),
        dimensions,
    ))
}

fn fit_image(width: f32, height: f32) -> (u32, u32) {
    let scale = (MAX_IMAGE_WIDTH / width.max(1.0)).min(1.0);
    (
        (width * scale).round().max(1.0) as u32,
        (height * scale).round().max(1.0) as u32,
    )
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let value = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((value >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((value >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((value >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(value & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn is_rendered_inline_tag(text: &str) -> bool {
    let text = text.trim();
    ["<u>", "</u>", "<sup>", "</sup>", "<sub>", "</sub>"]
        .iter()
        .any(|tag| text.eq_ignore_ascii_case(tag))
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

fn escape_attr(text: &str) -> String {
    escape(text).replace('"', "&quot;").replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_inline_styles_for_word() {
        let html = render_html(
            "# 标题\n\n普通 **粗体**、*斜体*、`代码`、~~删除~~、<u>下划线</u>、H<sup>2</sup>O 与 [链接](https://example.com)。\n\n> [!NOTE]\n> 提示正文。\n",
            None,
        );
        assert!(html.contains("'Times New Roman'"));
        assert!(html.contains("SimSun"));
        assert!(html.contains("font-size:12pt"));
        assert!(html.contains("text-indent:2em"));
        assert!(html.contains("line-height:1.5"));
        assert!(html.contains("font-size:16pt"));
        assert!(html.contains("SimHei"));
        assert!(html.contains("font-weight:700"));
        assert!(html.contains("<code style="));
        assert!(html.contains("<s style="));
        assert!(html.contains("text-decoration:underline"));
        assert!(html.contains("<sup>2</sup>"));
        assert!(html.contains("href=\"https://example.com\""));
        assert!(html.contains("注意"));
        assert!(html.contains("background-color:#0969da"));
        assert!(!html.contains("[!NOTE]"));
    }

    #[test]
    fn export_package_reuses_normalized_html_and_page_setup() {
        let package = build_docx_package("中文 English 混排\n", None);
        assert_eq!(&package[..4], b"PK\x03\x04");
        let text = String::from_utf8_lossy(&package);
        assert!(text.contains("word/afchunk.html"));
        assert!(text.contains("word/styles.xml"));
        assert!(text.contains("w:autoSpaceDE w:val=\"0\""));
        assert!(text.contains("中文English混排"));
        assert!(!text.contains("中文 English"));
        assert!(text.contains("w:pgSz w:w=\"11906\" w:h=\"16838\""));
        assert!(text.contains("w:left=\"1701\""));
        assert!(text.contains("PAGE"));
    }

    #[test]
    fn applies_thesis_heading_and_body_typography() {
        let html = render_html(
            "# 章标题\n\n## 节标题\n\n### 小节标题\n\n正文内容。\n",
            None,
        );
        assert!(html.contains("font-size:16pt"));
        assert!(html.contains("mso-fareast-font-family:SimHei"));
        assert!(html.contains("text-align:center;color:#000000"));
        assert!(html.contains("<h2 style="));
        assert!(html.contains("<h3 style="));
        assert!(html.contains("font-size:12pt"));
        assert!(html.contains("text-indent:2em"));
        assert!(html.contains("mso-char-indent-count:2.0"));
        assert!(html.contains("line-height:1.5"));
        assert!(html.contains("'Times New Roman'"));
        assert!(html.contains("SimSun"));
    }

    #[test]
    fn escapes_hostile_markup() {
        let html = render_html("<script>alert(1)</script>\n\n普通 & 文本", None);
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("普通&amp;文本"));
    }

    #[test]
    fn renders_nested_lists_and_tables() {
        let html = render_html(
            "1. 第一项\n   - 子项\n2. 第二项\n\n| A | B |\n| :- | -: |\n| 1 | 2 |\n",
            None,
        );
        assert!(html.contains("<ol start=\"1\""));
        assert!(html.contains("<ul style="));
        assert!(html.contains("<table align=\"center\" width=\"100%\" border=\"0\""));
        assert!(html.contains("<th width="));
        assert!(html.contains("border-top:1.5pt solid #1f2328"));
        assert!(html.contains("mso-border-bottom-alt:solid #1f2328 .75pt"));
        assert!(html.contains("text-align:center"));
    }

    #[test]
    fn removes_spaces_between_non_ascii_characters() {
        let html = render_html(
            "支持 **粗体**、`行内代码` 和 [链接](https://example.com)。\n\n中文 中文 English English\n\n`a b` 汉字\n\n```\n代码 保留\n```\n",
            None,
        );
        assert!(html.contains("支持<strong"));
        assert!(html.contains("</code>和<a"));
        assert!(!html.contains("支持 <strong"));
        assert!(!html.contains("</code> 和"));
        assert!(html.contains("中文中文English English"));
        assert!(!html.contains("中文 English"));
        assert!(html.contains(">a b</code>"));
        assert!(html.contains("代码 保留"));
    }

    #[test]
    fn removes_spaces_between_chinese_and_ascii_words_and_numbers() {
        let html = render_html(
            "中文 English 混排，Word 复制 2026 年，A 中文 B 中文。hello world\n",
            None,
        );
        assert!(html.contains("中文English混排"));
        assert!(html.contains("Word复制2026年"));
        assert!(html.contains("A中文B中文"));
        assert!(html.contains("hello world"));
        assert!(!html.contains("中文 English"));
        assert!(!html.contains("Word 复制"));
    }

    #[test]
    fn embeds_formulas_as_data_uri_images() {
        let html = render_html("行内 $E=mc^2$\n\n$$\nx^2\n$$\n", None);
        assert!(html.contains("data:image/png;base64,"));
        assert!(!html.contains("$E=mc^2$"));
        assert!(html.contains("alt=\"E=mc^2\""));
    }

    #[test]
    fn missing_images_fall_back_to_alt_text() {
        let html = render_html("![示意图](missing.png)", None);
        assert!(html.contains("[图片：示意图]"));
        assert!(!html.contains("file://"));
    }

    #[test]
    fn code_blocks_use_academic_word_style() {
        let html = render_html("```\nfn main() {}\n```\n", None);
        assert!(html.contains("Consolas"));
        assert!(html.contains("'SimSun'"));
        assert!(html.contains("font-size:9.5pt"));
        assert!(html.contains("background-color:#f7f7f7"));
        assert!(html.contains("border:0.75pt solid #bfbfbf"));
        assert!(!html.contains("border-radius"));
    }

    #[test]
    fn spacing_rules_cover_han_ascii_and_media() {
        assert!(should_remove_space('中', '中'));
        assert!(should_remove_space('中', 'A'));
        assert!(should_remove_space('A', '中'));
        assert!(!should_remove_space('A', 'B'));
        assert!(should_remove_space('中', ATOM));
        assert!(should_remove_space(ATOM, '中'));
        assert!(should_remove_space('A', ATOM));
        assert!(should_remove_space(ATOM, 'A'));
        assert!(should_remove_space('中', '，'));
    }

    #[test]
    fn base64_encoder_matches_known_values() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
    }

    #[test]
    fn plain_text_removes_markdown_markers() {
        let text = plain_text("# 标题\n\n**粗体** 与 `代码` 与 <u>下划线</u>\n");
        assert!(text.contains("标题"));
        assert!(text.contains("粗体"));
        assert!(!text.contains("**"));
        assert!(!text.contains('`'));
        assert!(!text.contains("<u>"));
        assert!(text.contains("下划线"));
    }
}
