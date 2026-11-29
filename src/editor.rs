use std::ops::Range;
use std::sync::OnceLock;

use eframe::egui;
use egui::text::{ByteIndex, CCursor, CCursorRange, LayoutJob, LayoutSection, TextFormat};
use egui::{Color32, FontFamily, FontId, Key, Modifiers, Stroke};
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::parsing::{SyntaxReference, SyntaxSet};

use crate::emphasis::{self, Issue};
use crate::theme::Palette;

pub const BODY_SIZE: f32 = crate::doc_style::BODY_PX;
pub const CODE_SIZE: f32 = crate::doc_style::CODE_PX;
pub const HEADING_SIZE: f32 = crate::doc_style::HEADING_PX[0];
pub const MAX_CONTENT_WIDTH: f32 = crate::doc_style::TEXT_WIDTH_PX + CONTENT_GUTTER;
pub const CONTENT_GUTTER: f32 = 30.0;
pub const TEXT_WIDTH: f32 = MAX_CONTENT_WIDTH - CONTENT_GUTTER;
pub const PAGE_TOP_PADDING: f32 = 64.0;
pub const PAGE_BOTTOM_PADDING: f32 = 140.0;
const BODY_LINE_HEIGHT: f32 = crate::doc_style::BODY_LINE_HEIGHT;
const INLINE_CODE_LINE_HEIGHT_SCALE: f32 = 1.36;
const SOURCE_LINE_NUMBER_STEP: usize = 10;
const SOURCE_GUTTER_WIDTH: f32 = 44.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LayoutMode {
    Block,
    Source,
    Preview,
}

#[derive(Clone, Copy)]
struct SourceTheme {
    accent: Color32,
    heading: Color32,
    marker: Color32,
    link: Color32,
    list: Color32,
    quote: Color32,
    active_line: Color32,
    line_number: Color32,
}

impl SourceTheme {
    fn from_palette(palette: &Palette) -> Self {
        if palette.dark {
            Self {
                accent: Color32::from_rgb(0xF0, 0x65, 0x95),
                heading: Color32::from_rgb(0xF0, 0x65, 0x95),
                marker: Color32::from_rgb(0xA9, 0xB1, 0xBC),
                link: Color32::from_rgb(0xE5, 0x99, 0x3E),
                list: Color32::from_rgb(0x8A, 0xA8, 0xFF),
                quote: palette.quote,
                active_line: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0x0D),
                line_number: palette.faint,
            }
        } else {
            Self {
                accent: Color32::from_rgb(0xD6, 0x33, 0x6C),
                heading: Color32::from_rgb(0xD6, 0x33, 0x6C),
                marker: Color32::from_rgb(0x8C, 0x95, 0x9F),
                link: Color32::from_rgb(0xB2, 0x6A, 0x00),
                list: Color32::from_rgb(0x4C, 0x6E, 0xF5),
                quote: palette.quote,
                active_line: Color32::from_rgba_unmultiplied(0x1F, 0x23, 0x28, 0x0C),
                line_number: palette.faint,
            }
        }
    }
}

struct SourceSyntax {
    syntaxes: SyntaxSet,
    themes: ThemeSet,
}

fn source_syntax() -> &'static SourceSyntax {
    static CACHE: OnceLock<SourceSyntax> = OnceLock::new();
    CACHE.get_or_init(|| SourceSyntax {
        syntaxes: two_face::syntax::extra_newlines(),
        themes: ThemeSet::load_defaults(),
    })
}

fn find_source_syntax<'a>(syntaxes: &'a SyntaxSet, language: &str) -> Option<&'a SyntaxReference> {
    syntaxes
        .find_syntax_by_token(language)
        .or_else(|| syntaxes.find_syntax_by_name(language))
        .or_else(|| syntaxes.find_syntax_by_extension(language))
}

fn source_theme_for(dark: bool) -> &'static Theme {
    let themes = &source_syntax().themes.themes;
    let name = if dark {
        "base16-ocean.dark"
    } else {
        "InspiredGitHub"
    };
    themes
        .get(name)
        .or_else(|| themes.values().next())
        .expect("syntect ships default themes")
}

fn syntect_color(color: syntect::highlighting::Color) -> Color32 {
    Color32::from_rgb(color.r, color.g, color.b)
}

const SOURCE_CODE_SIZE: f32 = 12.0;

fn source_code_format(color: Color32) -> TextFormat {
    TextFormat {
        font_id: FontId::new(SOURCE_CODE_SIZE, FontFamily::Monospace),
        color,
        line_height: Some(BODY_SIZE * BODY_LINE_HEIGHT),
        ..Default::default()
    }
}

struct FenceHighlighter {
    highlighter: Option<HighlightLines<'static>>,
    syntaxes: &'static SyntaxSet,
    fallback: Color32,
    font_id: FontId,
    line_height: f32,
    background: Color32,
}

impl FenceHighlighter {
    fn new(
        language: Option<&str>,
        palette: &Palette,
        font_id: FontId,
        line_height: f32,
        background: Color32,
    ) -> Self {
        let syntax_set = &source_syntax().syntaxes;
        let theme = source_theme_for(palette.dark);
        let highlighter = language
            .and_then(|language| find_source_syntax(syntax_set, language))
            .map(|syntax| HighlightLines::new(syntax, theme));
        Self {
            highlighter,
            syntaxes: syntax_set,
            fallback: palette.code,
            font_id,
            line_height,
            background,
        }
    }

    fn format(&self, color: Color32) -> TextFormat {
        TextFormat {
            font_id: self.font_id.clone(),
            color,
            line_height: Some(self.line_height),
            background: self.background,
            ..Default::default()
        }
    }

    fn push_line(&mut self, job: &mut LayoutJob, line: &str) {
        let Some(highlighter) = &mut self.highlighter else {
            append(job, line, self.format(self.fallback));
            return;
        };
        let source = format!("{line}\n");
        let Ok(runs) = highlighter.highlight_line(&source, self.syntaxes) else {
            append(job, line, self.format(self.fallback));
            return;
        };
        for (style, text) in runs {
            let text = text.strip_suffix('\n').unwrap_or(text);
            append(job, text, self.format(syntect_color(style.foreground)));
        }
    }
}

fn source_fence_highlighter(language: Option<&str>, palette: &Palette) -> FenceHighlighter {
    FenceHighlighter::new(
        language,
        palette,
        FontId::new(SOURCE_CODE_SIZE, FontFamily::Monospace),
        BODY_SIZE * BODY_LINE_HEIGHT,
        Color32::TRANSPARENT,
    )
}

fn block_fence_highlighter(
    language: Option<&str>,
    palette: &Palette,
    sizes: LayoutSizes,
) -> FenceHighlighter {
    FenceHighlighter::new(
        language,
        palette,
        FontId::new(sizes.code, FontFamily::Monospace),
        sizes.code * crate::doc_style::CODE_LINE_HEIGHT,
        palette.code_bg,
    )
}

pub fn code_preview_layout_job(
    code: &str,
    language: Option<&str>,
    palette: &Palette,
    sizes: LayoutSizes,
) -> LayoutJob {
    let mut job = LayoutJob {
        keep_trailing_whitespace: true,
        ..Default::default()
    };
    let mut highlighter = block_fence_highlighter(language, palette, sizes);
    let fallback = highlighter.format(palette.code);
    if code.is_empty() {
        append(&mut job, "\u{200b}", fallback);
        return job;
    }
    for (index, line) in code.lines().enumerate() {
        if index > 0 {
            append(&mut job, "\n", fallback.clone());
        }
        highlighter.push_line(&mut job, line);
    }
    job
}

fn fence_language(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let rest = trimmed
        .strip_prefix("```")
        .or_else(|| trimmed.strip_prefix("~~~"))?;
    let language = rest
        .trim()
        .split(|ch: char| ch.is_whitespace() || ch == ',')
        .next()?;
    (!language.is_empty()).then_some(language)
}

#[derive(Clone, Copy)]
pub struct LayoutSizes {
    body: f32,
    code: f32,
    inline_code: f32,
    headings: [f32; 6],
}

impl LayoutSizes {
    pub fn editor() -> Self {
        Self {
            body: BODY_SIZE,
            code: CODE_SIZE,
            inline_code: crate::doc_style::BODY_PX * crate::doc_style::INLINE_CODE_SCALE,
            headings: crate::doc_style::HEADING_PX,
        }
    }

    pub fn commonmark(ui: &egui::Ui) -> Self {
        let body = ui
            .style()
            .text_styles
            .get(&egui::TextStyle::Body)
            .map_or(BODY_SIZE, |font| font.size);
        let code = ui
            .style()
            .text_styles
            .get(&egui::TextStyle::Monospace)
            .map_or(CODE_SIZE, |font| font.size);
        Self {
            body,
            code,
            inline_code: crate::doc_style::BODY_PX * crate::doc_style::INLINE_CODE_SCALE,
            headings: crate::doc_style::HEADING_PX,
        }
    }

    pub fn heading(self, level: u8) -> f32 {
        let index = usize::from(level.saturating_sub(1)).min(self.headings.len() - 1);
        self.headings[index]
    }
}

#[derive(Debug, Default)]
pub struct EditorOutput {
    pub changed: bool,
    pub cursor: Option<(usize, usize)>,
    pub warning: Option<WarningHit>,
    pub open_find: bool,
    pub copy_to_word: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ContextMenuOutput {
    pub open_find: bool,
    pub copy_to_word: Option<String>,
    pub selection: Option<CCursorRange>,
}

#[derive(Clone, Debug)]
pub struct WarningHit {
    pub issue: Issue,
    pub rect: egui::Rect,
}

#[derive(Clone, Copy)]
pub struct SearchHighlights<'a> {
    pub ranges: &'a [Range<usize>],
    pub active: Option<usize>,
}

#[derive(Clone, Copy)]
pub struct CursorHint {
    pub byte_offset: usize,
}

#[derive(Clone, Copy)]
struct InlineContext {
    hide_all: bool,
    cursor: Option<usize>,
    start_offset: usize,
    sizes: LayoutSizes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnterAction {
    Newline,
    SplitBlock,
    ContinueList,
    ExitFence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineFormat {
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
    Math,
    Superscript,
    Subscript,
}

#[derive(Clone, Debug)]
pub struct InlineFormatResult {
    pub text: String,
    pub selection: Range<usize>,
}

impl InlineFormat {
    fn markers(self, selected: &str) -> (String, String) {
        match self {
            Self::Bold => ("**".to_owned(), "**".to_owned()),
            Self::Italic => ("*".to_owned(), "*".to_owned()),
            Self::Underline => ("<u>".to_owned(), "</u>".to_owned()),
            Self::Strike => ("~~".to_owned(), "~~".to_owned()),
            Self::Math => ("$".to_owned(), "$".to_owned()),
            Self::Superscript => ("<sup>".to_owned(), "</sup>".to_owned()),
            Self::Subscript => ("<sub>".to_owned(), "</sub>".to_owned()),
            Self::Code => {
                let mut longest = 0;
                let mut current = 0;
                for ch in selected.chars() {
                    if ch == '`' {
                        current += 1;
                        longest = longest.max(current);
                    } else {
                        current = 0;
                    }
                }
                let marker = "`".repeat(longest + 1);
                if selected.starts_with('`')
                    || selected.starts_with(' ')
                    || selected.ends_with('`')
                    || selected.ends_with(' ')
                {
                    (format!("{marker} "), format!(" {marker}"))
                } else {
                    (marker.clone(), marker)
                }
            }
        }
    }
}

pub fn toggle_inline_format(
    text: &str,
    range: Range<usize>,
    format: InlineFormat,
) -> Option<InlineFormatResult> {
    let start = range.start.min(text.len());
    let end = range.end.min(text.len());
    if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
        return None;
    }
    let before = &text[..start];
    let selected = &text[start..end];
    let after = &text[end..];
    let (open, close) = format.markers(selected);

    let (remove_outside, remove_inside) = match format {
        InlineFormat::Italic => {
            let before = star_run_before(before);
            let after = star_run_after(after);
            let lead = star_run_after(selected);
            let trail = star_run_before(selected);
            (
                before % 2 == 1 && after % 2 == 1 && before > 0,
                lead % 2 == 1 && trail % 2 == 1 && lead > 0,
            )
        }
        InlineFormat::Bold => {
            let before = star_run_before(before);
            let after = star_run_after(after);
            (
                before >= 2 && after >= 2,
                star_run_after(selected) >= 2 && star_run_before(selected) >= 2,
            )
        }
        _ => (
            before.ends_with(&open) && after.starts_with(&close),
            selected.starts_with(&open)
                && selected.ends_with(&close)
                && selected.len() >= open.len() + close.len(),
        ),
    };

    if remove_outside {
        let mut new = String::with_capacity(text.len() - open.len() - close.len());
        new.push_str(&before[..before.len() - open.len()]);
        new.push_str(selected);
        new.push_str(&after[close.len()..]);
        return Some(InlineFormatResult {
            text: new,
            selection: start - open.len()..end - open.len(),
        });
    }
    if remove_inside {
        let mut new = String::with_capacity(text.len() - open.len() - close.len());
        new.push_str(before);
        new.push_str(&selected[open.len()..selected.len() - close.len()]);
        new.push_str(after);
        return Some(InlineFormatResult {
            text: new,
            selection: start..end - open.len() - close.len(),
        });
    }

    let mut new = String::with_capacity(text.len() + open.len() + close.len());
    new.push_str(before);
    new.push_str(&open);
    new.push_str(selected);
    new.push_str(&close);
    new.push_str(after);
    Some(InlineFormatResult {
        text: new,
        selection: start + open.len()..end + open.len(),
    })
}

fn star_run_before(text: &str) -> usize {
    text.chars().rev().take_while(|ch| *ch == '*').count()
}

fn star_run_after(text: &str) -> usize {
    text.chars().take_while(|ch| *ch == '*').count()
}

#[derive(Clone)]
pub struct BlockEditOptions {
    pub focus: bool,
    pub cursor_byte: usize,
    pub enter: EnterAction,
    pub replace: Option<BlockReplace>,
    pub show_context_menu: bool,
}

#[derive(Clone)]
pub struct BlockReplace {
    pub text: String,
    pub cursor_byte: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockNav {
    Split(usize),
    MergePrevious,
    MergeNext,
    FocusPrevious { column: Option<usize> },
    FocusNext { column: Option<usize> },
    ExitList { line_start: usize, line_end: usize },
}

pub struct BlockEditorOutput {
    pub response: egui::Response,
    pub cursor_byte: usize,
    pub selection: Option<Range<usize>>,
    pub nav: Option<BlockNav>,
    pub galley: std::sync::Arc<egui::Galley>,
    pub galley_pos: egui::Pos2,
    pub warning: Option<WarningHit>,
    pub context: ContextMenuOutput,
}

fn text_edit_context_menu(
    ui: &mut egui::Ui,
    response: &egui::Response,
    id: egui::Id,
    text: &str,
    force_open: bool,
) -> ContextMenuOutput {
    let mut output = ContextMenuOutput::default();
    if force_open || response.secondary_clicked() {
        ui.memory_mut(|memory| memory.request_focus(id));
    }

    let state = egui::text_edit::TextEditState::load(ui.ctx(), id);
    let range = state.as_ref().and_then(|state| state.cursor.char_range());
    let has_selection = range.is_some_and(|range| !range.is_empty());
    let can_select_all = !text.is_empty();

    let open = if force_open || response.secondary_clicked() {
        Some(egui::SetOpenCommand::Bool(true))
    } else if response.clicked() {
        Some(egui::SetOpenCommand::Bool(false))
    } else {
        None
    };

    let ctx = ui.ctx().clone();
    let shortcut = |modifiers: Modifiers, key: Key| {
        ctx.format_shortcut(&egui::KeyboardShortcut::new(modifiers, key))
    };
    let cut_shortcut = shortcut(Modifiers::COMMAND, Key::X);
    let copy_shortcut = shortcut(Modifiers::COMMAND, Key::C);
    let paste_shortcut = shortcut(Modifiers::COMMAND, Key::V);
    let select_all_shortcut = shortcut(Modifiers::COMMAND, Key::A);
    let copy_word_shortcut = shortcut(Modifiers::COMMAND | Modifiers::ALT, Key::C);
    let find_shortcut = shortcut(Modifiers::COMMAND, Key::F);

    egui::Popup::from_response(response)
        .kind(egui::PopupKind::Menu)
        .layout(egui::Layout::top_down_justified(egui::Align::Min))
        .style(egui::containers::menu::menu_style)
        .at_pointer_fixed()
        .open_memory(open)
        .show(|ui| {
            ui.set_min_width(196.0);

            if ui
                .add_enabled(
                    has_selection,
                    egui::Button::new(crate::tr!("剪切", "Cut")).shortcut_text(cut_shortcut),
                )
                .clicked()
            {
                ui.memory_mut(|memory| memory.request_focus(id));
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestCut);
                ui.close();
            }
            if ui
                .add_enabled(
                    has_selection,
                    egui::Button::new(crate::tr!("复制", "Copy")).shortcut_text(copy_shortcut),
                )
                .clicked()
            {
                if let Some(range) = range.filter(|range| !range.is_empty()) {
                    ctx.copy_text(range.slice_str(text).to_owned());
                }
                ui.close();
            }
            if ui
                .add(egui::Button::new(crate::tr!("粘贴", "Paste")).shortcut_text(paste_shortcut))
                .clicked()
            {
                ui.memory_mut(|memory| memory.request_focus(id));
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                ui.close();
            }

            ui.separator();

            if ui
                .add(
                    egui::Button::new(crate::tr!("复制到 Word", "Copy for Word"))
                        .shortcut_text(copy_word_shortcut),
                )
                .clicked()
            {
                output.copy_to_word = Some(markdown_for_word(text, range));
                ui.close();
            }

            ui.separator();

            if ui
                .add_enabled(
                    can_select_all,
                    egui::Button::new(crate::tr!("全选", "Select All"))
                        .shortcut_text(select_all_shortcut),
                )
                .clicked()
            {
                let char_count = text.chars().count();
                let selection = CCursorRange::two(CCursor::new(0), CCursor::new(char_count));
                if let Some(mut state) = egui::text_edit::TextEditState::load(&ctx, id) {
                    state.cursor.set_char_range(Some(selection));
                    state.store(&ctx, id);
                }
                output.selection = Some(selection);
                ui.memory_mut(|memory| memory.request_focus(id));
                ui.close();
            }

            ui.separator();

            if ui
                .add(
                    egui::Button::new(crate::tr!("查找与替换…", "Find and Replace…"))
                        .shortcut_text(find_shortcut),
                )
                .clicked()
            {
                output.open_find = true;
                ui.close();
            }
        });

