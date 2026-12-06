// Typer vendor patch: use bat's syntax set (via two-face), resolve fence tags
// tolerantly (name, extension, and common aliases), and keep the host app's
// code block background instead of the syntax theme background.

use crate::alerts::AlertBundle;
use egui::{Galley, Pos2, Rect, RichText, TextBuffer, TextStyle, Ui, text::LayoutJob};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use crate::pulldown::ScrollableCache;

#[cfg(feature = "better_syntax_highlighting")]
use syntect::{
    easy::HighlightLines,
    highlighting::{Theme, ThemeSet},
    parsing::{SyntaxDefinition, SyntaxReference, SyntaxSet},
    util::LinesWithEndings,
};

#[cfg(feature = "better_syntax_highlighting")]
const DEFAULT_THEME_LIGHT: &str = "base16-ocean.light";
#[cfg(feature = "better_syntax_highlighting")]
const DEFAULT_THEME_DARK: &str = "base16-ocean.dark";

pub struct CommonMarkOptions<'f> {
    pub indentation_spaces: usize,
    pub max_image_width: Option<usize>,
    pub show_alt_text_on_hover: bool,
    pub default_width: Option<usize>,
    #[cfg(feature = "better_syntax_highlighting")]
    pub theme_light: String,
    #[cfg(feature = "better_syntax_highlighting")]
    pub theme_dark: String,
    pub use_explicit_uri_scheme: bool,
    pub default_implicit_uri_scheme: String,
    pub alerts: AlertBundle,
    /// Whether to present a mutable ui for things like checkboxes
    pub mutable: bool,
    pub math_fn: Option<&'f crate::RenderMathFn>,
    pub html_fn: Option<&'f crate::RenderHtmlFn>,
    /// Whether to enable scrolling to headings by their ID.
    /// To give a heading an ID, use the syntax `# Heading {#myheadingid}`. Then links to `#myheadingid` e.g. `[click me!](#myheadingid)` will scroll to that heading.
    pub enable_scroll_to_heading: bool,
}

impl std::fmt::Debug for CommonMarkOptions<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = f.debug_struct("CommonMarkOptions");

        s.field("indentation_spaces", &self.indentation_spaces)
            .field("max_image_width", &self.max_image_width)
            .field("show_alt_text_on_hover", &self.show_alt_text_on_hover)
            .field("default_width", &self.default_width);

        #[cfg(feature = "better_syntax_highlighting")]
        s.field("theme_light", &self.theme_light)
            .field("theme_dark", &self.theme_dark);

        s.field("use_explicit_uri_scheme", &self.use_explicit_uri_scheme)
            .field(
                "default_implicit_uri_scheme",
                &self.default_implicit_uri_scheme,
            )
            .field("alerts", &self.alerts)
            .field("mutable", &self.mutable)
            .finish()
    }
}

impl Default for CommonMarkOptions<'_> {
    fn default() -> Self {
        Self {
            indentation_spaces: 4,
            max_image_width: None,
            show_alt_text_on_hover: true,
            default_width: None,
            #[cfg(feature = "better_syntax_highlighting")]
            theme_light: DEFAULT_THEME_LIGHT.to_owned(),
            #[cfg(feature = "better_syntax_highlighting")]
            theme_dark: DEFAULT_THEME_DARK.to_owned(),
            use_explicit_uri_scheme: false,
            default_implicit_uri_scheme: "file://".to_owned(),
            alerts: AlertBundle::gfm(),
            mutable: false,
            math_fn: None,
            html_fn: None,
            enable_scroll_to_heading: false,
        }
    }
}

impl CommonMarkOptions<'_> {
    #[cfg(feature = "better_syntax_highlighting")]
    pub fn curr_theme(&self, ui: &Ui) -> &str {
        if ui.style().visuals.dark_mode {
            &self.theme_dark
        } else {
            &self.theme_light
        }
    }

    pub fn max_width(&self, ui: &Ui) -> f32 {
        let max_image_width = self.max_image_width.unwrap_or(0) as f32;
        let available_width = ui.available_width();

        let max_width = max_image_width.max(available_width);
        if let Some(default_width) = self.default_width {
            if default_width as f32 > max_width {
                default_width as f32
            } else {
                max_width
            }
        } else {
            max_width
        }
    }
}

