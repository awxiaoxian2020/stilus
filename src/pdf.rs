mod diagram;
mod markup;

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;

use eframe::egui::{Color32, ColorImage};
use pdf_writer::types::{
    ActionType, AnnotationType, CidFontType, FontFlags, LineJoinStyle, PageMode, SystemInfo,
    UnicodeCmap,
};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use pulldown_cmark::Alignment;
use rustybuzz::{Face, Feature, UnicodeBuffer};
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::{SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;

use crate::document::{self, BlockKind};
use crate::math;
use markup::{Block, Inline, Style};

const PAGE_W: f32 = crate::doc_style::PAGE_WIDTH_PT;
const PAGE_H: f32 = crate::doc_style::PAGE_HEIGHT_PT;
const MARGIN_X: f32 = crate::doc_style::MARGIN_X_PT;
const MARGIN_TOP: f32 = crate::doc_style::MARGIN_TOP_PT;
const MARGIN_BOTTOM: f32 = crate::doc_style::MARGIN_BOTTOM_PT;
const TEXT_WIDTH: f32 = crate::doc_style::TEXT_WIDTH_PT;
const BODY_SIZE: f32 = crate::doc_style::BODY_PT;
const CODE_SIZE: f32 = crate::doc_style::CODE_PT;
const MAX_PAGES: usize = 1500;
const MATH_DPI_SCALE: f32 = 4.0;
const LIST_MARKER_GUTTER: f32 = crate::doc_style::LIST_MARKER_GUTTER_PT;
const LIST_MARKER_GAP: f32 = crate::doc_style::LIST_MARKER_GAP_PT;

const FONT_SANS: usize = 0;
const FONT_SANS_BOLD: usize = 1;
const FONT_MONO: usize = 2;
const FONT_NAMES: [&[u8]; 3] = [b"F1", b"F2", b"F3"];

const TEXT_COLOR: Rgb = Rgb(crate::doc_style::rgb_f32(crate::doc_style::TEXT));
const MUTED_COLOR: Rgb = Rgb(crate::doc_style::rgb_f32(crate::doc_style::MUTED));
const LINK_COLOR: Rgb = Rgb(crate::doc_style::rgb_f32(crate::doc_style::LINK));
const CODE_BG: Rgb = Rgb(crate::doc_style::rgb_f32(crate::doc_style::CODE_BG));
const INLINE_CODE_BG: Rgb = Rgb(crate::doc_style::rgb_f32(crate::doc_style::INLINE_CODE_BG));
const QUOTE_BAR: Rgb = Rgb(crate::doc_style::rgb_f32(crate::doc_style::QUOTE_BAR));
const RULE_COLOR: Rgb = Rgb(crate::doc_style::rgb_f32(crate::doc_style::RULE));
const TABLE_HEADER_BG: Rgb = Rgb(crate::doc_style::rgb_f32(crate::doc_style::TABLE_HEADER_BG));
const TABLE_BORDER: Rgb = Rgb(crate::doc_style::rgb_f32(crate::doc_style::TABLE_BORDER));
const CHECK_BORDER: Rgb = Rgb(crate::doc_style::rgb_f32(crate::doc_style::CHECK_BORDER));
const CHECK_COLOR: Rgb = Rgb(crate::doc_style::rgb_f32(crate::doc_style::CHECK));

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rgb([f32; 3]);

struct SyntaxResources {
    ps: SyntaxSet,
    ts: ThemeSet,
}

thread_local! {
    static SYNTAX_RESOURCES: SyntaxResources = SyntaxResources {
        ps: two_face::syntax::extra_newlines(),
        ts: ThemeSet::load_defaults(),
    };
}

const CODE_THEME: &str = "InspiredGitHub";

pub fn export(markdown: &str, doc_path: Option<&Path>, output: &Path) -> Result<(), String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let bytes = render(markdown, doc_path)?;
        crate::workspace::write_bytes_atomic(output, &bytes)
    })) {
        Ok(result) => result,
        Err(_) => Err(crate::tr!("导出 PDF 失败", "PDF export failed").to_owned()),
    }
}

fn render(markdown: &str, doc_path: Option<&Path>) -> Result<Vec<u8>, String> {
    let fonts = Fonts::load()?;
    let title = doc_path
        .and_then(|path| path.file_stem())
        .map(|stem| stem.to_string_lossy().into_owned())
        .filter(|stem| !stem.trim().is_empty())
        .unwrap_or_else(|| crate::tr!("Stilus 文档", "Stilus Document").to_owned());
    let mut layout = Layout::new(&fonts, doc_path);
    layout.render_markdown(markdown);
    if layout.limit_hit {
        return Err(crate::tf!(
            "文档超过 {} 页，已停止导出；请拆分后再试",
            "Document exceeds {} pages; export stopped. Split it and try again.",
            MAX_PAGES
        ));
    }
    layout.finish(&title)
}

struct FontData {
    bytes: &'static [u8],
    index: u32,
    face: Face<'static>,
    ps_name: &'static str,
    cff: bool,
    fixed_pitch: bool,
}

struct Fonts {
    faces: [FontData; 3],
}

impl Fonts {
    fn load() -> Result<Self, String> {
        let faces = crate::fonts::export_faces().ok_or_else(|| {
            crate::tr!(
                "没有找到可用于导出的系统字体",
                "No system font is available for export"
            )
        })?;
        let faces = [
            FontData::new(
                faces.sans.bytes,
                faces.sans.index,
                "TYPRAA+SystemSans",
                false,
            )?,
            FontData::new(
                faces.sans_bold.bytes,
                faces.sans_bold.index,
                "TYPRAB+SystemSansBold",
                false,
            )?,
            FontData::new(
                faces.mono.bytes,
                faces.mono.index,
                "TYPRAC+SystemMono",
                true,
            )?,
        ];
        Ok(Self { faces })
    }

    fn covers(&self, font: usize, ch: char) -> bool {
        ch.is_whitespace() || self.faces[font].face.glyph_index(ch).is_some()
    }

    fn choose_font(&self, primary: usize, ch: char) -> Option<usize> {
        let order: &[usize] = match primary {
            FONT_MONO => &[FONT_MONO, FONT_SANS, FONT_SANS_BOLD],
            FONT_SANS_BOLD => &[FONT_SANS_BOLD, FONT_SANS, FONT_MONO],
            _ => &[FONT_SANS, FONT_MONO, FONT_SANS_BOLD],
        };
        order.iter().copied().find(|font| self.covers(*font, ch))
    }

    fn shape_mixed(&self, primary: usize, text: &str, size: f32) -> ShapedRun {
        let mut chunks: Vec<(usize, String)> = Vec::new();
        for ch in text.chars() {
            let font = self.choose_font(primary, ch).unwrap_or(primary);
            match chunks.last_mut() {
                Some((last_font, buffer)) if *last_font == font => buffer.push(ch),
                _ => chunks.push((font, ch.to_string())),
            }
        }

        let mut glyphs = Vec::new();
        let mut width = 0.0;
        for (font, chunk) in chunks {
            let mut shaped = self.shape_run(font, &chunk, size);
            for glyph in &mut shaped.glyphs {
                glyph.dx += width;
            }
            glyphs.extend(shaped.glyphs);
            width += shaped.width;
        }
        ShapedRun { glyphs, width }
    }

    fn shape_run(&self, font: usize, text: &str, size: f32) -> ShapedRun {
        let face = &self.faces[font];
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let features = [
            Feature::from_str("liga=0").expect("valid feature"),
            Feature::from_str("clig=0").expect("valid feature"),
            Feature::from_str("calt=0").expect("valid feature"),
        ];
        let shaped = rustybuzz::shape(&face.face, &features, buffer);
        let scale = size / face.face.units_per_em() as f32;
        let mut glyphs = Vec::new();
        let mut cursor = 0.0f32;
        for (info, pos) in shaped
            .glyph_infos()
            .iter()
            .zip(shaped.glyph_positions().iter())
        {
            let gid = info.glyph_id as u16;
            let advance = pos.x_advance as f32 * scale;
            glyphs.push(ShapedGlyph {
                font,
                gid,
                dx: cursor + pos.x_offset as f32 * scale,
                dy: pos.y_offset as f32 * scale,
            });
            cursor += advance;
        }
        ShapedRun {
            glyphs,
            width: cursor,
        }
    }

    fn width(&self, font: usize, text: &str, size: f32) -> f32 {
        self.shape_run(font, text, size).width
    }

    fn char_width(&self, font: usize, ch: char, size: f32) -> f32 {
        let face = &self.faces[font];
        face.face
            .glyph_index(ch)
            .and_then(|gid| face.face.glyph_hor_advance(gid))
            .map(|advance| advance as f32 / face.upem() * size)
            .unwrap_or(size * 0.5)
    }
}

impl FontData {
    fn new(
        bytes: &'static [u8],
        index: u32,
        ps_name: &'static str,
        fixed_pitch: bool,
    ) -> Result<Self, String> {
        let face = Face::from_slice(bytes, index).ok_or_else(|| {
            crate::tr!(
                "系统字体无法解析，PDF 导出已取消",
                "The system font could not be parsed; PDF export was cancelled"
            )
        })?;
        let cff = face.tables().cff.is_some();
        Ok(Self {
            bytes,
            index,
            face,
            ps_name,
            cff,
            fixed_pitch,
        })
    }

    fn upem(&self) -> f32 {
        self.face.units_per_em() as f32
    }

    fn width_1000(&self, gid: u16) -> f32 {
        self.face
            .glyph_hor_advance(ttf_parser::GlyphId(gid))
            .map(|advance| advance as f32 / self.upem() * 1000.0)
            .unwrap_or(0.0)
    }
}

#[derive(Clone, Copy)]
struct ShapedGlyph {
    font: usize,
    gid: u16,
    dx: f32,
    dy: f32,
}

#[derive(Clone)]
struct ShapedRun {
    glyphs: Vec<ShapedGlyph>,
    width: f32,
}

#[derive(Clone)]
struct TextAtom {
    text: String,
    run: ShapedRun,
    font: usize,
    size: f32,
    color: Rgb,
    italic: bool,
    underline: bool,
    strike: bool,
    bg: bool,
    link: Option<Arc<str>>,
    width: f32,
}

enum Atom {
    Text(TextAtom),
    Image {
        id: usize,
        width: f32,
        height: f32,
        depth: f32,
        alt: String,
    },
    Checkbox {
        checked: bool,
    },
    Break,
}

#[derive(Clone)]
enum LineItem {
    Run {
        run: ShapedRun,
        size: f32,
        color: Rgb,
        italic: bool,
        underline: bool,
        strike: bool,
        bg: bool,
        link: Option<Arc<str>>,
        width: f32,
    },
    Image {
        id: usize,
        width: f32,
        height: f32,
        depth: f32,
        alt: String,
    },
    Checkbox {
        checked: bool,
    },
}

struct Line {
    items: Vec<(f32, LineItem)>,
    ascent: f32,
    descent: f32,
    width: f32,
}

impl Line {
    fn new(size: f32, ascent_ratio: f32, descent_ratio: f32) -> Self {
        Self {
            items: Vec::new(),
            ascent: size * ascent_ratio,
            descent: size * descent_ratio,
            width: 0.0,
        }
    }

    fn height(&self) -> f32 {
        self.ascent + self.descent
    }
}

#[derive(Clone, Copy)]
struct Ctx {
    x: f32,
    width: f32,
    size: f32,
    color: Rgb,
}

enum Op {
    Text {
        font: usize,
        size: f32,
        color: Rgb,
        skew: f32,
        glyphs: Vec<PlacedGlyph>,
    },
    Rect {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: Rgb,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: Rgb,
    },
    Image {
        id: usize,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        alt: Option<String>,
    },
    Path {
        points: Vec<(f32, f32)>,
        closed: bool,
        fill: Option<Rgb>,
        stroke: Option<PathStrokeOp>,
    },
    SaveState,
    RestoreState,
    Transform([f32; 6]),
}

struct PathStrokeOp {
    width: f32,
    color: Rgb,
    dash: Option<(f32, f32)>,
}

struct PlacedGlyph {
    gid: u16,
    x: f32,
    y: f32,
}

#[derive(Default)]
struct Page {
    ops: Vec<Op>,
    images: BTreeSet<usize>,
    links: Vec<LinkTarget>,
}

struct LinkTarget {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    url: String,
}

struct LinkAnnot {
    id: Ref,
    rect: Rect,
    url: String,
}

enum ImageData {
    Rgb {
        width: u32,
        height: u32,
        rgb: Vec<u8>,
    },
    Jpeg {
        width: u32,
        height: u32,
        bytes: Vec<u8>,
        gray: bool,
    },
}

impl ImageData {
    fn width(&self) -> u32 {
        match self {
            ImageData::Rgb { width, .. } | ImageData::Jpeg { width, .. } => *width,
        }
    }

    fn height(&self) -> u32 {
        match self {
            ImageData::Rgb { height, .. } | ImageData::Jpeg { height, .. } => *height,
        }
    }
}

struct CachedImage {
    id: usize,
    width: f32,
    height: f32,
    depth: f32,
}

struct HeadingEntry {
    level: u8,
    title: String,
    page: usize,
    y: f32,
}

struct Layout<'a> {
    fonts: &'a Fonts,
    pages: Vec<Page>,
    images: Vec<ImageData>,
    image_cache: HashMap<String, CachedImage>,
    used: [BTreeSet<u16>; 3],
    headings: Vec<HeadingEntry>,
    y: f32,
    doc_dir: Option<PathBuf>,
    limit_hit: bool,
}

