//! A commonmark viewer for egui
//!
//! # Example
//!
//! ```
//! # use egui_commonmark::*;
//! # use egui::__run_test_ui;
//! let markdown =
//! r"# Hello world
//!
//! * A list
//! * [ ] Checkbox
//! ";
//!
//! # __run_test_ui(|ui| {
//! let mut cache = CommonMarkCache::default();
//! CommonMarkViewer::new().show(ui, &mut cache, markdown);
//! # });
//!
//! ```
//!
//! Remember to opt into the image formats you want to use!
//!
//! ```toml
//! image = { version = "0.25", default-features = false, features = ["png"] }
//! ```
//! # FAQ
//!
//! ## URL is not displayed when hovering over a link
//!
//! By default egui does not show urls when you hover hyperlinks. To enable it,
//! you can do the following before calling any ui related functions:
//!
//! ```
//! # use egui::__run_test_ui;
//! # __run_test_ui(|ui| {
//! ui.style_mut().url_in_tooltip = true;
//! # });
//! ```
//!
//!
//! # Compile time evaluation of markdown
//!
//! If you want to embed markdown directly the binary then you can enable the `macros` feature.
//! This will do the parsing of the markdown at compile time and output egui widgets.
//!
//! ## Example
//!
//! ```
//! use egui_commonmark::{CommonMarkCache, commonmark};
//! # egui::__run_test_ui(|ui| {
//! let mut cache = CommonMarkCache::default();
//! let _response = commonmark!(ui, &mut cache, "# ATX Heading Level 1");
//! # });
//! ```
//!
//! Alternatively you can embed a file
//!
//!
//! ## Example
//!
//! ```rust,ignore
//! use egui_commonmark::{CommonMarkCache, commonmark_str};
//! # egui::__run_test_ui(|ui| {
//! let mut cache = CommonMarkCache::default();
//! commonmark_str!(ui, &mut cache, "content.md");
//! # });
//! ```
//!
//! For more information check out the documentation for
//! [egui_commonmark_macros](https://docs.rs/crate/egui_commonmark_macros/latest)
#![cfg_attr(feature = "document-features", doc = "# Features")]
#![cfg_attr(feature = "document-features", doc = document_features::document_features!())]

use egui::{self, Id};

mod parsers;

pub use egui_commonmark_backend::RenderHtmlFn;
pub use egui_commonmark_backend::RenderMathFn;
pub use egui_commonmark_backend::alerts::{Alert, AlertBundle};
pub use egui_commonmark_backend::misc::CommonMarkCache;
pub use egui_commonmark_backend::misc::{SourceHitRegion, SourceSpanRegion};

#[cfg(feature = "better_syntax_highlighting")]
pub use egui_commonmark_backend::syntect;

#[cfg(feature = "macros")]
pub use egui_commonmark_macros::*;

#[cfg(feature = "macros")]
// Do not rely on this directly!
#[doc(hidden)]
pub use egui_commonmark_backend;

use egui_commonmark_backend::*;

pub(crate) fn typer_alert_ui(
    alert: &Alert,
    ui: &mut egui::Ui,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let accent = alert.accent_color;
    let mut content_bottom = 0.0;
    let frame = egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 20,
            right: 8,
            top: 8,
            bottom: 8,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (icon_rect, _) =
                    ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                draw_alert_icon(ui.painter(), icon_rect, alert, accent);
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(&alert.identifier_rendered)
                        .size(15.0)
                        .family(egui::FontFamily::Name(STRONG_FAMILY_NAME.into()))
                        .strong()
                        .color(accent),
                );
            });
            ui.add_space(8.0);
            add_contents(ui);
            content_bottom = ui.cursor().top();
        });
    let rect = frame.response.rect;
    let border_bottom = (content_bottom + 8.0).min(rect.bottom());
    ui.painter().rect_filled(
        egui::Rect::from_min_max(
            egui::pos2(rect.left(), rect.top()),
            egui::pos2(rect.left() + 4.0, border_bottom),
        ),
        0,
        accent,
    );
}