/// A rendered text run together with the source span it was produced from.
///
/// Typer uses this to map mouse positions back to Markdown byte offsets using
/// the exact galley that was painted this frame instead of re-laying out the
/// source with a different renderer.
#[derive(Clone, Debug)]
pub struct SourceHitRegion {
    pub rect: Rect,
    pub galley: Arc<Galley>,
    pub galley_pos: Pos2,
    pub source: Range<usize>,
}

impl SourceHitRegion {
    pub fn byte_at(&self, source: &str, pointer: Pos2) -> usize {
        let local = pointer - self.galley_pos + egui::vec2(self.galley.rect.left(), 0.0);
        let cursor = self.galley.cursor_from_pos(local);
        let rendered = self.galley.text();
        let byte_in_rendered = byte_index_at_char(rendered, cursor.index.into());
        let span_text = source.get(self.source.clone()).unwrap_or_default();
        let prefix = span_text.find(rendered).unwrap_or(0);
        (self.source.start + prefix + byte_in_rendered)
            .min(self.source.end)
            .min(source.len())
    }
}

/// A non-text source element (link label, image, …) that maps any click inside
/// its rectangle to a fixed source offset.
#[derive(Clone, Copy, Debug)]
pub struct SourceSpanRegion {
    pub rect: Rect,
    pub source_start: usize,
    pub source_end: usize,
}

fn byte_index_at_char(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map(|(byte_index, _)| byte_index)
        .unwrap_or(text.len())
}

#[derive(Default, Clone)]
pub struct Style {
    pub heading: Option<u8>,
    pub strong: bool,
    pub emphasis: bool,
    pub strikethrough: bool,
    pub underline: bool,
    pub superscript: bool,
    pub subscript: bool,
    pub quote: bool,
    pub code: bool,
}

impl Style {
    pub fn to_richtext(&self, ui: &Ui, text: &str) -> RichText {
        let mut text = RichText::new(text);

        if let Some(level) = self.heading {
            let max_height = ui
                .style()
                .text_styles
                .get(&TextStyle::Heading)
                .map_or(32.0, |d| d.size);
            let min_height = ui
                .style()
                .text_styles
                .get(&TextStyle::Body)
                .map_or(14.0, |d| d.size);
            let diff = max_height - min_height;

            match level {
                0 => {
                    text = text.strong().heading();
                }
                1 => {
                    let size = min_height + diff * 0.835;
                    text = text.strong().size(size);
                }
                2 => {
                    let size = min_height + diff * 0.668;
                    text = text.strong().size(size);
                }
                3 => {
                    let size = min_height + diff * 0.501;
                    text = text.strong().size(size);
                }
                4 => {
                    let size = min_height + diff * 0.334;
                    text = text.size(size);
                }
                // We only support 6 levels
                5.. => {
                    let size = min_height + diff * 0.167;
                    text = text.size(size);
                }
            }
        }

        if self.quote {
            text = text.weak();
        }

        if self.strong {
            text = text.strong();
        }

        if self.emphasis {
            // FIXME: Might want to add some space between the next text
            text = text.italics();
        }

        if self.strikethrough {
            text = text.strikethrough();
        }

        if self.underline {
            text = text.underline();
        }

        if self.code {
            text = text.code();
        }

        text
    }
}

#[derive(Default)]
pub struct Link {
    pub destination: String,
    pub text: Vec<RichText>,
    pub span: Option<Range<usize>>,
}

