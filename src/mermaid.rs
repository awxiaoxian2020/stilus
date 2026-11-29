use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

use eframe::egui;

const RENDER_SCALE: f32 = 2.0;
const MAX_CACHE_ENTRIES: usize = 24;
const MAX_SOURCE_BYTES: usize = 64 * 1024;

#[derive(Clone)]
pub struct RenderedMermaid {
    pub texture: egui::TextureHandle,
    pub size: egui::Vec2,
}

type CacheEntry = Result<RenderedMermaid, String>;

static CACHE: OnceLock<Mutex<HashMap<u64, CacheEntry>>> = OnceLock::new();
static FONTS: OnceLock<Arc<fontdb::Database>> = OnceLock::new();

fn cache() -> &'static Mutex<HashMap<u64, CacheEntry>> {
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn system_fonts() -> Arc<fontdb::Database> {
    FONTS
        .get_or_init(|| {
            let mut database = fontdb::Database::new();
            database.load_system_fonts();
            Arc::new(database)
        })
        .clone()
}

fn source_hash(source: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut hasher);
    hasher.finish()
}

pub fn block_source(source: &str) -> Option<&str> {
    let first_end = source.find('\n')?;
    let header = source[..first_end].trim_start();
    let rest = header
        .strip_prefix("```")
        .or_else(|| header.strip_prefix("~~~"))?;
    let language = rest
        .trim()
        .split(|ch: char| ch.is_whitespace() || ch == ',')
        .next()?;
    if !language.eq_ignore_ascii_case("mermaid") {
        return None;
    }
    let body = &source[first_end + 1..];
    let trimmed_end = body.trim_end_matches(['\n', '\r']);
    let last_line_start = trimmed_end.rfind('\n').map_or(0, |index| index + 1);
    let last_line = trimmed_end[last_line_start..].trim_start();
    if last_line.starts_with("```") || last_line.starts_with("~~~") {
        let cut = if last_line_start == 0 {
            0
        } else {
            last_line_start - 1
        };
        Some(&body[..cut])
    } else {
        Some(body)
    }
}

pub fn render(ctx: &egui::Context, source: &str) -> Result<RenderedMermaid, String> {
    let key = source_hash(source);
    if let Some(cached) = cache()
        .lock()
        .ok()
        .and_then(|cache| cache.get(&key).cloned())
    {
        return cached;
    }

    let rendered = render_uncached(ctx, source, key);
    if let Ok(mut cache) = cache().lock() {
        if cache.len() >= MAX_CACHE_ENTRIES {
            cache.clear();
        }
        cache.insert(key, rendered.clone());
    }
    rendered
}

pub fn render_image(source: &str, scale: f32) -> Result<(egui::ColorImage, egui::Vec2), String> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err("mermaid source is too large".to_owned());
    }
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let svg = mermaid_rs_renderer::render(source).map_err(|err| format!("{err}"))?;
        rasterize(&svg, scale)
    }))
    .unwrap_or_else(|_| Err("mermaid renderer panicked".to_owned()))
}

fn render_uncached(ctx: &egui::Context, source: &str, key: u64) -> Result<RenderedMermaid, String> {
    let (image, logical) = render_image(source, RENDER_SCALE)?;
    let texture = ctx.load_texture(
        format!("stilus-mermaid-{key:016x}"),
        image,
        egui::TextureOptions::LINEAR,
    );
    Ok(RenderedMermaid {
        texture,
        size: logical,
    })
}

fn rasterize(svg: &str, scale: f32) -> Result<(egui::ColorImage, egui::Vec2), String> {
    let mut options = resvg::usvg::Options::default();
    options.fontdb = system_fonts();
    let tree = resvg::usvg::Tree::from_str(svg, &options)
        .map_err(|err| format!("could not parse diagram svg: {err}"))?;
    let size = tree.size();
    let max_pixels = 4096.0;
    let scale = scale
        .min(max_pixels / size.width().max(1.0))
        .min(max_pixels / size.height().max(1.0))
        .max(0.25);
    let width = (size.width() * scale).ceil().max(1.0) as u32;
    let height = (size.height() * scale).ceil().max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| "diagram is too large to rasterize".to_owned())?;
    pixmap.fill(resvg::tiny_skia::Color::WHITE);
    {
        let mut pixmap_mut = pixmap.as_mut();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap_mut,
        );
    }
    let image =
        egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], pixmap.data());
    Ok((image, egui::vec2(size.width(), size.height())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_mermaid_fences() {
        assert_eq!(
            block_source("```mermaid\nflowchart LR; A-->B\n```"),
            Some("flowchart LR; A-->B")
        );
        assert_eq!(block_source("~~~Mermaid\npie\n~~~"), Some("pie"));
        assert_eq!(block_source("```rust\nfn main() {}\n```"), None);
        assert_eq!(block_source("plain text"), None);
    }

    #[test]
    fn invalid_diagrams_return_errors_instead_of_panicking() {
        let context = egui::Context::default();
        let cases = [
            "definitely not mermaid",
            "flowchart",
            "sequenceDiagram\n  ???",
            "```",
        ];
        for source in cases {
            let _ = render(&context, source);
            let _ = render_image(source, 2.0);
        }
    }

    #[test]
    fn rejects_oversized_sources() {
        let huge = format!("flowchart LR\n{}", "A-->B\n".repeat(20_000));
        assert!(render_image(&huge, 2.0).is_err());
    }

    #[test]
    fn renders_a_flowchart_texture() {
        let context = egui::Context::default();
        let rendered = render(
            &context,
            "flowchart LR\n  A[开始] --> B{判断}\n  B -->|是| C[结束]",
        )
        .expect("render mermaid");
        assert!(rendered.size.x > 1.0);
        assert!(rendered.size.y > 1.0);
        assert!(rendered.texture.size()[0] > 1);
    }
}