fn draw_alert_icon(
    painter: &egui::Painter,
    rect: egui::Rect,
    alert: &Alert,
    accent: egui::Color32,
) {
    let c = rect.center();
    let stroke = egui::Stroke::new(1.4, accent);
    match alert.identifier.as_str() {
        "NOTE" => {
            painter.circle_stroke(c, 6.2, stroke);
            painter.circle_filled(egui::pos2(c.x, c.y - 3.2), 1.0, accent);
            painter.line_segment(
                [egui::pos2(c.x, c.y - 1.2), egui::pos2(c.x, c.y + 3.8)],
                egui::Stroke::new(1.6, accent),
            );
        }
        "TIP" => {
            painter.circle_stroke(egui::pos2(c.x, c.y - 1.5), 4.4, stroke);
            painter.line_segment(
                [
                    egui::pos2(c.x - 2.5, c.y + 2.4),
                    egui::pos2(c.x - 2.5, c.y + 4.6),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x + 2.5, c.y + 2.4),
                    egui::pos2(c.x + 2.5, c.y + 4.6),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(c.x - 3.0, c.y + 4.6),
                    egui::pos2(c.x + 3.0, c.y + 4.6),
                ],
                stroke,
            );
            painter.line_segment(
                [egui::pos2(c.x, c.y - 6.6), egui::pos2(c.x, c.y - 5.1)],
                stroke,
            );
        }
        "IMPORTANT" => {
            let bubble =
                egui::Rect::from_center_size(egui::pos2(c.x, c.y - 1.0), egui::vec2(13.0, 10.0));
            painter.rect_stroke(
                bubble,
                egui::CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            let tail = vec![
                egui::pos2(c.x - 4.0, c.y + 4.0),
                egui::pos2(c.x - 5.0, c.y + 7.0),
                egui::pos2(c.x - 1.0, c.y + 4.0),
            ];
            painter.add(egui::Shape::convex_polygon(
                tail,
                egui::Color32::TRANSPARENT,
                stroke,
            ));
            painter.line_segment(
                [egui::pos2(c.x, c.y - 4.0), egui::pos2(c.x, c.y + 1.0)],
                egui::Stroke::new(1.6, accent),
            );
            painter.circle_filled(egui::pos2(c.x, c.y + 2.7), 0.9, accent);
        }
        "WARNING" => {
            let triangle = vec![
                egui::pos2(c.x, c.y - 7.0),
                egui::pos2(c.x - 7.0, c.y + 5.8),
                egui::pos2(c.x + 7.0, c.y + 5.8),
            ];
            painter.add(egui::Shape::closed_line(triangle, stroke));
            painter.line_segment(
                [egui::pos2(c.x, c.y - 2.5), egui::pos2(c.x, c.y + 1.2)],
                egui::Stroke::new(1.6, accent),
            );
            painter.circle_filled(egui::pos2(c.x, c.y + 3.4), 0.9, accent);
        }
        "CAUTION" => {
            let radius = 6.8;
            let points = (0..8)
                .map(|i| {
                    let angle = std::f32::consts::PI / 8.0 + i as f32 * std::f32::consts::TAU / 8.0;
                    egui::pos2(c.x + radius * angle.cos(), c.y + radius * angle.sin())
                })
                .collect();
            painter.add(egui::Shape::closed_line(points, stroke));
            painter.line_segment(
                [egui::pos2(c.x, c.y - 2.8), egui::pos2(c.x, c.y + 1.0)],
                egui::Stroke::new(1.6, accent),
            );
            painter.circle_filled(egui::pos2(c.x, c.y + 3.2), 0.9, accent);
        }
        _ => {
            painter.circle_stroke(c, 6.2, stroke);
        }
    }
}

#[derive(Debug, Default)]
pub struct CommonMarkViewer<'f> {
    options: CommonMarkOptions<'f>,
}

impl<'f> CommonMarkViewer<'f> {
    pub fn new() -> Self {
        Self::default()
    }

    /// The amount of spaces a bullet point is indented. By default this is 4
    /// spaces.
    pub fn indentation_spaces(mut self, spaces: usize) -> Self {
        self.options.indentation_spaces = spaces;
        self
    }

    /// The maximum size images are allowed to be. They will be scaled down if
    /// they are larger
    pub fn max_image_width(mut self, width: Option<usize>) -> Self {
        self.options.max_image_width = width;
        self
    }

    /// The default width of the ui. This is only respected if this is larger than
    /// the [`max_image_width`](Self::max_image_width)
    pub fn default_width(mut self, width: Option<usize>) -> Self {
        self.options.default_width = width;
        self
    }

    /// Show alt text when hovering over images. By default this is enabled.
    pub fn show_alt_text_on_hover(mut self, show: bool) -> Self {
        self.options.show_alt_text_on_hover = show;
        self
    }