impl Link {
    pub fn end(
        self,
        ui: &mut Ui,
        cache: &mut CommonMarkCache,
        options: &CommonMarkOptions,
        scroll_to_heading: &mut Option<String>,
    ) {
        let Self {
            destination,
            text,
            span,
        } = self;

        let mut layout_job = LayoutJob::default();
        for t in text {
            t.append_to(
                &mut layout_job,
                ui.style(),
                egui::FontSelection::Default,
                egui::Align::LEFT,
            );
        }
        let response = if cache.link_hooks().contains_key(&destination) {
            let ui_link = ui.link(layout_job);
            if ui_link.clicked() || ui_link.middle_clicked() {
                cache.link_hooks_mut().insert(destination, true);
            }
            ui_link
        } else if options.enable_scroll_to_heading
            && let Some(stripped) = destination.strip_prefix("#")
        {
            let link = ui.link(layout_job);
            if link.clicked() {
                scroll_to_heading.replace(stripped.to_string());
            }
            link
        } else {
            ui.hyperlink_to(layout_job, destination)
        };

        if let Some(span) = span {
            cache.push_source_span_region(SourceSpanRegion {
                rect: response.rect,
                source_start: span.start,
                source_end: span.end,
            });
        }
    }
}

pub struct Image {
    pub uri: String,
    pub alt_text: Vec<RichText>,
    pub span: Option<Range<usize>>,
}

impl Image {
    // FIXME: string conversion
    pub fn new(uri: &str, options: &CommonMarkOptions) -> Self {
        let has_scheme = uri.contains("://") || uri.starts_with("data:");
        let uri = if options.use_explicit_uri_scheme || has_scheme {
            uri.to_string()
        } else if is_absolute_path(uri) {
            absolute_path_uri(uri)
        } else {
            // Assume file scheme, resolved against the document directory by the host.
            format!("{}{uri}", options.default_implicit_uri_scheme)
        };

        Self {
            uri,
            alt_text: Vec::new(),
            span: None,
        }
    }

    pub fn end(self, ui: &mut Ui, options: &CommonMarkOptions, cache: &mut CommonMarkCache) {
        let span = self.span;
        let response = ui.add(
            egui::Image::from_uri(&self.uri)
                .fit_to_original_size(1.0)
                .max_width(options.max_width(ui)),
        );

        if let Some(span) = span {
            cache.push_source_span_region(SourceSpanRegion {
                rect: response.rect,
                source_start: span.start,
                source_end: span.end,
            });
        }

        if !self.alt_text.is_empty() && options.show_alt_text_on_hover {
            response.on_hover_ui_at_pointer(|ui| {
                for alt in self.alt_text {
                    ui.label(alt);
                }
            });
        }
    }
}

fn is_absolute_path(uri: &str) -> bool {
    if cfg!(windows) {
        uri.starts_with("\\\\")
            || uri.starts_with("//")
            || (uri.len() >= 3
                && uri.as_bytes()[0].is_ascii_alphabetic()
                && uri.as_bytes()[1] == b':'
                && matches!(uri.as_bytes()[2], b'/' | b'\\'))
    } else {
        uri.starts_with('/')
    }
}

fn absolute_path_uri(uri: &str) -> String {
    if cfg!(windows) {
        let normalized = uri.replace('\\', "/");
        if normalized.starts_with("//") {
            format!("file:{normalized}")
        } else {
            format!("file:///{normalized}")
        }
    } else {
        format!("file://{uri}")
    }
}

pub struct CodeBlock {
    pub lang: Option<String>,
    pub content: String,
    pub span: Option<Range<usize>>,
}

impl CodeBlock {
    pub fn end(
        &self,
        ui: &mut Ui,
        cache: &mut CommonMarkCache,
        options: &CommonMarkOptions,
        max_width: f32,
    ) {
        let hit = ui
            .scope(|ui| {
                Self::pre_syntax_highlighting(cache, options, ui);

                let mut layout = |ui: &Ui, string: &dyn TextBuffer, wrap_width: f32| {
                    let mut job = if let Some(lang) = &self.lang {
                        self.syntax_highlighting(cache, options, lang, ui, string.as_str())
                    } else {
                        plain_highlighting(ui, string.as_str())
                    };

                    job.wrap.max_width = wrap_width;
                    ui.fonts_mut(|f| f.layout_job(job))
                };

                crate::elements::code_block(ui, max_width, &self.content, &mut layout)
            })
            .inner;

        if let Some(span) = &self.span {
            cache.push_source_hit_region(SourceHitRegion {
                rect: hit.rect,
                galley: hit.galley,
                galley_pos: hit.galley_pos,
                source: span.clone(),
            });
        }
    }
}