impl<'a> Layout<'a> {
    fn new(fonts: &'a Fonts, doc_path: Option<&Path>) -> Self {
        Self {
            fonts,
            pages: vec![Page::default()],
            images: Vec::new(),
            image_cache: HashMap::new(),
            used: Default::default(),
            headings: Vec::new(),
            y: PAGE_H - MARGIN_TOP,
            doc_dir: doc_path
                .and_then(|path| path.parent())
                .map(Path::to_path_buf),
            limit_hit: false,
        }
    }

    fn remaining(&self) -> f32 {
        self.y - MARGIN_BOTTOM
    }

    fn page_empty(&self) -> bool {
        self.pages
            .last()
            .map(|page| page.ops.is_empty())
            .unwrap_or(true)
            && self.y >= PAGE_H - MARGIN_TOP - 0.01
    }

    fn new_page(&mut self) {
        if self.limit_hit {
            return;
        }
        if self.pages.len() >= MAX_PAGES {
            self.limit_hit = true;
            return;
        }
        self.pages.push(Page::default());
        self.y = PAGE_H - MARGIN_TOP;
    }

    fn space(&mut self, height: f32) {
        if height > 0.0 && !self.page_empty() && !self.limit_hit {
            self.y -= height;
        }
    }

    fn ensure_space(&mut self, height: f32) {
        if self.limit_hit {
            return;
        }
        if self.remaining() < height {
            self.new_page();
        }
    }

    fn ops(&mut self) -> &mut Vec<Op> {
        &mut self.pages.last_mut().expect("至少有一页").ops
    }

    fn mark_run(&mut self, run: &ShapedRun) {
        for glyph in &run.glyphs {
            if glyph.gid != 0 {
                self.used[glyph.font].insert(glyph.gid);
            }
        }
    }

    fn add_image(
        &mut self,
        key: String,
        image: ImageData,
        width: f32,
        height: f32,
        depth: f32,
    ) -> CachedImage {
        if let Some(cached) = self.image_cache.get(&key) {
            return CachedImage {
                id: cached.id,
                width,
                height,
                depth,
            };
        }
        let id = self.images.len();
        self.images.push(image);
        self.image_cache.insert(
            key,
            CachedImage {
                id,
                width,
                height,
                depth,
            },
        );
        CachedImage {
            id,
            width,
            height,
            depth,
        }
    }

    fn math_image(&mut self, latex: &str, display: bool, size: f32) -> Option<CachedImage> {
        let key = format!(
            "math:{}:{}:{}",
            display,
            (size * 10.0).round() as u32,
            latex
        );
        if let Some(cached) = self.image_cache.get(&key) {
            return Some(CachedImage {
                id: cached.id,
                width: cached.width,
                height: cached.height,
                depth: cached.depth,
            });
        }
        let descent = if display { 0.0 } else { size * 0.30 };
        let (image, dims) = math::render_image(
            latex,
            display,
            color32(TEXT_COLOR),
            size,
            MATH_DPI_SCALE,
            descent,
        )
        .ok()?;
        let data = color_image_to_rgb(&image);
        Some(self.add_image(key, data, dims.x, dims.y, descent))
    }

    fn markdown_image(&mut self, src: &str, max_width: f32) -> Option<CachedImage> {
        let path = self.resolve_image_path(src)?;
        let key = format!("file:{}", path.display());
        if let Some(cached) = self.image_cache.get(&key) {
            return Some(CachedImage {
                id: cached.id,
                width: cached.width,
                height: cached.height,
                depth: 0.0,
            });
        }
        let data = load_image_file(&path)?;
        let natural_w = data.width() as f32 * 0.75;
        let natural_h = data.height() as f32 * 0.75;
        let scale = (max_width / natural_w).min(1.0);
        Some(self.add_image(key, data, natural_w * scale, natural_h * scale, 0.0))
    }

    fn resolve_image_path(&self, src: &str) -> Option<PathBuf> {
        let src = src.trim();
        if src.is_empty()
            || src.starts_with("http://")
            || src.starts_with("https://")
            || src.starts_with("data:")
        {
            return None;
        }
        let decoded = src.replace("%20", " ");
        let path = PathBuf::from(decoded);
        if path.is_absolute() {
            return path.exists().then_some(path);
        }
        let base = self.doc_dir.clone()?;
        let candidate = base.join(path);
        candidate.exists().then_some(candidate)
    }

    fn render_markdown(&mut self, markdown: &str) {
        let ctx = Ctx {
            x: MARGIN_X,
            width: TEXT_WIDTH,
            size: BODY_SIZE,
            color: TEXT_COLOR,
        };
        let mut gap = 0.0;
        for block in document::parse_blocks(markdown) {
            if self.limit_hit {
                break;
            }
            if block.kind == BlockKind::Math {
                self.space(gap);
                if let Some(latex) = math::display_math_source(&block.source) {
                    self.render_math_block(latex, ctx);
                }
                gap = crate::doc_style::CODE_GAP_PT;
                continue;
            }
            if block.kind == BlockKind::Code {
                if let Some(xml) = crate::drawio::block_xml(&block.source) {
                    self.space(gap);
                    self.render_drawio_block(&xml, ctx);
                    gap = crate::doc_style::CODE_GAP_PT;
                    continue;
                }
                if let Some(source) = crate::mermaid::block_source(&block.source) {
                    if let Some(cached) = self.mermaid_image(source) {
                        self.space(gap);
                        self.render_mermaid_block(cached, ctx);
                        gap = crate::doc_style::CODE_GAP_PT;
                        continue;
                    }
                }
            }
            for parsed in markup::parse(&block.source) {
                if self.limit_hit {
                    break;
                }
                self.space(gap);
                gap = self.render_block(&parsed, ctx);
            }
        }
    }

    fn render_block(&mut self, block: &Block, ctx: Ctx) -> f32 {
        match block {
            Block::Paragraph(inlines) => {
                self.render_paragraph(inlines, ctx);
                crate::doc_style::PARAGRAPH_GAP_PT
            }
            Block::Heading(level, inlines) => {
                self.render_heading(*level, inlines, ctx);
                crate::doc_style::gap_after_pt(&BlockKind::Heading(*level))
            }
            Block::List {
                ordered,
                start,
                items,
            } => {
                self.render_list(*ordered, *start, items, ctx);
                crate::doc_style::LIST_GAP_PT
            }
            Block::Quote(inner) => {
                self.render_quote(inner, ctx);
                crate::doc_style::QUOTE_GAP_PT
            }
            Block::Code { text, language } => {
                self.render_code(text, language, ctx);
                crate::doc_style::CODE_GAP_PT
            }
            Block::Table {
                aligns,
                header,
                rows,
            } => {
                self.render_table(aligns, header, rows, ctx);
                crate::doc_style::TABLE_GAP_PT
            }
            Block::Rule => {
                self.render_rule(ctx);
                crate::doc_style::RULE_GAP_PT
            }
            Block::Html(text) => {
                self.render_code(text, "", ctx);
                10.0
            }
        }
    }

    fn render_paragraph(&mut self, inlines: &[Inline], ctx: Ctx) {
        if let Some(images) = image_only_inlines(inlines) {
            self.render_image_blocks(&images, ctx);
            return;
        }
        let lines = self.layout_inlines(inlines, ctx.width, ctx.size, ctx.color, false, 1.30, 0.42);
        if lines.is_empty() {
            return;
        }
        if !self.page_empty() {
            let needed = lines[0].height() + lines.get(1).map(|line| line.height()).unwrap_or(0.0);
            if self.remaining() < needed {
                self.new_page();
            }
        }
        self.draw_lines(&lines, ctx.x, ctx.width, Alignment::Left);
    }

    fn render_image_blocks(&mut self, images: &[ImageAtomRef], ctx: Ctx) {
        for image in images {
            match image {
                ImageAtomRef::File { src, alt } => {
                    let Some(cached) = self.markdown_image(src, ctx.width) else {
                        let lines = self.text_lines(
                            crate::tr!("[图片无法载入]", "[Image could not be loaded]"),
                            ctx.size,
                            MUTED_COLOR,
                            ctx.width,
                        );
                        self.draw_lines(&lines, ctx.x, ctx.width, Alignment::Left);
                        continue;
                    };
                    if self.limit_hit {
                        return;
                    }
                    let (width, height) = fit_block_image(cached.width, cached.height, ctx.width);
                    self.ensure_space(height + crate::doc_style::IMAGE_GAP_PT);
                    if self.limit_hit {
                        return;
                    }
                    let x = ctx.x + (ctx.width - width) / 2.0;
                    let y = self.y - height;
                    self.ops().push(Op::Image {
                        id: cached.id,
                        x,
                        y,
                        width,
                        height,
                        alt: image_alt(alt, src),
                    });
                    self.pages
                        .last_mut()
                        .expect("至少有一页")
                        .images
                        .insert(cached.id);
                    self.y = y - crate::doc_style::IMAGE_GAP_PT;
                }
                ImageAtomRef::Math(latex) => {
                    self.render_math_block(latex, ctx);
                }
            }
        }
    }

    fn mermaid_image(&mut self, source: &str) -> Option<CachedImage> {
        let key = format!("mermaid:{source}");
        if let Some(cached) = self.image_cache.get(&key) {
            return Some(CachedImage {
                id: cached.id,
                width: cached.width,
                height: cached.height,
                depth: cached.depth,
            });
        }
        let (image, dims) = crate::mermaid::render_image(source, 2.5).ok()?;
        let data = color_image_to_rgb(&image);
        Some(self.add_image(key, data, dims.x, dims.y, 0.0))
    }

    fn render_mermaid_block(&mut self, cached: CachedImage, ctx: Ctx) {
        let (width, height) = fit_block_image(cached.width, cached.height, ctx.width);
        self.ensure_space(height + 10.0);
        if self.limit_hit {
            return;
        }
        let x = ctx.x + (ctx.width - width) / 2.0;
        let y = self.y - height;
        self.ops().push(Op::Image {
            id: cached.id,
            x,
            y,
            width,
            height,
            alt: Some("Mermaid diagram".to_owned()),
        });
        self.pages
            .last_mut()
            .expect("至少有一页")
            .images
            .insert(cached.id);
        self.y = y - 10.0;
    }

    fn render_math_block(&mut self, latex: &str, ctx: Ctx) {
        let Some(cached) = self.math_image(latex, true, BODY_SIZE * 1.15) else {
            let lines = self.text_lines(latex, CODE_SIZE, MUTED_COLOR, ctx.width);
            self.draw_lines(&lines, ctx.x, ctx.width, Alignment::Left);
            return;
        };
        let (width, height) = fit_block_image(cached.width, cached.height, ctx.width);
        self.ensure_space(height + 10.0);
        if self.limit_hit {
            return;
        }
        let x = ctx.x + (ctx.width - width) / 2.0;
        let y = self.y - height;
        self.ops().push(Op::Image {
            id: cached.id,
            x,
            y,
            width,
            height,
            alt: Some(latex.to_owned()),
        });
        self.pages
            .last_mut()
            .expect("至少有一页")
            .images
            .insert(cached.id);
        self.y = y - 10.0;
    }

    fn render_heading(&mut self, level: u8, inlines: &[Inline], ctx: Ctx) {
        let size = crate::doc_style::heading_pt(level);
        let (ratio_a, ratio_d) = match level {
            1..=3 => (1.20, 0.32),
            4 => (1.22, 0.34),
            5 => (1.24, 0.36),
            _ => (1.26, 0.38),
        };
        let lines =
            self.layout_inlines(inlines, ctx.width, size, TEXT_COLOR, true, ratio_a, ratio_d);
        if lines.is_empty() {
            return;
        }
        let total: f32 = lines.iter().map(Line::height).sum();
        self.ensure_space(total + BODY_SIZE * 3.2);
        if self.limit_hit {
            return;
        }
        let title = plain_inline_text(inlines);
        if !title.is_empty() {
            self.headings.push(HeadingEntry {
                level,
                title,
                page: self.pages.len().saturating_sub(1),
                y: self.y,
            });
        }
        self.draw_lines(&lines, ctx.x, ctx.width, Alignment::Left);
    }

    fn render_rule(&mut self, ctx: Ctx) {
        self.ensure_space(2.0);
        if self.limit_hit {
            return;
        }
        let y = self.y - 1.0;
        self.ops().push(Op::Line {
            x1: ctx.x,
            y1: y,
            x2: ctx.x + ctx.width,
            y2: y,
            width: 0.7,
            color: RULE_COLOR,
        });
        self.y = y - 1.0;
    }