    /// Allows changing the default implicit `file://` uri scheme.
    /// This does nothing if [`explicit_image_uri_scheme`](`Self::explicit_image_uri_scheme`) is enabled
    ///
    /// # Example
    /// ```
    /// # use egui_commonmark::CommonMarkViewer;
    /// CommonMarkViewer::new().default_implicit_uri_scheme("https://example.org/");
    /// ```
    pub fn default_implicit_uri_scheme<S: Into<String>>(mut self, scheme: S) -> Self {
        self.options.default_implicit_uri_scheme = scheme.into();
        self
    }

    /// By default any image without a uri scheme such as `foo://` is assumed to
    /// be of the type `file://`. This assumption can sometimes be wrong or be done
    /// incorrectly, so if you want to always be explicit with the scheme then set
    /// this to `true`
    pub fn explicit_image_uri_scheme(mut self, use_explicit: bool) -> Self {
        self.options.use_explicit_uri_scheme = use_explicit;
        self
    }

    #[cfg(feature = "better_syntax_highlighting")]
    /// Set the syntax theme to be used inside code blocks in light mode
    pub fn syntax_theme_light<S: Into<String>>(mut self, theme: S) -> Self {
        self.options.theme_light = theme.into();
        self
    }

    #[cfg(feature = "better_syntax_highlighting")]
    /// Set the syntax theme to be used inside code blocks in dark mode
    pub fn syntax_theme_dark<S: Into<String>>(mut self, theme: S) -> Self {
        self.options.theme_dark = theme.into();
        self
    }

    /// Specify what kind of alerts are supported. This can also be used to localize alerts.
    ///
    /// By default [github flavoured markdown style alerts](https://docs.github.com/en/get-started/writing-on-github/getting-started-with-writing-and-formatting-on-github/basic-writing-and-formatting-syntax#alerts)
    /// are used
    pub fn alerts(mut self, alerts: AlertBundle) -> Self {
        self.options.alerts = alerts;
        self
    }

    /// Allows rendering math. This has to be done manually as you might want a different
    /// implementation for the web and native.
    ///
    /// The example is template code for rendering a svg image. Make sure to enable the
    /// `egui_extras/svg` feature for the result to show up.
    ///
    /// ## Example
    ///
    /// ```
    /// # use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};
    /// # use egui_commonmark::CommonMarkViewer;
    /// let mut math_images = Rc::new(RefCell::new(HashMap::new()));
    /// CommonMarkViewer::new()
    ///     .render_math_fn(Some(&move |ui, math, inline| {
    ///         let mut map = math_images.borrow_mut();
    ///         let svg = map
    ///             .entry(math.to_string())
    ///             .or_insert_with(|| {
    ///                 if inline {
    ///                     // render as inline
    ///                     // dummy data for the example
    ///                     Arc::new([0])
    ///                 } else {
    ///                     Arc::new([0])
    ///                 }
    ///             });
    ///
    ///     let uri = format!("{}.svg", egui::Id::from(math.to_string()).value());
    ///     ui.add(
    ///          egui::Image::new(egui::ImageSource::Bytes {
    ///             uri: uri.into(),
    ///             bytes: egui::load::Bytes::Shared(svg.clone()),
    ///          })
    ///          .fit_to_original_size(1.0),
    ///     );
    ///     }));
    /// ```
    pub fn render_math_fn(mut self, func: Option<&'f RenderMathFn>) -> Self {
        self.options.math_fn = func;
        self
    }

    /// Allows custom handling of html. Enabling this will disable plain text rendering
    /// of html blocks. Nodes are included in the provided text
    pub fn render_html_fn(mut self, func: Option<&'f RenderHtmlFn>) -> Self {
        self.options.html_fn = func;
        self
    }

    /// Enable scrolling to headings by their ID.
    /// To give a heading an ID, use the syntax `# Heading {#myheadingid}`. Then links to `#myheadingid` e.g. `[click me!](#myheadingid)` will scroll to that heading.
    pub fn enable_scroll_to_heading(mut self, enable: bool) -> Self {
        self.options.enable_scroll_to_heading = enable;
        self
    }

    /// Shows rendered markdown
    pub fn show(
        self,
        ui: &mut egui::Ui,
        cache: &mut CommonMarkCache,
        text: &str,
    ) -> egui::InnerResponse<()> {
        egui_commonmark_backend::prepare_show(cache, ui.ctx());

        let (response, _) = parsers::pulldown::CommonMarkViewerInternal::new().show(
            ui,
            cache,
            &self.options,
            text,
            None,
        );

        response
    }