#[cfg(not(feature = "better_syntax_highlighting"))]
impl CodeBlock {
    fn pre_syntax_highlighting(
        _cache: &mut CommonMarkCache,
        _options: &CommonMarkOptions,
        ui: &mut Ui,
    ) {
        ui.style_mut().visuals.extreme_bg_color = ui.visuals().extreme_bg_color;
    }

    fn syntax_highlighting(
        &self,
        _cache: &mut CommonMarkCache,
        _options: &CommonMarkOptions,
        extension: &str,
        ui: &Ui,
        text: &str,
    ) -> egui::text::LayoutJob {
        simple_highlighting(ui, text, extension)
    }
}

#[cfg(feature = "better_syntax_highlighting")]
impl CodeBlock {
    fn pre_syntax_highlighting(
        _cache: &mut CommonMarkCache,
        _options: &CommonMarkOptions,
        _ui: &mut Ui,
    ) {
        // 保留 Typer 自己的代码块背景与选区配色，只取语法前景色。
    }

    fn syntax_highlighting(
        &self,
        cache: &CommonMarkCache,
        options: &CommonMarkOptions,
        extension: &str,
        ui: &Ui,
        text: &str,
    ) -> egui::text::LayoutJob {
        if let Some(syntax) = find_syntax(&cache.ps, extension) {
            let mut job = egui::text::LayoutJob::default();
            let mut h = HighlightLines::new(syntax, cache.curr_theme(ui, options));

            for line in LinesWithEndings::from(text) {
                let ranges = h.highlight_line(line, &cache.ps).unwrap();
                for v in ranges {
                    let front = v.0.foreground;
                    job.append(
                        v.1,
                        0.0,
                        code_text_format(
                            TextStyle::Monospace.resolve(ui.style()),
                            syntect_color_to_egui(front),
                        ),
                    );
                }
            }

            job
        } else {
            simple_highlighting(ui, text, extension)
        }
    }
}

#[cfg(feature = "better_syntax_highlighting")]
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

fn simple_highlighting(ui: &Ui, text: &str, extension: &str) -> egui::text::LayoutJob {
    let mut job = egui_extras::syntax_highlighting::highlight(
        ui.ctx(),
        ui.style(),
        &egui_extras::syntax_highlighting::CodeTheme::from_style(ui.style()),
        text,
        extension,
    );
    let line_height = TextStyle::Monospace.resolve(ui.style()).size * 1.55;
    for section in &mut job.sections {
        section.format.line_height = Some(line_height);
    }
    job
}

fn code_text_format(font_id: egui::FontId, color: egui::Color32) -> egui::TextFormat {
    egui::TextFormat {
        line_height: Some(font_id.size * 1.55),
        font_id,
        color,
        ..Default::default()
    }
}

fn plain_highlighting(ui: &Ui, text: &str) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        text,
        0.0,
        code_text_format(
            TextStyle::Monospace.resolve(ui.style()),
            ui.style().visuals.text_color(),
        ),
    );
    job
}

#[cfg(feature = "better_syntax_highlighting")]
fn syntect_color_to_egui(color: syntect::highlighting::Color) -> egui::Color32 {
    egui::Color32::from_rgb(color.r, color.g, color.b)
}

#[cfg(feature = "better_syntax_highlighting")]
fn default_theme(ui: &Ui) -> &str {
    if ui.style().visuals.dark_mode {
        DEFAULT_THEME_DARK
    } else {
        DEFAULT_THEME_LIGHT
    }
}

/// A cache used for storing content such as images.
#[derive(Debug)]
pub struct CommonMarkCache {
    // Everything stored in `CommonMarkCache` must take into account that
    // the cache is for multiple `CommonMarkviewer`s with different source_ids.
    #[cfg(feature = "better_syntax_highlighting")]
    ps: SyntaxSet,

    #[cfg(feature = "better_syntax_highlighting")]
    ts: ThemeSet,