    output
}

fn secondary_selection_backup(ui: &egui::Ui, id: egui::Id) -> Option<(CCursorRange, egui::Pos2)> {
    if !ui.input(|input| input.pointer.secondary_pressed()) {
        return None;
    }
    let range = egui::text_edit::TextEditState::load(ui.ctx(), id)?
        .cursor
        .char_range()?;
    if range.is_empty() {
        return None;
    }
    let pos = ui.input(|input| input.pointer.interact_pos())?;
    Some((range, pos))
}

fn restore_secondary_selection(
    ui: &egui::Ui,
    id: egui::Id,
    text: &str,
    galley: &egui::Galley,
    galley_pos: egui::Pos2,
    editor_rect: egui::Rect,
    backup: Option<(CCursorRange, egui::Pos2)>,
) -> Option<CCursorRange> {
    let (range, pos) = backup?;
    if !editor_rect.contains(pos) {
        return None;
    }
    let clicked_char = char_index_at_byte(text, byte_at_galley(galley, galley_pos, text, pos));
    let [min, max] = range.sorted_cursors();
    if clicked_char < min.index.0 || clicked_char > max.index.0 {
        return None;
    }
    let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
    state.cursor.set_char_range(Some(range));
    state.store(ui.ctx(), id);
    Some(range)
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    text: &mut String,
    palette: &Palette,
    doc_version: u64,
    focus: bool,
    highlights: Option<SearchHighlights<'_>>,
    emphasis_issues: &[Issue],
    scroll_to: Option<usize>,
) -> EditorOutput {
    let mut output = EditorOutput::default();

    egui::ScrollArea::vertical()
        .id_salt(("editor_scroll", doc_version))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(PAGE_TOP_PADDING);
            let available = ui.available_width();
            let content_width =
                TEXT_WIDTH.min((available - 120.0 - SOURCE_GUTTER_WIDTH).max(260.0));
            let side = ((available - content_width - SOURCE_GUTTER_WIDTH) * 0.5).max(32.0);
            let source_theme = SourceTheme::from_palette(palette);

            ui.horizontal_top(|ui| {
                ui.add_space(side);
                ui.add_space(SOURCE_GUTTER_WIDTH);
                ui.vertical(|ui| {
                    ui.set_width(content_width);
                    ui.visuals_mut().text_cursor.stroke = Stroke::new(1.6, source_theme.accent);

                    let mut layouter =
                        |ui: &egui::Ui, buffer: &dyn egui::TextBuffer, wrap_width: f32| {
                            let mut job = source_layout_job(buffer.as_str(), palette, highlights);
                            job.wrap.max_width = wrap_width;
                            ui.ctx().fonts_mut(|fonts| fonts.layout_job(job))
                        };

                    let editor_id = egui::Id::new(("markdown_editor", doc_version));
                    let secondary_backup = secondary_selection_backup(ui, editor_id);

                    let mut pending_selection = None;
                    if ui.memory(|memory| memory.has_focus(editor_id)) {
                        if let Some(mut state) =
                            egui::text_edit::TextEditState::load(ui.ctx(), editor_id)
                        {
                            if let Some(selection) = state.cursor.char_range() {
                                if let Some(command) = line_command_from_input(ui) {
                                    if let Some(edit) = line_edit(text, selection, command) {
                                        if edit.text == text.as_str() {
                                            state.cursor.set_char_range(Some(edit.selection));
                                            state.store(ui.ctx(), editor_id);
                                        } else {
                                            let char_count = text.chars().count();
                                            state.cursor.set_char_range(Some(CCursorRange::two(
                                                CCursor::new(0),
                                                CCursor::new(char_count),
                                            )));
                                            state.store(ui.ctx(), editor_id);
                                            ui.input_mut(|input| {
                                                input.events.push(egui::Event::Paste(edit.text));
                                            });
                                        }
                                        pending_selection = Some(edit.selection);
                                    }
                                }
                            }
                        }
                    }

                    let edit = egui::TextEdit::multiline(text)
                        .id(editor_id)
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin::ZERO)
                        .desired_width(content_width)
                        .desired_rows(30)
                        .cursor_at_end(false)
                        .lock_focus(true)
                        .hint_text(
                            egui::RichText::new(crate::tr!("开始书写…", "Start writing…"))
                                .color(palette.faint),
                        )
                        .layouter(&mut layouter)
                        .show(ui);
                    if let Some(selection) = pending_selection {
                        if let Some(mut state) =
                            egui::text_edit::TextEditState::load(ui.ctx(), editor_id)
                        {
                            state.cursor.set_char_range(Some(selection));
                            state.store(ui.ctx(), editor_id);
                        }
                        let cursor_rect = edit
                            .galley
                            .pos_from_cursor(selection.primary)
                            .translate(edit.galley_pos.to_vec2())
                            .expand2(egui::vec2(12.0, 18.0));
                        ui.scroll_to_rect(cursor_rect, Some(egui::Align::Center));
                    }
                    let restored = if pending_selection.is_some() {
                        None
                    } else {
                        restore_secondary_selection(
                            ui,
                            editor_id,
                            text,
                            &edit.galley,
                            edit.galley_pos,
                            edit.response.response.rect,
                            secondary_backup,
                        )
                    };

                    if focus {
                        edit.response.request_focus();
                    }
                    output.changed = edit.response.changed();
                    let final_range = pending_selection.or(restored).or(edit.cursor_range);
                    if let Some(range) = final_range {
                        let (line, column) = line_column(text, range.primary.index.0);
                        output.cursor = Some((line, column));
                    }
                    let active_char = final_range.map_or(0, |range| range.primary.index.0);
                    paint_source_editor_overlay(
                        ui,
                        text,
                        &edit.galley,
                        edit.galley_pos,
                        &source_theme,
                        active_char,
                        content_width,
                    );
                    output.warning = paint_emphasis_warnings(
                        ui,
                        &edit.galley,
                        edit.galley_pos,
                        text,
                        emphasis_issues,
                        palette.warning,
                    );

                    if let Some(char_index) = scroll_to {
                        let char_count = text.chars().count();
                        let cursor = egui::text::CCursor::new(char_index.min(char_count));
                        let cursor_rect = edit.galley.pos_from_cursor(cursor);
                        let screen_rect = cursor_rect
                            .translate(edit.galley_pos.to_vec2())
                            .expand2(egui::vec2(12.0, 18.0));
                        ui.scroll_to_rect(screen_rect, Some(egui::Align::Center));
                    }

                    let context = text_edit_context_menu(
                        ui,
                        &edit.response.response,
                        editor_id,
                        text.as_str(),
                        false,
                    );
                    output.open_find |= context.open_find;
                    output.copy_to_word = context.copy_to_word;
                    if let Some(selection) = context.selection {
                        let (line, column) = line_column(text, selection.primary.index.0);
                        output.cursor = Some((line, column));
                    }

                    ui.add_space(PAGE_BOTTOM_PADDING);
                });
            });
        });

    output
}

fn source_line_number_visible(line_number: usize, active_line: usize) -> bool {
    line_number == 1
        || line_number.is_multiple_of(SOURCE_LINE_NUMBER_STEP)
        || line_number == active_line
}

#[allow(clippy::too_many_arguments)]
fn paint_source_editor_overlay(
    ui: &egui::Ui,
    text: &str,
    galley: &egui::Galley,
    galley_pos: egui::Pos2,
    theme: &SourceTheme,
    active_char: usize,
    content_width: f32,
) {
    if galley.rows.is_empty() {
        return;
    }
    let mut starts = Vec::new();
    let mut chars = 0usize;
    for line in text.split('\n') {
        starts.push(chars);
        chars += line.chars().count() + 1;
    }
    let total = text.chars().count();
    let active_char = active_char.min(total);
    let active_line = starts
        .partition_point(|start| *start <= active_char)
        .saturating_sub(1)
        .min(starts.len() - 1);

    let start_char = starts[active_line];
    let end_char = starts.get(active_line + 1).copied().unwrap_or(total);
    let start_rect = galley.pos_from_cursor(CCursor::new(start_char));
    let end_rect = galley.pos_from_cursor(CCursor::new(end_char.saturating_sub(1).max(start_char)));
    let y0 = galley_pos.y + start_rect.top();
    let y1 = galley_pos.y + end_rect.bottom();
    if y1 > y0 {
        ui.painter().rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(galley_pos.x - 8.0, y0),
                egui::pos2(galley_pos.x + content_width, y1),
            ),
            0.0,
            theme.active_line,
        );
    }

    let font = FontId::new(10.5, FontFamily::Monospace);
    for (index, start) in starts.iter().enumerate() {
        let line_number = index + 1;
        if line_number != starts.len() && !source_line_number_visible(line_number, active_line + 1)
        {
            continue;
        }
        let pos = galley.pos_from_cursor(CCursor::new(*start));
        let y = galley_pos.y + pos.center().y;
        ui.painter().text(
            egui::pos2(galley_pos.x - 12.0, y),
            egui::Align2::RIGHT_CENTER,
            line_number.to_string(),
            font.clone(),
            theme.line_number,
        );
    }
}

pub fn show_block(
    ui: &mut egui::Ui,
    text: &mut String,
    palette: &Palette,
    id: egui::Id,
    options: BlockEditOptions,
) -> BlockEditorOutput {
    let BlockEditOptions {
        focus,
        cursor_byte: requested_cursor,
        enter,
        replace,
        show_context_menu,
    } = options;
    let mut cursor_byte = requested_cursor.min(text.len());
    let focused = ui.memory(|memory| memory.has_focus(id));
    let plain_modifiers = ui.input(|input| input.modifiers.is_none());
    let mut pre_cursor = None;
    let mut pre_collapsed = false;
    let mut pre_byte_cursor = None;
    let mut pending_event = None;
    let mut pending_selection = None;
    let mut nav = None;

    let replacing = replace.is_some();
    if let Some(replace) = replace {
        ui.memory_mut(|memory| memory.request_focus(id));
        let char_count = text.chars().count();
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(
            CCursor::new(0),
            CCursor::new(char_count),
        )));
        state.store(ui.ctx(), id);
        cursor_byte = char_boundary_at_or_before(&replace.text, replace.cursor_byte);
        let cursor_char = char_index_at_byte(&replace.text, cursor_byte);
        pending_selection = Some(CCursorRange::one(CCursor::new(cursor_char)));
        pending_event = Some(egui::Event::Paste(replace.text));
    }

    if focused && !replacing {
        let state = egui::text_edit::TextEditState::load(ui.ctx(), id);
        let range = state.and_then(|state| state.cursor.char_range());
        let collapsed = range.is_none_or(|range| range.primary == range.secondary);
        let char_cursor = range
            .map(|range| range.primary.index.0)
            .unwrap_or_else(|| char_index_at_byte(text, cursor_byte));
        let byte_cursor = byte_index_at_char(text, char_cursor);
        pre_cursor = range.map(|range| range.primary);
        pre_collapsed = collapsed;
        pre_byte_cursor = Some(byte_cursor);

        if let Some(selection) = range {
            if let Some(command) = line_command_from_input(ui) {
                if let Some(edit) = line_edit(text, selection, command) {
                    if edit.text == text.as_str() {
                        let mut state =
                            egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                        state.cursor.set_char_range(Some(edit.selection));
                        state.store(ui.ctx(), id);
                        cursor_byte =
                            byte_index_at_char(&edit.text, edit.selection.primary.index.0);
                        pending_selection = Some(edit.selection);
                    } else {
                        let primary = edit.selection.primary.index.0;
                        cursor_byte = byte_index_at_char(&edit.text, primary);
                        let char_count = text.chars().count();
                        let mut state =
                            egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                        state.cursor.set_char_range(Some(CCursorRange::two(
                            CCursor::new(0),
                            CCursor::new(char_count),
                        )));
                        state.store(ui.ctx(), id);
                        pending_event = Some(egui::Event::Paste(edit.text));
                        pending_selection = Some(edit.selection);
                    }
                }
            }
        }

        if collapsed && plain_modifiers {
            match enter {
                EnterAction::SplitBlock => {
                    if byte_cursor <= text.len()
                        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter))
                    {
                        nav = Some(BlockNav::Split(byte_cursor));
                    }
                }
                EnterAction::ContinueList => {
                    if ui.input(|input| input.key_pressed(Key::Enter)) {
                        if let Some(action) = list_enter_action(text, byte_cursor) {
                            if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter))
                            {
                                match action {
                                    ListEnter::Continue { insert_at, snippet } => {
                                        cursor_byte = insert_at + snippet.len();
                                        ui.input_mut(|input| {
                                            input.events.push(egui::Event::Text(snippet))
                                        });
                                    }
                                    ListEnter::Exit {
                                        line_start,
                                        line_end,
                                    } => {
                                        nav = Some(BlockNav::ExitList {
                                            line_start,
                                            line_end,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
                EnterAction::Newline => {}
                EnterAction::ExitFence => {
                    if closing_fence_enter(text, byte_cursor)
                        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter))
                    {
                        nav = Some(BlockNav::Split(byte_cursor));
                    }
                }
            }
        }
        if nav.is_none()
            && collapsed
            && plain_modifiers
            && byte_cursor == 0
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Backspace))
        {
            nav = Some(BlockNav::MergePrevious);
        }

        if nav.is_none()
            && collapsed
            && plain_modifiers
            && byte_cursor == text.len()
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Delete))
        {
            nav = Some(BlockNav::MergeNext);
        }

        if nav.is_none()
            && collapsed
            && plain_modifiers
            && enter == EnterAction::ContinueList
            && ui.input(|input| input.key_pressed(Key::Backspace))
        {
            if let Some(item) = list_item_at(text, byte_cursor) {
                if byte_cursor == item.content_start {
                    let empty = text[item.content_start..item.line_end].trim().is_empty();
                    if empty {
                        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Backspace))
                        {
                            nav = Some(BlockNav::ExitList {
                                line_start: item.line_start,
                                line_end: item.line_end,
                            });
                        }
                    } else if ui
                        .input_mut(|input| input.consume_key(Modifiers::NONE, Key::Backspace))
                    {
                        let (remove_start, remove_end, new_char, new_byte) = if item.indent_len > 0
                        {
                            let leading = &text[item.line_start..];
                            let remove_bytes = if leading.starts_with('\t') {
                                1
                            } else {
                                leading
                                    .bytes()
                                    .take_while(|byte| *byte == b' ')
                                    .take(2)
                                    .count()
                            };
                            (
                                item.line_start,
                                item.line_start + remove_bytes,
                                char_cursor - remove_bytes,
                                byte_cursor - remove_bytes,
                            )
                        } else {
                            (
                                item.line_start,
                                item.content_start,
                                char_index_at_byte(text, item.line_start),
                                item.line_start,
                            )
                        };
                        let mut state =
                            egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                        state.cursor.set_char_range(Some(CCursorRange::two(
                            CCursor::new(char_index_at_byte(text, remove_start)),
                            CCursor::new(char_index_at_byte(text, remove_end)),
                        )));
                        state.store(ui.ctx(), id);
                        pending_event = Some(egui::Event::Key {
                            key: Key::Backspace,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: Modifiers::NONE,
                        });
                        pending_selection = Some(CCursorRange::one(CCursor::new(new_char)));
                        cursor_byte = new_byte;
                    }
                }
            }
        }

        if enter == EnterAction::ContinueList {
            let allowed = ui.input(|input| {
                !input.modifiers.alt
                    && !input.modifiers.ctrl
                    && !input.modifiers.command
                    && !input.modifiers.mac_cmd
            });
            let tab_pressed = ui.input(|input| input.key_pressed(Key::Tab));
            let shift = ui.input(|input| input.modifiers.shift);
            if allowed
                && tab_pressed
                && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Tab))
            {
                let selection = range.unwrap_or(CCursorRange::one(CCursor::new(char_cursor)));
                if let Some(action) = line_indent_action(text, selection, shift) {
                    let mut state =
                        egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                    state.cursor.set_char_range(Some(CCursorRange::two(
                        CCursor::new(action.select_start),
                        CCursor::new(action.select_end),
                    )));
                    state.store(ui.ctx(), id);
                    if collapsed {
                        let line_start = byte_index_at_char(text, action.select_start);
                        let line_end = text[line_start..]
                            .find('\n')
                            .map(|offset| line_start + offset)
                            .unwrap_or(text.len());
                        let line = &text[line_start..line_end];
                        let (new_char, new_byte) = if shift {
                            let remove_bytes = leading_removable(line);
                            if char_cursor >= action.select_start + remove_bytes {
                                (char_cursor - remove_bytes, byte_cursor - remove_bytes)
                            } else {
                                (action.select_start, line_start)
                            }
                        } else {
                            (char_cursor + 2, byte_cursor + 2)
                        };
                        pending_selection = Some(CCursorRange::one(CCursor::new(new_char)));
                        cursor_byte = new_byte;
                    } else {
                        let post_end = action.select_start + action.replacement.chars().count();
                        pending_selection = Some(CCursorRange::two(
                            CCursor::new(action.select_start),
                            CCursor::new(post_end),
                        ));
                        cursor_byte = action.new_cursor_byte;
                    }
                    pending_event = Some(egui::Event::Paste(action.replacement));
                }
            }
        }
    }

    if focus && pending_selection.is_none() {
        let char_index = char_index_at_byte(text, cursor_byte);
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(char_index))));
        state.store(ui.ctx(), id);
    }
    if let Some(event) = pending_event {
        ui.input_mut(|input| input.events.push(event));
    }

    let mut layouter = |ui: &egui::Ui, buffer: &dyn egui::TextBuffer, wrap_width: f32| {
        let mut sizes = LayoutSizes::editor();
        if let Some(font) = ui.style().text_styles.get(&egui::TextStyle::Monospace) {
            sizes.code = font.size;
        }
        let mut job = build_layout_job(
            buffer.as_str(),
            palette,
            None,
            Some(CursorHint {
                byte_offset: cursor_byte,
            }),
            false,
            LayoutMode::Block,
            sizes,
        );
        job.wrap.max_width = wrap_width;
        ui.ctx().fonts_mut(|fonts| fonts.layout_job(job))
    };

    let secondary_backup = secondary_selection_backup(ui, id);
    let mut output = egui::TextEdit::multiline(text)
        .id(id)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .desired_width(ui.available_width())
        .desired_rows(1)
        .cursor_at_end(false)
        .lock_focus(true)
        .layouter(&mut layouter)
        .show(ui);

    if pending_selection.is_none() {
        if let Some(range) = restore_secondary_selection(
            ui,
            id,
            text,
            &output.galley,
            output.galley_pos,
            output.response.rect,
            secondary_backup,
        ) {
            output.cursor_range = Some(range);
        }
    }

    if focus {
        output.response.request_focus();
    }

    if let Some(selection) = pending_selection {
        output.state.cursor.set_char_range(Some(selection));
        output.state.store(ui.ctx(), id);
        output.cursor_range = Some(selection);
    }

    if nav.is_none() && focused && plain_modifiers && pre_collapsed && pending_selection.is_none() {
        if let Some(range) = output.cursor_range {
            let pre_cursor = pre_cursor.unwrap_or(range.primary);
            let pre_byte =
                pre_byte_cursor.unwrap_or_else(|| byte_index_at_char(text, pre_cursor.index.0));
            nav = arrow_nav(ui, text, &output.galley, pre_cursor, pre_byte);
        }
    }

    let context = text_edit_context_menu(
        ui,
        &output.response.response,
        id,
        text.as_str(),
        show_context_menu,
    );
    let cursor_byte = context
        .selection
        .or(output.cursor_range)
        .map(|range| byte_index_at_char(text, range.primary.index.0))
        .unwrap_or(cursor_byte);
    let selection = output.cursor_range.and_then(|range| {
        if range.primary == range.secondary {
            return None;
        }
        let (start, end) = if range.primary.index.0 <= range.secondary.index.0 {
            (range.primary.index.0, range.secondary.index.0)
        } else {
            (range.secondary.index.0, range.primary.index.0)
        };
        Some(byte_index_at_char(text, start)..byte_index_at_char(text, end))
    });
    let warning = {
        let issues = emphasis::scan(text);
        paint_emphasis_warnings(
            ui,
            &output.galley,
            output.galley_pos,
            text,
            &issues,
            palette.warning,
        )
    };

    BlockEditorOutput {
        response: output.response.response,
        cursor_byte,
        selection,
        nav,
        galley: output.galley,
        galley_pos: output.galley_pos,
        warning,
        context,
    }
}