    /// Shows rendered markdown, and allows the rendered ui to mutate the source text.
    ///
    /// The only currently implemented mutation is allowing checkboxes to be toggled through the ui.
    pub fn show_mut(
        mut self,
        ui: &mut egui::Ui,
        cache: &mut CommonMarkCache,
        text: &mut String,
    ) -> egui::InnerResponse<()> {
        self.options.mutable = true;
        egui_commonmark_backend::prepare_show(cache, ui.ctx());

        let (mut inner_response, checkmark_events) =
            parsers::pulldown::CommonMarkViewerInternal::new().show(
                ui,
                cache,
                &self.options,
                text,
                None,
            );

        // Update source text for checkmarks that were clicked
        for ev in checkmark_events {
            if ev.checked {
                text.replace_range(ev.span, "[x]")
            } else {
                text.replace_range(ev.span, "[ ]")
            }

            inner_response.response.mark_changed();
        }

        inner_response
    }

    /// Shows markdown inside a [`ScrollArea`].
    /// This function is much more performant than just calling [`show`] inside a [`ScrollArea`],
    /// because it only renders elements that are visible.
    ///
    /// # Caveat
    ///
    /// This assumes that the markdown is static. If it does change, you have to clear the cache
    /// by using [`clear_scrollable_with_id`](CommonMarkCache::clear_scrollable_with_id) or
    /// [`clear_scrollable`](CommonMarkCache::clear_scrollable). If the content changes every frame,
    /// it's faster to call [`show`] directly.
    ///
    /// [`ScrollArea`]: egui::ScrollArea
    /// [`show`]: crate::CommonMarkViewer::show
    #[doc(hidden)] // Buggy in scenarios more complex than the example application
    #[cfg(feature = "pulldown_cmark")]
    pub fn show_scrollable(
        self,
        source_id: impl egui::AsId,
        ui: &mut egui::Ui,
        cache: &mut CommonMarkCache,
        text: &str,
    ) {
        egui_commonmark_backend::prepare_show(cache, ui.ctx());
        parsers::pulldown::CommonMarkViewerInternal::new().show_scrollable(
            Id::new(source_id),
            ui,
            cache,
            &self.options,
            text,
        );
    }
}

pub(crate) struct ListLevel {
    current_number: Option<u64>,
}

#[derive(Default)]
pub(crate) struct List {
    items: Vec<ListLevel>,
    has_list_begun: bool,
}

/// Typer: extra breathing room between list items, closer to Typora.
const LIST_ITEM_GAP: f32 = 4.0;
/// Typer: commonmark body text follows the same 1.6 line height as prose.
pub(crate) const BODY_LINE_HEIGHT: f32 = 1.72;
/// Typer: installed by the app's font setup; carries the real bold faces.
pub(crate) const STRONG_FAMILY_NAME: &str = "stilus-document-strong";
/// Typer: inline code backgrounds track this instead of the full prose line box.
pub(crate) const INLINE_CODE_LINE_HEIGHT: f32 = 1.20;
/// Typer: Typora gives each list level about 30px of indentation.
const LIST_INDENT: f32 = 24.0;
/// Typer: fixed marker column so numbers never push the text sideways.
const LIST_MARKER_WIDTH: f32 = 19.0;
const LIST_MARKER_GAP: f32 = 5.0;

impl List {
    pub fn start_level_with_number(&mut self, start_number: u64) {
        self.items.push(ListLevel {
            current_number: Some(start_number),
        });
    }

    pub fn start_level_without_number(&mut self) {
        self.items.push(ListLevel {
            current_number: None,
        });
    }

    pub fn is_inside_a_list(&self) -> bool {
        !self.items.is_empty()
    }

    pub fn is_last_level(&self) -> bool {
        self.items.len() == 1
    }

    pub fn start_item(&mut self, ui: &mut egui::Ui, _options: &CommonMarkOptions) {
        // To ensure that newlines are only inserted within the list and not before it
        if self.has_list_begun {
            newline(ui);
            let row_height = ui.text_style_height(&egui::TextStyle::Body) + LIST_ITEM_GAP;
            ui.allocate_exact_size(egui::vec2(0.0, row_height), egui::Sense::hover());
        } else {
            self.has_list_begun = true;
        }

        let len = self.items.len();
        if let Some(item) = self.items.last_mut() {
            ui.add_space((len - 1) as f32 * LIST_INDENT);

            if let Some(number) = &mut item.current_number {
                ordered_marker(ui, &number.to_string());
                *number += 1;
            } else if len > 1 {
                bullet_marker(ui, true);
            } else {
                bullet_marker(ui, false);
            }
        } else {
            unreachable!();
        }

        ui.add_space(LIST_MARKER_GAP);
    }