    fn render_code(&mut self, text: &str, language: &str, ctx: Ctx) {
        let pad = crate::doc_style::CODE_PAD_PT;
        let line_height = CODE_SIZE * crate::doc_style::CODE_LINE_HEIGHT;
        let spans = if language.is_empty() {
            Vec::new()
        } else {
            code_color_spans(text, language)
        };
        let lines = self.wrap_code(text, ctx.width - pad * 2.0, &spans);
        if lines.is_empty() {
            return;
        }
        let mut index = 0;
        while index < lines.len() {
            if self.limit_hit {
                return;
            }
            if !self.page_empty() && self.remaining() < pad * 2.0 + line_height * 2.0 {
                self.new_page();
            }
            let available = (self.remaining() - pad * 2.0).max(line_height);
            let max_lines = ((available / line_height).floor() as usize).max(1);
            let count = (lines.len() - index).min(max_lines);
            let block_height = pad * 2.0 + count as f32 * line_height;
            let block_top = self.y;
            self.ops().push(Op::Rect {
                x: ctx.x,
                y: block_top - block_height,
                width: ctx.width,
                height: block_height,
                color: CODE_BG,
            });
            let mut baseline = self.y - pad - CODE_SIZE * 1.18;
            for line in &lines[index..index + count] {
                let mut x = ctx.x + pad;
                for (run_text, color) in line {
                    if run_text.is_empty() {
                        continue;
                    }
                    let run = self.fonts.shape_mixed(FONT_MONO, run_text, CODE_SIZE);
                    let width = run.width;
                    self.emit_text(x, baseline, CODE_SIZE, *color, 0.0, run);
                    x += width;
                }
                baseline -= line_height;
            }
            self.y -= block_height;
            index += count;
            if index < lines.len() {
                self.new_page();
            }
        }
    }

    fn wrap_code(
        &self,
        text: &str,
        width: f32,
        spans: &[(Range<usize>, Rgb)],
    ) -> Vec<Vec<(String, Rgb)>> {
        let mut lines: Vec<Vec<(String, Rgb)>> = Vec::new();
        let mut line: Vec<(String, Rgb)> = Vec::new();
        let mut line_width = 0.0f32;
        let mut ended_with_newline = false;
        let mut span_index = 0;
        for (byte_index, ch) in text.char_indices() {
            if ch == '\r' {
                continue;
            }
            if ch == '\n' {
                lines.push(std::mem::take(&mut line));
                line_width = 0.0;
                ended_with_newline = true;
                continue;
            }
            ended_with_newline = false;
            while span_index < spans.len() && spans[span_index].0.end <= byte_index {
                span_index += 1;
            }
            let color = spans
                .get(span_index)
                .filter(|(range, _)| range.contains(&byte_index))
                .map(|(_, color)| *color)
                .unwrap_or(TEXT_COLOR);
            if ch == '\t' {
                for _ in 0..4 {
                    self.push_code_char(&mut lines, &mut line, &mut line_width, width, ' ', color);
                }
            } else {
                self.push_code_char(&mut lines, &mut line, &mut line_width, width, ch, color);
            }
        }
        if !ended_with_newline || lines.is_empty() {
            lines.push(line);
        }
        lines
    }

    fn push_code_char(
        &self,
        lines: &mut Vec<Vec<(String, Rgb)>>,
        line: &mut Vec<(String, Rgb)>,
        line_width: &mut f32,
        width: f32,
        ch: char,
        color: Rgb,
    ) {
        let font = self.fonts.choose_font(FONT_MONO, ch).unwrap_or(FONT_MONO);
        let advance = self.fonts.char_width(font, ch, CODE_SIZE);
        if !line.is_empty() && *line_width + advance > width {
            lines.push(std::mem::take(line));
            *line_width = 0.0;
        }
        match line.last_mut() {
            Some((text, last_color)) if *last_color == color => text.push(ch),
            _ => line.push((ch.to_string(), color)),
        }
        *line_width += advance;
    }

    fn list_marker_gutter(&self, ordered: bool, start: u64, count: usize, size: f32) -> f32 {
        let mut gutter = LIST_MARKER_GUTTER;
        if ordered {
            for index in 0..count {
                let marker = format!("{}.", start + index as u64);
                gutter = gutter.max(self.fonts.width(FONT_SANS, &marker, size));
            }
        }
        gutter
    }

    fn render_list(&mut self, ordered: bool, start: u64, items: &[markup::ListItem], ctx: Ctx) {
        let marker_gutter = self.list_marker_gutter(ordered, start, items.len(), ctx.size);
        for (index, item) in items.iter().enumerate() {
            if self.limit_hit {
                return;
            }
            self.space(if index == 0 { 0.0 } else { 3.0 });
            let number = start + index as u64;
            self.render_list_item(item, ctx, ordered, number, marker_gutter);
        }
    }

    fn render_list_item(
        &mut self,
        item: &markup::ListItem,
        ctx: Ctx,
        ordered: bool,
        number: u64,
        marker_gutter: f32,
    ) {
        let mut blocks = item.blocks.clone();
        let mut task = None;
        if let Some(Block::Paragraph(inlines)) = blocks.first_mut() {
            if let Some(Inline::Checkbox { checked }) = inlines.first() {
                task = Some(*checked);
                inlines.remove(0);
            }
        }

        let marker_text = if task.is_none() {
            Some(if ordered {
                format!("{number}.")
            } else {
                "•".to_owned()
            })
        } else {
            None
        };
        let marker_width = marker_text
            .as_ref()
            .map(|text| self.fonts.width(FONT_SANS, text, ctx.size))
            .unwrap_or(0.0);
        let marker_x = if ordered {
            ctx.x + marker_gutter - marker_width
        } else {
            ctx.x + 2.0
        };
        let content_x = (ctx.x + marker_gutter + LIST_MARKER_GAP).min(ctx.x + ctx.width * 0.5);
        let content_ctx = Ctx {
            x: content_x,
            width: (ctx.x + ctx.width - content_x).max(40.0),
            ..ctx
        };

        let mut first_paragraph = None;
        if matches!(blocks.first(), Some(Block::Paragraph(_))) {
            if let Some(Block::Paragraph(inlines)) = blocks.first() {
                first_paragraph = Some(inlines.clone());
                blocks.remove(0);
            }
        }

        if let Some(inlines) = first_paragraph {
            let lines = self.layout_inlines(
                &inlines,
                content_ctx.width,
                ctx.size,
                ctx.color,
                false,
                1.30,
                0.42,
            );
            if !lines.is_empty() {
                if !self.page_empty() {
                    let needed =
                        lines[0].height() + lines.get(1).map(|line| line.height()).unwrap_or(0.0);
                    if self.remaining() < needed {
                        self.new_page();
                    }
                }
                if self.limit_hit {
                    return;
                }
                let baseline = self.y - lines[0].ascent;
                if let Some(checked) = task {
                    self.draw_checkbox(ctx.x + 2.0, baseline, checked);
                } else if let Some(text) = &marker_text {
                    self.emit_marker_text(marker_x, baseline, text, ctx);
                }
                self.draw_lines(&lines, content_ctx.x, content_ctx.width, Alignment::Left);
            }
        } else if !self.page_empty() {
            let baseline = self.y - ctx.size * 1.30;
            if let Some(checked) = task {
                self.draw_checkbox(ctx.x + 2.0, baseline, checked);
            } else if let Some(text) = &marker_text {
                self.emit_marker_text(marker_x, baseline, text, ctx);
            }
        }

        let mut gap = 3.0;
        for block in &blocks {
            if self.limit_hit {
                return;
            }
            self.space(gap);
            gap = self.render_block(block, content_ctx);
        }
    }

    fn emit_marker_text(&mut self, x: f32, baseline: f32, text: &str, ctx: Ctx) {
        let run = self.fonts.shape_run(FONT_SANS, text, ctx.size);
        self.emit_text(x, baseline, ctx.size, ctx.color, 0.0, run);
    }

    fn render_quote(&mut self, blocks: &[Block], ctx: Ctx) {
        let start_page = self.pages.len() - 1;
        let start_y = self.y;
        let indent = crate::doc_style::QUOTE_INDENT_PT.min(ctx.width * 0.25);
        let inner_ctx = Ctx {
            x: ctx.x + indent,
            width: (ctx.width - indent).max(40.0),
            color: MUTED_COLOR,
            ..ctx
        };
        let mut gap = 0.0;
        for block in blocks {
            if self.limit_hit {
                return;
            }
            self.space(gap);
            gap = self.render_block(block, inner_ctx);
        }
        let end_page = self.pages.len() - 1;
        let end_y = self.y;
        for page_index in start_page..=end_page {
            let top = if page_index == start_page {
                start_y
            } else {
                PAGE_H - MARGIN_TOP
            };
            let bottom = if page_index == end_page {
                end_y
            } else {
                MARGIN_BOTTOM
            };
            if top - bottom > 1.0 {
                self.pages[page_index].ops.push(Op::Rect {
                    x: ctx.x + 2.0,
                    y: bottom,
                    width: crate::doc_style::QUOTE_BAR_PT,
                    height: top - bottom,
                    color: QUOTE_BAR,
                });
            }
        }
    }