fn paint_emphasis_warnings(
    ui: &mut egui::Ui,
    galley: &egui::Galley,
    galley_pos: egui::Pos2,
    text: &str,
    issues: &[Issue],
    color: egui::Color32,
) -> Option<WarningHit> {
    let painter = ui.painter().with_clip_rect(ui.clip_rect());
    let mut clicked = None;

    for issue in issues {
        let start_char = char_index_at_byte(text, issue.range.start);
        let end_char = char_index_at_byte(text, issue.range.end);
        let mut hit_rect: Option<egui::Rect> = None;
        let mut row_start = 0usize;

        for row in &galley.rows {
            let row_chars = row.char_count_excluding_newline().0;
            let row_end = row_start + row_chars;
            let start = start_char.max(row_start);
            let end = end_char.min(row_end);
            if start < end {
                let x0 = if start == row_start {
                    row.rect().left()
                } else {
                    galley.pos_from_cursor(CCursor::new(start)).left()
                };
                let x1 = if end == row_end {
                    row.rect().right()
                } else {
                    galley.pos_from_cursor(CCursor::new(end)).left()
                };
                if x1 > x0 + 1.0 {
                    paint_wavy_line(
                        &painter,
                        galley_pos.x + x0,
                        galley_pos.x + x1,
                        galley_pos.y + row.rect().bottom() - 2.0,
                        color,
                    );
                    let row_rect = egui::Rect::from_min_max(
                        egui::pos2(galley_pos.x + x0, galley_pos.y + row.rect().top()),
                        egui::pos2(galley_pos.x + x1, galley_pos.y + row.rect().bottom()),
                    );
                    hit_rect = Some(hit_rect.map_or(row_rect, |rect| rect.union(row_rect)));
                }
            }
            row_start += row.char_count_including_newline().0;
        }

        if let Some(rect) = hit_rect {
            let response = ui.interact(
                rect,
                egui::Id::new((
                    "stilus_emphasis_warning",
                    issue.range.start,
                    issue.range.end,
                )),
                egui::Sense::click(),
            );
            let response = crate::ui::hover_tip(
                response.on_hover_cursor(egui::CursorIcon::PointingHand),
                crate::tr!(
                    "中文标点导致强调标记失效，点击查看修复",
                    "CJK punctuation prevents emphasis markers; click to fix"
                ),
            );
            if response.clicked() {
                clicked = Some(WarningHit {
                    issue: issue.clone(),
                    rect,
                });
            }
        }
    }

    clicked
}

fn paint_wavy_line(painter: &egui::Painter, x0: f32, x1: f32, y: f32, color: egui::Color32) {
    let mut points = Vec::new();
    let mut x = x0;
    let mut up = true;
    while x < x1 {
        points.push(egui::pos2(x, y + if up { -1.25 } else { 1.25 }));
        x += 4.0;
        up = !up;
    }
    if points.len() >= 2 {
        painter.add(egui::Shape::line(points, egui::Stroke::new(1.25, color)));
    }
}

fn arrow_nav(
    ui: &egui::Ui,
    text: &str,
    galley: &egui::Galley,
    pre_cursor: CCursor,
    pre_byte: usize,
) -> Option<BlockNav> {
    let (left, right, up, down) = ui.input(|input| {
        (
            input.key_pressed(Key::ArrowLeft),
            input.key_pressed(Key::ArrowRight),
            input.key_pressed(Key::ArrowUp),
            input.key_pressed(Key::ArrowDown),
        )
    });

    if left && pre_byte == 0 {
        return Some(BlockNav::FocusPrevious { column: None });
    }
    if right && pre_byte == text.len() {
        return Some(BlockNav::FocusNext { column: None });
    }

    let row = cursor_visual_row(galley, pre_cursor.index.0, pre_cursor.prefer_next_row);
    let row_count = galley.rows.len();
    if row_count == 0 {
        return None;
    }
    if up && row == 0 {
        return Some(BlockNav::FocusPrevious {
            column: Some(source_column(text, pre_byte)),
        });
    }
    if down && row + 1 >= row_count {
        return Some(BlockNav::FocusNext {
            column: Some(source_column(text, pre_byte)),
        });
    }
    None
}

struct LineIndentAction {
    select_start: usize,
    select_end: usize,
    replacement: String,
    new_cursor_byte: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListDragItem {
    pub line_start: usize,
    pub indent: usize,
    pub subtree_end: usize,
}

pub fn list_drag_items(text: &str) -> Vec<ListDragItem> {
    let lines = line_records(text);
    let mut items = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if !line.list {
            continue;
        }
        let subtree_end = subtree_end_line(&lines, text, index);
        items.push(ListDragItem {
            line_start: line.start,
            indent: line.indent,
            subtree_end: lines[subtree_end].end,
        });
    }
    items
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListInsertSlot {
    BeforeLine,
    AsFirstChild,
    AfterSubtree,
}

pub fn move_list_item(
    text: &str,
    dragged_line_start: usize,
    target_line_start: usize,
    slot: ListInsertSlot,
    target_indent: usize,
) -> Option<(String, usize)> {
    let lines = line_records(text);
    let dragged_index = lines
        .iter()
        .position(|line| line.start == dragged_line_start && line.list)?;
    let target_index = lines
        .iter()
        .position(|line| line.start == target_line_start && line.list)?;
    let dragged_end = subtree_end_line(&lines, text, dragged_index);
    if target_index >= dragged_index && target_index <= dragged_end {
        return None;
    }
    if slot == ListInsertSlot::AsFirstChild {
        let mut next = target_index + 1;
        while next < lines.len() && text[lines[next].start..lines[next].end].trim().is_empty() {
            next += 1;
        }
        if next < lines.len() && lines[next].indent > target_indent {
            return None;
        }
    }

    let insertion = match slot {
        ListInsertSlot::BeforeLine => target_index,
        ListInsertSlot::AsFirstChild => target_index + 1,
        ListInsertSlot::AfterSubtree => subtree_end_line(&lines, text, target_index) + 1,
    };
    let original_indent = lines[dragged_index].indent;

    let mut remaining: Vec<&str> = text.split('\n').collect();
    let dragged: Vec<&str> = remaining.drain(dragged_index..=dragged_end).collect();
    let new_insert = if insertion > dragged_end {
        insertion - dragged.len()
    } else {
        insertion
    };
    if new_insert == dragged_index && target_indent == original_indent {
        return None;
    }

    let moved: Vec<String> = dragged
        .iter()
        .map(|line| adjust_line_indent(line, original_indent, target_indent))
        .collect();
    remaining.splice(new_insert..new_insert, moved.iter().map(String::as_str));

    let moved_line = remaining[new_insert];
    let actual_indent = moved_line.len() - moved_line.trim_start_matches([' ', '\t']).len();
    let marker_len = list_marker_prefix(&moved_line[actual_indent..])
        .map(|(marker_len, _)| marker_len)
        .unwrap_or(0);
    let mut cursor_byte = 0;
    for line in &remaining[..new_insert] {
        cursor_byte += line.len() + 1;
    }
    cursor_byte += actual_indent + marker_len;
    Some((remaining.join("\n"), cursor_byte))
}

fn subtree_end_line(lines: &[TextLine], text: &str, index: usize) -> usize {
    let indent = lines[index].indent;
    let mut end = index;
    let mut next = index + 1;
    while next < lines.len() {
        let content = &text[lines[next].start..lines[next].end];
        if content.trim().is_empty() {
            next += 1;
            continue;
        }
        if lines[next].indent > indent {
            end = next;
            next += 1;
        } else {
            break;
        }
    }
    end
}

pub fn reindent_list_item(
    text: &str,
    line_start: usize,
    target_indent: usize,
) -> Option<(String, usize)> {
    let lines = line_records(text);
    let index = lines
        .iter()
        .position(|line| line.start == line_start && line.list)?;
    let original_indent = lines[index].indent;
    if target_indent == original_indent {
        return None;
    }

    let mut subtree_end = index;
    let mut next = index + 1;
    while next < lines.len() {
        let content = &text[lines[next].start..lines[next].end];
        if content.trim().is_empty() {
            next += 1;
            continue;
        }
        if lines[next].indent > original_indent {
            subtree_end = next;
            next += 1;
        } else {
            break;
        }
    }

    let item_line = &text[lines[index].start..lines[index].end];
    let marker_len = list_marker_prefix(&item_line[lines[index].indent..])
        .map(|(marker_len, _)| marker_len)
        .unwrap_or(0);

    let mut result = String::with_capacity(text.len() + 4);
    let mut new_item_line_start = 0;
    for (line_index, segment) in text.split_inclusive('\n').enumerate() {
        if line_index == index {
            new_item_line_start = result.len();
        }
        let (content, newline) = match segment.strip_suffix('\n') {
            Some(content) => (content, "\n"),
            None => (segment, ""),
        };
        if line_index >= index && line_index <= subtree_end {
            result.push_str(&adjust_line_indent(content, original_indent, target_indent));
        } else {
            result.push_str(content);
        }
        result.push_str(newline);
    }
    let new_line_end = result[new_item_line_start..]
        .find('\n')
        .map(|offset| new_item_line_start + offset)
        .unwrap_or(result.len());
    let new_line = &result[new_item_line_start..new_line_end];
    let actual_indent = new_line.len() - new_line.trim_start_matches([' ', '\t']).len();
    let cursor_byte = new_item_line_start + actual_indent + marker_len;
    Some((result, cursor_byte))
}

fn adjust_line_indent(content: &str, original_indent: usize, target_indent: usize) -> String {
    if target_indent > original_indent {
        let mut result = String::with_capacity(content.len() + target_indent - original_indent);
        result.push_str(&" ".repeat(target_indent - original_indent));
        result.push_str(content);
        result
    } else {
        let remove = original_indent - target_indent;
        let mut cut = 0;
        for (index, (byte, ch)) in content.char_indices().enumerate() {
            if index >= remove || !matches!(ch, ' ' | '\t') {
                break;
            }
            cut = byte + ch.len_utf8();
        }
        content[cut..].to_owned()
    }
}

struct TextLine {
    start: usize,
    end: usize,
    indent: usize,
    list: bool,
}

fn line_records(text: &str) -> Vec<TextLine> {
    let mut lines = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        let end = start + line.len();
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        let list = list_marker_prefix(&line[indent..]).is_some();
        lines.push(TextLine {
            start,
            end,
            indent,
            list,
        });
        start = end + 1;
    }
    lines
}

fn line_indent_action(text: &str, range: CCursorRange, outdent: bool) -> Option<LineIndentAction> {
    let sorted = range.as_sorted_char_range();
    let start_char = sorted.start.0;
    let end_char = sorted.end.0;
    let start_byte = byte_index_at_char(text, start_char);
    let end_byte = byte_index_at_char(text, end_char);
    let effective_end = if end_char > start_char
        && end_byte > 0
        && text.as_bytes().get(end_byte - 1) == Some(&b'\n')
    {
        end_byte - 1
    } else {
        end_byte
    };

    let lines = line_records(text);
    let first = lines.iter().rposition(|line| line.start <= start_byte)?;
    let initial_last = lines.iter().rposition(|line| line.start <= effective_end)?;
    if first > initial_last {
        return None;
    }

    let mut last = initial_last;
    for index in first..=initial_last {
        if !lines[index].list || (outdent && lines[index].indent == 0) {
            continue;
        }
        let parent_indent = lines[index].indent;
        let mut next = index + 1;
        let mut subtree_end = index;
        while next < lines.len() {
            let content = &text[lines[next].start..lines[next].end];
            if content.trim().is_empty() {
                next += 1;
                continue;
            }
            if lines[next].indent > parent_indent {
                subtree_end = next;
                next += 1;
            } else {
                break;
            }
        }
        last = last.max(subtree_end);
    }

    let line_start = lines[first].start;
    let line_end = lines[last].end;
    if line_start >= line_end {
        return None;
    }
    let selected = &text[line_start..line_end];
    let replacement = if outdent {
        outdent_lines(selected)
    } else {
        indent_lines(selected)
    };
    if replacement == selected {
        return None;
    }
    Some(LineIndentAction {
        select_start: char_index_at_byte(text, line_start),
        select_end: char_index_at_byte(text, line_end),
        new_cursor_byte: line_start + replacement.len(),
        replacement,
    })
}

fn indent_lines(text: &str) -> String {
    let mut result = String::with_capacity(text.len() + 4);
    for line in text.split_inclusive('\n') {
        result.push_str("  ");
        result.push_str(line);
    }
    result
}

fn leading_removable(line: &str) -> usize {
    if line.starts_with('\t') {
        1
    } else {
        line.bytes()
            .take_while(|byte| *byte == b' ')
            .take(2)
            .count()
    }
}

fn outdent_lines(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if let Some(rest) = line.strip_prefix('\t') {
            result.push_str(rest);
        } else if let Some(rest) = line.strip_prefix("  ") {
            result.push_str(rest);
        } else if let Some(rest) = line.strip_prefix(' ') {
            result.push_str(rest);
        } else {
            result.push_str(line);
        }
    }
    result
}

fn source_column(text: &str, byte: usize) -> usize {
    let cursor = char_boundary_at_or_before(text, byte);
    let line_start = text[..cursor]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    text[line_start..cursor].chars().count()
}