    pub fn end_level(&mut self, ui: &mut egui::Ui, insert_newline: bool) {
        self.items.pop();

        if self.items.is_empty() && insert_newline {
            newline(ui);
        }
    }
}

fn list_marker_size(ui: &egui::Ui) -> egui::Vec2 {
    let body_size = egui::TextStyle::Body.resolve(ui.style()).size;
    egui::vec2(LIST_MARKER_WIDTH, body_size * BODY_LINE_HEIGHT)
}

fn ordered_marker(ui: &mut egui::Ui, number: &str) {
    let (rect, _) = ui.allocate_exact_size(list_marker_size(ui), egui::Sense::hover());
    let font_id = egui::TextStyle::Body.resolve(ui.style());
    // Line-height adds half-leading above and below the glyphs; the marker is
    // painted separately, so account for it to sit on the same baseline.
    let half_leading =
        (font_id.size * BODY_LINE_HEIGHT - ui.text_style_height(&egui::TextStyle::Body)) / 2.0;
    let anchor = rect.right_bottom() + egui::vec2(0.0, half_leading);
    ui.painter().text(
        anchor,
        egui::Align2::RIGHT_BOTTOM,
        format!("{number}."),
        font_id,
        ui.visuals().text_color(),
    );
}

/// Vertical offset from the line-box center to the ink center of a CJK glyph,
/// so bullets track Chinese text with whatever system font is in use.
fn cjk_visual_center_offset(ui: &egui::Ui, font_id: &egui::FontId) -> f32 {
    let id = egui::Id::new((
        "stilus_cjk_center_offset",
        font_id.size.to_bits(),
        format!("{:?}", font_id.family),
    ));
    if let Some(offset) = ui.data(|data| data.get_temp::<f32>(id)) {
        return offset;
    }
    let offset = ui
        .ctx()
        .fonts_mut(|fonts| {
            // Lay out with the same line-height override the body text uses,
            // so the glyph position matches the rows the marker sits next to.
            let text = "中";
            let job = egui::text::LayoutJob {
                text: text.to_owned(),
                sections: vec![egui::text::LayoutSection {
                    leading_space: 0.0,
                    byte_range: egui::text::ByteIndex(0)..egui::text::ByteIndex(text.len()),
                    format: egui::TextFormat {
                        font_id: font_id.clone(),
                        color: egui::Color32::WHITE,
                        line_height: Some(font_id.size * BODY_LINE_HEIGHT),
                        ..Default::default()
                    },
                }],
                ..Default::default()
            };
            let galley = fonts.layout_job(job);
            let row = galley.rows.first()?;
            let glyph = row.row.glyphs.iter().find(|glyph| glyph.chr == '中')?;
            if glyph.uv_rect.is_nothing() {
                return None;
            }
            let ink = egui::Rect::from_min_size(
                glyph.pos + glyph.uv_rect.offset,
                glyph.uv_rect.size,
            );
            Some(ink.center().y - row.row.size.y / 2.0)
        })
        .unwrap_or(0.0);
    ui.data_mut(|data| data.insert_temp(id, offset));
    offset
}

fn bullet_marker(ui: &mut egui::Ui, hollow: bool) {
    let (rect, _) = ui.allocate_exact_size(list_marker_size(ui), egui::Sense::hover());
    // The text row is taller than the marker's allocated box (custom line
    // height + list item gap); paint the dot on the text's visual center.
    let body = egui::TextStyle::Body.resolve(ui.style());
    let half_leading =
        (body.size * BODY_LINE_HEIGHT - ui.text_style_height(&egui::TextStyle::Body)) / 2.0;
    let center = egui::pos2(
        rect.right() - 8.0,
        rect.center().y
            + half_leading
            + LIST_ITEM_GAP
            + cjk_visual_center_offset(ui, &body),
    );
    let radius = rect.height() / 6.0;
    if hollow {
        ui.painter().circle(
            center,
            radius,
            egui::Color32::TRANSPARENT,
            egui::Stroke::new(0.6, ui.visuals().text_color()),
        );
    } else {
        ui.painter()
            .circle_filled(center, radius, ui.visuals().text_color());
    }
}
