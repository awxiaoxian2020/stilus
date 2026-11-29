use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

use eframe::egui;
use egui::{Color32, ColorImage, TextureHandle, Vec2};
use pulldown_cmark::{Event, Options, Parser};
use ratex_layout::{layout, to_display_list, validate_layout, LayoutOptions};
use ratex_render::{render_to_png, RenderOptions};
use ratex_types::color::Color;
use ratex_types::math_style::MathStyle;

pub const MAX_FORMULA_BYTES: usize = 8_192;
const MAX_FORMULA_DEPTH: usize = 128;
const MAX_IMAGE_DIMENSION: u32 = 16_384;
const MAX_IMAGE_PIXELS: u64 = 32_000_000;
pub const DISPLAY_MATH_SIZE: f32 = 16.1;
const MAX_CACHED_FORMULAS: usize = 256;
const MAX_PREVIEWED_FORMULAS: usize = 24;

#[derive(Clone, PartialEq, Eq, Hash)]
struct MathKey {
    latex: String,
    display: bool,
    color: [u8; 4],
    font_size: u32,
    dpr: u32,
    descent: u32,
}

#[derive(Clone)]
pub struct MathImage {
    pub texture: TextureHandle,
    pub size: Vec2,
}

#[derive(Default)]
pub struct MathCache {
    entries: HashMap<MathKey, MathImage>,
    order: VecDeque<MathKey>,
    counter: u64,
}

struct MathRequest<'a> {
    latex: &'a str,
    display: bool,
    color: Color32,
    font_size: f32,
    dpr: f32,
    descent: f32,
}

impl MathCache {
    fn get_or_render(
        &mut self,
        ctx: &egui::Context,
        request: &MathRequest<'_>,
    ) -> Result<MathImage, String> {
        let key = MathKey {
            latex: request.latex.to_owned(),
            display: request.display,
            color: request.color.to_array(),
            font_size: (request.font_size * 10.0).round() as u32,
            dpr: (request.dpr * 100.0).round() as u32,
            descent: (request.descent * 10.0).round() as u32,
        };
        if let Some(image) = self.entries.get(&key) {
            return Ok(image.clone());
        }

        let (image, size) = render_image(
            request.latex,
            request.display,
            request.color,
            request.font_size,
            request.dpr,
            request.descent,
        )?;
        self.counter = self.counter.wrapping_add(1);
        let texture = ctx.load_texture(
            format!("stilus-math-{}", self.counter),
            image,
            egui::TextureOptions::LINEAR,
        );
        let image = MathImage { texture, size };

        if self.entries.len() >= MAX_CACHED_FORMULAS {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, image.clone());
        Ok(image)
    }
}

pub fn render_math(
    ui: &mut egui::Ui,
    cache: &RefCell<MathCache>,
    latex: &str,
    inline: bool,
    font_size: f32,
    color: Color32,
    error_color: Color32,
) -> egui::Response {
    let dpr = ui.ctx().pixels_per_point();
    let descent = if inline {
        text_descent(ui, font_size)
    } else {
        0.0
    };
    let request = MathRequest {
        latex,
        display: !inline,
        color,
        font_size,
        dpr,
        descent,
    };
    let result = cache.borrow_mut().get_or_render(ui.ctx(), &request);

    match result {
        Ok(image) => {
            let container = ui.max_rect().width().max(24.0);
            let scale = (container / image.size.x).clamp(0.05, 1.0);
            let size = image.size * scale;
            let source = egui::load::SizedTexture::new(image.texture.id(), size);
            let response = ui.add(egui::Image::from_texture(source));
            crate::ui::hover_tip(response, latex)
        }
        Err(err) => crate::ui::hover_tip(
            ui.label(
                egui::RichText::new(latex)
                    .monospace()
                    .size(font_size * 0.9)
                    .color(error_color),
            ),
            err,
        ),
    }
}