fn cursor_visual_row(galley: &egui::Galley, char_index: usize, prefer_next_row: bool) -> usize {
    let mut row_index = 0;
    let mut row_start = 0;
    for (index, row) in galley.rows.iter().enumerate() {
        let row_end = row_start + row.char_count_excluding_newline().0;
        if char_index < row_end {
            return index;
        }
        if char_index == row_end {
            if prefer_next_row && index + 1 < galley.rows.len() {
                row_start += row.char_count_including_newline().0;
                row_index = index + 1;
                continue;
            }
            return index;
        }
        row_start += row.char_count_including_newline().0;
        row_index = index;
    }
    row_index
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ListEnter {
    Continue { insert_at: usize, snippet: String },
    Exit { line_start: usize, line_end: usize },
}

struct ListItem {
    line_start: usize,
    line_end: usize,
    indent_len: usize,
    content_start: usize,
    new_marker: String,
}

fn list_item_at(text: &str, cursor_byte: usize) -> Option<ListItem> {
    let cursor = char_boundary_at_or_before(text, cursor_byte.min(text.len()));
    let line_start = text[..cursor]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let line_end = text[cursor..]
        .find('\n')
        .map(|offset| cursor + offset)
        .unwrap_or(text.len());
    let line = &text[line_start..line_end];
    let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
    let indent = &line[..indent_len];
    let (marker_len, new_marker) = list_marker_prefix(&line[indent_len..])?;

    Some(ListItem {
        line_start,
        line_end,
        indent_len,
        content_start: line_start + indent_len + marker_len,
        new_marker: format!("{indent}{new_marker}"),
    })
}

fn list_marker_prefix(item: &str) -> Option<(usize, String)> {
    let (mut marker_len, mut new_marker) = if item.starts_with("- ") {
        (2, "- ".to_owned())
    } else if item.starts_with("* ") {
        (2, "* ".to_owned())
    } else if item.starts_with("+ ") {
        (2, "+ ".to_owned())
    } else {
        let digits_len = item
            .bytes()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if digits_len == 0 {
            return None;
        }
        let after_digits = &item[digits_len..];
        let delimiter = after_digits.chars().next()?;
        if !matches!(delimiter, '.' | ')') || !after_digits[1..].starts_with(' ') {
            return None;
        }
        let number = item[..digits_len].parse::<u64>().ok()?;
        (
            digits_len + 2,
            format!("{}{delimiter} ", number.checked_add(1)?),
        )
    };

    let after_marker = &item[marker_len..];
    if after_marker.starts_with("[ ] ")
        || after_marker.starts_with("[x] ")
        || after_marker.starts_with("[X] ")
    {
        marker_len += 4;
        new_marker.push_str("[ ] ");
    }
    Some((marker_len, new_marker))
}

fn list_enter_action(text: &str, cursor_byte: usize) -> Option<ListEnter> {
    let cursor = char_boundary_at_or_before(text, cursor_byte.min(text.len()));
    let item = list_item_at(text, cursor)?;
    if cursor < item.content_start {
        return None;
    }
    if text[item.content_start..item.line_end].trim().is_empty() {
        return Some(ListEnter::Exit {
            line_start: item.line_start,
            line_end: item.line_end,
        });
    }
    Some(ListEnter::Continue {
        insert_at: cursor,
        snippet: format!("\n{}", item.new_marker),
    })
}

pub(crate) fn byte_index_at_char(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map(|(byte_index, _)| byte_index)
        .unwrap_or(text.len())
}

pub(crate) fn char_index_at_byte(text: &str, byte_index: usize) -> usize {
    let byte_index = byte_index.min(text.len());
    text[..byte_index].chars().count()
}

pub(crate) fn markdown_for_word(text: &str, range: Option<CCursorRange>) -> String {
    let Some(range) = range.filter(|range| !range.is_empty()) else {
        return text.to_owned();
    };
    let [min, max] = range.sorted_cursors();
    let start = byte_index_at_char(text, min.index.0);
    let end = byte_index_at_char(text, max.index.0);
    text[start..end].to_owned()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LineCommand {
    MoveUp,
    MoveDown,
    CopyUp,
    CopyDown,
    Delete,
    Select,
    InsertBelow,
    InsertAbove,
}

struct LineEdit {
    text: String,
    selection: CCursorRange,
}

fn line_starts(lines: &[String]) -> Vec<usize> {
    let mut starts = Vec::with_capacity(lines.len());
    let mut offset = 0;
    for line in lines {
        starts.push(offset);
        offset += line.chars().count() + 1;
    }
    starts
}

fn line_at(starts: &[usize], char_index: usize) -> usize {
    let line = starts.partition_point(|start| *start <= char_index);
    line.saturating_sub(1).min(starts.len() - 1)
}

fn line_selection(primary: usize, secondary: usize, total: usize) -> CCursorRange {
    CCursorRange {
        primary: CCursor::new(primary.min(total)),
        secondary: CCursor::new(secondary.min(total)),
        h_pos: None,
    }
}

fn line_edit(text: &str, selection: CCursorRange, command: LineCommand) -> Option<LineEdit> {
    let total = text.chars().count();
    let [min, max] = selection.sorted_cursors();
    let min = min.index.0.min(total);
    let max = max.index.0.min(total);
    let primary = selection.primary.index.0.min(total);
    let secondary = selection.secondary.index.0.min(total);

    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let starts = line_starts(&lines);
    let first = line_at(&starts, min);
    let probe = if max > min { max - 1 } else { min };
    let last = line_at(&starts, probe);
    let block_start = starts[first];
    let block_end = if last + 1 < starts.len() {
        starts[last + 1]
    } else {
        total
    };
    let block_len = block_end - block_start;

    let finish = |lines: &[String], new_first: usize, primary: usize, secondary: usize| {
        let new_starts = line_starts(lines);
        let new_text = lines.join("\n");
        let new_total = new_text.chars().count();
        let new_block_start = new_starts.get(new_first).copied().unwrap_or(new_total);
        let map = |value: usize| {
            let offset = value.saturating_sub(block_start).min(block_len);
            (new_block_start + offset).min(new_total)
        };
        LineEdit {
            selection: line_selection(map(primary), map(secondary), new_total),
            text: new_text,
        }
    };

    match command {
        LineCommand::MoveUp => {
            if first == 0 {
                return None;
            }
            let moved: Vec<String> = lines.drain(first..=last).collect();
            lines.splice(first - 1..first - 1, moved);
            Some(finish(&lines, first - 1, primary, secondary))
        }
        LineCommand::MoveDown => {
            if last + 1 >= lines.len() {
                return None;
            }
            let moved: Vec<String> = lines.drain(first..=last).collect();
            lines.splice(first + 1..first + 1, moved);
            Some(finish(&lines, first + 1, primary, secondary))
        }
        LineCommand::CopyUp => {
            let copy = lines[first..=last].to_vec();
            lines.splice(first..first, copy);
            Some(finish(&lines, first, primary, secondary))
        }
        LineCommand::CopyDown => {
            let copy = lines[first..=last].to_vec();
            lines.splice(last + 1..last + 1, copy);
            Some(finish(&lines, last + 1, primary, secondary))
        }
        LineCommand::Delete => {
            lines.drain(first..=last);
            if lines.is_empty() {
                lines.push(String::new());
            }
            let new_text = lines.join("\n");
            let new_total = new_text.chars().count();
            let new_starts = line_starts(&lines);
            let line = first.min(lines.len() - 1);
            let column = if first >= lines.len() {
                lines[line].chars().count()
            } else {
                0
            };
            let cursor = (new_starts[line] + column).min(new_total);
            Some(LineEdit {
                text: new_text,
                selection: line_selection(cursor, cursor, new_total),
            })
        }
        LineCommand::Select => {
            let start = starts[first];
            let end = if last + 1 < starts.len() {
                starts[last + 1]
            } else {
                total
            };
            let already = !selection.is_empty() && min == start && max == end;
            let end = if already && last + 1 < lines.len() {
                if last + 2 < starts.len() {
                    starts[last + 2]
                } else {
                    total
                }
            } else {
                end
            };
            Some(LineEdit {
                text: text.to_owned(),
                selection: CCursorRange::two(CCursor::new(start), CCursor::new(end)),
            })
        }
        LineCommand::InsertBelow | LineCommand::InsertAbove => {
            let line = line_at(&starts, primary);
            let indent: String = lines[line]
                .chars()
                .take_while(|ch| *ch == ' ' || *ch == '\t')
                .collect();
            let indent_chars = indent.chars().count();
            let index = if command == LineCommand::InsertBelow {
                line + 1
            } else {
                line
            };
            lines.insert(index, indent);
            let new_text = lines.join("\n");
            let new_total = new_text.chars().count();
            let new_starts = line_starts(&lines);
            let cursor = (new_starts[index] + indent_chars).min(new_total);
            Some(LineEdit {
                text: new_text,
                selection: line_selection(cursor, cursor, new_total),
            })
        }
    }
}

fn line_command_from_input(ui: &egui::Ui) -> Option<LineCommand> {
    if ui.ctx().any_popup_open() {
        return None;
    }
    let commands = [
        (
            Modifiers::COMMAND | Modifiers::SHIFT,
            Key::K,
            LineCommand::Delete,
        ),
        (
            Modifiers::COMMAND | Modifiers::SHIFT,
            Key::Enter,
            LineCommand::InsertAbove,
        ),
        (Modifiers::COMMAND, Key::Enter, LineCommand::InsertBelow),
        (Modifiers::COMMAND, Key::L, LineCommand::Select),
        (
            Modifiers::SHIFT | Modifiers::ALT,
            Key::ArrowUp,
            LineCommand::CopyUp,
        ),
        (
            Modifiers::SHIFT | Modifiers::ALT,
            Key::ArrowDown,
            LineCommand::CopyDown,
        ),
        (Modifiers::ALT, Key::ArrowUp, LineCommand::MoveUp),
        (Modifiers::ALT, Key::ArrowDown, LineCommand::MoveDown),
    ];
    commands
        .into_iter()
        .find(|(modifiers, key, _)| ui.input_mut(|input| input.consume_key(*modifiers, *key)))
        .map(|(_, _, command)| command)
}

pub fn byte_at_galley(
    galley: &egui::Galley,
    origin: egui::Pos2,
    text: &str,
    pointer: egui::Pos2,
) -> usize {
    let local = pointer - origin + egui::vec2(galley.rect.left(), 0.0);
    let cursor = galley.cursor_from_pos(local);
    byte_index_at_char(text, cursor.index.into())
}

pub fn link_target_at(markdown: &str, byte: usize) -> Option<String> {
    use pulldown_cmark::{Event as MdEvent, Options as MdOptions, Parser as MdParser};
    use pulldown_cmark::{Tag as MdTag, TagEnd as MdTagEnd};

    if !markdown.contains('[') {
        return None;
    }

    let mut destination: Option<String> = None;
    let mut label_start = None;
    let mut label_last = None;

    for (event, range) in MdParser::new_ext(markdown, MdOptions::empty()).into_offset_iter() {
        match event {
            MdEvent::Start(MdTag::Link { dest_url, .. }) => {
                destination = Some(dest_url.to_string());
                label_start = None;
                label_last = None;
            }
            MdEvent::Text(_)
            | MdEvent::Code(_)
            | MdEvent::InlineHtml(_)
            | MdEvent::InlineMath(_)
                if destination.is_some() =>
            {
                label_start.get_or_insert(range.start);
                label_last = Some(range.end);
            }
            MdEvent::End(MdTagEnd::Link) => {
                if let Some(target) = destination.take() {
                    let on_label = label_start
                        .zip(label_last)
                        .is_some_and(|(start, last)| byte >= start && byte <= last);
                    if on_label && !target.starts_with('#') {
                        return Some(target);
                    }
                }
                label_start = None;
                label_last = None;
            }
            _ => {}
        }
    }
    None
}

fn line_column(text: &str, char_index: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut column = 1usize;
    for (index, ch) in text.chars().enumerate() {
        if index >= char_index {
            break;
        }
        if ch == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column)
}

#[cfg(test)]
pub fn layout_job(
    markdown: &str,
    palette: &Palette,
    highlights: Option<SearchHighlights<'_>>,
    cursor: Option<CursorHint>,
) -> LayoutJob {
    build_layout_job(
        markdown,
        palette,
        highlights,
        cursor,
        false,
        LayoutMode::Block,
        LayoutSizes::editor(),
    )
}

pub fn source_layout_job(
    markdown: &str,
    palette: &Palette,
    highlights: Option<SearchHighlights<'_>>,
) -> LayoutJob {
    build_layout_job(
        markdown,
        palette,
        highlights,
        None,
        false,
        LayoutMode::Source,
        LayoutSizes::editor(),
    )
}

pub fn preview_layout_job(markdown: &str, palette: &Palette, sizes: LayoutSizes) -> LayoutJob {
    build_layout_job(
        markdown,
        palette,
        None,
        None,
        true,
        LayoutMode::Preview,
        sizes,
    )
}

fn build_layout_job(
    markdown: &str,
    palette: &Palette,
    highlights: Option<SearchHighlights<'_>>,
    cursor: Option<CursorHint>,
    hide_all_markers: bool,
    mode: LayoutMode,
    sizes: LayoutSizes,
) -> LayoutJob {
    let mut job = LayoutJob {
        keep_trailing_whitespace: true,
        ..Default::default()
    };
    let source = (mode == LayoutMode::Source).then(|| SourceTheme::from_palette(palette));

    let cursor_offset = if hide_all_markers {
        None
    } else {
        cursor.map(|hint| char_boundary_at_or_before(markdown, hint.byte_offset))
    };
    let cursor_line = cursor_offset.map(|offset| {
        markdown[..offset]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count()
            + 1
    });

    let mut source_fence: Option<FenceHighlighter> = None;
    let mut block_fence: Option<FenceHighlighter> = None;
    let mut next_newline = base_format(sizes.body, palette.text);
    let mut line_start = 0usize;
    for (line_index, line) in markdown.split('\n').enumerate() {
        let line_number = line_index + 1;
        let on_cursor_line = cursor_line == Some(line_number);
        if line_index > 0 {
            job.append("\n", 0.0, next_newline.clone());
            next_newline = base_format(sizes.body, palette.text);
        }
        let trimmed = line.trim_start();
        if let Some(theme) = source.as_ref() {
            if let Some(fence) = source_fence.as_mut() {
                if is_fence(trimmed) {
                    append(&mut job, line, source_code_format(theme.marker));
                    source_fence = None;
                } else {
                    fence.push_line(&mut job, line);
                }
                line_start += line.len() + 1;
                continue;
            }
            if is_fence(trimmed) {
                append(&mut job, line, source_code_format(theme.marker));
                source_fence = Some(source_fence_highlighter(fence_language(trimmed), palette));
                line_start += line.len() + 1;
                continue;
            }
        } else if let Some(fence) = block_fence.as_mut() {
            if is_fence(trimmed) {
                if on_cursor_line {
                    let format = mono_format(sizes.code, palette.faint);
                    append(&mut job, line, format.clone());
                    next_newline = format;
                } else {
                    append(&mut job, line, hidden_marker_format(FontFamily::Monospace));
                    next_newline = hidden_marker_format(crate::fonts::document_family());
                }
                block_fence = None;
            } else {
                fence.push_line(&mut job, line);
                next_newline = fence.format(palette.code);
            }
            line_start += line.len() + 1;
            continue;
        } else if is_fence(trimmed) {
            if on_cursor_line {
                let format = mono_format(sizes.code, palette.faint);
                append(&mut job, line, format.clone());
                next_newline = format;
            } else {
                append(&mut job, line, hidden_marker_format(FontFamily::Monospace));
                next_newline = hidden_marker_format(crate::fonts::document_family());
            }
            block_fence = Some(block_fence_highlighter(
                fence_language(trimmed),
                palette,
                sizes,
            ));
            line_start += line.len() + 1;
            continue;
        }
        let hide_line_markers = hide_all_markers || (cursor_line.is_some() && !on_cursor_line);
        let line_cursor = if !hide_all_markers && on_cursor_line {
            cursor_offset.map(|offset| offset.saturating_sub(line_start).min(line.len()))
        } else {
            None
        };
        push_line(
            &mut job,
            line,
            palette,
            hide_line_markers,
            line_cursor,
            sizes,
            source.as_ref(),
        );
        next_newline = base_format(sizes.body, palette.text);
        line_start += line.len() + 1;
    }

    if let Some(highlights) = highlights {
        apply_highlights(&mut job, highlights.ranges, highlights.active, palette);
    }

    job
}

fn char_boundary_at_or_before(text: &str, byte_offset: usize) -> usize {
    let mut offset = byte_offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

fn apply_highlights(
    job: &mut LayoutJob,
    ranges: &[Range<usize>],
    active: Option<usize>,
    palette: &Palette,
) {
    if ranges.is_empty() {
        return;
    }

    let old_sections = std::mem::take(&mut job.sections);
    let mut sections = Vec::with_capacity(old_sections.len() + ranges.len() * 2);

    for section in old_sections {
        let section_start = section.byte_range.start.0;
        let section_end = section.byte_range.end.0;
        let mut cuts = vec![section_start, section_end];
        let first_overlap = ranges.partition_point(|range| range.end <= section_start);
        for range in ranges.iter().skip(first_overlap) {
            if range.start >= section_end {
                break;
            }
            cuts.push(range.start.max(section_start));
            cuts.push(range.end.min(section_end));
        }
        cuts.sort_unstable();
        cuts.dedup();

        let mut first_segment = true;
        for pair in cuts.windows(2) {
            let start = pair[0];
            let end = pair[1];
            if start >= end {
                continue;
            }
            let mut format = section.format.clone();
            let after = ranges.partition_point(|range| range.start < end);
            if after > 0 {
                let index = after - 1;
                if ranges[index].end > start {
                    format.background = if Some(index) == active {
                        palette.find_active
                    } else {
                        palette.find_match
                    };
                }
            }
            sections.push(LayoutSection {
                leading_space: if first_segment {
                    section.leading_space
                } else {
                    0.0
                },
                byte_range: ByteIndex(start)..ByteIndex(end),
                format,
            });
            first_segment = false;
        }
    }

    job.sections = sections;
}

#[allow(clippy::too_many_arguments)]
fn push_line(
    job: &mut LayoutJob,
    line: &str,
    palette: &Palette,
    hide_all: bool,
    cursor: Option<usize>,
    sizes: LayoutSizes,
    source: Option<&SourceTheme>,
) {
    let trimmed = line.trim_start();

    if line.is_empty() {
        return;
    }
    if is_hr(trimmed) {
        append(
            job,
            line,
            base_format(
                sizes.body,
                source.map_or(palette.faint, |theme| theme.marker),
            ),
        );
        return;
    }

    let indent_len = line.len() - trimmed.len();
    if indent_len > 0 {
        append(
            job,
            &line[..indent_len],
            base_format(sizes.body, palette.text),
        );
    }

    if let Some((level, prefix_len)) = heading_prefix(trimmed) {
        let size = sizes.heading(level);
        let color = source.map_or(palette.strong, |theme| theme.heading);
        // While editing a block, heading punctuation is muted like every other
        // marker; source mode keeps its syntax color.
        let marker_color = source.map_or(palette.faint, |theme| theme.heading);
        let marker = if hide_all {
            hidden_marker_format(crate::fonts::document_family())
        } else {
            heading_format(size, marker_color)
        };
        append(job, &trimmed[..prefix_len], marker);
        append(job, &trimmed[prefix_len..], heading_format(size, color));
        return;
    }

    if trimmed.starts_with('>') {
        let mut prefix_len = 0;
        let bytes = trimmed.as_bytes();
        while prefix_len < bytes.len() && bytes[prefix_len] == b'>' {
            prefix_len += 1;
            if prefix_len < bytes.len() && bytes[prefix_len] == b' ' {
                prefix_len += 1;
            }
        }
        let quote_color = source.map_or(palette.quote, |theme| theme.quote);
        append(
            job,
            &trimmed[..prefix_len],
            base_format(
                sizes.body,
                source.map_or(palette.faint, |theme| theme.marker),
            ),
        );
        push_inline(
            job,
            &trimmed[prefix_len..],
            quote_color,
            sizes.body,
            palette,
            InlineContext {
                hide_all,
                cursor,
                start_offset: indent_len + prefix_len,
                sizes,
            },
            source,
        );
        return;
    }

    if let Some(marker_len) = list_marker_len(trimmed) {
        append(
            job,
            &trimmed[..marker_len],
            base_format(sizes.body, source.map_or(palette.faint, |theme| theme.list)),
        );
        let rest = &trimmed[marker_len..];
        if let Some((checkbox_len, checked)) = task_marker(rest) {
            let color = if checked {
                palette.accent
            } else {
                palette.faint
            };
            append(job, &rest[..checkbox_len], base_format(sizes.body, color));
            push_inline(
                job,
                &rest[checkbox_len..],
                palette.text,
                sizes.body,
                palette,
                InlineContext {
                    hide_all,
                    cursor,
                    start_offset: indent_len + marker_len + checkbox_len,
                    sizes,
                },
                source,
            );
        } else {
            push_inline(
                job,
                rest,
                palette.text,
                sizes.body,
                palette,
                InlineContext {
                    hide_all,
                    cursor,
                    start_offset: indent_len + marker_len,
                    sizes,
                },
                source,
            );
        }
        return;
    }

    push_inline(
        job,
        trimmed,
        palette.text,
        sizes.body,
        palette,
        InlineContext {
            hide_all,
            cursor,
            start_offset: indent_len,
            sizes,
        },
        source,
    );
}

fn pair_is_valid(
    job: &LayoutJob,
    after: &str,
    offset: usize,
    marker_len: usize,
    close_start: usize,
    marker: char,
) -> bool {
    let before_open = job
        .text
        .get(..offset)
        .and_then(|text| text.chars().next_back());
    let after_open = after.chars().next();
    let before_close = after[..close_start].chars().next_back();
    let after_close = after[close_start + marker_len..].chars().next();
    crate::emphasis::can_open(marker, before_open, after_open)
        && crate::emphasis::can_close(marker, before_close, after_close)
}

fn push_inline(
    job: &mut LayoutJob,
    mut rest: &str,
    color: Color32,
    size: f32,
    palette: &Palette,
    context: InlineContext,
    source: Option<&SourceTheme>,
) {
    let InlineContext {
        hide_all,
        cursor,
        start_offset,
        sizes,
    } = context;
    let mut offset = start_offset;

    while !rest.is_empty() {
        let mut handled_html = false;
        for (open, close, script) in [
            ("<u>", "</u>", None),
            ("<sup>", "</sup>", Some(true)),
            ("<sub>", "</sub>", Some(false)),
        ] {
            let Some(after) = rest.strip_prefix(open) else {
                continue;
            };
            let Some(end) = after.find(close) else {
                continue;
            };
            let span_end = offset + open.len() + end + close.len();
            let show = show_markers(hide_all, cursor, offset, span_end);
            let marker = marker_format(
                size,
                crate::fonts::document_family(),
                palette,
                !show,
                source.map(|theme| theme.marker),
            );
            append(job, open, marker.clone());
            let first_section = job.sections.len();
            push_inline(
                job,
                &after[..end],
                color,
                size,
                palette,
                InlineContext {
                    hide_all,
                    cursor,
                    sizes,
                    start_offset: offset + open.len(),
                },
                source,
            );
            match script {
                Some(superscript) => apply_script_style(job, first_section, superscript),
                None => {
                    for section in &mut job.sections[first_section..] {
                        section.format.underline = Stroke::new(1.0, section.format.color);
                    }
                }
            }
            append(job, close, marker);
            offset = span_end;
            rest = &after[end + close.len()..];
            handled_html = true;
            break;
        }
        if handled_html {
            continue;
        }

        if let Some(after) = rest.strip_prefix('^') {
            if let Some(end) = after.find('^') {
                if end > 0 && !after[..end].contains('\n') {
                    let span_end = offset + 1 + end + 1;
                    let show = show_markers(hide_all, cursor, offset, span_end);
                    let marker = marker_format(
                        size,
                        crate::fonts::document_family(),
                        palette,
                        !show,
                        source.map(|theme| theme.marker),
                    );
                    append(job, "^", marker.clone());
                    let first_section = job.sections.len();
                    push_inline(
                        job,
                        &after[..end],
                        color,
                        size,
                        palette,
                        InlineContext {
                            hide_all,
                            cursor,
                            sizes,
                            start_offset: offset + 1,
                        },
                        source,
                    );
                    apply_script_style(job, first_section, true);
                    append(job, "^", marker);
                    offset = span_end;
                    rest = &after[end + 1..];
                    continue;
                }
            }
        }

        if let Some(after) = rest.strip_prefix('`') {
            if let Some(end) = after.find('`') {
                let span_end = offset + 1 + end + 1;
                let show = show_markers(hide_all, cursor, offset, span_end);
                let marker = marker_format(
                    size,
                    FontFamily::Monospace,
                    palette,
                    !show,
                    source.map(|theme| theme.marker),
                );
                append(job, "`", marker.clone());
                append(
                    job,
                    &after[..end],
                    inline_code_format(sizes.inline_code, palette),
                );
                append(job, "`", marker);
                offset = span_end;
                rest = &after[end + 1..];
                continue;
            }
        }

        if let Some(after) = rest.strip_prefix("**") {
            if let Some(end) = after.find("**") {
                if !pair_is_valid(job, after, offset, 2, end, '*') {
                    append(job, "**", base_format(size, color));
                    offset += 2;
                    rest = &rest[2..];
                    continue;
                }
                let span_end = offset + 2 + end + 2;
                let show = show_markers(hide_all, cursor, offset, span_end);
                let marker = marker_format(
                    size,
                    if source.is_some() {
                        crate::fonts::document_strong_family()
                    } else {
                        crate::fonts::document_family()
                    },
                    palette,
                    !show,
                    source.map(|_| palette.strong),
                );
                append(job, "**", marker.clone());
                append(job, &after[..end], strong_format(size, palette));
                append(job, "**", marker);
                offset = span_end;
                rest = &after[end + 2..];
                continue;
            }
        }

        if let Some(after) = rest.strip_prefix("__") {
            if let Some(end) = after.find("__") {
                if !pair_is_valid(job, after, offset, 2, end, '_') {
                    append(job, "__", base_format(size, color));
                    offset += 2;
                    rest = &rest[2..];
                    continue;
                }
                let span_end = offset + 2 + end + 2;
                let show = show_markers(hide_all, cursor, offset, span_end);
                let marker = marker_format(
                    size,
                    if source.is_some() {
                        crate::fonts::document_strong_family()
                    } else {
                        crate::fonts::document_family()
                    },
                    palette,
                    !show,
                    source.map(|_| palette.strong),
                );
                append(job, "__", marker.clone());
                append(job, &after[..end], strong_format(size, palette));
                append(job, "__", marker);
                offset = span_end;
                rest = &after[end + 2..];
                continue;
            }
        }

        if let Some(after) = rest.strip_prefix("~~") {
            if let Some(end) = after.find("~~") {
                if !pair_is_valid(job, after, offset, 2, end, '~') {
                    append(job, "~~", base_format(size, color));
                    offset += 2;
                    rest = &rest[2..];
                    continue;
                }
                let span_end = offset + 2 + end + 2;
                let show = show_markers(hide_all, cursor, offset, span_end);
                let marker = marker_format(
                    size,
                    crate::fonts::document_family(),
                    palette,
                    !show,
                    source.map(|theme| theme.marker),
                );
                append(job, "~~", marker.clone());
                append(job, &after[..end], strike_format(size, palette));
                append(job, "~~", marker);
                offset = span_end;
                rest = &after[end + 2..];
                continue;
            }
        }

        if rest.starts_with('~') && !rest.starts_with("~~") {
            if let Some(after) = rest.strip_prefix('~') {
                if let Some(end) = after.find('~') {
                    if end > 0 && !after[..end].contains('\n') {
                        let span_end = offset + 1 + end + 1;
                        let show = show_markers(hide_all, cursor, offset, span_end);
                        let marker = marker_format(
                            size,
                            crate::fonts::document_family(),
                            palette,
                            !show,
                            source.map(|theme| theme.marker),
                        );
                        append(job, "~", marker.clone());
                        let first_section = job.sections.len();
                        push_inline(
                            job,
                            &after[..end],
                            color,
                            size,
                            palette,
                            InlineContext {
                                hide_all,
                                cursor,
                                sizes,
                                start_offset: offset + 1,
                            },
                            source,
                        );
                        apply_script_style(job, first_section, false);
                        append(job, "~", marker);
                        offset = span_end;
                        rest = &after[end + 1..];
                        continue;
                    }
                }
            }
        }

        if let Some(after) = rest.strip_prefix("[^") {
            if let Some(end) = after.find(']') {
                let label = &after[..end];
                if !label.is_empty() && !label.contains('\n') {
                    let span_end = offset + 2 + end + 1;
                    let show = show_markers(hide_all, cursor, offset, span_end);
                    let marker = marker_format(
                        size,
                        crate::fonts::document_family(),
                        palette,
                        !show,
                        source.map(|theme| theme.marker),
                    );
                    append(job, "[^", marker.clone());
                    let first_section = job.sections.len();
                    append(job, label, base_format(size, color));
                    apply_script_style(job, first_section, true);
                    append(job, "]", marker);
                    offset = span_end;
                    rest = &after[end + 1..];
                    continue;
                }
            }
        }

        if let Some(after_bang) = rest.strip_prefix("![") {
            if let Some(label_end) = after_bang.find("](") {
                if let Some(url_end) = after_bang[label_end + 2..].find(')') {
                    let absolute_url_end = label_end + 2 + url_end;
                    let span_end = offset + 2 + absolute_url_end + 1;
                    let show = show_markers(hide_all, cursor, offset, span_end);
                    let marker = marker_format(
                        size,
                        crate::fonts::document_family(),
                        palette,
                        !show,
                        source.map(|theme| theme.marker),
                    );
                    append(job, "![", marker.clone());
                    append(
                        job,
                        &after_bang[..label_end],
                        base_format(size, palette.muted),
                    );
                    append(job, "](", marker.clone());
                    let url = if show {
                        url_format(size, palette, source)
                    } else {
                        hidden_marker_format(crate::fonts::document_family())
                    };
                    append(job, &after_bang[label_end + 2..absolute_url_end], url);
                    append(job, ")", marker);
                    offset = span_end;
                    rest = &after_bang[absolute_url_end + 1..];
                    continue;
                }
            }
        }

        if rest.starts_with('[') {
            if let Some(label_end) = rest.find("](") {
                if let Some(url_end) = rest[label_end + 2..].find(')') {
                    let absolute_url_end = label_end + 2 + url_end;
                    let span_end = offset + absolute_url_end + 1;
                    let show = show_markers(hide_all, cursor, offset, span_end);
                    let marker = marker_format(
                        size,
                        crate::fonts::document_family(),
                        palette,
                        !show,
                        source.map(|theme| theme.link),
                    );
                    append(job, "[", marker.clone());
                    append(job, &rest[1..label_end], link_format(size, palette, source));
                    append(job, "](", marker.clone());
                    let url = if show {
                        url_format(size, palette, source)
                    } else {
                        hidden_marker_format(crate::fonts::document_family())
                    };
                    append(job, &rest[label_end + 2..absolute_url_end], url);
                    append(job, ")", marker);
                    offset = span_end;
                    rest = &rest[absolute_url_end + 1..];
                    continue;
                }
            }
        }

        let first = match rest.chars().next() {
            Some(ch) => ch,
            None => break,
        };

        if first == '*' || first == '_' {
            let marker_len = first.len_utf8();
            let after = &rest[marker_len..];
            if let Some(end) = after.find(first) {
                if end > 0 {
                    if !pair_is_valid(job, after, offset, marker_len, end, first) {
                        append(job, &rest[..marker_len], base_format(size, color));
                        offset += marker_len;
                        rest = after;
                        continue;
                    }
                    let span_end = offset + marker_len + end + marker_len;
                    let show = show_markers(hide_all, cursor, offset, span_end);
                    let marker = marker_format(
                        size,
                        crate::fonts::document_family(),
                        palette,
                        !show,
                        source.map(|_| palette.text),
                    );
                    append(job, &rest[..marker_len], marker.clone());
                    append(job, &after[..end], italic_format(size, color));
                    append(job, &after[end..end + marker_len], marker);
                    offset = span_end;
                    rest = &after[end + marker_len..];
                    continue;
                }
            }
        }

        let first_len = first.len_utf8();
        let next = rest[first_len..]
            .char_indices()
            .find(|(_, ch)| matches!(ch, '`' | '*' | '_' | '~' | '[' | '<' | '^'))
            .map(|(index, _)| first_len + index)
            .unwrap_or(rest.len());
        append(job, &rest[..next], base_format(size, color));
        offset += next;
        rest = &rest[next..];
    }
}

fn show_markers(hide_all: bool, cursor: Option<usize>, start: usize, end: usize) -> bool {
    if hide_all {
        return false;
    }
    match cursor {
        Some(cursor) => cursor >= start && cursor <= end,
        None => true,
    }
}

fn apply_script_style(job: &mut LayoutJob, from: usize, superscript: bool) {
    for section in &mut job.sections[from..] {
        section.format.font_id.size *= 0.75;
        section.format.line_height = Some(section.format.font_id.size * 1.2);
        section.format.valign = if superscript {
            egui::Align::Min
        } else {
            egui::Align::Max
        };
    }
}

fn append(job: &mut LayoutJob, text: &str, format: TextFormat) {
    if !text.is_empty() {
        job.append(text, 0.0, format);
    }
}

fn base_format(size: f32, color: Color32) -> TextFormat {
    TextFormat {
        font_id: FontId::new(size, crate::fonts::document_family()),
        color,
        line_height: Some(size * BODY_LINE_HEIGHT),
        ..Default::default()
    }
}

fn heading_format(size: f32, color: Color32) -> TextFormat {
    TextFormat {
        font_id: FontId::new(size, crate::fonts::document_strong_family()),
        color,
        line_height: Some(size * crate::doc_style::HEADING_LINE_HEIGHT),
        ..Default::default()
    }
}

fn mono_format(size: f32, color: Color32) -> TextFormat {
    TextFormat {
        font_id: FontId::new(size, FontFamily::Monospace),
        color,
        line_height: Some(size * crate::doc_style::CODE_LINE_HEIGHT),
        ..Default::default()
    }
}

fn strong_format(size: f32, palette: &Palette) -> TextFormat {
    TextFormat {
        font_id: FontId::new(size, crate::fonts::document_strong_family()),
        color: palette.strong,
        ..base_format(size, palette.strong)
    }
}

fn italic_format(size: f32, color: Color32) -> TextFormat {
    TextFormat {
        italics: true,
        ..base_format(size, color)
    }
}

fn strike_format(size: f32, palette: &Palette) -> TextFormat {
    TextFormat {
        color: palette.faint,
        strikethrough: Stroke::new(1.0, palette.faint),
        ..base_format(size, palette.faint)
    }
}

fn link_format(size: f32, palette: &Palette, source: Option<&SourceTheme>) -> TextFormat {
    let color = source.map_or(palette.accent, |theme| theme.link);
    TextFormat {
        color,
        ..base_format(size, color)
    }
}

fn url_format(size: f32, palette: &Palette, source: Option<&SourceTheme>) -> TextFormat {
    let color = source.map_or(palette.muted, |theme| theme.link);
    TextFormat {
        color,
        ..base_format(size, color)
    }
}

fn inline_code_format(size: f32, palette: &Palette) -> TextFormat {
    TextFormat {
        font_id: FontId::new(size, FontFamily::Monospace),
        color: palette.code,
        background: palette.code_bg,
        line_height: Some(size * INLINE_CODE_LINE_HEIGHT_SCALE),
        valign: egui::Align::Center,
        ..Default::default()
    }
}

fn inline_marker_format(
    size: f32,
    family: FontFamily,
    palette: &Palette,
    color: Option<Color32>,
) -> TextFormat {
    let color = color.unwrap_or(palette.faint);
    if family == FontFamily::Monospace {
        return TextFormat {
            font_id: FontId::new(size, family),
            color,
            line_height: Some(size * INLINE_CODE_LINE_HEIGHT_SCALE),
            valign: egui::Align::Center,
            ..Default::default()
        };
    }
    TextFormat {
        font_id: FontId::new(size, family),
        color,
        ..base_format(size, color)
    }
}

fn marker_format(
    size: f32,
    family: FontFamily,
    palette: &Palette,
    hide_markers: bool,
    color: Option<Color32>,
) -> TextFormat {
    if hide_markers {
        hidden_marker_format(family)
    } else {
        inline_marker_format(size, family, palette, color)
    }
}

fn hidden_marker_format(family: FontFamily) -> TextFormat {
    TextFormat {
        font_id: FontId::new(0.1, family),
        color: Color32::TRANSPARENT,
        ..Default::default()
    }
}

fn is_fence(trimmed: &str) -> bool {
    trimmed.starts_with("```") || trimmed.starts_with("~~~")
}

fn closing_fence_enter(text: &str, byte: usize) -> bool {
    if byte > text.len() || !text.is_char_boundary(byte) {
        return false;
    }
    let line_start = text[..byte].rfind('\n').map_or(0, |index| index + 1);
    let rest_line = text[byte..].split('\n').next().unwrap_or("");
    if !rest_line.trim().is_empty() {
        return false;
    }
    let line = text[line_start..byte].trim_start();
    if !is_fence(line) {
        return false;
    }
    let fences_before = text[..line_start]
        .split('\n')
        .filter(|previous| is_fence(previous.trim_start()))
        .count();
    fences_before % 2 == 1
}

fn is_hr(line: &str) -> bool {
    let mut symbol = None;
    let mut count = 0;
    for ch in line.chars() {
        if ch.is_whitespace() {
            continue;
        }
        match symbol {
            None => {
                if matches!(ch, '-' | '*' | '_') {
                    symbol = Some(ch);
                    count = 1;
                } else {
                    return false;
                }
            }
            Some(expected) if ch == expected => count += 1,
            Some(_) => return false,
        }
    }
    count >= 3
}

fn heading_prefix(line: &str) -> Option<(u8, usize)> {
    let level = line.bytes().take_while(|byte| *byte == b'#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = &line[level..];
    if rest.is_empty() {
        return Some((level as u8, level));
    }
    if rest.starts_with(' ') {
        Some((level as u8, level + 1))
    } else {
        None
    }
}

fn list_marker_len(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    if bytes.len() >= 2 && matches!(bytes[0], b'-' | b'*' | b'+') && bytes[1] == b' ' {
        return Some(2);
    }

    let mut digits = 0;
    while digits < bytes.len() && digits < 9 && bytes[digits].is_ascii_digit() {
        digits += 1;
    }
    if digits > 0
        && digits + 1 < bytes.len()
        && matches!(bytes[digits], b'.' | b')')
        && bytes[digits + 1] == b' '
    {
        return Some(digits + 2);
    }
    None
}

fn task_marker(rest: &str) -> Option<(usize, bool)> {
    if rest.starts_with("[ ] ") {
        Some((4, false))
    } else if rest.starts_with("[x] ") || rest.starts_with("[X] ") {
        Some((4, true))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_job_preserves_every_character() {
        let sample = "# 标题\n\n普通 **粗体** 与 `code`\n\n```rust\nfn main() {}\n```\n\n> 引用\n- [x] 完成\n\n---\n";
        let job = layout_job(sample, &Palette::light(), None, None);
        assert_eq!(job.text, sample);
        job.debug_sanity_check();
    }

    #[test]
    fn layout_tolerates_hostile_characters() {
        let palette = Palette::light();
        let samples = vec![
            "\0\u{1}\u{7}# 标题\r\n\r\n- item \u{0}\n- \u{202e}bidi".to_owned(),
            "\u{feff}# BOM\n\n**未闭合 `代码".to_owned(),
            "👨‍👩‍👧‍👦 e\u{301} 💥\n\n| a | b |\n| - | - |\n| \0 | 🧪 |".to_owned(),
            "#".repeat(2000),
            ">".repeat(2000),
        ];
        for sample in &samples {
            let job = layout_job(
                sample,
                &palette,
                None,
                Some(CursorHint {
                    byte_offset: sample.len(),
                }),
            );
            assert_eq!(job.text, *sample);
            for section in &job.sections {
                assert!(sample.is_char_boundary(section.byte_range.start.0));
                assert!(sample.is_char_boundary(section.byte_range.end.0));
            }
            let preview = preview_layout_job(sample, &palette, LayoutSizes::editor());
            assert_eq!(preview.text, *sample);
            preview.debug_sanity_check();
            let _ = list_drag_items(sample);
        }

        let context = egui::Context::default();
        crate::fonts::install(&context);
        let _ = context.run_ui(egui::RawInput::default(), |ui| {
            for sample in &samples {
                let mut job = preview_layout_job(sample, &palette, LayoutSizes::editor());
                job.wrap.max_width = 240.0;
                let _ = ui.ctx().fonts_mut(|fonts| fonts.layout_job(job));
            }
        });
    }

    #[test]
    fn normal_markdown_lines_stay_intact() {
        let sample = "今天写一点东西。\n\n## 第二节\n\n- one\n- two";
        let job = layout_job(sample, &Palette::dark(), None, None);
        assert_eq!(job.text, sample);
    }

    #[test]
    fn inline_code_markers_are_styled() {
        let job = layout_job("`code` text", &Palette::light(), None, None);
        assert!(job.sections.len() >= 3);
        assert_eq!(job.text, "`code` text");
    }

    #[test]
    fn search_highlights_keep_text_intact() {
        let sample = "alpha beta alpha";
        let ranges = vec![0..5, 11..16];
        let palette = Palette::light();
        let job = layout_job(
            sample,
            &palette,
            Some(SearchHighlights {
                ranges: &ranges,
                active: Some(1),
            }),
            None,
        );
        assert_eq!(job.text, sample);
        job.debug_sanity_check();
        assert!(job
            .sections
            .iter()
            .any(|section| section.format.background == palette.find_active));
        assert!(job
            .sections
            .iter()
            .any(|section| section.format.background == palette.find_match));
    }

    #[test]
    fn shows_only_markers_of_inline_element_at_cursor() {
        let sample = "**one** 与 `code` 以及 **two**\nnext line **hidden**\n";
        let palette = Palette::light();
        let cursor = sample.find("one").unwrap() + 1;
        let job = layout_job(
            sample,
            &palette,
            None,
            Some(CursorHint {
                byte_offset: cursor,
            }),
        );
        assert_eq!(job.text, sample);
        job.debug_sanity_check();

        assert!(format_at(&job, sample.find("**").unwrap()).font_id.size > 1.0);
        assert!(format_at(&job, sample.find("`").unwrap()).font_id.size < 1.0);
        assert!(
            format_at(&job, sample.find("**two**").unwrap())
                .font_id
                .size
                < 1.0
        );
        assert!(
            format_at(&job, sample.find("next line").unwrap())
                .font_id
                .size
                > 1.0
        );
        assert!(format_at(&job, sample.rfind("**").unwrap()).font_id.size < 1.0);
    }

    #[test]
    fn hides_image_syntax_away_from_cursor() {
        let sample = "图片如图 ![截图](assets/shot.png) 所示";
        let palette = Palette::light();
        let cursor = sample.find("图片").unwrap();
        let job = layout_job(
            sample,
            &palette,
            None,
            Some(CursorHint {
                byte_offset: cursor,
            }),
        );
        assert_eq!(job.text, sample);
        job.debug_sanity_check();
        assert!(format_at(&job, sample.find("截图").unwrap()).font_id.size > 1.0);
        assert!(
            format_at(&job, sample.find("assets/shot.png").unwrap())
                .font_id
                .size
                < 1.0
        );
    }

    #[test]
    fn maps_pointer_x_to_source_bytes() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let _ = context.run_ui(egui::RawInput::default(), |ui| {
            let palette = Palette::light();
            let text = "abcdef";
            let sizes = LayoutSizes::commonmark(ui);
            let mut job = preview_layout_job(text, &palette, sizes);
            job.wrap.max_width = 240.0;
            let galley = ui.ctx().fonts_mut(|fonts| fonts.layout_job(job));
            let origin = egui::pos2(20.0, 30.0);
            let center_y = origin.y + galley.size().y / 2.0;

            assert_eq!(
                byte_at_galley(&galley, origin, text, egui::pos2(origin.x, center_y),),
                0
            );
            assert_eq!(
                byte_at_galley(
                    &galley,
                    origin,
                    text,
                    egui::pos2(origin.x + 500.0, center_y),
                ),
                text.len()
            );

            let middle = galley.pos_from_cursor(CCursor::new(3));
            let pointer = origin + middle.center().to_vec2();
            assert_eq!(byte_at_galley(&galley, origin, text, pointer), 3);
        });
    }

    #[test]
    fn arrows_at_block_edges_request_neighbor_blocks() {
        assert_eq!(
            arrow_nav_for("alpha", 5, Key::ArrowRight),
            Some(BlockNav::FocusNext { column: None })
        );
        assert_eq!(
            arrow_nav_for("alpha", 0, Key::ArrowLeft),
            Some(BlockNav::FocusPrevious { column: None })
        );
        assert_eq!(
            arrow_nav_for("alpha", 2, Key::ArrowUp),
            Some(BlockNav::FocusPrevious { column: Some(2) })
        );
        assert_eq!(
            arrow_nav_for("alpha", 2, Key::ArrowDown),
            Some(BlockNav::FocusNext { column: Some(2) })
        );
    }

    fn arrow_nav_for(text: &str, cursor_chars: usize, key: Key) -> Option<BlockNav> {
        arrow_nav_for_width(text, cursor_chars, key, 1200.0)
    }

    fn arrow_nav_for_width(
        text: &str,
        cursor_chars: usize,
        key: Key,
        width: f32,
    ) -> Option<BlockNav> {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let id = egui::Id::new("arrow_editor");
        let mut text = text.to_owned();
        context.memory_mut(|memory| memory.request_focus(id));
        let mut state = egui::text_edit::TextEditState::default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(cursor_chars))));
        state.store(&context, id);
        let cursor_byte = byte_index_at_char(&text, cursor_chars);

        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 400.0),
            )),
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut nav = None;
        let _ = context.run_ui(raw, |ui| {
            nav = show_block(
                ui,
                &mut text,
                &Palette::light(),
                id,
                BlockEditOptions {
                    focus: false,
                    cursor_byte,
                    enter: EnterAction::Newline,
                    replace: None,
                    show_context_menu: false,
                },
            )
            .nav;
        });
        nav
    }

    #[test]
    fn up_on_a_wrapped_second_row_stays_inside_the_block() {
        assert_eq!(
            arrow_nav_for_width("one two three four", 10, Key::ArrowUp, 70.0),
            None
        );
    }

    #[test]
    fn enter_on_an_empty_list_item_exits_the_list() {
        assert_eq!(
            list_enter_action("- one\n- ", 8),
            Some(ListEnter::Exit {
                line_start: 6,
                line_end: 8
            })
        );
        assert_eq!(
            list_enter_action("- one\n- \n- three", 8),
            Some(ListEnter::Exit {
                line_start: 6,
                line_end: 8
            })
        );
    }

    fn list_continuation(text: &str, cursor: usize) -> Option<(usize, String)> {
        match list_enter_action(text, cursor) {
            Some(ListEnter::Continue { insert_at, snippet }) => Some((insert_at, snippet)),
            _ => None,
        }
    }

    #[test]
    fn continues_bullet_list_items_at_the_cursor() {
        assert_eq!(list_continuation("- one", 5), Some((5, "\n- ".to_owned())));
        assert_eq!(
            list_continuation("- one two", 5),
            Some((5, "\n- ".to_owned()))
        );
    }

    #[test]
    fn enter_continues_list_inside_the_block_editor() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let id = egui::Id::new("list_editor");
        let mut text = "- one".to_owned();
        context.memory_mut(|memory| memory.request_focus(id));
        let mut state = egui::text_edit::TextEditState::default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(text.chars().count()))));
        state.store(&context, id);
        let cursor_byte = text.len();

        let raw = egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut changed = false;
        let _ = context.run_ui(raw, |ui| {
            let output = show_block(
                ui,
                &mut text,
                &Palette::light(),
                id,
                BlockEditOptions {
                    focus: false,
                    cursor_byte,
                    enter: EnterAction::ContinueList,
                    replace: None,
                    show_context_menu: false,
                },
            );
            changed = output.response.changed();
        });

        assert_eq!(text, "- one\n- ");
        assert!(changed);
        let state = egui::text_edit::TextEditState::load(&context, id).expect("editor state");
        assert_eq!(
            state.cursor.char_range().unwrap().primary.index.0,
            text.chars().count()
        );

        let undo = egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            }],
            ..Default::default()
        };
        let cursor_byte = text.len();
        let _ = context.run_ui(undo, |ui| {
            let _ = show_block(
                ui,
                &mut text,
                &Palette::light(),
                id,
                BlockEditOptions {
                    focus: false,
                    cursor_byte,
                    enter: EnterAction::ContinueList,
                    replace: None,
                    show_context_menu: false,
                },
            );
        });
        assert_eq!(text, "- one");
    }

    #[test]
    fn enter_on_an_empty_list_item_requests_list_exit() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let id = egui::Id::new("exit_list_editor");
        let mut text = "- one\n- ".to_owned();
        context.memory_mut(|memory| memory.request_focus(id));
        let mut state = egui::text_edit::TextEditState::default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(text.chars().count()))));
        state.store(&context, id);
        let cursor_byte = text.len();

        let raw = egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut nav = None;
        let _ = context.run_ui(raw, |ui| {
            nav = show_block(
                ui,
                &mut text,
                &Palette::light(),
                id,
                BlockEditOptions {
                    focus: false,
                    cursor_byte,
                    enter: EnterAction::ContinueList,
                    replace: None,
                    show_context_menu: false,
                },
            )
            .nav;
        });

        assert_eq!(text, "- one\n- ");
        assert_eq!(
            nav,
            Some(BlockNav::ExitList {
                line_start: 6,
                line_end: 8
            })
        );
    }

    #[test]
    fn tab_indents_and_shift_tab_outdents_list_items() {
        let (context, text, cursor, changed) = run_list_tab("- one", 2, false);
        assert_eq!(text, "  - one");
        assert_eq!(cursor, Some(4));
        assert!(changed);

        let mut text = text;
        undo_block_edit(&context, &mut text);
        assert_eq!(text, "- one");

        let (context, text, cursor, changed) = run_list_tab("  - one", 4, true);
        assert_eq!(text, "- one");
        assert_eq!(cursor, Some(2));
        assert!(changed);

        let mut text = text;
        undo_block_edit(&context, &mut text);
        assert_eq!(text, "  - one");
    }

    fn run_list_tab(
        text: &str,
        cursor_chars: usize,
        shift: bool,
    ) -> (egui::Context, String, Option<usize>, bool) {
        let modifiers = if shift {
            Modifiers::SHIFT
        } else {
            Modifiers::NONE
        };
        let (context, text, cursor, changed, _) =
            run_list_key(text, cursor_chars, Key::Tab, modifiers);
        (context, text, cursor, changed)
    }

    #[test]
    fn delete_at_block_end_requests_merge_next() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let id = egui::Id::new("merge_next_editor");
        let mut text = "alpha".to_owned();
        context.memory_mut(|memory| memory.request_focus(id));
        let mut state = egui::text_edit::TextEditState::default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(5))));
        state.store(&context, id);

        let _ = context.run_ui(egui::RawInput::default(), |ui| {
            let _ = show_block(
                ui,
                &mut text,
                &Palette::light(),
                id,
                BlockEditOptions {
                    focus: false,
                    cursor_byte: 5,
                    enter: EnterAction::SplitBlock,
                    replace: None,
                    show_context_menu: false,
                },
            );
        });

        let raw = egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut nav = None;
        let _ = context.run_ui(raw, |ui| {
            let output = show_block(
                ui,
                &mut text,
                &Palette::light(),
                id,
                BlockEditOptions {
                    focus: false,
                    cursor_byte: 5,
                    enter: EnterAction::SplitBlock,
                    replace: None,
                    show_context_menu: false,
                },
            );
            nav = output.nav;
        });

        assert_eq!(nav, Some(BlockNav::MergeNext));
        assert_eq!(text, "alpha");
    }

    fn run_list_key(
        text: &str,
        cursor_chars: usize,
        key: Key,
        modifiers: Modifiers,
    ) -> (egui::Context, String, Option<usize>, bool, Option<BlockNav>) {
        run_list_selection(
            text,
            CCursorRange::one(CCursor::new(cursor_chars)),
            key,
            modifiers,
        )
    }

    fn run_list_selection(
        text: &str,
        selection: CCursorRange,
        key: Key,
        modifiers: Modifiers,
    ) -> (egui::Context, String, Option<usize>, bool, Option<BlockNav>) {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let id = egui::Id::new("list_tab_editor");
        let mut text = text.to_owned();
        context.memory_mut(|memory| memory.request_focus(id));
        let mut state = egui::text_edit::TextEditState::default();
        state.cursor.set_char_range(Some(selection));
        state.store(&context, id);
        let cursor_byte = byte_index_at_char(&text, selection.primary.index.0);

        let _ = context.run_ui(egui::RawInput::default(), |ui| {
            let _ = show_block(
                ui,
                &mut text,
                &Palette::light(),
                id,
                BlockEditOptions {
                    focus: false,
                    cursor_byte,
                    enter: EnterAction::ContinueList,
                    replace: None,
                    show_context_menu: false,
                },
            );
        });

        let raw = egui::RawInput {
            modifiers,
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let mut changed = false;
        let mut nav = None;
        let _ = context.run_ui(raw, |ui| {
            let output = show_block(
                ui,
                &mut text,
                &Palette::light(),
                id,
                BlockEditOptions {
                    focus: false,
                    cursor_byte,
                    enter: EnterAction::ContinueList,
                    replace: None,
                    show_context_menu: false,
                },
            );
            changed = output.response.changed();
            nav = output.nav;
        });
        let state = egui::text_edit::TextEditState::load(&context, id).expect("editor state");
        let cursor = state.cursor.char_range().map(|range| range.primary.index.0);
        (context, text, cursor, changed, nav)
    }

    fn undo_block_edit(context: &egui::Context, text: &mut String) {
        let raw = egui::RawInput {
            events: vec![egui::Event::Key {
                key: Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            }],
            ..Default::default()
        };
        let cursor_byte = text.len();
        let _ = context.run_ui(raw, |ui| {
            let _ = show_block(
                ui,
                text,
                &Palette::light(),
                egui::Id::new("list_tab_editor"),
                BlockEditOptions {
                    focus: false,
                    cursor_byte,
                    enter: EnterAction::ContinueList,
                    replace: None,
                    show_context_menu: false,
                },
            );
        });
    }

    #[test]
    fn tab_indents_multiple_selected_list_lines() {
        let range = CCursorRange::two(CCursor::new(0), CCursor::new(11));
        let (context, text, cursor, changed, _) =
            run_list_selection("- one\n- two", range, Key::Tab, Modifiers::NONE);
        assert_eq!(text, "  - one\n  - two");
        assert_eq!(cursor, Some(15));
        assert!(changed);

        let mut text = text;
        undo_block_edit(&context, &mut text);
        assert_eq!(text, "- one\n- two");

        let range = CCursorRange::two(CCursor::new(0), CCursor::new(15));
        let (context, text, cursor, changed, _) =
            run_list_selection("  - one\n  - two", range, Key::Tab, Modifiers::SHIFT);
        assert_eq!(text, "- one\n- two");
        assert_eq!(cursor, Some(11));
        assert!(changed);

        let mut text = text;
        undo_block_edit(&context, &mut text);
        assert_eq!(text, "  - one\n  - two");
    }

    #[test]
    fn reports_draggable_list_items_and_reindents_their_subtrees() {
        let text = "- parent\n  - child\n- sibling";
        let items = list_drag_items(text);
        assert_eq!(
            items,
            vec![
                ListDragItem {
                    line_start: 0,
                    indent: 0,
                    subtree_end: 18
                },
                ListDragItem {
                    line_start: 9,
                    indent: 2,
                    subtree_end: 18
                },
                ListDragItem {
                    line_start: 19,
                    indent: 0,
                    subtree_end: 28
                },
            ]
        );

        let (result, cursor) = reindent_list_item(text, 0, 2).expect("reindent");
        assert_eq!(result, "  - parent\n    - child\n- sibling");
        assert_eq!(cursor, 4);
        assert_eq!(reindent_list_item(text, 0, 0), None);

        let nested = "  - parent\n    - child\n- sibling";
        let (result, cursor) = reindent_list_item(nested, 0, 0).expect("reindent");
        assert_eq!(result, "- parent\n  - child\n- sibling");
        assert_eq!(cursor, 2);

        let (result, cursor) = reindent_list_item("- [x] done", 0, 2).expect("reindent");
        assert_eq!(result, "  - [x] done");
        assert_eq!(cursor, 8);
    }

    #[test]
    fn moves_sibling_list_items_with_their_subtrees() {
        let text = "- A\n  - A1\n- B\n- C";
        let (result, cursor) =
            move_list_item(text, 0, 11, ListInsertSlot::AfterSubtree, 0).expect("move");
        assert_eq!(result, "- B\n- A\n  - A1\n- C");
        assert_eq!(cursor, 6);

        let (result, cursor) =
            move_list_item(text, 11, 0, ListInsertSlot::BeforeLine, 0).expect("move");
        assert_eq!(result, "- B\n- A\n  - A1\n- C");
        assert_eq!(cursor, 2);

        assert_eq!(
            move_list_item(text, 0, 11, ListInsertSlot::BeforeLine, 0),
            None
        );
        assert_eq!(
            move_list_item(text, 0, 0, ListInsertSlot::AfterSubtree, 0),
            None
        );
    }

    #[test]
    fn moves_list_items_across_parents() {
        let text = "- A\n  - A1\n- B\n  - B1";

        let (result, cursor) =
            move_list_item(text, 4, 11, ListInsertSlot::AfterSubtree, 0).expect("outdent");
        assert_eq!(result, "- A\n- B\n  - B1\n- A1");
        assert_eq!(cursor, 17);

        let (result, cursor) =
            move_list_item(text, 4, 15, ListInsertSlot::BeforeLine, 2).expect("move");
        assert_eq!(result, "- A\n- B\n  - A1\n  - B1");
        assert_eq!(cursor, 12);

        let (result, cursor) =
            move_list_item(text, 0, 11, ListInsertSlot::AsFirstChild, 2).expect("nest");
        assert_eq!(result, "- B\n  - A\n    - A1\n  - B1");
        assert_eq!(cursor, 8);

        let (result, cursor) =
            move_list_item("- A\n- X", 4, 0, ListInsertSlot::AsFirstChild, 2).expect("indent");
        assert_eq!(result, "- A\n  - X");
        assert_eq!(cursor, 8);

        assert_eq!(
            move_list_item(text, 15, 11, ListInsertSlot::AsFirstChild, 2),
            None
        );
        assert_eq!(
            move_list_item(text, 0, 4, ListInsertSlot::AfterSubtree, 0),
            None
        );
        assert_eq!(
            move_list_item("- A\n    - C", 0, 0, ListInsertSlot::AsFirstChild, 2),
            None
        );
    }

    #[test]
    fn block_replacement_replaces_text_with_undo() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let id = egui::Id::new("list_tab_editor");
        let mut text = "- one".to_owned();
        let replacement = BlockReplace {
            text: "- one\n  - child".to_owned(),
            cursor_byte: 4,
        };

        let mut changed = false;
        let mut cursor = 0;
        let _ = context.run_ui(egui::RawInput::default(), |ui| {
            let output = show_block(
                ui,
                &mut text,
                &Palette::light(),
                id,
                BlockEditOptions {
                    focus: false,
                    cursor_byte: 0,
                    enter: EnterAction::ContinueList,
                    replace: Some(replacement.clone()),
                    show_context_menu: false,
                },
            );
            changed = output.response.changed();
            cursor = output.cursor_byte;
        });

        assert_eq!(text, "- one\n  - child");
        assert_eq!(cursor, 4);
        assert!(changed);

        undo_block_edit(&context, &mut text);
        assert_eq!(text, "- one");
    }

    #[test]
    fn tab_indents_a_list_item_subtree() {
        let (context, text, cursor, changed) =
            run_list_tab("- parent\n  - child\n- sibling", 2, false);
        assert_eq!(text, "  - parent\n    - child\n- sibling");
        assert_eq!(cursor, Some(4));
        assert!(changed);

        let mut text = text;
        undo_block_edit(&context, &mut text);
        assert_eq!(text, "- parent\n  - child\n- sibling");
    }

    #[test]
    fn shift_tab_outdents_a_list_item_subtree() {
        let (context, text, cursor, changed) =
            run_list_tab("  - parent\n    - child\n- sibling", 4, true);
        assert_eq!(text, "- parent\n  - child\n- sibling");
        assert_eq!(cursor, Some(2));
        assert!(changed);

        let mut text = text;
        undo_block_edit(&context, &mut text);
        assert_eq!(text, "  - parent\n    - child\n- sibling");
    }

    #[test]
    fn shift_tab_at_top_level_leaves_child_items_alone() {
        let (_, text, cursor, changed) = run_list_tab("- parent\n  - child", 2, true);
        assert_eq!(text, "- parent\n  - child");
        assert_eq!(cursor, Some(2));
        assert!(!changed);
    }

    #[test]
    fn backspace_at_list_content_start_removes_marker_or_outdents() {
        let (context, text, cursor, changed, _) =
            run_list_key("- one", 2, Key::Backspace, Modifiers::NONE);
        assert_eq!(text, "one");
        assert_eq!(cursor, Some(0));
        assert!(changed);

        let mut text = text;
        undo_block_edit(&context, &mut text);
        assert_eq!(text, "- one");

        let (context, text, cursor, changed, _) =
            run_list_key("  - one", 4, Key::Backspace, Modifiers::NONE);
        assert_eq!(text, "- one");
        assert_eq!(cursor, Some(2));
        assert!(changed);

        let mut text = text;
        undo_block_edit(&context, &mut text);
        assert_eq!(text, "  - one");
    }

    #[test]
    fn backspace_removes_task_list_markers() {
        let (_, text, cursor, changed, _) =
            run_list_key("- [x] done", 6, Key::Backspace, Modifiers::NONE);
        assert_eq!(text, "done");
        assert_eq!(cursor, Some(0));
        assert!(changed);
    }

    #[test]
    fn backspace_on_an_empty_list_item_requests_exit() {
        let (_, text, _, _, nav) = run_list_key("- one\n- ", 8, Key::Backspace, Modifiers::NONE);
        assert_eq!(text, "- one\n- ");
        assert_eq!(
            nav,
            Some(BlockNav::ExitList {
                line_start: 6,
                line_end: 8
            })
        );
    }

    #[test]
    fn continues_nested_task_items_unchecked() {
        let text = "  - [x] done";
        assert_eq!(
            list_continuation(text, text.len()),
            Some((text.len(), "\n  - [ ] ".to_owned()))
        );
    }

    #[test]
    fn continues_ordered_lists_with_the_next_number() {
        assert_eq!(
            list_continuation("9. nine", 7),
            Some((7, "\n10. ".to_owned()))
        );
        assert_eq!(
            list_continuation("3) three", 8),
            Some((8, "\n4) ".to_owned()))
        );
    }

    #[test]
    fn does_not_continue_plain_text_or_marker_prefixes() {
        assert_eq!(list_continuation("plain text", 3), None);
        assert_eq!(list_continuation("- item", 1), None);
    }

    #[test]
    fn finds_link_target_only_inside_link_label() {
        let sample = "查看 [文档](https://example.com/a) 与 [本地](#标题)";
        let label = sample.find("文档").unwrap();
        assert_eq!(
            link_target_at(sample, label).as_deref(),
            Some("https://example.com/a")
        );
        assert_eq!(link_target_at(sample, sample.find("查看").unwrap()), None);
        assert_eq!(link_target_at(sample, sample.find("本地").unwrap()), None);
    }

    #[test]
    fn link_targets_ignore_surrounding_text_and_hidden_url() {
        let sample = "前文 [文档](https://example.com/a) 后文";
        let open = sample.find('[').unwrap();
        let close_bracket = sample.find("](").unwrap();
        let url = open + 1 + sample[open + 1..].find("](").unwrap() + 2;

        assert_eq!(link_target_at(sample, open - 1), None);
        assert_eq!(link_target_at(sample, open), None);
        assert_eq!(
            link_target_at(sample, open + 1),
            Some("https://example.com/a".to_owned())
        );
        assert_eq!(
            link_target_at(sample, close_bracket),
            Some("https://example.com/a".to_owned())
        );
        assert_eq!(link_target_at(sample, close_bracket + 1), None);
        assert_eq!(link_target_at(sample, url), None);
        assert_eq!(link_target_at(sample, sample.len() - 1), None);
    }

    #[test]
    fn alert_markers_do_not_turn_the_following_link_into_a_giant_target() {
        let sample = "> [!NOTE]\n> 查看 [文档](https://example.com)。";
        let link_open = sample.rfind('[').unwrap();
        assert_eq!(
            link_target_at(sample, sample.find("[!NOTE]").unwrap()),
            None
        );
        assert_eq!(link_target_at(sample, link_open), None);
        assert_eq!(
            link_target_at(sample, sample.find("文档").unwrap()),
            Some("https://example.com".to_owned())
        );
    }

    #[test]
    fn ignores_image_syntax_when_looking_for_links() {
        let sample = "图片 ![截图](assets/shot.png) 之后";
        let label = sample.find("截图").unwrap();
        assert_eq!(link_target_at(sample, label), None);
    }

    #[test]
    fn cjk_punctuation_never_breaks_at_the_wrong_end() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx);
        let _ = ctx.run_ui(egui::RawInput::default(), |_ui| {});

        let forbidden_start = "，。；：？！）］｝」』】》”’…—";
        let forbidden_end = "（［｛【《「『〈〔〖“‘";

        let mut sample = "甲乙丙丁，戊己庚辛，壬癸子丑。寅卯辰巳，午未申酉，戌亥。".repeat(4);
        sample.push_str("甲乙丙丁（戊己庚辛）壬癸子丑（寅卯辰巳）午未申酉。");

        let job = LayoutJob::simple(
            sample,
            FontId::new(BODY_SIZE, crate::fonts::document_family()),
            Color32::BLACK,
            140.0,
        );
        let galley = ctx.fonts_mut(|fonts| fonts.layout_job(job));
        let rows: Vec<String> = galley.rows.iter().map(|row| row.text()).collect();

        for row in &rows {
            if let Some(first) = row.chars().next() {
                assert!(
                    !forbidden_start.contains(first),
                    "wrapped row starts with punctuation: {row:?} in {rows:?}"
                );
            }
            if let Some(last) = row.chars().next_back() {
                assert!(
                    !forbidden_end.contains(last),
                    "wrapped row ends with opening punctuation: {row:?} in {rows:?}"
                );
            }
        }
    }

    #[test]
    fn invalid_cjk_emphasis_stays_literal_in_the_paragraph_view() {
        let sample = "这是**（重点）**内容";
        let palette = Palette::light();
        let job = preview_layout_job(sample, &palette, LayoutSizes::editor());

        let content = format_at(&job, sample.find("重点").unwrap());
        assert_eq!(content.font_id.family, crate::fonts::document_family());
        assert!(format_at(&job, sample.find("**").unwrap()).font_id.size > 1.0);
    }

    #[test]
    fn valid_emphasis_next_to_punctuation_still_renders() {
        let sample = "**加粗**（注）后文";
        let palette = Palette::light();
        let job = preview_layout_job(sample, &palette, LayoutSizes::editor());

        let content = format_at(&job, sample.find("加粗").unwrap());
        assert_eq!(
            content.font_id.family,
            crate::fonts::document_strong_family()
        );
        assert!(format_at(&job, sample.find("**").unwrap()).font_id.size < 1.0);
    }

    #[test]
    fn document_typography_matches_pdf_scale() {
        let sample = "# 标题\n\n正文";
        let palette = Palette::light();
        let job = preview_layout_job(sample, &palette, LayoutSizes::editor());
        let heading = format_at(&job, sample.find("标题").unwrap());
        let body = format_at(&job, sample.find("正文").unwrap());

        assert_eq!(
            heading.font_id.family,
            crate::fonts::document_strong_family()
        );
        assert_eq!(heading.font_id.size, crate::doc_style::HEADING_PX[0]);
        assert_eq!(
            heading.line_height,
            Some(crate::doc_style::HEADING_PX[0] * crate::doc_style::HEADING_LINE_HEIGHT)
        );
        assert_eq!(body.font_id.family, crate::fonts::document_family());
        assert_eq!(body.font_id.size, crate::doc_style::BODY_PX);
        assert_eq!(
            body.line_height,
            Some(crate::doc_style::BODY_PX * crate::doc_style::BODY_LINE_HEIGHT)
        );
    }

    #[test]
    fn bold_keeps_the_body_line_height_and_baseline() {
        let sample = "普通 **粗体 Bold** 与 `code` 正文";
        let palette = Palette::light();
        let job = preview_layout_job(sample, &palette, LayoutSizes::editor());
        let body = format_at(&job, sample.find("普通").unwrap());
        let bold = format_at(&job, sample.find("粗体").unwrap());
        let code = format_at(&job, sample.find("code").unwrap());
        assert_eq!(bold.font_id.size, body.font_id.size);
        assert_eq!(bold.line_height, body.line_height);
        assert_eq!(bold.valign, body.valign);
        assert_eq!(code.valign, egui::Align::Center);
        assert!(code.line_height.unwrap() < body.line_height.unwrap());
    }

    #[test]
    fn preview_job_hides_all_markers() {
        let sample = "# 标题\n\n正文 **粗体** 与 `code`，[链接](https://example.com)";
        let palette = Palette::light();
        let job = preview_layout_job(sample, &palette, LayoutSizes::editor());
        assert_eq!(job.text, sample);
        job.debug_sanity_check();

        assert!(format_at(&job, sample.find('#').unwrap()).font_id.size < 1.0);
        assert!(format_at(&job, sample.find("**").unwrap()).font_id.size < 1.0);
        assert!(format_at(&job, sample.find('`').unwrap()).font_id.size < 1.0);
        assert!(
            format_at(&job, sample.find("https://").unwrap())
                .font_id
                .size
                < 1.0
        );
        assert!(format_at(&job, sample.find("粗体").unwrap()).font_id.size > 1.0);
    }

    #[test]
    fn hides_heading_and_links_away_from_cursor_line() {
        let sample = "# 标题\n\n第一段 [链接](https://example.com)\n";
        let palette = Palette::light();
        let cursor = sample.find("第一段").unwrap() + 1;
        let job = layout_job(
            sample,
            &palette,
            None,
            Some(CursorHint {
                byte_offset: cursor,
            }),
        );
        assert_eq!(job.text, sample);
        job.debug_sanity_check();
        assert!(format_at(&job, sample.find('#').unwrap()).font_id.size < 1.0);
        assert!(
            format_at(&job, sample.find("https://").unwrap())
                .font_id
                .size
                < 1.0
        );
    }

    #[test]
    fn inline_format_toggles_bold_and_italic_without_corrupting_each_other() {
        let result = toggle_inline_format("hello", 1..4, InlineFormat::Bold).expect("bold");
        assert_eq!(result.text, "h**ell**o");
        assert_eq!(result.selection, 3..6);

        let removed =
            toggle_inline_format(&result.text, result.selection.clone(), InlineFormat::Bold)
                .expect("bold off");
        assert_eq!(removed.text, "hello");
        assert_eq!(removed.selection, 1..4);

        let italic = toggle_inline_format("a**b**c", 3..4, InlineFormat::Italic).expect("italic");
        assert_eq!(italic.text, "a***b***c");
        let removed_italic =
            toggle_inline_format(&italic.text, italic.selection.clone(), InlineFormat::Italic)
                .expect("italic off");
        assert_eq!(removed_italic.text, "a**b**c");
        assert_eq!(removed_italic.selection, 3..4);
    }

    #[test]
    fn inline_format_wraps_underline_and_code() {
        let underline = toggle_inline_format("hello", 1..4, InlineFormat::Underline).expect("u");
        assert_eq!(underline.text, "h<u>ell</u>o");
        let removed = toggle_inline_format(
            &underline.text,
            underline.selection.clone(),
            InlineFormat::Underline,
        )
        .expect("u off");
        assert_eq!(removed.text, "hello");

        let code = toggle_inline_format("hello", 1..4, InlineFormat::Code).expect("code");
        assert_eq!(code.text, "h`ell`o");
        let removed = toggle_inline_format(&code.text, code.selection.clone(), InlineFormat::Code)
            .expect("code off");
        assert_eq!(removed.text, "hello");
    }

    #[test]
    fn inline_format_wraps_superscript_and_subscript() {
        let sup = toggle_inline_format("x2", 1..2, InlineFormat::Superscript).expect("sup");
        assert_eq!(sup.text, "x<sup>2</sup>");
        let removed =
            toggle_inline_format(&sup.text, sup.selection.clone(), InlineFormat::Superscript)
                .expect("sup off");
        assert_eq!(removed.text, "x2");

        let sub = toggle_inline_format("H2O", 1..2, InlineFormat::Subscript).expect("sub");
        assert_eq!(sub.text, "H<sub>2</sub>O");
        let removed =
            toggle_inline_format(&sub.text, sub.selection.clone(), InlineFormat::Subscript)
                .expect("sub off");
        assert_eq!(removed.text, "H2O");
    }

    #[test]
    fn preview_raises_superscript_and_lowers_subscript() {
        let palette = Palette::light();
        let sample = "H^2^O 与 CO~2~";
        let job = preview_layout_job(sample, &palette, LayoutSizes::editor());
        let sup = format_at(&job, sample.find('2').unwrap());
        assert!(sup.font_id.size < BODY_SIZE);
        assert_eq!(sup.valign, egui::Align::Min);
        let sub = format_at(&job, sample.rfind('2').unwrap());
        assert!(sub.font_id.size < BODY_SIZE);
        assert_eq!(sub.valign, egui::Align::Max);
        assert!(format_at(&job, sample.find('^').unwrap()).font_id.size < 1.0);
        assert!(format_at(&job, sample.find('~').unwrap()).font_id.size < 1.0);
    }

    #[test]
    fn footnote_references_are_raised_and_their_syntax_is_hidden() {
        let palette = Palette::light();
        let sample = "正文[^1] 与 [^note] 结束";
        let job = preview_layout_job(sample, &palette, LayoutSizes::editor());
        let numeric = format_at(&job, sample.find('1').unwrap());
        assert!(numeric.font_id.size < BODY_SIZE);
        assert_eq!(numeric.valign, egui::Align::Min);
        let bracket = format_at(&job, sample.find("[^").unwrap());
        assert!(bracket.font_id.size < 1.0);
        let word = format_at(&job, sample.find("note").unwrap());
        assert_eq!(word.valign, egui::Align::Min);
    }

    #[test]
    fn underline_tags_are_concealed_and_styled_in_preview() {
        let palette = Palette::light();
        let sample = "正文 <u>下划线</u> 文本";
        let job = preview_layout_job(sample, &palette, LayoutSizes::editor());
        assert_eq!(job.text, sample);
        let content = format_at(&job, sample.find("下划线").unwrap());
        assert!(content.underline.width > 0.0);
        let tag = format_at(&job, sample.find("<u>").unwrap());
        assert!(tag.font_id.size < 1.0);
        assert_eq!(tag.color, Color32::TRANSPARENT);
    }

    #[test]
    fn inline_code_shares_the_body_baseline() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx);
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            let palette = Palette::light();
            let mut job = LayoutJob::default();
            job.append("正文", 0.0, base_format(BODY_SIZE, palette.text));
            job.append(
                "code",
                0.0,
                inline_code_format(BODY_SIZE * crate::doc_style::INLINE_CODE_SCALE, &palette),
            );
            job.append("正文", 0.0, base_format(BODY_SIZE, palette.text));
            let galley = ui.ctx().fonts_mut(|fonts| fonts.layout_job(job));
            let row = &galley.rows[0];
            let body = &row.glyphs[0];
            let code = &row.glyphs[2];
            // Centered smaller fonts sit within a few px of the baseline,
            // depending on system font ascent metrics.
            assert!(
                (body.pos.y - code.pos.y).abs() <= 4.0,
                "body baseline {} vs inline code baseline {}",
                body.pos.y,
                code.pos.y
            );
        });
    }

    #[test]
    fn block_edit_markers_are_muted() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx);
        let palette = Palette::light();
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            let heading = build_layout_job(
                "# 标题",
                &palette,
                None,
                Some(CursorHint { byte_offset: 0 }),
                false,
                LayoutMode::Block,
                LayoutSizes::editor(),
            );
            assert_eq!(format_at(&heading, 0).color, palette.faint);
            assert_eq!(format_at(&heading, 2).color, palette.strong);

            let bold = build_layout_job(
                "**粗体**",
                &palette,
                None,
                Some(CursorHint { byte_offset: 3 }),
                false,
                LayoutMode::Block,
                LayoutSizes::editor(),
            );
            assert_eq!(format_at(&bold, 0).color, palette.faint);
            assert_eq!(format_at(&bold, 8).color, palette.faint);
            assert_eq!(format_at(&bold, 3).color, palette.strong);

            let list = build_layout_job(
                "- 项目",
                &palette,
                None,
                Some(CursorHint { byte_offset: 3 }),
                false,
                LayoutMode::Block,
                LayoutSizes::editor(),
            );
            assert_eq!(format_at(&list, 0).color, palette.faint);
        });
    }

    #[test]
    fn word_copy_uses_the_selection_else_the_whole_scope() {
        let text = "开头 hello **world** 结尾";
        assert_eq!(markdown_for_word(text, None), text);

        let start = "开头 hello ".chars().count();
        let end = "开头 hello **world**".chars().count();
        let selection = CCursorRange::two(CCursor::new(start), CCursor::new(end));
        assert_eq!(markdown_for_word(text, Some(selection)), "**world**");

        let collapsed = CCursorRange::one(CCursor::new(2));
        assert_eq!(markdown_for_word(text, Some(collapsed)), text);
    }

    #[test]
    fn right_click_keeps_a_selection_under_the_pointer() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx);
        let palette = Palette::light();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 400.0));
        let id = egui::Id::new("right_click_selection");
        let mut text = "hello world".to_owned();
        ctx.memory_mut(|memory| memory.request_focus(id));
        let selection = CCursorRange::two(CCursor::new(1), CCursor::new(5));
        let mut state = egui::text_edit::TextEditState::default();
        state.cursor.set_char_range(Some(selection));
        state.store(&ctx, id);

        let mut galley = None;
        let mut galley_pos = egui::Pos2::ZERO;
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let output = show_block(
                    ui,
                    &mut text,
                    &palette,
                    id,
                    BlockEditOptions {
                        focus: false,
                        cursor_byte: 0,
                        enter: EnterAction::Newline,
                        replace: None,
                        show_context_menu: true,
                    },
                );
                galley = Some(output.galley);
                galley_pos = output.galley_pos;
            },
        );
        let galley = galley.expect("galley");
        let inside = galley.pos_from_cursor(CCursor::new(3)).center() + galley_pos.to_vec2();

        for events in [
            vec![egui::Event::PointerMoved(inside)],
            vec![egui::Event::PointerButton {
                pos: inside,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: inside,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            let _ = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = show_block(
                        ui,
                        &mut text,
                        &palette,
                        id,
                        BlockEditOptions {
                            focus: false,
                            cursor_byte: 0,
                            enter: EnterAction::Newline,
                            replace: None,
                            show_context_menu: true,
                        },
                    );
                },
            );
        }

        let range = egui::text_edit::TextEditState::load(&ctx, id)
            .and_then(|state| state.cursor.char_range())
            .expect("cursor range");
        assert_eq!(range.primary.index.0, 5);
        assert_eq!(range.secondary.index.0, 1);
    }

    #[test]
    fn right_click_outside_a_selection_moves_the_caret() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx);
        let palette = Palette::light();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 400.0));
        let id = egui::Id::new("right_click_outside");
        let mut text = "hello world".to_owned();
        ctx.memory_mut(|memory| memory.request_focus(id));
        let mut state = egui::text_edit::TextEditState::default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::two(CCursor::new(1), CCursor::new(5))));
        state.store(&ctx, id);

        let mut galley = None;
        let mut galley_pos = egui::Pos2::ZERO;
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let output = show_block(
                    ui,
                    &mut text,
                    &palette,
                    id,
                    BlockEditOptions {
                        focus: false,
                        cursor_byte: 0,
                        enter: EnterAction::Newline,
                        replace: None,
                        show_context_menu: true,
                    },
                );
                galley = Some(output.galley);
                galley_pos = output.galley_pos;
            },
        );
        let galley = galley.expect("galley");
        let outside = galley.pos_from_cursor(CCursor::new(9)).center() + galley_pos.to_vec2();

        for events in [
            vec![egui::Event::PointerMoved(outside)],
            vec![egui::Event::PointerButton {
                pos: outside,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            let _ = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = show_block(
                        ui,
                        &mut text,
                        &palette,
                        id,
                        BlockEditOptions {
                            focus: false,
                            cursor_byte: 0,
                            enter: EnterAction::Newline,
                            replace: None,
                            show_context_menu: true,
                        },
                    );
                },
            );
        }

        let range = egui::text_edit::TextEditState::load(&ctx, id)
            .and_then(|state| state.cursor.char_range())
            .expect("cursor range");
        assert_eq!(range.primary.index.0, 9);
        assert_eq!(range.secondary.index.0, 9);
    }

    #[test]
    fn line_commands_follow_vscode_line_semantics() {
        let text = "one\ntwo\nthree";
        let cursor = CCursorRange::one(CCursor::new(5));

        let moved_up = line_edit(text, cursor, LineCommand::MoveUp).expect("move up");
        assert_eq!(moved_up.text, "two\none\nthree");
        assert_eq!(moved_up.selection.primary.index.0, 1);

        let moved_down = line_edit(text, cursor, LineCommand::MoveDown).expect("move down");
        assert_eq!(moved_down.text, "one\nthree\ntwo");
        assert_eq!(moved_down.selection.primary.index.0, 11);

        let copied_up = line_edit(text, cursor, LineCommand::CopyUp).expect("copy up");
        assert_eq!(copied_up.text, "one\ntwo\ntwo\nthree");
        assert_eq!(copied_up.selection.primary.index.0, 5);

        let copied_down = line_edit(text, cursor, LineCommand::CopyDown).expect("copy down");
        assert_eq!(copied_down.text, "one\ntwo\ntwo\nthree");
        assert_eq!(copied_down.selection.primary.index.0, 9);

        let deleted = line_edit(text, cursor, LineCommand::Delete).expect("delete");
        assert_eq!(deleted.text, "one\nthree");
        assert_eq!(deleted.selection.primary.index.0, 4);

        let selected = line_edit(text, cursor, LineCommand::Select).expect("select");
        assert_eq!(selected.text, text);
        assert_eq!(selected.selection.sorted_cursors()[0].index.0, 4);
        assert_eq!(selected.selection.sorted_cursors()[1].index.0, 8);

        let above = line_edit(text, cursor, LineCommand::InsertAbove).expect("insert above");
        assert_eq!(above.text, "one\n\ntwo\nthree");
        assert_eq!(above.selection.primary.index.0, 4);

        let below = line_edit(text, cursor, LineCommand::InsertBelow).expect("insert below");
        assert_eq!(below.text, "one\ntwo\n\nthree");
        assert_eq!(below.selection.primary.index.0, 8);
    }

    #[test]
    fn line_commands_handle_cjk_and_indentation() {
        let text = "甲\n  乙\n丙";
        let cursor = CCursorRange::one(CCursor::new(3));
        let below = line_edit(text, cursor, LineCommand::InsertBelow).expect("insert below");
        assert_eq!(below.text, "甲\n  乙\n  \n丙");
        assert_eq!(below.selection.primary.index.0, 8);

        let above = line_edit(text, cursor, LineCommand::InsertAbove).expect("insert above");
        assert_eq!(above.text, "甲\n  \n  乙\n丙");
        assert_eq!(above.selection.primary.index.0, 4);

        let selected = line_edit(text, cursor, LineCommand::Select).expect("select");
        assert_eq!(selected.selection.sorted_cursors()[0].index.0, 2);
        assert_eq!(selected.selection.sorted_cursors()[1].index.0, 6);
    }

    #[test]
    fn alt_down_moves_the_current_line_in_the_block_editor() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx);
        let palette = Palette::light();
        let id = egui::Id::new("line_shortcut_editor");
        let mut text = "one\ntwo\nthree".to_owned();
        ctx.memory_mut(|memory| memory.request_focus(id));
        let mut state = egui::text_edit::TextEditState::default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(5))));
        state.store(&ctx, id);

        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = show_block(
                ui,
                &mut text,
                &palette,
                id,
                BlockEditOptions {
                    focus: false,
                    cursor_byte: 0,
                    enter: EnterAction::Newline,
                    replace: None,
                    show_context_menu: false,
                },
            );
        });

        let mut cursor_byte = None;
        let _ = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: Key::ArrowDown,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::ALT,
                }],
                ..Default::default()
            },
            |ui| {
                let output = show_block(
                    ui,
                    &mut text,
                    &palette,
                    id,
                    BlockEditOptions {
                        focus: false,
                        cursor_byte: 0,
                        enter: EnterAction::Newline,
                        replace: None,
                        show_context_menu: false,
                    },
                );
                cursor_byte = Some(output.cursor_byte);
            },
        );

        assert_eq!(text, "one\nthree\ntwo");
        assert_eq!(cursor_byte, Some(11));
    }

    #[test]
    fn alt_down_moves_the_current_line_in_the_source_editor() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx);
        let palette = Palette::light();
        let doc_version = 1;
        let id = egui::Id::new(("markdown_editor", doc_version));
        let mut text = "one\ntwo\nthree".to_owned();
        ctx.memory_mut(|memory| memory.request_focus(id));
        let mut state = egui::text_edit::TextEditState::default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(5))));
        state.store(&ctx, id);

        for events in [
            Vec::new(),
            vec![egui::Event::Key {
                key: Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::ALT,
            }],
        ] {
            let _ = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = show(ui, &mut text, &palette, doc_version, false, None, &[], None);
                },
            );
        }

        assert_eq!(text, "one\nthree\ntwo");
        let range = egui::text_edit::TextEditState::load(&ctx, id)
            .and_then(|state| state.cursor.char_range())
            .expect("selection");
        assert_eq!(range.primary.index.0, 11);
    }

    #[test]
    fn cmd_l_selects_the_current_line_in_the_block_editor() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx);
        let palette = Palette::light();
        let id = egui::Id::new("select_line_shortcut");
        let mut text = "one\ntwo\nthree".to_owned();
        ctx.memory_mut(|memory| memory.request_focus(id));
        let mut state = egui::text_edit::TextEditState::default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(5))));
        state.store(&ctx, id);

        for events in [
            Vec::new(),
            vec![egui::Event::Key {
                key: Key::L,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            }],
        ] {
            let _ = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = show_block(
                        ui,
                        &mut text,
                        &palette,
                        id,
                        BlockEditOptions {
                            focus: false,
                            cursor_byte: 0,
                            enter: EnterAction::Newline,
                            replace: None,
                            show_context_menu: false,
                        },
                    );
                },
            );
        }

        let range = egui::text_edit::TextEditState::load(&ctx, id)
            .and_then(|state| state.cursor.char_range())
            .expect("selection");
        assert_eq!(range.sorted_cursors()[0].index.0, 4);
        assert_eq!(range.sorted_cursors()[1].index.0, 8);
    }

    #[test]
    fn line_shortcuts_are_undoable() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx);
        let palette = Palette::light();
        let id = egui::Id::new("line_shortcut_undo");
        let mut text = "one\ntwo\nthree".to_owned();
        ctx.memory_mut(|memory| memory.request_focus(id));
        let mut state = egui::text_edit::TextEditState::default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(5))));
        state.store(&ctx, id);

        let run = |text: &mut String, events: Vec<egui::Event>| {
            let _ = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = show_block(
                        ui,
                        text,
                        &palette,
                        id,
                        BlockEditOptions {
                            focus: false,
                            cursor_byte: 0,
                            enter: EnterAction::Newline,
                            replace: None,
                            show_context_menu: false,
                        },
                    );
                },
            );
        };

        run(&mut text, Vec::new());
        run(
            &mut text,
            vec![egui::Event::Key {
                key: Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::ALT,
            }],
        );
        assert_eq!(text, "one\nthree\ntwo");

        run(
            &mut text,
            vec![egui::Event::Key {
                key: Key::Z,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            }],
        );
        assert_eq!(text, "one\ntwo\nthree");
    }

    #[test]
    fn source_line_numbers_use_intervals_and_the_active_line() {
        assert!(source_line_number_visible(1, 31));
        assert!(source_line_number_visible(10, 31));
        assert!(source_line_number_visible(20, 31));
        assert!(source_line_number_visible(30, 31));
        assert!(source_line_number_visible(31, 31));
        assert!(!source_line_number_visible(2, 31));
        assert!(!source_line_number_visible(11, 31));
        assert!(!source_line_number_visible(29, 31));
    }

    #[test]
    fn source_mode_uses_syntax_colors_and_highlights_fenced_code() {
        let palette = Palette::light();
        let theme = SourceTheme::from_palette(&palette);
        let sample = "# 标题\n\n- 项目\n\n[链接](https://example.com) 与 **粗体** 和 `code`\n\n```rust\nfn main() {}\n```";
        let job = source_layout_job(sample, &palette, None);

        assert_eq!(
            format_at(&job, sample.find("标题").unwrap()).color,
            theme.heading
        );
        assert_eq!(format_at(&job, sample.find('-').unwrap()).color, theme.list);
        assert_eq!(
            format_at(&job, sample.find("链接").unwrap()).color,
            theme.link
        );
        assert_eq!(
            format_at(&job, sample.find("粗体").unwrap()).color,
            palette.strong
        );
        assert_eq!(
            format_at(&job, sample.find("code").unwrap()).color,
            palette.code
        );

        let function = format_at(&job, sample.rfind("fn").unwrap());
        assert_eq!(function.font_id.family, FontFamily::Monospace);
        assert_eq!(function.font_id.size, SOURCE_CODE_SIZE);
        assert_ne!(function.color, palette.code);
        assert_ne!(
            function.color,
            format_at(&job, sample.rfind("main").unwrap()).color
        );
    }

    #[test]
    fn block_mode_highlights_fenced_code_and_conceals_fences() {
        let palette = Palette::light();
        let sample = "```rust\nfn main() {}\n```";
        let job = layout_job(
            sample,
            &palette,
            None,
            Some(CursorHint {
                byte_offset: sample.find("main").unwrap(),
            }),
        );

        assert_eq!(job.text, sample);
        let hidden_fence = format_at(&job, 0);
        assert_eq!(hidden_fence.color, Color32::TRANSPARENT);
        assert!(hidden_fence.font_id.size < 1.0);

        let function = format_at(&job, sample.find("fn").unwrap());
        assert_eq!(function.font_id.family, FontFamily::Monospace);
        assert_eq!(function.font_id.size, CODE_SIZE);
        assert_ne!(function.color, palette.code);
        assert_ne!(
            function.color,
            format_at(&job, sample.find("main").unwrap()).color
        );
    }

    #[test]
    fn block_mode_reveals_the_fence_on_the_cursor_line() {
        let palette = Palette::light();
        let sample = "```rust\nfn main() {}\n```";
        let job = layout_job(sample, &palette, None, Some(CursorHint { byte_offset: 1 }));
        let fence = format_at(&job, 0);
        assert_ne!(fence.color, Color32::TRANSPARENT);
        assert_eq!(fence.font_id.size, CODE_SIZE);
        assert_eq!(fence.font_id.family, FontFamily::Monospace);
    }

    #[test]
    fn block_mode_falls_back_for_language_less_fences() {
        let palette = Palette::light();
        let sample = "```\nplain\n```";
        let job = layout_job(
            sample,
            &palette,
            None,
            Some(CursorHint {
                byte_offset: sample.find("plain").unwrap(),
            }),
        );
        let format = format_at(&job, sample.find("plain").unwrap());
        assert_eq!(format.font_id.family, FontFamily::Monospace);
        assert_eq!(format.color, palette.code);
    }

    #[test]
    fn closing_fence_enter_only_triggers_for_closed_code_blocks() {
        let closed = "```rust\nfn main() {}\n```";
        assert!(closing_fence_enter(closed, closed.len()));
        assert!(!closing_fence_enter(closed, closed.len() - 1));
        assert!(!closing_fence_enter("```rust", 7));
        assert!(!closing_fence_enter("```rust\nfn main() {}", 20));
        assert!(!closing_fence_enter("text\n```", 8));
        assert!(closing_fence_enter("```\ncode\n```\n", 12));
    }

    #[test]
    fn source_mode_handles_unknown_and_unlabelled_fences() {
        let palette = Palette::light();
        for sample in ["```unknownlang\nfoo\n```", "```\nfoo\n```"] {
            let job = source_layout_job(sample, &palette, None);
            let format = format_at(&job, sample.find("foo").unwrap());
            assert_eq!(format.font_id.family, FontFamily::Monospace);
            assert_eq!(format.color, palette.code);
        }
    }

    fn format_at(job: &LayoutJob, byte: usize) -> &TextFormat {
        &job.sections
            .iter()
            .find(|section| section.byte_range.start.0 <= byte && byte < section.byte_range.end.0)
            .expect("section at byte")
            .format
    }
}