    fn render_table(
        &mut self,
        aligns: &[Alignment],
        header: &[Vec<Inline>],
        rows: &[Vec<Vec<Inline>>],
        ctx: Ctx,
    ) {
        let columns = aligns
            .len()
            .max(header.len())
            .max(rows.iter().map(Vec::len).max().unwrap_or(0));
        if columns == 0 {
            return;
        }
        let cell_size = BODY_SIZE * crate::doc_style::TABLE_CELL_SCALE;
        let pad_x = crate::doc_style::TABLE_PAD_X_PT;
        let pad_y = crate::doc_style::TABLE_PAD_Y_PT;
        let mut natural = vec![0.0f32; columns];
        for (index, cell) in header.iter().enumerate() {
            natural[index] = natural[index].max(self.inline_width(cell, cell_size, true));
        }
        for row in rows {
            for (index, cell) in row.iter().enumerate() {
                natural[index] = natural[index].max(self.inline_width(cell, cell_size, false));
            }
        }
        let mut widths: Vec<f32> = natural.iter().map(|width| width + pad_x * 2.0).collect();
        let total: f32 = widths.iter().sum();
        if total > ctx.width {
            let factor = ctx.width / total;
            for width in &mut widths {
                *width = (*width * factor).max(36.0);
            }
            let current: f32 = widths.iter().sum();
            if current > ctx.width {
                let squeeze = ctx.width / current;
                for width in &mut widths {
                    *width *= squeeze;
                }
            }
        }

        let mut header_layout = Vec::with_capacity(columns);
        for (index, width) in widths.iter().copied().enumerate() {
            let inlines = header.get(index).map(Vec::as_slice).unwrap_or(&[]);
            let lines = self.layout_inlines(
                inlines,
                width - pad_x * 2.0,
                cell_size,
                TEXT_COLOR,
                true,
                1.28,
                0.40,
            );
            header_layout.push(TableCellLayout { lines });
        }
        let header_height = header_layout
            .iter()
            .map(|cell| cell.lines.iter().map(Line::height).sum::<f32>())
            .fold(0.0f32, f32::max)
            + pad_y * 2.0;

        self.ensure_space(header_height + cell_size * 4.5);
        if self.limit_hit {
            return;
        }
        self.draw_table_row(
            &header_layout,
            aligns,
            &widths,
            ctx,
            pad_x,
            pad_y,
            true,
            header_height,
        );

        for row in rows {
            if self.limit_hit {
                return;
            }
            let mut cells = Vec::with_capacity(columns);
            for (index, width) in widths.iter().copied().enumerate() {
                let inlines = row.get(index).map(Vec::as_slice).unwrap_or(&[]);
                let lines = self.layout_inlines(
                    inlines,
                    width - pad_x * 2.0,
                    cell_size,
                    TEXT_COLOR,
                    false,
                    1.28,
                    0.40,
                );
                cells.push(TableCellLayout { lines });
            }
            self.render_table_row(
                cells,
                &header_layout,
                header_height,
                aligns,
                &widths,
                ctx,
                pad_x,
                pad_y,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_table_row(
        &mut self,
        mut cells: Vec<TableCellLayout>,
        header_layout: &[TableCellLayout],
        header_height: f32,
        aligns: &[Alignment],
        widths: &[f32],
        ctx: Ctx,
        pad_x: f32,
        pad_y: f32,
    ) {
        let page_capacity = PAGE_H - MARGIN_TOP - MARGIN_BOTTOM;
        loop {
            if self.limit_hit {
                return;
            }
            let content_height = table_row_content_height(&cells) + pad_y * 2.0;
            let remaining = self.remaining();
            if content_height <= remaining + 0.01 {
                self.draw_table_row(
                    &cells,
                    aligns,
                    widths,
                    ctx,
                    pad_x,
                    pad_y,
                    false,
                    content_height,
                );
                return;
            }
            if content_height <= page_capacity - header_height - 0.01 && !self.page_empty() {
                self.new_page();
                self.draw_table_header(
                    header_layout,
                    aligns,
                    widths,
                    ctx,
                    pad_x,
                    pad_y,
                    header_height,
                );
                continue;
            }
            let max_line = cells
                .iter()
                .flat_map(|cell| cell.lines.iter())
                .map(Line::height)
                .fold(0.0f32, f32::max);
            if remaining < pad_y * 2.0 + max_line && !self.page_empty() {
                self.new_page();
                self.draw_table_header(
                    header_layout,
                    aligns,
                    widths,
                    ctx,
                    pad_x,
                    pad_y,
                    header_height,
                );
                continue;
            }
            let capacity = (remaining - pad_y * 2.0).max(max_line);
            let (chunk, chunk_height) = take_table_row_chunk(&mut cells, capacity, pad_y);
            self.draw_table_row(
                &chunk,
                aligns,
                widths,
                ctx,
                pad_x,
                pad_y,
                false,
                chunk_height,
            );
            if cells.iter().all(|cell| cell.lines.is_empty()) {
                return;
            }
            self.new_page();
            if self.limit_hit {
                return;
            }
            self.draw_table_header(
                header_layout,
                aligns,
                widths,
                ctx,
                pad_x,
                pad_y,
                header_height,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_table_header(
        &mut self,
        header_layout: &[TableCellLayout],
        aligns: &[Alignment],
        widths: &[f32],
        ctx: Ctx,
        pad_x: f32,
        pad_y: f32,
        header_height: f32,
    ) {
        self.draw_table_row(
            header_layout,
            aligns,
            widths,
            ctx,
            pad_x,
            pad_y,
            true,
            header_height,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_table_row(
        &mut self,
        cells: &[TableCellLayout],
        aligns: &[Alignment],
        widths: &[f32],
        ctx: Ctx,
        pad_x: f32,
        pad_y: f32,
        header: bool,
        row_height: f32,
    ) {
        let top = self.y;
        let bottom = top - row_height;
        if header {
            self.ops().push(Op::Rect {
                x: ctx.x,
                y: bottom,
                width: ctx.width,
                height: row_height,
                color: TABLE_HEADER_BG,
            });
        } else {
            self.ops().push(Op::Line {
                x1: ctx.x,
                y1: bottom,
                x2: ctx.x + ctx.width,
                y2: bottom,
                width: 0.55,
                color: TABLE_BORDER,
            });
        }
        let mut x = ctx.x;
        for (index, cell) in cells.iter().enumerate() {
            let width = widths[index];
            let alignment = aligns.get(index).copied().unwrap_or(Alignment::None);
            let mut baseline =
                top - pad_y - cell.lines.first().map(|line| line.ascent).unwrap_or(10.0);
            for line in &cell.lines {
                if baseline + line.ascent < bottom + pad_y - 1.0 {
                    break;
                }
                self.emit_line(line, x + pad_x, baseline, width - pad_x * 2.0, alignment);
                baseline -= line.height();
            }
            x += width;
        }
        if header {
            self.ops().push(Op::Line {
                x1: ctx.x,
                y1: bottom,
                x2: ctx.x + ctx.width,
                y2: bottom,
                width: 0.8,
                color: TABLE_BORDER,
            });
        }
        self.y = bottom;
    }

    fn inline_width(&mut self, inlines: &[Inline], size: f32, bold: bool) -> f32 {
        let atoms = self.atoms_for_inlines(inlines, size, TEXT_COLOR, bold);
        let mut width = 0.0f32;
        for atom in atoms {
            match atom {
                Atom::Text(atom) => width += atom.width,
                Atom::Image {
                    width: image_width, ..
                } => width += image_width,
                Atom::Checkbox { .. } => width += 12.0,
                Atom::Break => width = 0.0,
            }
        }
        width
    }

    fn atoms_for_inlines(
        &mut self,
        inlines: &[Inline],
        size: f32,
        color: Rgb,
        bold: bool,
    ) -> Vec<Atom> {
        let mut atoms = Vec::new();
        for inline in inlines {
            match inline {
                Inline::Text { text, style } => {
                    let cleaned = sanitize_text(text);
                    if cleaned.is_empty() {
                        continue;
                    }
                    let font = if style.code {
                        FONT_MONO
                    } else if bold || style.bold {
                        FONT_SANS_BOLD
                    } else {
                        FONT_SANS
                    };
                    let mut text_size = if style.code {
                        size * crate::doc_style::INLINE_CODE_SCALE
                    } else {
                        size
                    };
                    if style.superscript || style.subscript {
                        text_size *= 0.72;
                    }
                    let text_color = if style.link { LINK_COLOR } else { color };
                    let mut pieces = split_line_breaks(&cleaned);
                    if pieces.is_empty() {
                        pieces.push(cleaned.clone());
                    }
                    for piece in pieces {
                        if piece.is_empty() {
                            atoms.push(Atom::Break);
                            continue;
                        }
                        let mut run = self.fonts.shape_mixed(font, &piece, text_size);
                        if style.superscript {
                            for glyph in &mut run.glyphs {
                                glyph.dy += text_size * 0.42;
                            }
                        } else if style.subscript {
                            for glyph in &mut run.glyphs {
                                glyph.dy -= text_size * 0.22;
                            }
                        }
                        self.mark_run(&run);
                        let width = run.width;
                        atoms.push(Atom::Text(TextAtom {
                            text: piece,
                            run,
                            font,
                            size: text_size,
                            color: text_color,
                            italic: style.italic,
                            underline: style.link || style.underline,
                            strike: style.strike,
                            bg: style.code,
                            link: style.link_url.clone(),
                            width,
                        }));
                    }
                }
                Inline::Math { latex, display } => {
                    let math_size = if *display { BODY_SIZE * 1.15 } else { size };
                    if let Some(cached) = self.math_image(latex, *display, math_size) {
                        atoms.push(Atom::Image {
                            id: cached.id,
                            width: cached.width,
                            height: cached.height,
                            depth: cached.depth,
                            alt: latex.clone(),
                        });
                    } else {
                        let run = self.fonts.shape_run(FONT_MONO, latex, size * 0.9);
                        self.mark_run(&run);
                        let width = run.width;
                        atoms.push(Atom::Text(TextAtom {
                            text: latex.clone(),
                            run,
                            font: FONT_MONO,
                            size: size * 0.9,
                            color: MUTED_COLOR,
                            italic: false,
                            underline: false,
                            strike: false,
                            bg: false,
                            link: None,
                            width,
                        }));
                    }
                }
                Inline::Image { src, alt } => {
                    if let Some(cached) = self.markdown_image(src, TEXT_WIDTH) {
                        atoms.push(Atom::Image {
                            id: cached.id,
                            width: cached.width,
                            height: cached.height,
                            depth: 0.0,
                            alt: image_alt(alt, src).unwrap_or_default(),
                        });
                    } else {
                        let label = if alt.trim().is_empty() {
                            crate::tr!("[图片无法载入]", "[Image could not be loaded]").to_owned()
                        } else {
                            crate::tf!("[图片：{}]", "[Image: {}]", alt.trim())
                        };
                        let run = self.fonts.shape_run(FONT_SANS, &label, size * 0.9);
                        self.mark_run(&run);
                        let width = run.width;
                        atoms.push(Atom::Text(TextAtom {
                            text: label,
                            run,
                            font: FONT_SANS,
                            size: size * 0.9,
                            color: MUTED_COLOR,
                            italic: false,
                            underline: false,
                            strike: false,
                            bg: false,
                            link: None,
                            width,
                        }));
                    }
                }
                Inline::Checkbox { checked } => atoms.push(Atom::Checkbox { checked: *checked }),
                Inline::Footnote(name) => {
                    let label = name.clone();
                    let text_size = size * 0.72;
                    let mut run = self.fonts.shape_run(FONT_SANS, &label, text_size);
                    for glyph in &mut run.glyphs {
                        glyph.dy += text_size * 0.36;
                    }
                    self.mark_run(&run);
                    let width = run.width;
                    atoms.push(Atom::Text(TextAtom {
                        text: label,
                        run,
                        font: FONT_SANS,
                        size: text_size,
                        color: LINK_COLOR,
                        italic: false,
                        underline: false,
                        strike: false,
                        bg: false,
                        link: None,
                        width,
                    }));
                }
                Inline::HardBreak => atoms.push(Atom::Break),
            }
        }
        atoms
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_inlines(
        &mut self,
        inlines: &[Inline],
        width: f32,
        size: f32,
        color: Rgb,
        bold: bool,
        ascent_ratio: f32,
        descent_ratio: f32,
    ) -> Vec<Line> {
        let atoms = self.atoms_for_inlines(inlines, size, color, bold);
        let mut lines = Vec::new();
        let mut line = Line::new(size, ascent_ratio, descent_ratio);
        let mut x = 0.0f32;

        for atom in atoms {
            if self.limit_hit {
                break;
            }
            match atom {
                Atom::Break => {
                    if !line.items.is_empty() {
                        lines.push(std::mem::replace(
                            &mut line,
                            Line::new(size, ascent_ratio, descent_ratio),
                        ));
                        x = 0.0;
                    }
                }
                Atom::Text(atom) => {
                    self.place_text_atom(
                        &mut lines,
                        &mut line,
                        &mut x,
                        width,
                        size,
                        ascent_ratio,
                        descent_ratio,
                        atom,
                    );
                }
                Atom::Image {
                    id,
                    width: image_width,
                    height,
                    depth,
                    alt,
                } => {
                    let mut width_scale = 1.0;
                    if image_width > width && width > 0.0 {
                        width_scale = width / image_width;
                    }
                    let image_width = image_width * width_scale;
                    let height = height * width_scale;
                    let depth = depth * width_scale;
                    if x > 0.0 && x + image_width > width + 0.5 {
                        lines.push(std::mem::replace(
                            &mut line,
                            Line::new(size, ascent_ratio, descent_ratio),
                        ));
                        x = 0.0;
                    }
                    line.items.push((
                        x,
                        LineItem::Image {
                            id,
                            width: image_width,
                            height,
                            depth,
                            alt,
                        },
                    ));
                    line.ascent = line.ascent.max(height - depth + 2.0);
                    line.descent = line.descent.max(depth);
                    x += image_width;
                    line.width = x;
                }
                Atom::Checkbox { checked } => {
                    if x > 0.0 && x + 14.0 > width + 0.5 {
                        lines.push(std::mem::replace(
                            &mut line,
                            Line::new(size, ascent_ratio, descent_ratio),
                        ));
                        x = 0.0;
                    }
                    line.items.push((x, LineItem::Checkbox { checked }));
                    line.ascent = line.ascent.max(size * 0.75);
                    x += 14.0;
                    line.width = x;
                }
            }
        }
        if !line.items.is_empty() {
            lines.push(line);
        }
        lines
    }

    #[allow(clippy::too_many_arguments)]
    fn place_text_atom(
        &mut self,
        lines: &mut Vec<Line>,
        line: &mut Line,
        x: &mut f32,
        width: f32,
        size: f32,
        ascent_ratio: f32,
        descent_ratio: f32,
        atom: TextAtom,
    ) {
        let starts_with_closing = atom.text.chars().next().is_some_and(is_closing_punctuation);
        if !starts_with_closing && *x > 0.0 && *x + atom.width > width + 0.5 {
            lines.push(std::mem::replace(
                line,
                Line::new(size, ascent_ratio, descent_ratio),
            ));
            *x = 0.0;
        }
        let chars = atom.text.chars().count();
        if atom.width > width && chars > 1 && line.items.is_empty() {
            for ch in atom.text.chars() {
                let text = ch.to_string();
                let run = self.fonts.shape_mixed(atom.font, &text, atom.size);
                self.mark_run(&run);
                let piece_width = run.width;
                let piece = TextAtom {
                    text,
                    run,
                    font: atom.font,
                    size: atom.size,
                    color: atom.color,
                    italic: atom.italic,
                    underline: atom.underline,
                    strike: atom.strike,
                    bg: atom.bg,
                    link: atom.link.clone(),
                    width: piece_width,
                };
                self.place_text_atom(
                    lines,
                    line,
                    x,
                    width,
                    size,
                    ascent_ratio,
                    descent_ratio,
                    piece,
                );
                if self.limit_hit {
                    return;
                }
            }
            return;
        }
        line.items.push((
            *x,
            LineItem::Run {
                run: atom.run,
                size: atom.size,
                color: atom.color,
                italic: atom.italic,
                underline: atom.underline,
                strike: atom.strike,
                bg: atom.bg,
                link: atom.link,
                width: atom.width,
            },
        ));
        *x += atom.width;
        line.width = *x;
        line.ascent = line.ascent.max(size * ascent_ratio);
        line.descent = line.descent.max(size * descent_ratio);
    }

    fn text_lines(&mut self, text: &str, size: f32, color: Rgb, width: f32) -> Vec<Line> {
        let inlines = vec![Inline::Text {
            text: text.to_owned(),
            style: Style::default(),
        }];
        self.layout_inlines(&inlines, width, size, color, false, 1.3, 0.42)
    }

    fn draw_lines(&mut self, lines: &[Line], x: f32, width: f32, alignment: Alignment) {
        for (index, line) in lines.iter().enumerate() {
            if self.limit_hit {
                return;
            }
            if self.remaining() < line.height() {
                self.new_page();
                if self.limit_hit {
                    return;
                }
            } else if index + 2 == lines.len()
                && index > 0
                && self.remaining() - line.height() < lines[index + 1].height()
            {
                self.new_page();
                if self.limit_hit {
                    return;
                }
            }
            let baseline = self.y - line.ascent;
            self.emit_line(line, x, baseline, width, alignment);
            self.y -= line.height();
        }
    }

    fn add_link(&mut self, x: f32, y: f32, width: f32, height: f32, url: &str) {
        let page = self.pages.last_mut().expect("至少有一页");
        if let Some(last) = page.links.last_mut() {
            let contiguous = (last.x + last.width - x).abs() < 0.01;
            let same_line = (last.y - y).abs() < 0.01 && (last.height - height).abs() < 0.01;
            if contiguous && same_line && last.url == url {
                last.width += width;
                return;
            }
        }
        page.links.push(LinkTarget {
            x,
            y,
            width,
            height,
            url: url.to_owned(),
        });
    }

    fn emit_line(&mut self, line: &Line, x: f32, baseline: f32, width: f32, alignment: Alignment) {
        let offset = match alignment {
            Alignment::Center => ((width - line.width) / 2.0).max(0.0),
            Alignment::Right => (width - line.width).max(0.0),
            _ => 0.0,
        };
        for (dx, item) in &line.items {
            let item_x = x + offset + dx;
            match item {
                LineItem::Run {
                    run,
                    size,
                    color,
                    italic,
                    underline,
                    strike,
                    bg,
                    link,
                    width,
                } => {
                    if *bg {
                        self.ops().push(Op::Rect {
                            x: item_x - 1.5,
                            y: baseline - size * 0.30,
                            width: width + 3.0,
                            height: size * 1.15,
                            color: INLINE_CODE_BG,
                        });
                    }
                    if *underline {
                        self.ops().push(Op::Line {
                            x1: item_x,
                            y1: baseline - 1.7,
                            x2: item_x + width,
                            y2: baseline - 1.7,
                            width: 0.55,
                            color: *color,
                        });
                    }
                    if *strike {
                        self.ops().push(Op::Line {
                            x1: item_x,
                            y1: baseline + size * 0.26,
                            x2: item_x + width,
                            y2: baseline + size * 0.26,
                            width: 0.55,
                            color: *color,
                        });
                    }
                    self.emit_run(run, *size, *color, *italic, item_x, baseline);
                    if let Some(url) = link {
                        if is_clickable_url(url) {
                            self.add_link(item_x, baseline - size * 0.95, *width, size * 1.23, url);
                        }
                    }
                }
                LineItem::Image {
                    id,
                    width,
                    height,
                    depth,
                    alt,
                } => {
                    let alt = (!alt.is_empty()).then(|| alt.clone());
                    self.ops().push(Op::Image {
                        id: *id,
                        x: item_x,
                        y: baseline - depth,
                        width: *width,
                        height: *height,
                        alt,
                    });
                    self.pages
                        .last_mut()
                        .expect("至少有一页")
                        .images
                        .insert(*id);
                }
                LineItem::Checkbox { checked, .. } => {
                    self.draw_checkbox(item_x, baseline, *checked);
                }
            }
        }
    }

    fn emit_text(
        &mut self,
        x: f32,
        baseline: f32,
        size: f32,
        color: Rgb,
        skew: f32,
        run: ShapedRun,
    ) {
        self.mark_run(&run);
        self.emit_run(&run, size, color, skew != 0.0, x, baseline);
    }

    fn emit_run(
        &mut self,
        run: &ShapedRun,
        size: f32,
        color: Rgb,
        italic: bool,
        x: f32,
        baseline: f32,
    ) {
        let mut groups: Vec<(usize, Vec<PlacedGlyph>)> = Vec::new();
        for glyph in &run.glyphs {
            if glyph.gid == 0 {
                continue;
            }
            let placed = PlacedGlyph {
                gid: glyph.gid,
                x: x + glyph.dx,
                y: baseline + glyph.dy,
            };
            match groups.last_mut() {
                Some((font, glyphs)) if *font == glyph.font => glyphs.push(placed),
                _ => groups.push((glyph.font, vec![placed])),
            }
        }
        let skew = if italic { 0.21 } else { 0.0 };
        for (font, glyphs) in groups {
            if glyphs.is_empty() {
                continue;
            }
            self.ops().push(Op::Text {
                font,
                size,
                color,
                skew,
                glyphs,
            });
        }
    }

    fn draw_checkbox(&mut self, x: f32, baseline: f32, checked: bool) {
        let side = 8.5;
        let bottom = baseline - 2.0;
        let top = bottom + side;
        let left = x;
        let right = x + side;
        for (x1, y1, x2, y2) in [
            (left, bottom, right, bottom),
            (right, bottom, right, top),
            (right, top, left, top),
            (left, top, left, bottom),
        ] {
            self.ops().push(Op::Line {
                x1,
                y1,
                x2,
                y2,
                width: 0.7,
                color: CHECK_BORDER,
            });
        }
        if checked {
            self.ops().push(Op::Line {
                x1: left + 1.8,
                y1: bottom + 4.2,
                x2: left + 3.5,
                y2: bottom + 2.5,
                width: 1.1,
                color: CHECK_COLOR,
            });
            self.ops().push(Op::Line {
                x1: left + 3.5,
                y1: bottom + 2.5,
                x2: right - 1.4,
                y2: top - 1.7,
                width: 1.1,
                color: CHECK_COLOR,
            });
        }
    }

    fn finish(self, title: &str) -> Result<Vec<u8>, String> {
        write_pdf(self, title)
    }
}

fn color32(color: Rgb) -> Color32 {
    Color32::from_rgb(
        (color.0[0] * 255.0).round().clamp(0.0, 255.0) as u8,
        (color.0[1] * 255.0).round().clamp(0.0, 255.0) as u8,
        (color.0[2] * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

fn color_image_to_rgb(image: &ColorImage) -> ImageData {
    let mut rgb = Vec::with_capacity(image.pixels.len() * 3);
    for pixel in &image.pixels {
        let alpha = pixel.a() as u32;
        let inverse = 255 - alpha;
        for channel in [pixel.r(), pixel.g(), pixel.b()] {
            rgb.push(((channel as u32 * alpha + 255 * inverse) / 255) as u8);
        }
    }
    ImageData::Rgb {
        width: image.size[0] as u32,
        height: image.size[1] as u32,
        rgb,
    }
}

struct TableCellLayout {
    lines: Vec<Line>,
}

fn table_row_content_height(cells: &[TableCellLayout]) -> f32 {
    cells
        .iter()
        .map(|cell| cell.lines.iter().map(Line::height).sum::<f32>())
        .fold(0.0f32, f32::max)
}

fn take_table_row_chunk(
    cells: &mut [TableCellLayout],
    capacity: f32,
    pad_y: f32,
) -> (Vec<TableCellLayout>, f32) {
    let mut chunk = Vec::with_capacity(cells.len());
    let mut height = 0.0f32;
    for cell in cells.iter_mut() {
        let mut used = 0.0f32;
        let mut take = 0usize;
        for line in &cell.lines {
            if take > 0 && used + line.height() > capacity + 0.01 {
                break;
            }
            used += line.height();
            take += 1;
        }
        let rest = cell.lines.split_off(take);
        let lines = std::mem::replace(&mut cell.lines, rest);
        height = height.max(used);
        chunk.push(TableCellLayout { lines });
    }
    (chunk, height + pad_y * 2.0)
}

const MAX_IMAGE_PIXELS: u64 = 12_000_000;

fn load_image_file(path: &Path) -> Option<ImageData> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(128 * 1024 * 1024);
    let mut reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    if reader.format() == Some(image::ImageFormat::Jpeg)
        && std::fs::metadata(path).is_ok_and(|meta| meta.len() <= 64 * 1024 * 1024)
    {
        if let Ok(bytes) = std::fs::read(path) {
            if let Some((width, height, components)) = jpeg_info(&bytes) {
                if width > 0
                    && height > 0
                    && width as u64 * height as u64 <= MAX_IMAGE_PIXELS
                    && matches!(components, 1 | 3)
                {
                    return Some(ImageData::Jpeg {
                        width,
                        height,
                        bytes,
                        gray: components == 1,
                    });
                }
            }
        }
    }
    reader.limits(limits);
    let mut dynamic = reader.decode().ok()?;
    let (mut width, mut height) = (dynamic.width(), dynamic.height());
    if width == 0 || height == 0 {
        return None;
    }
    if width as u64 * height as u64 > MAX_IMAGE_PIXELS {
        let factor = (MAX_IMAGE_PIXELS as f64 / (width as f64 * height as f64)).sqrt() as f32;
        width = ((width as f32 * factor).round() as u32).max(1);
        height = ((height as f32 * factor).round() as u32).max(1);
        dynamic = dynamic.resize_exact(width, height, image::imageops::FilterType::Triangle);
    }
    let rgba = dynamic.to_rgba8();
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for pixel in rgba.pixels() {
        let alpha = pixel[3] as u32;
        let inverse = 255 - alpha;
        for channel in [pixel[0], pixel[1], pixel[2]] {
            rgb.push(((channel as u32 * alpha + 255 * inverse) / 255) as u8);
        }
    }
    Some(ImageData::Rgb { width, height, rgb })
}

fn jpeg_info(bytes: &[u8]) -> Option<(u32, u32, u8)> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut index = 2;
    while index + 4 <= bytes.len() {
        if bytes[index] != 0xFF {
            index += 1;
            continue;
        }
        let mut marker = bytes[index + 1];
        index += 2;
        while marker == 0xFF {
            marker = *bytes.get(index)?;
            index += 1;
        }
        match marker {
            0xD8 | 0x01 | 0xD0..=0xD7 => continue,
            0xD9 | 0xDA => return None,
            _ => {}
        }
        let length = u16::from_be_bytes([*bytes.get(index)?, *bytes.get(index + 1)?]) as usize;
        if length < 2 {
            return None;
        }
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            if length < 8 || *bytes.get(index + 2)? != 8 {
                return None;
            }
            let height =
                u16::from_be_bytes([*bytes.get(index + 3)?, *bytes.get(index + 4)?]) as u32;
            let width = u16::from_be_bytes([*bytes.get(index + 5)?, *bytes.get(index + 6)?]) as u32;
            let components = *bytes.get(index + 7)?;
            return Some((width, height, components));
        }
        index += length;
    }
    None
}

fn image_alt(alt: &str, src: &str) -> Option<String> {
    let alt = alt.trim();
    if !alt.is_empty() {
        Some(alt.to_owned())
    } else {
        let src = src.trim();
        (!src.is_empty()).then(|| src.to_owned())
    }
}

fn fit_block_image(width: f32, height: f32, max_width: f32) -> (f32, f32) {
    let max_height = PAGE_H - MARGIN_TOP - MARGIN_BOTTOM - 20.0;
    let mut scale = 1.0f32;
    if width > max_width {
        scale = max_width / width;
    }
    if height * scale > max_height {
        scale = max_height / height;
    }
    (width * scale, height * scale)
}

fn find_syntax<'a>(ps: &'a SyntaxSet, language: &str) -> Option<&'a SyntaxReference> {
    let token = language
        .split([' ', ','])
        .next()
        .unwrap_or(language)
        .trim()
        .trim_matches(|ch: char| matches!(ch, '{' | '}' | '.' | '#'));
    let alias = match token.to_ascii_lowercase().as_str() {
        "golang" => "go",
        "csharp" | "c#" => "cs",
        "fsharp" | "f#" => "fs",
        "objc" | "objective-c" => "m",
        "objective-c++" => "mm",
        "shell" | "console" | "terminal" => "sh",
        "jsx" | "mjs" | "cjs" => "js",
        "text" | "plaintext" => "txt",
        _ => token,
    };
    ps.find_syntax_by_name(alias)
        .or_else(|| ps.find_syntax_by_extension(alias))
        .or_else(|| {
            ps.syntaxes()
                .iter()
                .find(|syntax| syntax.name.eq_ignore_ascii_case(alias))
        })
        .or_else(|| {
            ps.syntaxes().iter().find(|syntax| {
                syntax
                    .file_extensions
                    .iter()
                    .any(|extension| extension.eq_ignore_ascii_case(alias))
            })
        })
}

fn code_color_spans(code: &str, language: &str) -> Vec<(Range<usize>, Rgb)> {
    SYNTAX_RESOURCES.with(|resources| {
        let Some(syntax) = find_syntax(&resources.ps, language) else {
            return Vec::new();
        };
        let Some(theme) = resources.ts.themes.get(CODE_THEME) else {
            return Vec::new();
        };
        let mut highlighter = HighlightLines::new(syntax, theme);
        let mut spans = Vec::new();
        let mut offset = 0usize;
        for line in LinesWithEndings::from(code) {
            let Ok(ranges) = highlighter.highlight_line(line, &resources.ps) else {
                break;
            };
            for (style, text) in ranges {
                let start = offset + (text.as_ptr() as usize - line.as_ptr() as usize);
                let end = start + text.len();
                if start < end {
                    let foreground = style.foreground;
                    spans.push((
                        start..end,
                        Rgb([
                            foreground.r as f32 / 255.0,
                            foreground.g as f32 / 255.0,
                            foreground.b as f32 / 255.0,
                        ]),
                    ));
                }
            }
            offset += line.len();
        }
        spans
    })
}

fn plain_inline_text(inlines: &[Inline]) -> String {
    let mut text = String::new();
    for inline in inlines {
        match inline {
            Inline::Text { text: piece, .. } => text.push_str(piece),
            Inline::Math { latex, .. } => text.push_str(latex),
            Inline::Image { src, alt } => {
                if alt.trim().is_empty() {
                    text.push_str(src);
                } else {
                    text.push_str(alt);
                }
            }
            Inline::Footnote(name) => {
                text.push('[');
                text.push_str(name);
                text.push(']');
            }
            Inline::Checkbox { .. } | Inline::HardBreak => text.push(' '),
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_clickable_url(url: &str) -> bool {
    let url = url.trim().to_ascii_lowercase();
    ["http://", "https://", "mailto:", "ftp://"]
        .iter()
        .any(|scheme| url.starts_with(scheme))
}

fn pdf_uri(url: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(url.len());
    for &byte in url.trim().as_bytes() {
        match byte {
            b' ' => bytes.extend_from_slice(b"%20"),
            0x21..=0x7E => bytes.push(byte),
            _ => bytes.extend_from_slice(format!("%{byte:02X}").as_bytes()),
        }
    }
    bytes
}

fn is_closing_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '。' | '，'
            | '、'
            | '；'
            | '：'
            | '！'
            | '？'
            | '）'
            | '》'
            | '」'
            | '』'
            | '】'
            | '〕'
            | '…'
            | '—'
            | '.'
            | ','
            | ';'
            | ':'
            | '!'
            | '?'
            | ')'
            | ']'
            | '}'
            | '”'
            | '’'
    )
}

fn sanitize_text(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '\n' | '\r' | '\t' => ' ',
            ch if ch.is_control() => ' ',
            ch => ch,
        })
        .collect()
}

fn split_line_breaks(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut pieces = Vec::new();
    let mut start = 0;
    for (index, _) in unicode_linebreak::linebreaks(text) {
        if index > start && index < text.len() {
            pieces.push(text[start..index].to_owned());
            start = index;
        }
    }
    if start < text.len() {
        pieces.push(text[start..].to_owned());
    }
    if pieces.is_empty() {
        pieces.push(text.to_owned());
    }
    pieces
}

enum ImageAtomRef {
    File { src: String, alt: String },
    Math(String),
}

fn image_only_inlines(inlines: &[Inline]) -> Option<Vec<ImageAtomRef>> {
    let mut images = Vec::new();
    for inline in inlines {
        match inline {
            Inline::Image { src, alt } => images.push(ImageAtomRef::File {
                src: src.clone(),
                alt: alt.clone(),
            }),
            Inline::Math {
                latex,
                display: true,
            } => images.push(ImageAtomRef::Math(latex.clone())),
            Inline::Text { text, .. } if text.trim().is_empty() => {}
            Inline::HardBreak => {}
            _ => return None,
        }
    }
    (!images.is_empty()).then_some(images)
}

struct PreparedFont {
    remap: HashMap<u16, u16>,
    subset: Vec<u8>,
    widths: Vec<f32>,
    to_unicode: Vec<u8>,
    base_name: &'static str,
    cff: bool,
    fixed_pitch: bool,
    ascent: f32,
    descent: f32,
    cap_height: f32,
    bbox: [f32; 4],
}

fn prepare_font(font: &FontData, used: &BTreeSet<u16>) -> Result<PreparedFont, String> {
    let info = SystemInfo {
        registry: Str(b"Adobe"),
        ordering: Str(b"Identity"),
        supplement: 0,
    };
    let mut remapper = subsetter::GlyphRemapper::new();
    for gid in used {
        remapper.remap(*gid);
    }
    let subset = subsetter::subset(font.bytes, font.index, &remapper)
        .map_err(|err| crate::tf!("字体子集化失败：{}", "Font subsetting failed: {}", err))?;
    let mut widths = Vec::new();
    let mut remap = HashMap::new();
    for old in remapper.remapped_gids() {
        if let Some(new) = remapper.get(old) {
            remap.insert(old, new);
        }
        widths.push(font.width_1000(old));
    }

    let chars = gid_to_char(font, used);
    let mut cmap = UnicodeCmap::new(Name(b"ToUnicode"), info);
    for old in remapper.remapped_gids() {
        if old == 0 {
            continue;
        }
        if let (Some(new), Some(ch)) = (remapper.get(old), chars.get(&old)) {
            cmap.pair(new, *ch);
        }
    }

    let upem = font.upem();
    let bbox = font.face.global_bounding_box();
    Ok(PreparedFont {
        remap,
        subset,
        widths,
        to_unicode: cmap.finish().into_vec(),
        base_name: font.ps_name,
        cff: font.cff,
        fixed_pitch: font.fixed_pitch,
        ascent: font.face.ascender() as f32 / upem * 1000.0,
        descent: font.face.descender() as f32 / upem * 1000.0,
        cap_height: font
            .face
            .capital_height()
            .map(|value| value as f32 / upem * 1000.0)
            .unwrap_or(700.0),
        bbox: [
            bbox.x_min as f32 / upem * 1000.0,
            bbox.y_min as f32 / upem * 1000.0,
            bbox.x_max as f32 / upem * 1000.0,
            bbox.y_max as f32 / upem * 1000.0,
        ],
    })
}

fn gid_to_char(font: &FontData, used: &BTreeSet<u16>) -> HashMap<u16, char> {
    let mut map: HashMap<u16, (char, u8)> = HashMap::new();
    let Some(cmap) = font.face.tables().cmap else {
        return HashMap::new();
    };
    for subtable in cmap.subtables {
        subtable.codepoints(|codepoint| {
            let Some(ch) = char::from_u32(codepoint) else {
                return;
            };
            if let Some(gid) = font.face.glyph_index(ch) {
                if gid.0 == 0 || !used.contains(&gid.0) {
                    return;
                }
                let score = if is_compatibility_codepoint(codepoint) {
                    1
                } else {
                    0
                };
                match map.get(&gid.0) {
                    Some((_, existing)) if *existing <= score => {}
                    _ => {
                        map.insert(gid.0, (ch, score));
                    }
                }
            }
        });
    }
    map.into_iter().map(|(gid, (ch, _))| (gid, ch)).collect()
}

fn is_compatibility_codepoint(codepoint: u32) -> bool {
    (0x2E80..=0x2FFF).contains(&codepoint)
        || (0xF900..=0xFAFF).contains(&codepoint)
        || (0xFE30..=0xFE4F).contains(&codepoint)
}

fn write_pdf(layout: Layout<'_>, title: &str) -> Result<Vec<u8>, String> {
    if layout.limit_hit {
        return Err(crate::tr!("文档页数过多", "Too many pages").to_owned());
    }
    let fonts = layout.fonts;
    let mut prepared = Vec::new();
    for (index, font) in fonts.faces.iter().enumerate() {
        prepared.push(prepare_font(font, &layout.used[index])?);
    }

    let mut pdf = Pdf::new();
    let catalog_id = Ref::new(1);
    let pages_id = Ref::new(2);
    let mut next_ref = 3;
    let mut alloc = || {
        let reference = Ref::new(next_ref);
        next_ref += 1;
        reference
    };

    let page_ids: Vec<Ref> = layout.pages.iter().map(|_| alloc()).collect();
    let content_ids: Vec<Ref> = layout.pages.iter().map(|_| alloc()).collect();
    let image_ids: Vec<Ref> = layout.images.iter().map(|_| alloc()).collect();
    let font_refs: Vec<(Ref, Ref, Ref, Ref, Ref)> = fonts
        .faces
        .iter()
        .map(|_| (alloc(), alloc(), alloc(), alloc(), alloc()))
        .collect();
    let info_id = alloc();
    let mut link_annots: Vec<Vec<LinkAnnot>> = Vec::with_capacity(layout.pages.len());
    for page in &layout.pages {
        let mut annots = Vec::new();
        for link in &page.links {
            annots.push(LinkAnnot {
                id: alloc(),
                rect: Rect::new(link.x, link.y, link.x + link.width, link.y + link.height),
                url: link.url.clone(),
            });
        }
        link_annots.push(annots);
    }
    let outline_root = (!layout.headings.is_empty()).then(&mut alloc);
    let outline_ids: Vec<Ref> = layout.headings.iter().map(|_| alloc()).collect();

    struct OutlineNode {
        parent: Option<usize>,
        children: Vec<usize>,
        prev: Option<usize>,
        next: Option<usize>,
    }

    fn outline_descendants(nodes: &[OutlineNode], index: usize) -> usize {
        nodes[index]
            .children
            .iter()
            .map(|&child| 1 + outline_descendants(nodes, child))
            .sum()
    }

    let mut nodes: Vec<OutlineNode> = layout
        .headings
        .iter()
        .map(|_| OutlineNode {
            parent: None,
            children: Vec::new(),
            prev: None,
            next: None,
        })
        .collect();
    let mut stack: Vec<usize> = Vec::new();
    for index in 0..layout.headings.len() {
        while let Some(&top) = stack.last() {
            if layout.headings[top].level < layout.headings[index].level {
                break;
            }
            stack.pop();
        }
        nodes[index].parent = stack.last().copied();
        if let Some(parent) = nodes[index].parent {
            nodes[parent].children.push(index);
        }
        stack.push(index);
    }
    let roots: Vec<usize> = (0..nodes.len())
        .filter(|index| nodes[*index].parent.is_none())
        .collect();
    let mut sibling_groups = vec![roots.clone()];
    for node in &nodes {
        if !node.children.is_empty() {
            sibling_groups.push(node.children.clone());
        }
    }
    for group in &sibling_groups {
        for pair in group.windows(2) {
            nodes[pair[0]].next = Some(pair[1]);
            nodes[pair[1]].prev = Some(pair[0]);
        }
    }

    let mut catalog = pdf.catalog(catalog_id);
    catalog.pages(pages_id);
    if let Some(root) = outline_root {
        catalog.outlines(root);
        catalog.page_mode(PageMode::UseOutlines);
    }
    catalog.finish();

    pdf.pages(pages_id)
        .kids(page_ids.iter().copied())
        .count(page_ids.len() as i32);

    for (index, page) in layout.pages.iter().enumerate() {
        let mut writer = pdf.page(page_ids[index]);
        writer.parent(pages_id);
        writer.media_box(Rect::new(0.0, 0.0, PAGE_W, PAGE_H));
        writer.contents(content_ids[index]);
        {
            let mut resources = writer.resources();
            {
                let mut font_dict = resources.fonts();
                for (font_index, (type0, _, _, _, _)) in font_refs.iter().enumerate() {
                    font_dict.pair(Name(FONT_NAMES[font_index]), *type0);
                }
            }
            if !page.images.is_empty() {
                let mut xobjects = resources.x_objects();
                for image in &page.images {
                    let name = format!("Im{image}");
                    xobjects.pair(Name(name.as_bytes()), image_ids[*image]);
                }
            }
        }
        if !link_annots[index].is_empty() {
            writer.annotations(link_annots[index].iter().map(|annot| annot.id));
        }
    }

    for annots in &link_annots {
        for annot in annots {
            let mut link = pdf.annotation(annot.id);
            link.subtype(AnnotationType::Link);
            link.rect(annot.rect);
            link.border(0.0, 0.0, 0.0, None);
            let uri = pdf_uri(&annot.url);
            link.action().action_type(ActionType::Uri).uri(Str(&uri));
            link.finish();
        }
    }

    for (data, image_id) in layout.images.iter().zip(image_ids.iter()) {
        match data {
            ImageData::Rgb { width, height, rgb } => {
                let compressed = miniz_oxide::deflate::compress_to_vec_zlib(rgb, 6);
                let mut object = pdf.image_xobject(*image_id, &compressed);
                object.filter(Filter::FlateDecode);
                object.width(*width as i32);
                object.height(*height as i32);
                object.color_space().device_rgb();
                object.bits_per_component(8);
            }
            ImageData::Jpeg {
                width,
                height,
                bytes,
                gray,
            } => {
                let mut object = pdf.image_xobject(*image_id, bytes);
                object.filter(Filter::DctDecode);
                object.width(*width as i32);
                object.height(*height as i32);
                if *gray {
                    object.color_space().device_gray();
                } else {
                    object.color_space().device_rgb();
                }
                object.bits_per_component(8);
            }
        }
    }

    for (index, prepared) in prepared.iter().enumerate() {
        let (type0_id, cid_id, descriptor_id, font_file_id, to_unicode_id) = font_refs[index];
        let base_name = prepared.base_name;
        let info = SystemInfo {
            registry: Str(b"Adobe"),
            ordering: Str(b"Identity"),
            supplement: 0,
        };

        let mut type0 = pdf.type0_font(type0_id);
        type0.base_font(Name(base_name.as_bytes()));
        type0.encoding_predefined(Name(b"Identity-H"));
        type0.descendant_font(cid_id);
        type0.to_unicode(to_unicode_id);
        type0.finish();

        let mut cid = pdf.cid_font(cid_id);
        cid.subtype(if prepared.cff {
            CidFontType::Type0
        } else {
            CidFontType::Type2
        });
        cid.base_font(Name(base_name.as_bytes()));
        cid.system_info(info);
        cid.font_descriptor(descriptor_id);
        cid.default_width(1000.0);
        cid.widths().consecutive(0, prepared.widths.iter().copied());
        if !prepared.cff {
            cid.cid_to_gid_map_predefined(Name(b"Identity"));
        }
        cid.finish();

        let mut descriptor = pdf.font_descriptor(descriptor_id);
        descriptor.name(Name(base_name.as_bytes()));
        let mut flags = FontFlags::NON_SYMBOLIC;
        if prepared.fixed_pitch {
            flags |= FontFlags::FIXED_PITCH;
        }
        descriptor.flags(flags);
        descriptor.bbox(Rect::new(
            prepared.bbox[0],
            prepared.bbox[1],
            prepared.bbox[2],
            prepared.bbox[3],
        ));
        descriptor.italic_angle(0.0);
        descriptor.ascent(prepared.ascent);
        descriptor.descent(prepared.descent);
        descriptor.cap_height(prepared.cap_height);
        descriptor.stem_v(if index == FONT_SANS_BOLD { 120.0 } else { 80.0 });
        if prepared.cff {
            descriptor.font_file3(font_file_id);
        } else {
            descriptor.font_file2(font_file_id);
        }
        descriptor.finish();

        let font_bytes = miniz_oxide::deflate::compress_to_vec_zlib(&prepared.subset, 6);
        let mut stream = pdf.stream(font_file_id, &font_bytes);
        stream.filter(Filter::FlateDecode);
        if prepared.cff {
            stream.pair(Name(b"Subtype"), Name(b"OpenType"));
        }
        stream.finish();

        let to_unicode = miniz_oxide::deflate::compress_to_vec_zlib(&prepared.to_unicode, 6);
        pdf.stream(to_unicode_id, &to_unicode)
            .filter(Filter::FlateDecode);
    }

    for (page, content_id) in layout.pages.iter().zip(content_ids.iter()) {
        let mut content = Content::new();
        for op in &page.ops {
            match op {
                Op::Text {
                    font,
                    size,
                    color,
                    skew,
                    glyphs,
                } => {
                    let prepared = &prepared[*font];
                    content.begin_text();
                    content.set_fill_rgb(color.0[0], color.0[1], color.0[2]);
                    content.set_font(Name(FONT_NAMES[*font]), *size);
                    for glyph in glyphs {
                        let Some(cid) = prepared.remap.get(&glyph.gid) else {
                            continue;
                        };
                        content.set_text_matrix([1.0, 0.0, *skew, 1.0, glyph.x, glyph.y]);
                        content.show(Str(&cid.to_be_bytes()));
                    }
                    content.end_text();
                }
                Op::Rect {
                    x,
                    y,
                    width,
                    height,
                    color,
                } => {
                    content.set_fill_rgb(color.0[0], color.0[1], color.0[2]);
                    content.rect(*x, *y, *width, *height);
                    content.fill_nonzero();
                }
                Op::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    width,
                    color,
                } => {
                    content.set_stroke_rgb(color.0[0], color.0[1], color.0[2]);
                    content.set_line_width(*width);
                    content.move_to(*x1, *y1);
                    content.line_to(*x2, *y2);
                    content.stroke();
                }
                Op::Path {
                    points,
                    closed,
                    fill,
                    stroke,
                } => {
                    content.save_state();
                    if let Some(stroke) = stroke {
                        content.set_stroke_rgb(
                            stroke.color.0[0],
                            stroke.color.0[1],
                            stroke.color.0[2],
                        );
                        content.set_line_width(stroke.width);
                        content.set_line_join(LineJoinStyle::RoundJoin);
                        if let Some((dash, gap)) = stroke.dash {
                            content.set_dash_pattern([dash, gap], 0.0);
                        }
                    }
                    if let Some(fill) = fill {
                        content.set_fill_rgb(fill.0[0], fill.0[1], fill.0[2]);
                    }
                    if points.len() >= 2 {
                        content.move_to(points[0].0, points[0].1);
                        for point in &points[1..] {
                            content.line_to(point.0, point.1);
                        }
                        if *closed {
                            content.close_path();
                        }
                        match (fill.is_some(), stroke.is_some()) {
                            (true, true) => {
                                content.fill_nonzero_and_stroke();
                            }
                            (true, false) => {
                                content.fill_nonzero();
                            }
                            (false, true) => {
                                content.stroke();
                            }
                            (false, false) => {}
                        }
                    }
                    content.restore_state();
                }
                Op::SaveState => {
                    content.save_state();
                }
                Op::RestoreState => {
                    content.restore_state();
                }
                Op::Transform(matrix) => {
                    content.transform(*matrix);
                }
                Op::Image {
                    id,
                    x,
                    y,
                    width,
                    height,
                    alt,
                } => {
                    let name = format!("Im{id}");
                    if let Some(alt) = alt {
                        let mut marked =
                            content.begin_marked_content_with_properties(Name(b"Span"));
                        marked.properties().actual_text(TextStr(alt));
                    }
                    content.save_state();
                    content.transform([*width, 0.0, 0.0, *height, *x, *y]);
                    content.x_object(Name(name.as_bytes()));
                    content.restore_state();
                    if alt.is_some() {
                        content.end_marked_content();
                    }
                }
            }
        }
        let bytes = content.finish().into_vec();
        let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&bytes, 6);
        pdf.stream(*content_id, &compressed)
            .filter(Filter::FlateDecode);
    }

    if let Some(root_id) = outline_root {
        let mut root = pdf.outline(root_id);
        if let (Some(first), Some(last)) = (roots.first(), roots.last()) {
            root.first(outline_ids[*first]);
            root.last(outline_ids[*last]);
        }
        root.count(layout.headings.len() as i32);
        root.finish();

        for (index, entry) in layout.headings.iter().enumerate() {
            let node = &nodes[index];
            let mut item = pdf.outline_item(outline_ids[index]);
            item.title(TextStr(&entry.title));
            item.parent(
                node.parent
                    .map(|parent| outline_ids[parent])
                    .unwrap_or(root_id),
            );
            if let Some(prev) = node.prev {
                item.prev(outline_ids[prev]);
            }
            if let Some(next) = node.next {
                item.next(outline_ids[next]);
            }
            if let (Some(&first), Some(&last)) = (node.children.first(), node.children.last()) {
                item.first(outline_ids[first]);
                item.last(outline_ids[last]);
                item.count(outline_descendants(&nodes, index) as i32);
            }
            item.dest()
                .page(page_ids[entry.page])
                .xyz(0.0, entry.y, None);
            item.finish();
        }
    }

    let mut info = pdf.document_info(info_id);
    info.title(TextStr(title));
    info.creator(TextStr("Stilus"));
    info.producer(TextStr("Stilus"));
    info.finish();

    Ok(pdf.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn distinct_colors(spans: &[(Range<usize>, Rgb)]) -> usize {
        let mut colors: Vec<Rgb> = Vec::new();
        for (_, color) in spans {
            if !colors.contains(color) {
                colors.push(*color);
            }
        }
        colors.len()
    }

    const SAMPLE: &str = "# Stilus 导出测试\n\n这是正文，包含 **粗体**、*斜体*、`行内代码` 以及[链接](https://example.com)。English text mixed with 中文，行内公式 $E = mc^2$。\n\n![示例图片](docs/assets/stilus-light.png)\n\n## 二级标题\n\n- 第一项\n- 第二项，包含 `code`\n  - 嵌套列表\n  - 另一项\n- [x] 已完成任务\n- [ ] 未完成任务\n\n1. 第一步\n2. 第二步\n   - 子步骤\n3. 第三步\n\n### 三级标题\n\n#### 四级标题\n\n> 引用段落。\n> 第二行引用。\n>\n> - 引用内列表\n> - 第二项\n\n```rust\nfn main() {\n    println!(\"你好，Stilus\");\n}\n```\n\n| 名称 | 说明 |\n| --- | --- |\n| 公式 | $\\frac{-b \\pm \\sqrt{b^2-4ac}}{2a}$ |\n| 代码 | `cargo test` |\n\n$$\n\\int_0^\\infty e^{-x^2} \\, dx = \\frac{\\sqrt{\\pi}}{2}\n$$\n\n---\n\n最后一段。\n";
    const LONG_PARAGRAPH: &str = "中文段落用于测试分页与自动换行。The quick brown fox jumps over the lazy dog. 这是一段较长的文字，用来确认排版在页面宽度内自动折行，并且跨页时不会丢失内容。";

    #[test]
    fn exports_vector_pdf_with_chinese_text() {
        let bytes = render(SAMPLE, None).expect("export sample");
        assert!(bytes.starts_with(b"%PDF-1."));
        assert!(bytes.len() > 20_000, "pdf size {}", bytes.len());
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Subtype /Type0"));
        assert!(text.contains("ToUnicode"));
        assert!(text.contains("/Type /Page"));
    }

    #[test]
    fn paginates_long_documents() {
        let mut markdown = String::new();
        for _ in 0..140 {
            markdown.push_str(LONG_PARAGRAPH);
            markdown.push_str("\n\n");
        }
        let bytes = render(&markdown, None).expect("export long document");
        let text = String::from_utf8_lossy(&bytes);
        let pages = text.matches("/Type /Page").count() - text.matches("/Type /Pages").count();
        assert!(pages >= 2, "expected multiple pages, got {pages}");
    }

    #[test]
    fn exports_outline_and_clickable_links() {
        let markdown = "# 一级\n\n正文 [链接](https://example.com/path?x=1) 与 [本地锚点](#section)。\n\n## 二级\n\n### 三级\n";
        let bytes = render(markdown, None).expect("render");
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Outlines"));
        assert!(text.contains("/UseOutlines"));
        assert!(text.contains("/Annots"));
        assert!(text.contains("/URI"));
        assert!(text.contains("https://example.com/path?x=1"));
        assert_eq!(
            text.matches("/Subtype /Link").count(),
            1,
            "only external links should become annotations"
        );
    }

    #[test]
    fn omits_script_links() {
        let bytes =
            render("[x](javascript:alert(1)) 与 [y](data:text/html,hi)", None).expect("render");
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("/URI"));
        assert!(!text.contains("/Annots"));
    }

    #[test]
    fn splits_tall_table_rows_across_pages() {
        let mut cell = String::new();
        for index in 0..700 {
            cell.push_str(&format!("项目{index}内容。"));
        }
        let markdown = format!("| 内容 |\n| --- |\n| {cell} |\n");
        let bytes = render(&markdown, None).expect("render tall table");
        let text = String::from_utf8_lossy(&bytes);
        let pages = text.matches("/Type /Page").count() - text.matches("/Type /Pages").count();
        assert!(pages >= 2, "expected split table, got {pages} pages");
    }

    #[test]
    fn exports_mermaid_blocks_as_images() {
        let markdown = "```mermaid\nflowchart LR\n  A[Start] --> B[End]\n```\n";
        let bytes = render(markdown, None).expect("render mermaid pdf");
        let needle = b"/Subtype /Image";
        assert!(
            bytes.windows(needle.len()).any(|window| window == needle),
            "mermaid block should be embedded as an image"
        );
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains("flowchart LR"),
            "mermaid source should not be exported as code"
        );
    }

    #[test]
    fn invalid_mermaid_falls_back_to_code() {
        let bytes = render("```mermaid\ndefinitely not mermaid\n```\n", None).expect("render");
        let needle = b"/Subtype /Image";
        assert!(
            !bytes.windows(needle.len()).any(|window| window == needle),
            "invalid mermaid must not be embedded as an image"
        );
    }

    #[test]
    fn embeds_jpeg_without_reencoding() {
        let dir = std::env::temp_dir().join(format!("stilus-pdf-jpeg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create dir");
        let path = dir.join("sample.jpg");
        let image = image::RgbImage::from_fn(32, 32, |x, y| {
            image::Rgb([(x * 8) as u8, (y * 8) as u8, 128])
        });
        image
            .save_with_format(&path, image::ImageFormat::Jpeg)
            .expect("save jpeg");
        let data = load_image_file(&path).expect("load jpeg");
        assert!(matches!(data, ImageData::Jpeg { .. }));
        let markdown = format!("![示例]({})\n", path.display());
        let bytes = render(&markdown, None).expect("render jpeg");
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/DCTDecode"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn escapes_non_ascii_link_targets() {
        assert_eq!(
            pdf_uri("https://example.com/中文 a").as_slice(),
            b"https://example.com/%E4%B8%AD%E6%96%87%20a".as_slice()
        );
        assert!(is_clickable_url("HTTPS://Example.com"));
        assert!(!is_clickable_url("javascript:alert(1)"));
        assert!(!is_clickable_url("#local-anchor"));
    }

    #[test]
    fn highlights_supported_code_languages() {
        let code = "fn main() { let s = \"hi\"; }";
        let spans = code_color_spans(code, "rust");
        assert!(!spans.is_empty());
        assert!(spans
            .iter()
            .all(|(range, _)| range.end <= code.len() && !range.is_empty()));
        assert!(distinct_colors(&spans) >= 3);
        assert!(distinct_colors(&code_color_spans("const x = 1; // note", "js")) >= 3);
        assert!(
            distinct_colors(&code_color_spans(
                "name = \"stilus\"\nversion = \"0.1\"",
                "toml"
            )) >= 3
        );
        assert!(distinct_colors(&code_color_spans("fn main() {}", "rust,ignore")) >= 3);
        assert!(code_color_spans("plain text", "unknown-language").is_empty());
    }

    #[test]
    fn preview_highlights_code_blocks() {
        let ctx = eframe::egui::Context::default();
        ctx.set_visuals(eframe::egui::Visuals::light());
        let mut cache = egui_commonmark::CommonMarkCache::default();
        let input = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                egui_commonmark::CommonMarkViewer::new()
                    .syntax_theme_light("InspiredGitHub")
                    .show(
                        ui,
                        &mut cache,
                        "```rust\nfn main() { let s = \"hi\"; }\n```",
                    );
            });
        });
        fn collect(shape: &eframe::egui::epaint::Shape, colors: &mut Vec<Color32>) {
            use eframe::egui::epaint::Shape;
            match shape {
                Shape::Text(text) => {
                    if !text.galley.job.text.contains("fn main") {
                        return;
                    }
                    for section in &text.galley.job.sections {
                        let color = section.format.color;
                        if section.byte_range.start != section.byte_range.end
                            && !colors.contains(&color)
                        {
                            colors.push(color);
                        }
                    }
                }
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, colors);
                    }
                }
                _ => {}
            }
        }
        let mut colors = Vec::new();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut colors);
        }
        assert!(colors.len() >= 3, "preview code colors: {colors:?}");
    }

    #[test]
    fn preview_matches_document_style() {
        let ctx = eframe::egui::Context::default();
        crate::fonts::install(&ctx);
        crate::theme::apply(&ctx, crate::theme::ThemePref::Light);
        let palette = crate::theme::Palette::light();
        let mut cache = egui_commonmark::CommonMarkCache::default();
        let input = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let markdown = "```rust\nfn main() {}\n```\n\n> 引用\n\n| A | B |\n| - | - |\n| 1 | 2 |\n\n> [!NOTE]\n> 支持 **粗体**、`行内代码` 和 [链接](https://example.com)。\n";
        let output = ctx.run_ui(input, |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                ui.scope(|ui| {
                    ui.style_mut().text_styles.insert(
                        eframe::egui::TextStyle::Body,
                        eframe::egui::FontId::new(
                            crate::doc_style::BODY_PX,
                            crate::fonts::document_family(),
                        ),
                    );
                    ui.style_mut().text_styles.insert(
                        eframe::egui::TextStyle::Heading,
                        eframe::egui::FontId::new(
                            crate::doc_style::HEADING_PX[0],
                            crate::fonts::document_strong_family(),
                        ),
                    );
                    ui.style_mut().text_styles.insert(
                        eframe::egui::TextStyle::Monospace,
                        eframe::egui::FontId::new(
                            crate::doc_style::CODE_PX,
                            eframe::egui::FontFamily::Monospace,
                        ),
                    );
                    egui_commonmark::CommonMarkViewer::new()
                        .syntax_theme_light("InspiredGitHub")
                        .show(ui, &mut cache, markdown);
                });
            });
        });

        #[derive(Default)]
        struct Checks {
            bg_rects: usize,
            quote_bars: usize,
            code_line_height: Option<f32>,
            header_bold: bool,
            inline_code_height: Option<f32>,
            link_highlight: bool,
        }

        fn visit(
            shape: &eframe::egui::epaint::Shape,
            palette: &crate::theme::Palette,
            checks: &mut Checks,
        ) {
            use eframe::egui::epaint::Shape;
            match shape {
                Shape::Rect(rect) => {
                    if rect.fill == palette.code_bg
                        || rect.fill == crate::doc_style::color32(crate::doc_style::TABLE_HEADER_BG)
                    {
                        checks.bg_rects += 1;
                    }
                }
                Shape::LineSegment { stroke, .. } => {
                    if stroke.color == palette.border && (stroke.width - 2.5).abs() < 0.01 {
                        checks.quote_bars += 1;
                    }
                }
                Shape::Text(text) if text.galley.job.text.contains("fn main") => {
                    for section in &text.galley.job.sections {
                        if section.format.line_height.is_some() {
                            checks.code_line_height = section.format.line_height;
                        }
                    }
                }
                Shape::Text(text) if text.galley.job.text.trim() == "A" => {
                    if text.galley.job.sections.iter().any(|section| {
                        section.format.font_id.family == crate::fonts::document_strong_family()
                    }) {
                        checks.header_bold = true;
                    }
                }
                Shape::Text(text) => {
                    if text.galley.job.text.contains("行内代码") {
                        for section in &text.galley.job.sections {
                            if section.format.line_height == Some(crate::doc_style::BODY_PX * 1.20)
                            {
                                checks.inline_code_height = section.format.line_height;
                            }
                        }
                    }
                    if text.galley.job.text.contains("链接")
                        && text
                            .galley
                            .job
                            .sections
                            .iter()
                            .any(|section| section.format.color == palette.accent)
                    {
                        checks.link_highlight = true;
                    }
                }
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        visit(shape, palette, checks);
                    }
                }
                _ => {}
            }
        }

        let mut checks = Checks::default();
        for clipped in &output.shapes {
            visit(&clipped.shape, &palette, &mut checks);
        }
        assert!(
            checks.bg_rects >= 2,
            "code/table backgrounds: {}",
            checks.bg_rects
        );
        assert!(checks.quote_bars >= 1, "quote bars: {}", checks.quote_bars);
        assert!(
            checks.header_bold,
            "table header should use the document strong family"
        );
        assert_eq!(
            checks.code_line_height,
            Some(crate::doc_style::CODE_PX * crate::doc_style::CODE_LINE_HEIGHT)
        );
        assert!(
            checks.inline_code_height.is_some(),
            "inline code should keep its own line height"
        );
        assert!(
            checks.link_highlight,
            "links should stay highlighted inside alerts"
        );
    }

    #[test]
    fn lists_syntax_languages_when_requested() {
        let Ok(_) = std::env::var("STILUS_SYNTAX_LIST") else {
            return;
        };
        let set = two_face::syntax::extra_newlines();
        let mut syntaxes: Vec<_> = set.syntaxes().iter().collect();
        syntaxes.sort_by(|left, right| left.name.cmp(&right.name));
        println!("{} syntaxes", syntaxes.len());
        for syntax in syntaxes {
            println!("{}: {}", syntax.name, syntax.file_extensions.join(", "));
        }
    }

    #[test]
    fn dumps_language_resolution_when_requested() {
        let Ok(_) = std::env::var("STILUS_SYNTAX_DEBUG") else {
            return;
        };
        for (lang, code) in [
            ("rust", "fn main() { let x = 1; }"),
            ("Rust", "fn main() { let x = 1; }"),
            ("rs", "fn main() { let x = 1; }"),
            ("python", "def f(x): return x"),
            ("py", "def f(x): return x"),
            ("javascript", "const x = 1;"),
            ("js", "const x = 1;"),
            ("go", "func main() {}"),
            ("golang", "func main() {}"),
        ] {
            let spans = code_color_spans(code, lang);
            let mut colors: Vec<Rgb> = Vec::new();
            for (_, color) in &spans {
                if !colors.contains(color) {
                    colors.push(*color);
                }
            }
            println!("{lang}: spans={} colors={}", spans.len(), colors.len());
        }
    }

    #[test]
    fn handles_hostile_documents_without_panicking() {
        let html = "[图片](javascript:alert(1))".repeat(50);
        let hashes = "#".repeat(2000);
        let dashes = "-\n".repeat(2000);
        let quotes = "> ".repeat(500) + "引用";
        let samples = [
            "\0#\0\n\n\0",
            "```\n未闭合",
            "| a | b |\n| - | - |\n| \u{0} | 🧪 |",
            "$$\n\\frac{1}{\n$$",
            "![](missing.png)",
            html.as_str(),
            hashes.as_str(),
            dashes.as_str(),
            quotes.as_str(),
        ];
        for sample in samples {
            let result = std::panic::catch_unwind(|| render(sample, None));
            assert!(result.is_ok(), "panic on hostile input");
        }
    }

    #[test]
    fn list_gutter_keeps_multi_digit_numbers_aligned() {
        let fonts = Fonts::load().expect("system fonts");
        let layout = Layout::new(&fonts, None);
        let single = layout.list_marker_gutter(true, 1, 9, BODY_SIZE);
        let double = layout.list_marker_gutter(true, 1, 12, BODY_SIZE);
        let triple = layout.list_marker_gutter(true, 1, 100, BODY_SIZE);
        assert!(double >= fonts.width(FONT_SANS, "12.", BODY_SIZE));
        assert!(triple >= fonts.width(FONT_SANS, "100.", BODY_SIZE));
        assert!(triple > double);
        assert!(double >= single);
    }

    #[test]
    fn exports_empty_document() {
        let bytes = render("", None).expect("export empty");
        assert!(bytes.starts_with(b"%PDF-"));
        let text = String::from_utf8_lossy(&bytes);
        assert_eq!(
            text.matches("/Type /Page").count() - text.matches("/Type /Pages").count(),
            1
        );
    }

    #[test]
    fn exports_drawio_diagram() {
        let source = "# 图表\n\n```drawio\n<mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/><mxCell id=\"a\" value=\"开始\" style=\"rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;\" vertex=\"1\" parent=\"1\"><mxGeometry x=\"40\" y=\"40\" width=\"120\" height=\"60\" as=\"geometry\"/></mxCell><mxCell id=\"b\" value=\"完成\" style=\"ellipse;whiteSpace=wrap;html=1;\" vertex=\"1\" parent=\"1\"><mxGeometry x=\"300\" y=\"40\" width=\"120\" height=\"60\" as=\"geometry\"/></mxCell><mxCell id=\"e\" value=\"go\" style=\"edgeStyle=orthogonalEdgeStyle;html=1;endArrow=classic;\" edge=\"1\" parent=\"1\" source=\"a\" target=\"b\"><mxGeometry relative=\"1\" as=\"geometry\"/></mxCell></root></mxGraphModel>\n```\n\n正文。\n";
        let bytes = render(source, None).expect("export drawio diagram");
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(bytes.len() > 2_000);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Type /Page"));
    }

    #[test]
    fn dumps_sample_pdf_when_requested() {
        let Ok(dir) = std::env::var("STILUS_PDF_DUMP") else {
            return;
        };
        std::fs::create_dir_all(&dir).expect("create dump dir");
        let path = Path::new(&dir).join("stilus-sample.pdf");
        let bytes = render(SAMPLE, Some(Path::new("README.md"))).expect("render sample");
        std::fs::write(&path, bytes).expect("write sample");
        let empty = render("", None).expect("render empty");
        std::fs::write(Path::new(&dir).join("stilus-empty.pdf"), empty)
            .expect("write empty sample");
        let mut cell = String::new();
        for index in 0..700 {
            cell.push_str(&format!("项目{index}内容。"));
        }
        let table = format!("# 表格跨页\n\n| 内容 |\n| --- |\n| {cell} |\n");
        let table = render(&table, None).expect("render tall table");
        std::fs::write(Path::new(&dir).join("stilus-tall-table.pdf"), table)
            .expect("write table sample");
        let jpeg_path = Path::new(&dir).join("stilus-sample.jpg");
        let photo = image::RgbImage::from_fn(1200, 800, |x, y| {
            image::Rgb([
                (x * 255 / 1199) as u8,
                (y * 255 / 799) as u8,
                ((x + y) % 256) as u8,
            ])
        });
        photo
            .save_with_format(&jpeg_path, image::ImageFormat::Jpeg)
            .expect("save jpeg");
        let markdown = format!("# JPEG 直通\n\n![示例]({})\n", jpeg_path.display());
        let jpeg = render(&markdown, None).expect("render jpeg sample");
        std::fs::write(Path::new(&dir).join("stilus-jpeg.pdf"), jpeg).expect("write jpeg sample");
        let drawio_source = "# 复杂图表\n\n```drawio\n<mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/><mxCell id=\"lane\" value=\"流程泳道\" style=\"swimlane;whiteSpace=wrap;html=1;startSize=28;fillColor=#f5f5f5;strokeColor=#666666;swimlaneFillColor=#ffffff;\" vertex=\"1\" parent=\"1\"><mxGeometry x=\"20\" y=\"20\" width=\"260\" height=\"180\" as=\"geometry\"/></mxCell><mxCell id=\"n1\" value=\"收集输入并校验\" style=\"rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;\" vertex=\"1\" parent=\"lane\"><mxGeometry x=\"30\" y=\"50\" width=\"100\" height=\"50\" as=\"geometry\"/></mxCell><mxCell id=\"n2\" value=\"dashed\" style=\"rounded=0;whiteSpace=wrap;html=1;fillColor=#d5e8d4;strokeColor=#82b366;dashed=1;\" vertex=\"1\" parent=\"lane\"><mxGeometry x=\"150\" y=\"110\" width=\"80\" height=\"40\" as=\"geometry\"/></mxCell><mxCell id=\"cyl\" value=\"数据库\" style=\"shape=cylinder3;whiteSpace=wrap;html=1;boundedLbl=1;backgroundOutline=1;fillColor=#dae8fc;strokeColor=#6c8ebf;\" vertex=\"1\" parent=\"1\"><mxGeometry x=\"340\" y=\"30\" width=\"110\" height=\"80\" as=\"geometry\"/></mxCell><mxCell id=\"cloud\" value=\"互联网\" style=\"ellipse;shape=cloud;whiteSpace=wrap;html=1;fillColor=#fff2cc;strokeColor=#d6b656;\" vertex=\"1\" parent=\"1\"><mxGeometry x=\"320\" y=\"170\" width=\"150\" height=\"80\" as=\"geometry\"/></mxCell><mxCell id=\"rot\" value=\"旋转 30°\" style=\"rounded=0;whiteSpace=wrap;html=1;rotation=30;fillColor=#f8cecc;strokeColor=#b85450;\" vertex=\"1\" parent=\"1\"><mxGeometry x=\"520\" y=\"40\" width=\"130\" height=\"50\" as=\"geometry\"/></mxCell><mxCell id=\"e1\" value=\"查询\" style=\"edgeStyle=orthogonalEdgeStyle;rounded=1;html=1;endArrow=classic;startArrow=block;\" edge=\"1\" parent=\"1\" source=\"cyl\" target=\"cloud\"><mxGeometry relative=\"1\" as=\"geometry\"><Array as=\"points\"><mxPoint x=\"300\" y=\"70\"/><mxPoint x=\"300\" y=\"210\"/></Array></mxGeometry></mxCell><mxCell id=\"e2\" style=\"curved=1;html=1;endArrow=open;dashed=1;strokeColor=#9673a6;\" edge=\"1\" parent=\"1\" source=\"n1\" target=\"n2\"><mxGeometry relative=\"1\" as=\"geometry\"/></mxCell></root></mxGraphModel>\n```\n\n正文。\n";
        let drawio = render(drawio_source, None).expect("render drawio sample");
        std::fs::write(Path::new(&dir).join("stilus-drawio.pdf"), drawio)
            .expect("write drawio sample");
        eprintln!("wrote {}", path.display());
    }
}