pub fn display_math_source(source: &str) -> Option<&str> {
    let trimmed = source.trim();
    for (open, close) in [("$$", "$$"), ("\\[", "\\]")] {
        if let Some(inner) = trimmed
            .strip_prefix(open)
            .and_then(|rest| rest.strip_suffix(close))
        {
            let inner = inner.trim();
            if !inner.is_empty() && inner.len() <= MAX_FORMULA_BYTES {
                return Some(inner);
            }
        }
    }
    None
}

pub fn extract_math(source: &str) -> Vec<(String, bool)> {
    if let Some(latex) = display_math_source(source) {
        return vec![(latex.to_owned(), true)];
    }
    let mut options = Options::empty();
    options.insert(Options::ENABLE_MATH);
    let mut formulas = Vec::new();
    for event in Parser::new_ext(source, options) {
        match event {
            Event::InlineMath(latex) => formulas.push((latex.into_string(), false)),
            Event::DisplayMath(latex) => formulas.push((latex.into_string(), true)),
            _ => {}
        }
        if formulas.len() >= MAX_PREVIEWED_FORMULAS {
            break;
        }
    }
    formulas
}

pub fn contains_math(source: &str) -> bool {
    if !source.contains('$') {
        return false;
    }
    let mut options = Options::empty();
    options.insert(Options::ENABLE_MATH);
    Parser::new_ext(source, options)
        .any(|event| matches!(event, Event::InlineMath(_) | Event::DisplayMath(_)))
}

pub fn render_image(
    latex: &str,
    display: bool,
    color: Color32,
    font_size: f32,
    dpr: f32,
    text_descent: f32,
) -> Result<(ColorImage, Vec2), String> {
    if latex.len() > MAX_FORMULA_BYTES {
        return Err(crate::tr!(
            "公式过长，已跳过渲染",
            "Formula too long; rendering skipped"
        )
        .to_owned());
    }
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        render_image_inner(latex, display, color, font_size, dpr, text_descent)
    }))
    .map_err(|_| crate::tr!("公式渲染失败", "Formula rendering failed").to_owned())?
}

fn render_image_inner(
    latex: &str,
    display: bool,
    color: Color32,
    font_size: f32,
    dpr: f32,
    text_descent: f32,
) -> Result<(ColorImage, Vec2), String> {
    let font_size = font_size.clamp(6.0, 96.0);
    let dpr = dpr.clamp(0.5, 4.0);
    let padding = 2.0;
    let (png, list_depth) = render_png_bytes(latex, display, color, font_size, dpr)?;
    let decoded = image::load_from_memory(&png)
        .map_err(|err| {
            crate::tf!(
                "公式图像解码失败：{}",
                "Formula image decoding failed: {}",
                err
            )
        })?
        .to_rgba8();
    let (width, height) = decoded.dimensions();
    if width == 0 || height == 0 {
        return Err(crate::tr!("公式图像为空", "Formula image is empty").to_owned());
    }
    if image_too_large(width, height) {
        return Err(crate::tr!(
            "公式图像过大，已跳过渲染",
            "Formula image is too large; rendering skipped"
        )
        .to_owned());
    }

    let extra_bottom = if display {
        0
    } else {
        let image_bottom = (padding + list_depth * font_size) * dpr;
        ((text_descent.max(0.0) * dpr - image_bottom).ceil()).max(0.0) as u32
    };
    let total_height = height + extra_bottom;
    let mut rgba = decoded.into_raw();
    if extra_bottom > 0 {
        rgba.resize((width * total_height * 4) as usize, 0);
    }

    let image = ColorImage::from_rgba_unmultiplied([width as usize, total_height as usize], &rgba);
    let size = Vec2::new(width as f32 / dpr, total_height as f32 / dpr);
    Ok((image, size))
}

