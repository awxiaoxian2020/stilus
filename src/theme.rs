use eframe::egui;
use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};
use serde::{Deserialize, Serialize};

use crate::i18n;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePref {
    pub fn label(self) -> &'static str {
        match self {
            Self::System => i18n::pick("跟随系统", "System"),
            Self::Light => i18n::pick("浅色", "Light"),
            Self::Dark => i18n::pick("深色", "Dark"),
        }
    }

    pub fn to_egui(self) -> egui::ThemePreference {
        match self {
            Self::System => egui::ThemePreference::System,
            Self::Light => egui::ThemePreference::Light,
            Self::Dark => egui::ThemePreference::Dark,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub window_bg: Color32,
    pub sidebar_bg: Color32,
    pub editor_bg: Color32,
    pub text: Color32,
    pub strong: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub border: Color32,
    pub hover: Color32,
    pub active: Color32,
    pub selection: Color32,
    pub find_match: Color32,
    pub find_active: Color32,
    pub code: Color32,
    pub code_bg: Color32,
    pub quote: Color32,
    pub danger: Color32,
    pub warning: Color32,
}

impl Palette {
    pub fn light() -> Self {
        Self {
            dark: false,
            window_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            sidebar_bg: Color32::from_rgb(0xF5, 0xF6, 0xF7),
            editor_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            text: crate::doc_style::color32(crate::doc_style::TEXT),
            strong: crate::doc_style::color32(crate::doc_style::TEXT),
            muted: crate::doc_style::color32(crate::doc_style::MUTED),
            faint: Color32::from_rgba_unmultiplied(
                crate::doc_style::MUTED[0],
                crate::doc_style::MUTED[1],
                crate::doc_style::MUTED[2],
                0xB0,
            ),
            accent: crate::doc_style::color32(crate::doc_style::LINK),
            border: Color32::from_rgb(0xE1, 0xE4, 0xE8),
            hover: Color32::from_rgba_unmultiplied(0x1F, 0x23, 0x28, 0x0A),
            active: Color32::from_rgb(0xEC, 0xEE, 0xF1),
            selection: Color32::from_rgba_unmultiplied(0x09, 0x69, 0xDA, 0x2E),
            find_match: Color32::from_rgba_unmultiplied(0xFF, 0xD5, 0x4F, 0x66),
            find_active: Color32::from_rgba_unmultiplied(0xFF, 0xB8, 0x1F, 0xB8),
            code: crate::doc_style::color32(crate::doc_style::CODE_TEXT),
            code_bg: crate::doc_style::color32(crate::doc_style::CODE_BG),
            quote: crate::doc_style::color32(crate::doc_style::MUTED),
            danger: Color32::from_rgb(0xCF, 0x22, 0x2E),
            warning: Color32::from_rgb(0xB5, 0x7A, 0x00),
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            window_bg: Color32::from_rgb(0x1E, 0x1E, 0x1E),
            sidebar_bg: Color32::from_rgb(0x25, 0x25, 0x26),
            editor_bg: Color32::from_rgb(0x1E, 0x1E, 0x1E),
            text: Color32::from_rgb(0xD4, 0xD4, 0xD4),
            strong: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            muted: Color32::from_rgb(0x9A, 0xA0, 0xA6),
            faint: Color32::from_rgba_unmultiplied(0x9A, 0xA0, 0xA6, 0xB0),
            accent: Color32::from_rgb(0x58, 0xA6, 0xFF),
            border: Color32::from_rgb(0x3A, 0x3A, 0x3A),
            hover: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0x0D),
            active: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0x14),
            selection: Color32::from_rgba_unmultiplied(0x58, 0xA6, 0xFF, 0x38),
            find_match: Color32::from_rgba_unmultiplied(0xD9, 0xA5, 0x10, 0x52),
            find_active: Color32::from_rgba_unmultiplied(0xF2, 0xC8, 0x4A, 0xA8),
            code: Color32::from_rgb(0xE6, 0xED, 0xF3),
            code_bg: Color32::from_rgb(0x2D, 0x2D, 0x2D),
            quote: Color32::from_rgb(0x9D, 0xA5, 0xB0),
            danger: Color32::from_rgb(0xF8, 0x51, 0x49),
            warning: Color32::from_rgb(0xE5, 0xC0, 0x7B),
        }
    }

    pub fn for_theme(theme: egui::Theme) -> Self {
        match theme {
            egui::Theme::Light => Self::light(),
            egui::Theme::Dark => Self::dark(),
        }
    }
}

pub fn current(ctx: &egui::Context) -> Palette {
    Palette::for_theme(ctx.theme())
}

pub fn apply(ctx: &egui::Context, pref: ThemePref) {
    ctx.set_theme(pref.to_egui());
    ctx.set_style_of(
        egui::Theme::Light,
        style_for(Palette::light(), egui::Theme::Light),
    );
    ctx.set_style_of(
        egui::Theme::Dark,
        style_for(Palette::dark(), egui::Theme::Dark),
    );
}

fn style_for(palette: Palette, theme: egui::Theme) -> egui::Style {
    let mut style = theme.default_style();
    let visuals = &mut style.visuals;

    visuals.override_text_color = Some(palette.text);
    visuals.panel_fill = palette.window_bg;
    visuals.window_fill = palette.sidebar_bg;
    visuals.extreme_bg_color = palette.editor_bg;
    visuals.faint_bg_color = if theme == egui::Theme::Light {
        crate::doc_style::color32(crate::doc_style::TABLE_HEADER_BG)
    } else {
        palette.code_bg
    };
    visuals.code_bg_color = palette.code_bg;
    visuals.hyperlink_color = palette.accent;
    visuals.selection.bg_fill = palette.selection;
    visuals.selection.stroke = Stroke::new(1.0, palette.accent);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 14,
        spread: 0,
        color: Color32::from_black_alpha(if theme == egui::Theme::Light { 24 } else { 80 }),
    };

    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, palette.border);
    visuals.widgets.noninteractive.fg_stroke.color = palette.text;
    visuals.widgets.noninteractive.weak_bg_fill = palette.sidebar_bg;
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.fg_stroke.color = palette.text;
    visuals.widgets.hovered.weak_bg_fill = palette.hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, palette.border);
    visuals.widgets.hovered.fg_stroke.color = palette.strong;
    visuals.widgets.active.weak_bg_fill = palette.active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, palette.accent);
    visuals.widgets.active.fg_stroke.color = palette.strong;
    visuals.text_cursor.stroke = Stroke::new(1.6, palette.accent);

    style.spacing.item_spacing = egui::vec2(8.0, 5.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.tooltip_width = 320.0;
    style.spacing.menu_margin = egui::Margin::same(8);
    let mut scroll = egui::style::ScrollStyle::floating();
    scroll.bar_width = 8.0;
    scroll.floating_width = 4.0;
    scroll.handle_min_length = 28.0;
    scroll.dormant_handle_opacity = 0.0;
    scroll.active_handle_opacity = 0.45;
    style.spacing.scroll = scroll;
    style.animation_time = 0.12;
    style.url_in_tooltip = true;
    style.text_styles = [
        (
            TextStyle::Heading,
            FontId::new(33.0, crate::fonts::strong_family()),
        ),
        (TextStyle::Body, FontId::new(16.0, FontFamily::Proportional)),
        (
            TextStyle::Monospace,
            FontId::new(14.0, FontFamily::Monospace),
        ),
        (
            TextStyle::Button,
            FontId::new(13.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Small,
            FontId::new(11.5, FontFamily::Proportional),
        ),
    ]
    .into();

    style
}