    /// The ID of the heading to scroll to. This is set when a link whose destination is a fragment (e.g. `#my-heading`) has been clicked.
    scroll_to_id_target: Option<String>,
    link_hooks: HashMap<String, bool>,

    scroll: HashMap<egui::Id, ScrollableCache>,
    source_hit_regions: Vec<SourceHitRegion>,
    source_span_regions: Vec<SourceSpanRegion>,
    pub(self) has_installed_loaders: bool,
}

#[allow(clippy::derivable_impls)]
impl Default for CommonMarkCache {
    fn default() -> Self {
        Self {
            #[cfg(feature = "better_syntax_highlighting")]
            ps: two_face::syntax::extra_newlines(),
            #[cfg(feature = "better_syntax_highlighting")]
            ts: ThemeSet::load_defaults(),
            link_hooks: HashMap::new(),
            scroll: Default::default(),
            source_hit_regions: Vec::new(),
            source_span_regions: Vec::new(),
            scroll_to_id_target: None,
            has_installed_loaders: false,
        }
    }
}

impl CommonMarkCache {
    pub fn clear_source_hit_regions(&mut self) {
        self.source_hit_regions.clear();
        self.source_span_regions.clear();
    }

    pub fn take_source_hit_regions(
        &mut self,
    ) -> (Vec<SourceHitRegion>, Vec<SourceSpanRegion>) {
        (
            std::mem::take(&mut self.source_hit_regions),
            std::mem::take(&mut self.source_span_regions),
        )
    }

    pub fn push_source_hit_region(&mut self, region: SourceHitRegion) {
        self.source_hit_regions.push(region);
    }

    pub fn push_source_span_region(&mut self, region: SourceSpanRegion) {
        self.source_span_regions.push(region);
    }
    #[cfg(feature = "better_syntax_highlighting")]
    pub fn add_syntax_from_folder(&mut self, path: &str) {
        let mut builder = self.ps.clone().into_builder();
        let _ = builder.add_from_folder(path, true);
        self.ps = builder.build();
    }

    #[cfg(feature = "better_syntax_highlighting")]
    pub fn add_syntax_from_str(
        &mut self,
        s: &str,
        fallback_name: Option<&str>,
    ) -> Result<(), syntect::parsing::ParseSyntaxError> {
        let mut builder = self.ps.clone().into_builder();
        SyntaxDefinition::load_from_str(s, true, fallback_name).map(|d| builder.add(d))?;
        self.ps = builder.build();
        Ok(())
    }