fn render_png_bytes(
    latex: &str,
    display: bool,
    color: Color32,
    font_size: f32,
    dpr: f32,
) -> Result<(Vec<u8>, f32), String> {
    if formula_depth_exceeded(latex) {
        return Err(crate::tr!(
            "公式嵌套过深，已跳过渲染",
            "Formula nesting is too deep; rendering skipped"
        )
        .to_owned());
    }
    let ast = ratex_parser::parse(latex)
        .map_err(|err| crate::tf!("公式解析失败：{}", "Formula parsing failed: {}", err))?;
    let style = if display {
        MathStyle::Display
    } else {
        MathStyle::Text
    };
    let layout_options = LayoutOptions::default()
        .with_style(style)
        .with_color(Color::new(
            color.r() as f32 / 255.0,
            color.g() as f32 / 255.0,
            color.b() as f32 / 255.0,
            color.a() as f32 / 255.0,
        ));
    let lbox = layout(&ast, &layout_options);
    validate_layout(&lbox)?;
    let list = to_display_list(&lbox);
    let png = render_to_png(
        &list,
        &RenderOptions {
            font_size,
            padding: 2.0,
            background_color: Color::new(0.0, 0.0, 0.0, 0.0),
            font_dir: String::new(),
            device_pixel_ratio: dpr,
        },
    )?;
    Ok((png, list.depth as f32))
}

pub fn render_word_png(latex: &str, display: bool) -> Result<(Vec<u8>, u32, u32), String> {
    if latex.len() > MAX_FORMULA_BYTES {
        return Err(crate::tr!(
            "公式过长，已跳过渲染",
            "Formula too long; rendering skipped"
        )
        .to_owned());
    }
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let (png, _) = render_png_bytes(
            latex,
            display,
            Color32::from_rgb(0x24, 0x29, 0x2f),
            if display { 18.0 } else { 16.0 },
            2.0,
        )?;
        let decoded = image::load_from_memory(&png).map_err(|err| {
            crate::tf!(
                "公式图像解码失败：{}",
                "Formula image decoding failed: {}",
                err
            )
        })?;
        let (width, height) = (decoded.width(), decoded.height());
        if width == 0 || height == 0 {
            return Err(crate::tr!("公式图像为空", "Formula image is empty").to_owned());
        }
        if image_too_large(width, height) {
            return Err(crate::tr!(
                "公式图像过大，已跳过渲染",
                "Formula image is too large; rendering skipped"
            )
            .to_owned());
        }
        Ok((png, width, height))
    }))
    .map_err(|_| crate::tr!("公式渲染失败", "Formula rendering failed").to_owned())?
}

fn formula_depth_exceeded(latex: &str) -> bool {
    let mut depth = 0usize;
    let mut max_depth = 0usize;
    let mut escaped = false;
    for ch in latex.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '{' => {
                depth += 1;
                max_depth = max_depth.max(depth);
            }
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    max_depth > MAX_FORMULA_DEPTH || latex.matches("\\left").count() > MAX_FORMULA_DEPTH
}

fn image_too_large(width: u32, height: u32) -> bool {
    width > MAX_IMAGE_DIMENSION
        || height > MAX_IMAGE_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS
}

pub fn text_descent(ui: &egui::Ui, font_size: f32) -> f32 {
    let font_id = egui::FontId::new(font_size, egui::FontFamily::Proportional);
    let galley = ui
        .ctx()
        .fonts_mut(|fonts| fonts.layout_no_wrap("x".to_owned(), font_id, Color32::WHITE));
    galley
        .rows
        .first()
        .and_then(|row| row.row.glyphs.first())
        .map(|glyph| (glyph.line_height - glyph.font_ascent).max(0.0))
        .unwrap_or(font_size * 0.28)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_and_rejects_formulas() {
        let (image, size) = render_image(
            r"\frac{-b \pm \sqrt{b^2-4ac}}{2a}",
            false,
            Color32::BLACK,
            16.5,
            2.0,
            5.0,
        )
        .expect("render formula");
        assert!(size.x > 0.0 && size.y > 0.0);
        assert!(image.pixels.iter().any(|pixel| pixel.a() > 0));

        let (image, size) = render_image(
            r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
            true,
            Color32::WHITE,
            18.0,
            2.0,
            0.0,
        )
        .expect("render matrix");
        assert!(size.x > 0.0 && size.y > 0.0);
        assert!(image.pixels.iter().any(|pixel| pixel.a() > 0));

        assert!(render_image(r"\frac{1}{", false, Color32::BLACK, 16.5, 2.0, 5.0).is_err());
    }

    #[test]
    fn detects_display_and_inline_math() {
        assert_eq!(display_math_source("$$x + y$$"), Some("x + y"));
        assert_eq!(display_math_source("\\[ a^2 + b^2 \\]"), Some("a^2 + b^2"));
        assert_eq!(display_math_source("$x$"), None);
        assert_eq!(display_math_source("$$\n$$"), None);

        assert!(contains_math("行内 $E=mc^2$ 公式"));
        assert!(contains_math("$$x$$"));
        assert!(!contains_math("价格是 $5"));
        assert!(!contains_math("普通段落"));

        let extracted = extract_math("行内 $E=mc^2$ 与块级 $$x$$");
        assert_eq!(
            extracted,
            vec![("E=mc^2".to_owned(), false), ("x".to_owned(), true)]
        );
        assert_eq!(
            extract_math("$$\n\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}\n=\n$$\n"),
            vec![(
                "\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}\n=".to_owned(),
                true
            )]
        );
    }

    #[test]
    fn dumps_samples_when_requested() {
        let Ok(dir) = std::env::var("STILUS_MATH_DUMP") else {
            return;
        };
        std::fs::create_dir_all(&dir).expect("create dump dir");
        let samples = [
            (r"E = mc^2", false),
            (r"\frac{-b \pm \sqrt{b^2-4ac}}{2a}", false),
            (r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}", true),
            (r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}", true),
            (r"\sum_{k=1}^{n} k = \frac{n(n+1)}{2}", false),
        ];
        for (index, (latex, display)) in samples.iter().enumerate() {
            let (image, size) = render_image(
                latex,
                *display,
                Color32::BLACK,
                if *display { 18.0 } else { 16.5 },
                2.0,
                5.0,
            )
            .expect("render sample");
            let mut rgba = Vec::with_capacity(image.pixels.len() * 4);
            for pixel in &image.pixels {
                rgba.extend_from_slice(&pixel.to_array());
            }
            let path = format!("{dir}/math-{index}.png");
            image::save_buffer(
                &path,
                &rgba,
                image.size[0] as u32,
                image.size[1] as u32,
                image::ColorType::Rgba8,
            )
            .expect("save sample");
            eprintln!("{path} size={size:?}");
        }
    }

    #[test]
    fn malformed_formulas_do_not_panic() {
        let samples = [
            "",
            "\\",
            "\\\\",
            "{",
            "}}}",
            "\\frac",
            "\\frac{}{}",
            "\\begin{matrix}",
            "\\end{matrix}",
            "\\left(",
            "\\unknowncommand{",
            "中文 $x$ \\text{",
            "😀 \\over",
            "$$",
            "\u{0}\u{7f}",
        ];
        for sample in samples {
            let _ = render_image(sample, false, Color32::WHITE, 16.0, 2.0, 4.0);
            let _ = render_image(sample, true, Color32::WHITE, 16.0, 2.0, 0.0);
            let _ = render_word_png(sample, false);
        }
    }

    #[test]
    fn pathologically_nested_formulas_are_rejected() {
        let braces = format!("{}{}", "{".repeat(600), "}".repeat(600));
        assert!(render_image(&braces, false, Color32::WHITE, 16.0, 1.0, 0.0).is_err());
        let lefts = "\\left(".repeat(600);
        assert!(render_image(&lefts, false, Color32::WHITE, 16.0, 1.0, 0.0).is_err());
        assert!(render_word_png(&lefts, false).is_err());
    }

    #[test]
    fn image_size_limits_are_enforced() {
        assert!(!image_too_large(1920, 1080));
        assert!(image_too_large(MAX_IMAGE_DIMENSION + 1, 10));
        assert!(image_too_large(10, MAX_IMAGE_DIMENSION + 1));
        assert!(image_too_large(8_000, 5_000));
    }
}