    #[cfg(feature = "better_syntax_highlighting")]
    /// Add more color themes for code blocks(.tmTheme files). Set the color theme with
    /// [`syntax_theme_dark`](CommonMarkViewer::syntax_theme_dark) and
    /// [`syntax_theme_light`](CommonMarkViewer::syntax_theme_light)
    pub fn add_syntax_themes_from_folder(
        &mut self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<(), syntect::LoadingError> {
        self.ts.add_from_folder(path)
    }

    #[cfg(feature = "better_syntax_highlighting")]
    /// Add color theme for code blocks(.tmTheme files). Set the color theme with
    /// [`syntax_theme_dark`](CommonMarkViewer::syntax_theme_dark) and
    /// [`syntax_theme_light`](CommonMarkViewer::syntax_theme_light)
    pub fn add_syntax_theme_from_bytes(
        &mut self,
        name: impl Into<String>,
        bytes: &[u8],
    ) -> Result<(), syntect::LoadingError> {
        let mut cursor = std::io::Cursor::new(bytes);
        self.ts
            .themes
            .insert(name.into(), ThemeSet::load_from_reader(&mut cursor)?);
        Ok(())
    }

    /// Get the desired fragment. This is the id which will be scrolled to if it is found in the markdown.
    pub fn scroll_to_id_target(&self) -> Option<&str> {
        self.scroll_to_id_target.as_deref()
    }

    /// Get mutable access to the desired fragment. Setting this will cause the viewer to scroll to the heading with this id if it exists. Setting it to None will prevent scrolling.
    pub fn scroll_to_id_target_mut(&mut self) -> &mut Option<String> {
        &mut self.scroll_to_id_target
    }

    /// Clear the cache for all scrollable elements
    pub fn clear_scrollable(&mut self) {
        self.scroll.clear();
    }

    /// Clear the cache for a specific scrollable viewer. Returns false if the
    /// id was not in the cache.
    pub fn clear_scrollable_with_id(&mut self, source_id: impl egui::AsId) -> bool {
        self.scroll.remove(&egui::Id::new(source_id)).is_some()
    }

    /// If the user clicks on a link in the markdown render that has `name` as a link. The hook
    /// specified with this method will be set to true. It's status can be acquired
    /// with [`get_link_hook`](Self::get_link_hook). Be aware that all hook state is reset once
    /// [`CommonMarkViewer::show`] gets called
    ///
    /// # Why use link hooks
    ///
    /// egui provides a method for checking links afterwards so why use this instead?
    ///
    /// ```rust
    /// # use egui::__run_test_ctx;
    /// # __run_test_ctx(|ctx| {
    /// ctx.output_mut(|o| for command in &o.commands {
    ///     matches!(command, egui::OutputCommand::OpenUrl(_));
    /// });
    /// # });
    /// ```
    ///
    /// The main difference is that link hooks allows egui_commonmark to check for link hooks
    /// while rendering. Normally when hovering over a link, egui_commonmark will display the full
    /// url. With link hooks this feature is disabled, but to do that all hooks must be known.
    // Works when displayed through egui_commonmark
    #[allow(rustdoc::broken_intra_doc_links)]
    pub fn add_link_hook<S: Into<String>>(&mut self, name: S) {
        self.link_hooks.insert(name.into(), false);
    }

    /// Returns None if the link hook could not be found. Returns the last known status of the
    /// hook otherwise.
    pub fn remove_link_hook(&mut self, name: &str) -> Option<bool> {
        self.link_hooks.remove(name)
    }

    /// Get status of link. Returns true if it was clicked
    pub fn get_link_hook(&self, name: &str) -> Option<bool> {
        self.link_hooks.get(name).copied()
    }

    /// Remove all link hooks
    pub fn link_hooks_clear(&mut self) {
        self.link_hooks.clear();
    }

    /// All link hooks
    pub fn link_hooks(&self) -> &HashMap<String, bool> {
        &self.link_hooks
    }

    /// Raw access to link hooks
    pub fn link_hooks_mut(&mut self) -> &mut HashMap<String, bool> {
        &mut self.link_hooks
    }

    /// Set all link hooks to false
    fn deactivate_link_hooks(&mut self) {
        for v in self.link_hooks.values_mut() {
            *v = false;
        }
    }

    #[cfg(feature = "better_syntax_highlighting")]
    fn curr_theme(&self, ui: &Ui, options: &CommonMarkOptions) -> &Theme {
        self.ts
            .themes
            .get(options.curr_theme(ui))
            // Since we have called load_defaults, the default theme *should* always be available..
            .unwrap_or_else(|| &self.ts.themes[default_theme(ui)])
    }
}

pub fn scroll_cache<'a>(cache: &'a mut CommonMarkCache, id: &egui::Id) -> &'a mut ScrollableCache {
    if !cache.scroll.contains_key(id) {
        cache.scroll.insert(*id, Default::default());
    }
    cache.scroll.get_mut(id).unwrap()
}

/// Should be called before any rendering
pub fn prepare_show(cache: &mut CommonMarkCache, ctx: &egui::Context) {
    if !cache.has_installed_loaders {
        // Even though the install function can be called multiple times, its not the cheapest
        // so we ensure that we only call it once.
        // This could be done at the creation of the cache, however it is better to keep the
        // cache free from egui's Ui and Context types as this allows it to be created before
        // any egui instances. It also keeps the API similar to before the introduction of the
        // image loaders.
        #[cfg(feature = "embedded_image")]
        crate::data_url_loader::install_loader(ctx);

        egui_extras::install_image_loaders(ctx);
        cache.has_installed_loaders = true;
    }

    cache.deactivate_link_hooks();
}
