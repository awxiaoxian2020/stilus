use std::cell::RefCell;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Layout, Margin, Rect,
    Sense, Stroke, TextStyle, Vec2,
};

use crate::app::{
    Action, ActiveBlock, CrossSelection, EmphasisPopup, EmphasisTarget, FileOpDialog, InlineRename,
    ListDragState, SidebarTab, StilusApp, ToastKind, UpdateDownloadState, ViewMode, WysiwygState,
};
use crate::document::{Block, BlockKind};
use crate::drawio;
use crate::editor;
use crate::emphasis;
use crate::format::{MarkdownCommand, SelectionScope, SelectionTarget};
use crate::i18n::{self, LanguagePref};
use crate::keymap::{KeyAction, KeyBinding, KeyName};
use crate::markdown;
use crate::math;
use crate::table::{CellPos, TableAlign, TableEditor};
use crate::theme::{self, Palette, ThemePref};
use crate::update;
use crate::workspace::{self, FileNode};

pub(crate) fn hover_tip(response: egui::Response, text: impl std::fmt::Display) -> egui::Response {
    response.on_hover_ui(|ui| {
        ui.set_max_width(320.0);
        let mut job = egui::text::LayoutJob::single_section(
            text.to_string(),
            egui::TextFormat {
                font_id: egui::FontId::new(12.0, egui::FontFamily::Proportional),
                color: ui.visuals().text_color(),
                ..Default::default()
            },
        );
        job.wrap.max_width = ui.available_width();
        job.wrap.break_anywhere = true;
        ui.add(egui::Label::new(job));
    })
}

pub(crate) fn render(app: &mut StilusApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();

    app.flush_pending_input(&ctx);
    app.poll_disk_changes(&ctx);
    app.handle_shortcuts(&ctx);
    app.handle_close_request(&ctx);
    app.maybe_autosave();
    app.process_native_open_events(&ctx);
    app.poll_update_check(&ctx);
    app.poll_update_download(&ctx);

    let palette = theme::current(&ctx);
    #[cfg(not(target_os = "macos"))]
    toolbar(app, ui, &palette);
    status_bar(app, ui, &palette);
    if app.show_sidebar {
        sidebar(app, ui, &palette);
    }
    if app.find.open {
        find_bar(app, ui, &palette);
    }
    main_area(app, ui, &palette);

    app.process_actions(&ctx);
    overlays(app, &ctx, &palette);
    app.update_title(&ctx);

    if let Some(deadline) = app.autosave_at {
        let wait = deadline
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(50));
        ctx.request_repaint_after(wait);
    }
    if app.toast.is_some() {
        ctx.request_repaint_after(Duration::from_millis(150));
    }
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn toolbar(app: &mut StilusApp, ui: &mut egui::Ui, palette: &Palette) {
    egui::Panel::top("stilus_toolbar")
        .frame(
            egui::Frame::new()
                .fill(palette.sidebar_bg)
                .inner_margin(Margin::symmetric(12, 6)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let sidebar_hint = if app.show_sidebar {
                    crate::tr!("隐藏侧栏", "Hide sidebar")
                } else {
                    crate::tr!("显示侧栏", "Show sidebar")
                };
                if hover_tip(
                    ui.add(
                        egui::Button::new(
                            egui::RichText::new(crate::tr!("侧栏", "Sidebar")).size(11.5),
                        )
                        .frame(false),
                    ),
                    sidebar_hint,
                )
                .clicked()
                {
                    app.actions.push(Action::ToggleSidebar);
                }
                ui.add_space(4.0);

                #[cfg(not(target_os = "macos"))]
                {
                    app_menu(app, ui, palette);
                    ui.add_space(4.0);
                }

                let marker = if app.doc.dirty { "● " } else { "" };
                let title = format!("{marker}{}", app.doc.display_name());
                let title_width = ui.available_width().max(100.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(title_width, 20.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(title).size(13.0).color(palette.strong),
                            )
                            .truncate(),
                        );
                    },
                );
            });
        });
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn menu_entry(ui: &mut egui::Ui, label: &str, shortcut: Option<egui::KeyboardShortcut>) -> bool {
    let mut button = egui::Button::new(label);
    if let Some(shortcut) = shortcut {
        button = button.shortcut_text(ui.ctx().format_shortcut(&shortcut));
    }
    ui.add(button).clicked()
}

#[derive(Clone, Copy)]
enum MenuIcon {
    Folder,
    File,
    Copy,
    Rename,
    Delete,
}

fn menu_row_background(
    ui: &egui::Ui,
    rect: Rect,
    palette: &Palette,
    selected: bool,
    hovered: bool,
) {
    let fill = if selected {
        Some(palette.active)
    } else if hovered {
        Some(palette.hover)
    } else {
        None
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    }
}

fn menu_icon_item(
    ui: &mut egui::Ui,
    palette: &Palette,
    width: f32,
    icon: MenuIcon,
    label: &str,
    danger: bool,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click());
    menu_row_background(ui, rect, palette, false, response.hovered());
    let color = if danger { palette.danger } else { palette.text };
    let icon_color = if danger {
        palette.danger
    } else {
        palette.muted
    };
    let painter = ui.painter().with_clip_rect(rect);
    paint_menu_icon(
        &painter,
        icon,
        egui::pos2(rect.left() + 14.0, rect.center().y),
        icon_color,
    );
    painter.text(
        egui::pos2(rect.left() + 28.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        color,
    );
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn checkable_menu_item(
    ui: &mut egui::Ui,
    palette: &Palette,
    width: f32,
    label: &str,
    checked: bool,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click());
    menu_row_background(ui, rect, palette, checked, response.hovered());
    let painter = ui.painter().with_clip_rect(rect);
    let color = if checked {
        palette.strong
    } else {
        palette.text
    };
    painter.text(
        egui::pos2(rect.left() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        color,
    );
    if checked {
        let stroke = Stroke::new(1.6, palette.accent);
        let tip = egui::pos2(rect.right() - 15.0, rect.center().y);
        painter.line_segment(
            [
                egui::pos2(tip.x - 3.0, tip.y),
                egui::pos2(tip.x - 0.5, tip.y + 3.0),
            ],
            stroke,
        );
        painter.line_segment(
            [
                egui::pos2(tip.x - 0.5, tip.y + 3.0),
                egui::pos2(tip.x + 4.0, tip.y - 3.5),
            ],
            stroke,
        );
    }
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn paint_menu_icon(painter: &egui::Painter, icon: MenuIcon, center: egui::Pos2, color: Color32) {
    let (x, y) = (center.x, center.y);
    match icon {
        MenuIcon::Folder => paint_folder_icon(painter, x, y, color),
        MenuIcon::File => paint_file_icon(painter, x, y, color),
        MenuIcon::Copy => {
            let stroke = Stroke::new(1.2, color);
            painter.rect_stroke(
                Rect::from_min_max(egui::pos2(x - 6.0, y - 5.0), egui::pos2(x + 1.0, y + 3.0)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_stroke(
                Rect::from_min_max(egui::pos2(x - 2.0, y - 2.0), egui::pos2(x + 5.0, y + 5.0)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        MenuIcon::Rename => {
            painter.line_segment(
                [egui::pos2(x - 4.5, y + 4.5), egui::pos2(x + 4.5, y - 4.5)],
                Stroke::new(1.8, color),
            );
            painter.line_segment(
                [egui::pos2(x - 4.5, y + 4.5), egui::pos2(x - 1.2, y + 3.4)],
                Stroke::new(1.2, color),
            );
        }
        MenuIcon::Delete => {
            let stroke = Stroke::new(1.2, color);
            painter.rect_stroke(
                Rect::from_min_max(egui::pos2(x - 4.0, y - 2.5), egui::pos2(x + 4.0, y + 5.0)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.line_segment(
                [egui::pos2(x - 5.5, y - 4.0), egui::pos2(x + 5.5, y - 4.0)],
                Stroke::new(1.6, color),
            );
            painter.line_segment(
                [egui::pos2(x - 1.5, y - 5.5), egui::pos2(x + 1.5, y - 5.5)],
                stroke,
            );
            painter.line_segment(
                [egui::pos2(x - 1.5, y - 0.5), egui::pos2(x - 1.5, y + 3.5)],
                stroke,
            );
            painter.line_segment(
                [egui::pos2(x + 1.5, y - 0.5), egui::pos2(x + 1.5, y + 3.5)],
                stroke,
            );
        }
    }
}

fn menu_shortcut(app: &StilusApp, action: KeyAction) -> Option<egui::KeyboardShortcut> {
    app.keymap.get(action).map(|binding| binding.to_egui())
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn app_menu(app: &mut StilusApp, ui: &mut egui::Ui, palette: &Palette) {
    use egui::{Key, KeyboardShortcut, Modifiers};

    let shortcut = |modifiers: Modifiers, key: Key| Some(KeyboardShortcut::new(modifiers, key));

    ui.menu_button(crate::tr!("文件", "File"), |ui| {
        if menu_entry(ui, crate::tr!("打开文件…", "Open File…"), None) {
            app.actions.push(Action::OpenFileDialog);
            ui.close();
        }
        if menu_entry(
            ui,
            crate::tr!("打开文件夹…", "Open Folder…"),
            menu_shortcut(app, KeyAction::OpenFolder),
        ) {
            app.actions.push(Action::OpenFolderDialog);
            ui.close();
        }
        if menu_entry(
            ui,
            crate::tr!("新建文件", "New File"),
            menu_shortcut(app, KeyAction::NewFile),
        ) {
            app.actions.push(Action::NewFile);
            ui.close();
        }
        ui.separator();
        if menu_entry(
            ui,
            crate::tr!("保存", "Save"),
            menu_shortcut(app, KeyAction::Save),
        ) {
            app.actions.push(Action::Save);
            ui.close();
        }
        if menu_entry(
            ui,
            crate::tr!("另存为…", "Save As…"),
            menu_shortcut(app, KeyAction::SaveAs),
        ) {
            app.actions.push(Action::SaveAs);
            ui.close();
        }
        if menu_entry(
            ui,
            crate::tr!("导出 PDF…", "Export PDF…"),
            menu_shortcut(app, KeyAction::ExportPdf),
        ) {
            app.actions.push(Action::ExportPdf);
            ui.close();
        }
        if menu_entry(ui, crate::tr!("导出 Word…", "Export Word…"), None) {
            app.actions.push(Action::ExportWord);
            ui.close();
        }
        if menu_entry(
            ui,
            crate::tr!("导出 ZIP（含图片）…", "Export ZIP (with Images)…"),
            None,
        ) {
            app.actions.push(Action::ExportZip);
            ui.close();
        }
        ui.separator();
        if menu_entry(
            ui,
            crate::tr!("设置…", "Settings…"),
            shortcut(Modifiers::COMMAND, Key::Comma),
        ) {
            app.actions.push(Action::ShowSettings);
            ui.close();
        }
        if menu_entry(
            ui,
            crate::tr!("退出", "Quit"),
            menu_shortcut(app, KeyAction::Quit),
        ) {
            app.actions.push(Action::Quit);
            ui.close();
        }
    });
    ui.menu_button(crate::tr!("编辑", "Edit"), |ui| {
        if menu_entry(
            ui,
            crate::tr!("撤销", "Undo"),
            shortcut(Modifiers::COMMAND, Key::Z),
        ) {
            app.actions.push(Action::Undo);
            ui.close();
        }
        if menu_entry(
            ui,
            crate::tr!("重做", "Redo"),
            shortcut(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z),
        ) {
            app.actions.push(Action::Redo);
            ui.close();
        }
        ui.separator();
        if menu_entry(
            ui,
            crate::tr!("剪切", "Cut"),
            shortcut(Modifiers::COMMAND, Key::X),
        ) {
            app.actions.push(Action::Cut);
            ui.close();
        }
        if menu_entry(
            ui,
            crate::tr!("复制", "Copy"),
            shortcut(Modifiers::COMMAND, Key::C),
        ) {
            app.actions.push(Action::Copy);
            ui.close();
        }
        if menu_entry(
            ui,
            crate::tr!("粘贴", "Paste"),
            shortcut(Modifiers::COMMAND, Key::V),
        ) {
            app.actions.push(Action::Paste);
            ui.close();
        }
        ui.separator();
        if menu_entry(
            ui,
            crate::tr!("查找与替换…", "Find and Replace…"),
            menu_shortcut(app, KeyAction::Find),
        ) {
            app.actions.push(Action::OpenFind);
            ui.close();
        }
        ui.separator();
        if menu_entry(ui, crate::tr!("修复强调标记", "Fix Emphasis"), None) {
            app.actions.push(Action::FixEmphasis);
            ui.close();
        }
    });
    ui.menu_button(crate::tr!("格式", "Format"), |ui| {
        markdown_format_menu(app, ui);
    });
    ui.menu_button(crate::tr!("段落", "Paragraph"), |ui| {
        markdown_paragraph_menu(app, ui);
    });
    ui.menu_button(crate::tr!("视图", "View"), |ui| {
        if menu_entry(
            ui,
            crate::tr!("显示/隐藏侧边栏", "Show/Hide Sidebar"),
            menu_shortcut(app, KeyAction::ToggleSidebar),
        ) {
            app.actions.push(Action::ToggleSidebar);
            ui.close();
        }
        if menu_entry(
            ui,
            crate::tr!("源码视图", "Source View"),
            menu_shortcut(app, KeyAction::ToggleMode),
        ) {
            app.actions.push(Action::ToggleMode);
            ui.close();
        }
        ui.separator();
        ui.menu_button(crate::tr!("主题", "Theme"), |ui| {
            for pref in [ThemePref::System, ThemePref::Light, ThemePref::Dark] {
                if checkable_menu_item(ui, palette, 170.0, pref.label(), app.theme_pref == pref) {
                    app.actions.push(Action::SetTheme(pref));
                    ui.close();
                }
            }
        });
        ui.menu_button(crate::tr!("语言", "Language"), |ui| {
            for pref in [
                LanguagePref::System,
                LanguagePref::Chinese,
                LanguagePref::English,
            ] {
                if checkable_menu_item(
                    ui,
                    palette,
                    170.0,
                    i18n::pref_label(pref),
                    app.language_pref == pref,
                ) {
                    app.actions.push(Action::SetLanguage(pref));
                    ui.close();
                }
            }
        });
    });
    ui.menu_button(crate::tr!("帮助", "Help"), |ui| {
        if menu_entry(ui, crate::tr!("检查更新…", "Check for Updates…"), None) {
            app.actions.push(Action::CheckUpdates);
            ui.close();
        }
        ui.separator();
        if menu_entry(ui, crate::tr!("关于 Stilus", "About Stilus"), None) {
            app.actions.push(Action::ShowAbout);
            ui.close();
        }
    });
}

fn markdown_format_menu(app: &mut StilusApp, ui: &mut egui::Ui) {
    for (label, command) in [
        (crate::tr!("加粗", "Bold"), MarkdownCommand::Bold),
        (crate::tr!("斜体", "Italic"), MarkdownCommand::Italic),
        (
            crate::tr!("下划线", "Underline"),
            MarkdownCommand::Underline,
        ),
        (
            crate::tr!("删除线", "Strikethrough"),
            MarkdownCommand::Strike,
        ),
        (
            crate::tr!("行内代码", "Inline Code"),
            MarkdownCommand::InlineCode,
        ),
    ] {
        markdown_menu_item(app, ui, label, command);
    }
    ui.separator();
    for (label, command) in [
        (
            crate::tr!("行内公式", "Inline Math"),
            MarkdownCommand::InlineMath,
        ),
        (
            crate::tr!("上标", "Superscript"),
            MarkdownCommand::Superscript,
        ),
        (crate::tr!("下标", "Subscript"), MarkdownCommand::Subscript),
        (crate::tr!("超链接", "Hyperlink"), MarkdownCommand::Link),
        (crate::tr!("图片", "Image"), MarkdownCommand::Image),
        (crate::tr!("脚注", "Footnote"), MarkdownCommand::Footnote),
    ] {
        markdown_menu_item(app, ui, label, command);
    }
    ui.separator();
    markdown_menu_item(
        app,
        ui,
        crate::tr!("清除格式", "Clear Formatting"),
        MarkdownCommand::ClearFormat,
    );
}

fn markdown_paragraph_menu(app: &mut StilusApp, ui: &mut egui::Ui) {
    markdown_menu_item(
        app,
        ui,
        crate::tr!("正文", "Paragraph"),
        MarkdownCommand::Paragraph,
    );
    ui.menu_button(crate::tr!("标题", "Heading"), |ui| {
        for level in 1..=6u8 {
            let label = match level {
                1 => crate::tr!("一级标题", "Heading 1"),
                2 => crate::tr!("二级标题", "Heading 2"),
                3 => crate::tr!("三级标题", "Heading 3"),
                4 => crate::tr!("四级标题", "Heading 4"),
                5 => crate::tr!("五级标题", "Heading 5"),
                _ => crate::tr!("六级标题", "Heading 6"),
            };
            markdown_menu_item(app, ui, label, MarkdownCommand::Heading(level));
        }
    });
    markdown_menu_item(app, ui, crate::tr!("引用", "Quote"), MarkdownCommand::Quote);
    ui.separator();
    for (label, command) in [
        (
            crate::tr!("无序列表", "Unordered List"),
            MarkdownCommand::BulletList,
        ),
        (
            crate::tr!("有序列表", "Ordered List"),
            MarkdownCommand::OrderedList,
        ),
        (
            crate::tr!("任务列表", "Task List"),
            MarkdownCommand::TaskList,
        ),
    ] {
        markdown_menu_item(app, ui, label, command);
    }
    ui.separator();
    for (label, command) in [
        (
            crate::tr!("代码块", "Code Block"),
            MarkdownCommand::CodeBlock,
        ),
        (
            crate::tr!("公式块", "Math Block"),
            MarkdownCommand::MathBlock,
        ),
        (crate::tr!("表格", "Table"), MarkdownCommand::Table),
        (
            crate::tr!("分隔线", "Horizontal Rule"),
            MarkdownCommand::Rule,
        ),
    ] {
        markdown_menu_item(app, ui, label, command);
    }
}

fn markdown_menu_item(
    app: &mut StilusApp,
    ui: &mut egui::Ui,
    label: &str,
    command: MarkdownCommand,
) {
    if ui.button(label).clicked() {
        app.actions.push(Action::Markdown(command));
        ui.close();
    }
}

fn find_input(
    ui: &mut egui::Ui,
    buffer: &mut String,
    id: &'static str,
    hint: &'static str,
    palette: &Palette,
) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(buffer)
            .id(egui::Id::new(id))
            .hint_text(hint)
            .desired_width(200.0)
            .frame(
                egui::Frame::new()
                    .fill(palette.editor_bg)
                    .stroke(Stroke::new(1.0, palette.border))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 3)),
            ),
    )
}

fn find_bar(app: &mut StilusApp, ui: &mut egui::Ui, palette: &Palette) {
    egui::Panel::top("stilus_find")
        .frame(
            egui::Frame::new()
                .fill(palette.sidebar_bg)
                .inner_margin(Margin::symmetric(12, 6)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(crate::tr!("查找", "Find"))
                        .size(10.5)
                        .color(palette.muted),
                );
                let search = find_input(
                    ui,
                    &mut app.find.query,
                    "stilus_find_search",
                    crate::tr!("查找…", "Find…"),
                    palette,
                );
                if app.find.focus_pending {
                    search.request_focus();
                    app.find.focus_pending = false;
                }
                if search.changed() {
                    app.find_query_changed();
                }

                if hover_tip(
                    ui.selectable_label(
                        app.find.case_sensitive,
                        egui::RichText::new("Aa").size(10.5),
                    ),
                    crate::tr!("区分大小写", "Match case"),
                )
                .clicked()
                {
                    app.find_case_toggled();
                    app.find.focus_pending = true;
                }

                let total = app.find.matches.len();
                let current = app.find.active.map(|index| index + 1).unwrap_or(0);
                ui.label(
                    egui::RichText::new(format!("{current}/{total}"))
                        .size(10.5)
                        .color(palette.muted),
                );

                let has_matches = total > 0;
                if hover_tip(
                    ui.add_enabled(
                        has_matches,
                        egui::Button::new(egui::RichText::new("↑").size(11.0)).frame(false),
                    ),
                    crate::tr!("上一个（⇧Enter）", "Previous (⇧Enter)"),
                )
                .clicked()
                {
                    app.find_step(false);
                    app.find.focus_pending = true;
                }
                if hover_tip(
                    ui.add_enabled(
                        has_matches,
                        egui::Button::new(egui::RichText::new("↓").size(11.0)).frame(false),
                    ),
                    crate::tr!("下一个（Enter）", "Next (Enter)"),
                )
                .clicked()
                {
                    app.find_step(true);
                    app.find.focus_pending = true;
                }
                if ui
                    .selectable_label(
                        app.find.replace_visible,
                        egui::RichText::new(crate::tr!("替换", "Replace")).size(10.5),
                    )
                    .clicked()
                {
                    app.find.replace_visible = !app.find.replace_visible;
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if hover_tip(
                        ui.add(egui::Button::new(egui::RichText::new("×").size(13.0)).frame(false)),
                        crate::tr!("关闭（Esc）", "Close (Esc)"),
                    )
                    .clicked()
                    {
                        app.close_find();
                    }
                });
            });

            if app.find.open && app.find.replace_visible {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(crate::tr!("替换为", "Replace with"))
                            .size(10.5)
                            .color(palette.muted),
                    );
                    find_input(
                        ui,
                        &mut app.find.replacement,
                        "stilus_find_replace",
                        crate::tr!("替换为…", "Replace with…"),
                        palette,
                    );
                    let can_replace = app.find.active.is_some() && !app.find.matches.is_empty();
                    if ui
                        .add_enabled(
                            can_replace,
                            egui::Button::new(crate::tr!("替换", "Replace")),
                        )
                        .clicked()
                    {
                        app.replace_current(ui.ctx());
                        app.find.focus_pending = true;
                    }
                    if ui
                        .add_enabled(
                            !app.find.matches.is_empty(),
                            egui::Button::new(crate::tr!("全部替换", "Replace All")),
                        )
                        .clicked()
                    {
                        app.replace_all(ui.ctx());
                        app.find.focus_pending = true;
                    }
                    ui.label(
                        egui::RichText::new(crate::tr!(
                            "Enter 下一个 · ⇧Enter 上一个",
                            "Enter next · ⇧Enter previous"
                        ))
                        .size(9.5)
                        .color(palette.faint),
                    );
                });
            }
        });
}

fn status_bar(app: &mut StilusApp, ui: &mut egui::Ui, palette: &Palette) {
    let _response = egui::Panel::bottom("stilus_status")
        .frame(
            egui::Frame::new()
                .fill(palette.editor_bg)
                .inner_margin(Margin::symmetric(12, 2)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (path, full_path) = app.status_path();
                let response = ui.add(
                    egui::Label::new(egui::RichText::new(path).size(10.0).color(palette.faint))
                        .truncate(),
                );
                if let Some(full_path) = full_path {
                    hover_tip(response, full_path);
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !app.emphasis_issues.is_empty() {
                        let label = crate::tf!(
                            "{} 处强调可能失效 · 全部修复",
                            "{} emphasis warnings · Fix all",
                            app.emphasis_issues.len()
                        );
                        if hover_tip(
                            ui.add(
                                egui::Button::new(
                                    egui::RichText::new(label)
                                        .size(10.5)
                                        .color(palette.warning),
                                )
                                .frame(false),
                            ),
                            crate::tr!(
                                "中文标点导致 ** 无法解析；点击在失效边界补空格",
                                "CJK punctuation prevents ** from parsing; click to add spaces at the broken boundaries"
                            ),
                        )
                        .clicked()
                        {
                            app.actions.push(Action::FixEmphasis);
                        }
                    }
                    let (state, color) = if app.doc.dirty {
                        (crate::tr!("未保存", "Unsaved"), palette.danger)
                    } else if app.doc.path.is_some() {
                        (crate::tr!("已保存", "Saved"), palette.muted)
                    } else {
                        (crate::tr!("新文档", "New document"), palette.muted)
                    };
                    ui.label(egui::RichText::new(state).size(10.5).color(color));
                    if app.mode == ViewMode::Wysiwyg {
                        if let Some(range) = app.wysiwyg_selection_range() {
                            let count = app.doc.text[range].chars().count();
                            ui.label(
                                egui::RichText::new(crate::tf!(
                                    "已选 {} 字符",
                                    "{} selected",
                                    count
                                ))
                                .size(10.5)
                                .color(palette.muted),
                            );
                        }
                    }
                    if app.mode == ViewMode::Edit {
                        ui.label(
                            egui::RichText::new(crate::tf!(
                                "行 {}，列 {}",
                                "Ln {}, Col {}",
                                app.cursor_line,
                                app.cursor_col
                            ))
                            .size(10.5)
                            .color(palette.muted),
                        );
                        if app.doc.text.len() as u64 > crate::workspace::LARGE_FILE_BYTES {
                            ui.label(
                                egui::RichText::new(crate::tr!(
                                    "大文件 · 源码",
                                    "Large file · Source"
                                ))
                                .size(10.5)
                                .color(palette.muted),
                            );
                        }
                    }
                    ui.label(
                        egui::RichText::new(i18n::quantity(app.stats.lines, "行", "line", "lines"))
                            .size(10.5)
                            .color(palette.muted),
                    );
                    ui.label(
                        egui::RichText::new(i18n::quantity(
                            app.stats.chars,
                            "字符",
                            "char",
                            "chars",
                        ))
                        .size(10.5)
                        .color(palette.muted),
                    );
                    ui.label(
                        egui::RichText::new(i18n::quantity(app.stats.words, "字", "word", "words"))
                            .size(10.5)
                            .color(palette.muted),
                    );
                });
            });
        });
}

fn sidebar(app: &mut StilusApp, ui: &mut egui::Ui, palette: &Palette) {
    let response = egui::Panel::left("stilus_sidebar")
        .resizable(true)
        .default_size(app.sidebar_width)
        .min_size(200.0)
        .max_size(380.0)
        .frame(
            egui::Frame::new()
                .fill(palette.sidebar_bg)
                .inner_margin(Margin::symmetric(10, 8)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if sidebar_tab(
                    ui,
                    app.sidebar_tab == SidebarTab::Files,
                    crate::tr!("文件", "Files"),
                    palette,
                )
                .clicked()
                {
                    app.sidebar_tab = SidebarTab::Files;
                }
                ui.add_space(12.0);
                if sidebar_tab(
                    ui,
                    app.sidebar_tab == SidebarTab::Outline,
                    crate::tr!("大纲", "Outline"),
                    palette,
                )
                .clicked()
                {
                    app.sidebar_tab = SidebarTab::Outline;
                }
            });
            ui.add_space(6.0);

            egui::ScrollArea::vertical()
                .id_salt(match app.sidebar_tab {
                    SidebarTab::Files => "stilus_file_tree",
                    SidebarTab::Outline => "stilus_outline",
                })
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    match app.sidebar_tab {
                        SidebarTab::Files => file_tree(app, ui, palette),
                        SidebarTab::Outline => outline(app, ui, palette),
                    }

                    let remaining = ui.available_size();
                    if remaining.y > 0.0 {
                        ui.allocate_response(remaining, Sense::click())
                            .context_menu(|ui| {
                                if menu_icon_item(
                                    ui,
                                    palette,
                                    200.0,
                                    MenuIcon::File,
                                    crate::tr!("新建文件", "New File"),
                                    false,
                                ) {
                                    app.actions.push(Action::NewFileInWorkspace);
                                    ui.close();
                                }
                            });
                    }
                });
        });

    app.sidebar_width = response.response.rect.width();
}

fn sidebar_tab(
    ui: &mut egui::Ui,
    selected: bool,
    label: &str,
    palette: &Palette,
) -> egui::Response {
    let color = if selected {
        palette.strong
    } else {
        palette.muted
    };
    let response =
        ui.add(egui::Button::new(egui::RichText::new(label).size(12.0).color(color)).frame(false));
    if selected {
        ui.painter().hline(
            response.rect.x_range(),
            response.rect.bottom() + 1.0,
            Stroke::new(1.5, palette.accent),
        );
    }
    response
}

fn outline(app: &mut StilusApp, ui: &mut egui::Ui, palette: &Palette) {
    let headings = markdown::headings(&app.doc.text);
    if headings.is_empty() {
        ui.add_space(18.0);
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new(crate::tr!(
                    "当前文档还没有标题",
                    "This document has no headings"
                ))
                .size(11.0)
                .color(palette.muted),
            );
        });
        return;
    }

    for heading in headings {
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::click());
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(5), palette.hover);
        }

        let indent = 4.0 + (heading.level.saturating_sub(1) as f32) * 11.0;
        let (size, color) = match heading.level {
            1 => (12.5, palette.strong),
            2 => (12.0, palette.strong),
            3 => (11.5, palette.text),
            _ => (11.0, palette.muted),
        };
        let label = if heading.text.trim().is_empty() {
            crate::tr!("（无标题）", "(Untitled)")
        } else {
            heading.text.trim()
        };
        let painter = ui
            .painter()
            .with_clip_rect(rect.shrink2(Vec2::new(2.0, 0.0)));
        painter.text(
            egui::pos2(rect.left() + indent, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(size),
            color,
        );

        let response = hover_tip(
            response.on_hover_cursor(CursorIcon::PointingHand),
            crate::tr!("跳转到此标题", "Jump to this heading"),
        );
        if response.clicked() {
            app.actions
                .push(Action::JumpToHeading(heading.content_offset));
        }
    }
}

#[derive(Default)]
struct TreeRenderState {
    drawn: usize,
    limit: usize,
    clipped: bool,
}

fn tree_notice(ui: &mut egui::Ui, palette: &Palette, text: &str) {
    ui.label(egui::RichText::new(text).size(9.5).color(palette.muted));
    ui.add_space(2.0);
}

fn file_tree(app: &mut StilusApp, ui: &mut egui::Ui, palette: &Palette) {
    if app.workspace.is_none() {
        ui.add_space(18.0);
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new(crate::tr!("尚未打开文件夹", "No folder open"))
                    .size(11.5)
                    .color(palette.muted),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(crate::tr!(
                    "选择本地 Markdown 笔记目录",
                    "Choose a local Markdown folder"
                ))
                .size(10.5)
                .color(palette.faint),
            );
            ui.add_space(10.0);
            if ui
                .add(egui::Button::new(
                    egui::RichText::new(crate::tr!("打开文件夹", "Open Folder"))
                        .size(11.5)
                        .color(palette.accent),
                ))
                .clicked()
            {
                app.actions.push(Action::OpenFolderDialog);
            }
        });
        return;
    }

    let workspace = app.workspace.as_ref().expect("workspace");
    let total_nodes = workspace::node_count(&workspace.nodes);
    if workspace.truncated {
        tree_notice(
            ui,
            palette,
            &crate::tf!(
                "文件夹内容过多，仅加载前 {} 项",
                "Too many items; loaded first {} only",
                workspace::MAX_WORKSPACE_NODES
            ),
        );
    }
    if workspace.skipped_dirs > 0 {
        tree_notice(
            ui,
            palette,
            &crate::tf!(
                "{} 个文件夹无法读取，已跳过",
                "Skipped {} unreadable folders",
                workspace.skipped_dirs
            ),
        );
    }

    let mut limit = app.tree_limit.max(1);
    if total_nodes > limit {
        tree_notice(
            ui,
            palette,
            &crate::tf!(
                "内容较多，当前最多显示 {} 个可见条目",
                "Lots of content; showing at most {} visible items",
                limit
            ),
        );
        if ui
            .add(egui::Button::new(
                egui::RichText::new(crate::tr!("显示更多", "Show more")).size(10.0),
            ))
            .clicked()
        {
            limit = (limit + crate::app::TREE_PAGE).min(total_nodes);
            app.tree_limit = limit;
        }
        ui.add_space(2.0);
    }

    let root_open = app.expanded_dirs.contains(&workspace.root);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 27.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(5), palette.hover);
    }
    let painter = ui
        .painter()
        .with_clip_rect(rect.shrink2(Vec2::new(2.0, 0.0)));
    let indent = 6.0;
    paint_chevron(
        &painter,
        rect.left() + indent + 4.0,
        rect.center().y,
        root_open,
        palette.faint,
    );
    paint_folder_icon(
        &painter,
        rect.left() + indent + 12.0,
        rect.center().y,
        palette.muted,
    );
    painter.text(
        egui::pos2(rect.left() + indent + 29.0, rect.center().y),
        Align2::LEFT_CENTER,
        &workspace.name,
        FontId::new(12.5, crate::fonts::strong_family()),
        palette.strong,
    );
    let response = hover_tip(
        response.on_hover_cursor(CursorIcon::PointingHand),
        workspace::display_path(&workspace.root),
    );
    response.context_menu(|ui| {
        if menu_icon_item(
            ui,
            palette,
            200.0,
            MenuIcon::Folder,
            crate::tr!("在文件资源管理器中打开", "Open in File Explorer"),
            false,
        ) {
            app.actions
                .push(Action::OpenFolderInFileManager(workspace.root.clone()));
            ui.close();
        }
    });
    if response.clicked() {
        app.actions.push(Action::ToggleDir(workspace.root.clone()));
    }

    if workspace.nodes.is_empty() {
        if root_open {
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(crate::tr!(
                        "没有找到 Markdown 文件",
                        "No Markdown files found"
                    ))
                    .size(11.0)
                    .color(palette.muted),
                );
            });
        }
        return;
    }

    if !root_open {
        return;
    }

    let nodes = &workspace.nodes;
    let expanded = &app.expanded_dirs;
    let current = app.doc.path.as_deref();
    let actions = &mut app.actions;
    let rename = &mut app.inline_rename;
    let mut state = TreeRenderState {
        limit,
        ..Default::default()
    };
    render_tree(
        ui, nodes, 1, expanded, current, palette, actions, rename, &mut state,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_tree(
    ui: &mut egui::Ui,
    nodes: &[FileNode],
    depth: usize,
    expanded: &std::collections::HashSet<std::path::PathBuf>,
    current: Option<&Path>,
    palette: &Palette,
    actions: &mut Vec<Action>,
    rename: &mut Option<InlineRename>,
    state: &mut TreeRenderState,
) {
    let row_height = 27.0;
    for node in nodes {
        if state.clipped {
            return;
        }
        if state.drawn >= state.limit {
            state.clipped = true;
            return;
        }
        state.drawn += 1;
        let is_open = node.is_dir && expanded.contains(&node.path);
        let indent = 6.0 + depth as f32 * 14.0;
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), row_height), Sense::click());
        let selected = !node.is_dir && current == Some(node.path.as_path());
        let renaming = rename
            .as_ref()
            .is_some_and(|rename| rename.path == node.path);

        if selected {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(5), palette.active);
        } else if response.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(5), palette.hover);
        }

        let painter = ui
            .painter()
            .with_clip_rect(rect.shrink2(Vec2::new(2.0, 0.0)));
        let text_color = if selected {
            palette.strong
        } else {
            palette.text
        };
        let icon_color = if selected {
            palette.text
        } else {
            palette.muted
        };
        if node.is_dir {
            paint_chevron(
                &painter,
                rect.left() + indent + 4.0,
                rect.center().y,
                is_open,
                palette.faint,
            );
            paint_folder_icon(
                &painter,
                rect.left() + indent + 12.0,
                rect.center().y,
                icon_color,
            );
            painter.text(
                egui::pos2(rect.left() + indent + 29.0, rect.center().y),
                Align2::LEFT_CENTER,
                &node.name,
                FontId::proportional(12.5),
                text_color,
            );
        } else {
            paint_file_icon(
                &painter,
                rect.left() + indent + 12.0,
                rect.center().y,
                icon_color,
            );
            if !renaming {
                painter.text(
                    egui::pos2(rect.left() + indent + 29.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    &node.name,
                    FontId::proportional(12.5),
                    text_color,
                );
            }
        }

        let response = hover_tip(
            response.on_hover_cursor(CursorIcon::PointingHand),
            workspace::display_path(&node.path),
        );
        if !renaming {
            response.context_menu(|ui| {
                if node.is_dir {
                    if menu_icon_item(
                        ui,
                        palette,
                        200.0,
                        MenuIcon::Folder,
                        crate::tr!("在文件资源管理器中打开", "Open in File Explorer"),
                        false,
                    ) {
                        actions.push(Action::OpenFolderInFileManager(node.path.clone()));
                        ui.close();
                    }
                    return;
                }
                if menu_icon_item(
                    ui,
                    palette,
                    200.0,
                    MenuIcon::File,
                    crate::tr!("打开", "Open"),
                    false,
                ) {
                    actions.push(Action::OpenFile(node.path.clone()));
                    ui.close();
                }
                if menu_icon_item(
                    ui,
                    palette,
                    200.0,
                    MenuIcon::File,
                    crate::tr!("用默认应用打开", "Open with Default App"),
                    false,
                ) {
                    actions.push(Action::OpenFileWithDefault(node.path.clone()));
                    ui.close();
                }
                if menu_icon_item(
                    ui,
                    palette,
                    200.0,
                    MenuIcon::Folder,
                    crate::tr!("在文件资源管理器中显示", "Reveal in File Explorer"),
                    false,
                ) {
                    actions.push(Action::RevealFileInFileManager(node.path.clone()));
                    ui.close();
                }
                if menu_icon_item(
                    ui,
                    palette,
                    200.0,
                    MenuIcon::Copy,
                    crate::tr!("复制路径", "Copy Path"),
                    false,
                ) {
                    actions.push(Action::CopyPath(node.path.clone()));
                    ui.close();
                }
                ui.separator();
                if menu_icon_item(
                    ui,
                    palette,
                    200.0,
                    MenuIcon::Rename,
                    crate::tr!("重命名…", "Rename…"),
                    false,
                ) {
                    actions.push(Action::RenameFile(node.path.clone()));
                    ui.close();
                }
                if menu_icon_item(
                    ui,
                    palette,
                    200.0,
                    MenuIcon::Delete,
                    crate::tr!("删除", "Delete"),
                    true,
                ) {
                    actions.push(Action::DeleteFile(node.path.clone()));
                    ui.close();
                }
            });
        }
        if response.clicked() {
            actions.push(if node.is_dir {
                Action::ToggleDir(node.path.clone())
            } else {
                Action::OpenFile(node.path.clone())
            });
        }

        if renaming {
            if let Some(rename) = rename.as_mut() {
                let id = egui::Id::new(("stilus_inline_rename", &rename.path));
                let edit_rect = Rect::from_min_max(
                    egui::pos2(rect.left() + indent + 29.0, rect.top() + 3.0),
                    egui::pos2(rect.right() - 4.0, rect.bottom() - 3.0),
                );
                let output = ui.put(
                    edit_rect,
                    egui::TextEdit::singleline(&mut rename.buffer)
                        .id(id)
                        .font(FontId::proportional(12.5))
                        .margin(Margin::symmetric(4, 1))
                        .hint_text(crate::tr!("文件名", "File name")),
                );
                if rename.focus_pending {
                    output.request_focus();
                    if let Some(mut edit_state) = egui::text_edit::TextEditState::load(ui.ctx(), id)
                    {
                        let chars = rename.buffer.chars().count();
                        edit_state
                            .cursor
                            .set_char_range(Some(egui::text::CCursorRange::two(
                                egui::text::CCursor::new(0),
                                egui::text::CCursor::new(chars),
                            )));
                        edit_state.store(ui.ctx(), id);
                    }
                    rename.focus_pending = false;
                }
                let escape = ui.input(|input| input.key_pressed(egui::Key::Escape));
                let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
                if escape {
                    actions.push(Action::CancelInlineRename);
                } else if enter || output.lost_focus() {
                    actions.push(Action::CommitInlineRename);
                }
            }
        }

        if is_open {
            render_tree(
                ui,
                &node.children,
                depth + 1,
                expanded,
                current,
                palette,
                actions,
                rename,
                state,
            );
        }
    }
}

fn paint_chevron(painter: &egui::Painter, x: f32, center_y: f32, open: bool, color: Color32) {
    let stroke = Stroke::new(1.1, color);
    if open {
        painter.line_segment(
            [
                egui::pos2(x, center_y - 2.0),
                egui::pos2(x + 3.0, center_y + 1.0),
            ],
            stroke,
        );
        painter.line_segment(
            [
                egui::pos2(x + 3.0, center_y + 1.0),
                egui::pos2(x + 6.0, center_y - 2.0),
            ],
            stroke,
        );
    } else {
        painter.line_segment(
            [
                egui::pos2(x + 1.0, center_y - 3.0),
                egui::pos2(x + 4.0, center_y),
            ],
            stroke,
        );
        painter.line_segment(
            [
                egui::pos2(x + 4.0, center_y),
                egui::pos2(x + 1.0, center_y + 3.0),
            ],
            stroke,
        );
    }
}

fn paint_folder_icon(painter: &egui::Painter, x: f32, center_y: f32, color: Color32) {
    let fill = color.gamma_multiply(0.22);
    painter.rect_filled(
        Rect::from_min_size(egui::pos2(x, center_y - 3.0), Vec2::new(12.0, 8.0)),
        CornerRadius::same(2),
        fill,
    );
    painter.rect_filled(
        Rect::from_min_size(egui::pos2(x, center_y - 5.0), Vec2::new(5.5, 3.0)),
        CornerRadius::same(1),
        fill,
    );
    painter.line_segment(
        [
            egui::pos2(x + 1.0, center_y - 0.5),
            egui::pos2(x + 11.0, center_y - 0.5),
        ],
        Stroke::new(0.8, color.gamma_multiply(0.8)),
    );
}

fn paint_file_icon(painter: &egui::Painter, x: f32, center_y: f32, color: Color32) {
    let fill = color.gamma_multiply(0.18);
    painter.rect_filled(
        Rect::from_min_size(egui::pos2(x + 1.0, center_y - 5.0), Vec2::new(9.0, 11.0)),
        CornerRadius::same(2),
        fill,
    );
    for offset in [1.5, 4.0] {
        painter.line_segment(
            [
                egui::pos2(x + 3.0, center_y - 5.0 + offset),
                egui::pos2(x + 8.0, center_y - 5.0 + offset),
            ],
            Stroke::new(0.8, color.gamma_multiply(0.75)),
        );
    }
}

fn main_area(app: &mut StilusApp, ui: &mut egui::Ui, palette: &Palette) {
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(palette.editor_bg))
        .show(ui, |ui| match app.mode {
            ViewMode::Edit => edit_area(app, ui, palette),
            ViewMode::Wysiwyg => {
                wysiwyg_area(app, ui, palette);
            }
        });
}

fn edit_area(app: &mut StilusApp, ui: &mut egui::Ui, palette: &Palette) {
    let focus = app.focus_editor;
    let version = app.doc.version;
    let scroll_to = app.editor_scroll_to.take();
    let output = {
        let highlights = app.find.open.then(|| editor::SearchHighlights {
            ranges: &app.find.matches,
            active: app.find.active,
        });
        let text = &mut app.doc.text;
        editor::show(
            ui,
            text,
            palette,
            version,
            focus,
            highlights,
            &app.emphasis_issues,
            scroll_to,
        )
    };

    app.focus_editor = false;
    if let Some((line, column)) = output.cursor {
        app.cursor_line = line;
        app.cursor_col = column;
    }
    if output.changed {
        app.mark_document_changed();
    }
    if output.open_find {
        app.actions.push(Action::OpenFind);
    }
    if let Some(markdown) = output.copy_to_word {
        app.actions.push(Action::CopyToWord(markdown));
    }
    if let Some(warning) = output.warning {
        app.emphasis_popup = Some(EmphasisPopup {
            target: EmphasisTarget::Source,
            line: emphasis::line_bounds(&app.doc.text, warning.issue.range.start),
            anchor: warning.rect,
        });
    }
}

#[derive(Clone, Debug)]
struct FormatSelection {
    scope: SelectionScope,
    range: std::ops::Range<usize>,
    anchor: Rect,
}

#[derive(Clone, Debug)]
enum FootnoteLink {
    Definition(String),
    Reference(String),
}

#[derive(Default)]
struct WysiwygUiResult {
    changed: bool,
    start_empty: bool,
    start_trailing: bool,
    clicked_block: Option<(usize, usize)>,
    context_menu_block: Option<(usize, usize)>,
    open_find: bool,
    copy_to_word: Option<String>,
    copy_code: Option<String>,
    split: Option<usize>,
    merge_previous: bool,
    merge_next: bool,
    focus_previous: Option<Option<usize>>,
    focus_next: Option<Option<usize>>,
    exit_list: Option<(usize, usize)>,
    warning: Option<(std::ops::Range<usize>, Rect)>,
    geometry: Vec<BlockGeometry>,
    active_caret: Option<usize>,
    page_rect: Option<Rect>,
    dragged_block: Option<(usize, usize)>,
    preview_press: bool,
    extend_selection: Option<(usize, usize)>,
    cross_anchor: Option<usize>,
    format_selection: Option<FormatSelection>,
    selection_rect: Option<Rect>,
    footnote_link: Option<FootnoteLink>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockTarget {
    Preview(usize),
    Active,
}

enum BlockHit {
    Galley {
        galley: Arc<egui::Galley>,
        origin: egui::Pos2,
    },
    Commonmark {
        regions: Vec<egui_commonmark::SourceHitRegion>,
        spans: Vec<egui_commonmark::SourceSpanRegion>,
    },
    Start,
}

impl BlockHit {
    fn byte_at(&self, source: &str, body_rect: Rect, pointer: egui::Pos2) -> usize {
        match self {
            Self::Galley { galley, origin } => {
                editor::byte_at_galley(galley, *origin, source, pointer)
            }
            Self::Commonmark { regions, spans } => {
                commonmark_byte_at(regions, spans, source, body_rect, pointer)
            }
            Self::Start => 0,
        }
    }
}

struct BlockGeometry {
    target: BlockTarget,
    body_rect: Rect,
    hit: BlockHit,
}

fn commonmark_byte_at(
    regions: &[egui_commonmark::SourceHitRegion],
    spans: &[egui_commonmark::SourceSpanRegion],
    source: &str,
    body_rect: Rect,
    pointer: egui::Pos2,
) -> usize {
    if let Some(span) = spans.iter().find(|span| span.rect.contains(pointer)) {
        return span.source_start.min(source.len());
    }
    if let Some(region) = regions.iter().find(|region| region.rect.contains(pointer)) {
        return region.byte_at(source, pointer);
    }
    let nearest = regions.iter().min_by(|a, b| {
        region_distance(a.rect, pointer)
            .partial_cmp(&region_distance(b.rect, pointer))
            .unwrap_or(Ordering::Equal)
    });
    if let Some(region) = nearest {
        return region.byte_at(source, pointer);
    }
    if pointer.y >= body_rect.center().y {
        source.len()
    } else {
        0
    }
}

fn region_distance(rect: Rect, pointer: egui::Pos2) -> (f32, f32) {
    let dy = if pointer.y < rect.top() {
        rect.top() - pointer.y
    } else if pointer.y > rect.bottom() {
        pointer.y - rect.bottom()
    } else {
        0.0
    };
    let dx = if pointer.x < rect.left() {
        rect.left() - pointer.x
    } else if pointer.x > rect.right() {
        pointer.x - rect.right()
    } else {
        0.0
    };
    (dy, dx)
}

fn nearest_geometry(geometry: &[BlockGeometry], pointer: egui::Pos2) -> Option<(usize, bool)> {
    let on_row = geometry
        .iter()
        .enumerate()
        .filter(|(_, block)| {
            block.body_rect.top() <= pointer.y && pointer.y <= block.body_rect.bottom()
        })
        .min_by(|(_, a), (_, b)| {
            region_distance(a.body_rect, pointer)
                .1
                .partial_cmp(&region_distance(b.body_rect, pointer).1)
                .unwrap_or(Ordering::Equal)
        });
    if let Some((index, _)) = on_row {
        return Some((index, true));
    }
    geometry
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            region_distance(a.body_rect, pointer)
                .partial_cmp(&region_distance(b.body_rect, pointer))
                .unwrap_or(Ordering::Equal)
        })
        .map(|(index, _)| (index, false))
}

fn inline_selection_anchor(
    galley: &egui::Galley,
    origin: egui::Pos2,
    text: &str,
    range: &std::ops::Range<usize>,
) -> Rect {
    let start = editor::char_index_at_byte(text, range.start);
    let end = editor::char_index_at_byte(text, range.end);
    let start = galley
        .pos_from_cursor(egui::text::CCursor::new(start))
        .translate(origin.to_vec2());
    let end = galley
        .pos_from_cursor(egui::text::CCursor::new(end))
        .translate(origin.to_vec2());
    let rect = start.union(end);
    Rect::from_min_max(
        rect.min,
        egui::pos2(
            rect.max.x.max(rect.min.x + 1.0),
            rect.max.y.max(rect.min.y + editor::BODY_SIZE),
        ),
    )
}

fn blank_click_target<'a>(
    geometry: &[BlockGeometry],
    pointer: egui::Pos2,
    source_for: impl Fn(BlockTarget) -> &'a str,
) -> Option<(BlockTarget, usize)> {
    let (index, inside_row) = nearest_geometry(geometry, pointer)?;
    let block = geometry.get(index)?;
    let source = source_for(block.target);
    let byte = if inside_row {
        block.hit.byte_at(source, block.body_rect, pointer)
    } else if pointer.y < block.body_rect.top() {
        0
    } else {
        source.len()
    };
    Some((block.target, byte.min(source.len())))
}

fn geometry_doc_point<'a>(
    geometry: &[BlockGeometry],
    blocks: &'a [Block],
    active: Option<&'a ActiveBlock>,
    pointer: egui::Pos2,
) -> Option<(BlockTarget, usize)> {
    let (target, byte) = blank_click_target(geometry, pointer, |target| match target {
        BlockTarget::Preview(index) => blocks.get(index).map_or("", |block| block.source.as_str()),
        BlockTarget::Active => active.map_or("", |block| block.buffer.as_str()),
    })?;
    let base = match target {
        BlockTarget::Preview(index) => blocks.get(index)?.range.start,
        BlockTarget::Active => active?.range.start,
    };
    Some((target, base.saturating_add(byte)))
}

fn finish_active_block(app: &mut StilusApp, ctx: &egui::Context) {
    let Some(active) = app.wysiwyg.active.as_ref() else {
        return;
    };
    let editor_id = egui::Id::new((
        "stilus_wysiwyg_active_editor",
        app.doc.version,
        active.index,
        active.range.start,
    ));
    app.sync_active_wysiwyg_block();
    ctx.memory_mut(|memory| memory.surrender_focus(editor_id));
    app.finish_wysiwyg_block();
}

fn begin_selection_from_preview(
    app: &mut StilusApp,
    ctx: &egui::Context,
    geometry: &[BlockGeometry],
    index: usize,
    byte: usize,
    pointer: Option<egui::Pos2>,
) {
    let Some(block) = app.wysiwyg.blocks.get(index) else {
        return;
    };
    let anchor = block.range.start + byte.min(block.source.len());
    let head = pointer
        .and_then(|pointer| {
            geometry_doc_point(
                geometry,
                &app.wysiwyg.blocks,
                app.wysiwyg.active.as_ref(),
                pointer,
            )
        })
        .map(|(_, doc)| doc)
        .unwrap_or(anchor);
    finish_active_block(app, ctx);
    app.wysiwyg.selection = Some(CrossSelection { anchor, head });
    app.wysiwyg.selection_drag = true;
    ctx.request_repaint();
}

fn begin_selection_from_active(
    app: &mut StilusApp,
    ctx: &egui::Context,
    geometry: &[BlockGeometry],
    anchor: usize,
    pointer: Option<egui::Pos2>,
) {
    let Some(pointer) = pointer else {
        return;
    };
    let Some((target, head)) = geometry_doc_point(
        geometry,
        &app.wysiwyg.blocks,
        app.wysiwyg.active.as_ref(),
        pointer,
    ) else {
        return;
    };
    if target == BlockTarget::Active {
        return;
    }
    let len = app.doc.text.len();
    finish_active_block(app, ctx);
    app.wysiwyg.selection = Some(CrossSelection {
        anchor: anchor.min(len),
        head: head.min(len),
    });
    app.wysiwyg.selection_drag = true;
    ctx.request_repaint();
}

fn selection_within_region(
    source: &str,
    region: &egui_commonmark::SourceHitRegion,
    selection: std::ops::Range<usize>,
) -> Option<std::ops::Range<usize>> {
    let start = selection.start.max(region.source.start);
    let end = selection.end.min(region.source.end);
    if start >= end {
        return None;
    }
    let rendered = region.galley.text();
    let span_text = source.get(region.source.clone())?;
    let prefix = span_text.find(rendered).unwrap_or(0);
    let base = region.source.start + prefix;
    let lo = start.max(base);
    let hi = end.min(base + rendered.len());
    (lo < hi).then_some((lo - base)..(hi - base))
}

fn paint_galley_selection(
    painter: &egui::Painter,
    text: &str,
    galley: &egui::Galley,
    origin: egui::Pos2,
    range: std::ops::Range<usize>,
    color: Color32,
) -> Option<Rect> {
    if text.is_empty() || range.start >= range.end {
        return None;
    }
    let start_char = editor::char_index_at_byte(text, range.start.min(text.len()));
    let end_char = editor::char_index_at_byte(text, range.end.min(text.len()));
    if start_char >= end_char {
        return None;
    }

    let mut painted: Option<Rect> = None;
    let mut row_start = 0usize;
    for row in &galley.rows {
        let glyphs = row.glyphs.len();
        let row_end = row_start + glyphs;
        let row_rect = row.rect().translate(origin.to_vec2());
        let from = start_char.max(row_start);
        let to = end_char.min(row_end);
        if from < to {
            let x0 = row_rect.left() + row.x_offset(egui::text::CharIndex(from - row_start));
            let x1 = row_rect.left() + row.x_offset(egui::text::CharIndex(to - row_start));
            let rect = Rect::from_min_max(
                egui::pos2(x0, row_rect.top()),
                egui::pos2(x1.max(x0 + 1.0), row_rect.bottom()),
            );
            painter.rect_filled(rect, CornerRadius::ZERO, color);
            painted = Some(painted.map_or(rect, |existing| existing.union(rect)));
        } else if glyphs == 0
            && row.ends_with_newline
            && start_char <= row_start
            && end_char > row_start
        {
            let rect = Rect::from_min_size(
                egui::pos2(row_rect.left(), row_rect.top()),
                egui::vec2(6.0, row_rect.height()),
            );
            painter.rect_filled(rect, CornerRadius::ZERO, color);
            painted = Some(painted.map_or(rect, |existing| existing.union(rect)));
        }
        if row.ends_with_newline && start_char < row_end && end_char > row_end {
            let x = row_rect.right();
            let rect = Rect::from_min_max(
                egui::pos2(x, row_rect.top()),
                egui::pos2(x + 4.0, row_rect.bottom()),
            );
            painter.rect_filled(rect, CornerRadius::ZERO, color);
            painted = Some(painted.map_or(rect, |existing| existing.union(rect)));
        }
        row_start = row_end + usize::from(row.ends_with_newline);
    }
    painted
}

fn paint_block_range(
    painter: &egui::Painter,
    block: &Block,
    body_rect: Rect,
    hit: &BlockHit,
    range: std::ops::Range<usize>,
    color: Color32,
) -> Option<Rect> {
    match hit {
        BlockHit::Galley { galley, origin } => {
            paint_galley_selection(painter, &block.source, galley, *origin, range, color)
        }
        BlockHit::Commonmark { regions, spans } => {
            let mut painted = None;
            for region in regions {
                let Some(region_range) =
                    selection_within_region(&block.source, region, range.clone())
                else {
                    continue;
                };
                if let Some(rect) = paint_galley_selection(
                    painter,
                    region.galley.text(),
                    &region.galley,
                    region.galley_pos,
                    region_range,
                    color,
                ) {
                    painted = Some(painted.map_or(rect, |existing: Rect| existing.union(rect)));
                }
            }
            for span in spans {
                if span.source_start < range.end && span.source_end > range.start {
                    painter.rect_filled(span.rect, CornerRadius::same(2), color);
                    painted =
                        Some(painted.map_or(span.rect, |existing: Rect| existing.union(span.rect)));
                }
            }
            if painted.is_none() && regions.is_empty() && spans.is_empty() {
                painter.rect_filled(body_rect, CornerRadius::same(2), color);
                return Some(body_rect);
            }
            painted
        }
        BlockHit::Start => {
            painter.rect_filled(body_rect, CornerRadius::same(2), color);
            Some(body_rect)
        }
    }
}

fn paint_block_selection(
    ui: &egui::Ui,
    layout: WysiwygLayout<'_>,
    block: &Block,
    body_rect: Rect,
    hit: &BlockHit,
) -> Option<Rect> {
    let (sel_start, sel_end) = layout.doc_selection?;
    if sel_start >= block.range.end || sel_end <= block.range.start {
        return None;
    }
    let color = layout.palette.selection;
    let painter = ui.painter();
    if sel_start <= block.range.start && sel_end >= block.range.end {
        painter.rect_filled(body_rect, CornerRadius::same(2), color);
        return Some(body_rect);
    }
    let lo = sel_start
        .saturating_sub(block.range.start)
        .min(block.source.len());
    let hi = sel_end
        .saturating_sub(block.range.start)
        .min(block.source.len());
    if lo >= hi {
        return None;
    }
    paint_block_range(painter, block, body_rect, hit, lo..hi, color)
}

fn paint_block_matches(
    ui: &egui::Ui,
    layout: WysiwygLayout<'_>,
    block: &Block,
    body_rect: Rect,
    hit: &BlockHit,
) {
    if layout.find_ranges.is_empty() {
        return;
    }
    let painter = ui.painter();
    for (index, range) in layout.find_ranges.iter().enumerate() {
        if range.start >= block.range.end || range.end <= block.range.start {
            continue;
        }
        let lo = range
            .start
            .saturating_sub(block.range.start)
            .min(block.source.len());
        let hi = range
            .end
            .saturating_sub(block.range.start)
            .min(block.source.len());
        if lo >= hi {
            continue;
        }
        let color = if layout.find_active == Some(index) {
            layout.palette.find_active
        } else {
            layout.palette.find_match
        };
        paint_block_range(painter, block, body_rect, hit, lo..hi, color);
    }
}

#[derive(Clone, Copy)]
struct WysiwygLayout<'a> {
    palette: &'a Palette,
    content_width: f32,
    version: u64,
    doc_selection: Option<(usize, usize)>,
    find_ranges: &'a [std::ops::Range<usize>],
    find_active: Option<usize>,
    image_base_uri: Option<&'a str>,
}

fn wysiwyg_area(app: &mut StilusApp, ui: &mut egui::Ui, palette: &Palette) -> Vec<BlockGeometry> {
    if app.wysiwyg.blocks.is_empty() && app.wysiwyg.active.is_none() {
        app.start_wysiwyg_block();
    }
    let version = app.doc.version;
    let scroll_to = app.wysiwyg.scroll_to.take();
    let mut result = WysiwygUiResult::default();

    let scroll = egui::ScrollArea::vertical()
        .id_salt(("stilus_wysiwyg", version))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(editor::PAGE_TOP_PADDING);
            let available = ui.available_width();
            let content_width = editor::MAX_CONTENT_WIDTH.min((available - 120.0).max(320.0));
            let side = ((available - content_width) * 0.5 - editor::CONTENT_GUTTER * 0.5).max(20.0);

            ui.horizontal_top(|ui| {
                ui.add_space(side);
                ui.vertical(|ui| {
                    ui.set_width(content_width);
                    let style = ui.style_mut();
                    style.text_styles.insert(
                        TextStyle::Body,
                        FontId::new(editor::BODY_SIZE, crate::fonts::document_family()),
                    );
                    style.text_styles.insert(
                        TextStyle::Heading,
                        FontId::new(editor::HEADING_SIZE, crate::fonts::document_strong_family()),
                    );
                    style.text_styles.insert(
                        TextStyle::Monospace,
                        FontId::new(editor::CODE_SIZE, FontFamily::Monospace),
                    );
                    style.spacing.item_spacing.x = 4.0;
                    result =
                        render_wysiwyg_blocks(app, ui, palette, content_width, version, scroll_to);
                });
            });
            ui.add_space(editor::PAGE_BOTTOM_PADDING);
        });
    result.page_rect = Some(scroll.inner_rect);
    let pointer = ui.input(|input| input.pointer.interact_pos());
    if result.format_selection.is_none() {
        if let Some(selection) = app.wysiwyg.selection {
            let range = selection.range();
            let len = app.doc.text.len();
            let range = range.start.min(len)..range.end.min(len);
            if !range.is_empty() {
                let head = range.end;
                let anchor = result
                    .selection_rect
                    .or_else(|| {
                        result
                            .geometry
                            .iter()
                            .find_map(|geometry| match geometry.target {
                                BlockTarget::Preview(index) => app
                                    .wysiwyg
                                    .blocks
                                    .get(index)
                                    .filter(|block| {
                                        block.range.start <= head && head <= block.range.end
                                    })
                                    .map(|_| geometry.body_rect),
                                _ => None,
                            })
                    })
                    .or(result.page_rect);
                if let Some(anchor) = anchor {
                    result.format_selection = Some(FormatSelection {
                        scope: SelectionScope::Document,
                        range,
                        anchor: Rect::from_min_size(
                            egui::pos2(anchor.center().x, anchor.top()),
                            egui::vec2(1.0, editor::BODY_SIZE),
                        ),
                    });
                }
            }
        }
    }
    let (format_command, format_toolbar_rect) = if ui.input(|input| input.pointer.primary_down()) {
        (None, None)
    } else {
        format_toolbar(ui, palette, version, result.format_selection.as_ref())
    };
    let toolbar_hovered = format_toolbar_rect
        .zip(pointer)
        .is_some_and(|(rect, pointer)| rect.contains(pointer));

    let blank_clicked = result.clicked_block.is_none()
        && result.dragged_block.is_none()
        && result.context_menu_block.is_none()
        && result.active_caret.is_none()
        && !result.start_empty
        && app.confirm.is_none()
        && app.emphasis_popup.is_none()
        && !ui.ctx().any_popup_open()
        && !toolbar_hovered
        && ui.input(|input| input.pointer.primary_clicked());
    if blank_clicked {
        if let Some(pointer) = pointer {
            let inside_page = result.page_rect.is_some_and(|page| page.contains(pointer));
            let on_block = result
                .geometry
                .iter()
                .any(|block| block.body_rect.contains(pointer));
            if inside_page && !on_block {
                if app.wysiwyg.blocks.is_empty() && app.wysiwyg.active.is_none() {
                    result.start_empty = true;
                } else {
                    let target = {
                        let blocks = &app.wysiwyg.blocks;
                        let active = app.wysiwyg.active.as_ref();
                        blank_click_target(&result.geometry, pointer, |target| match target {
                            BlockTarget::Preview(index) => {
                                blocks.get(index).map_or("", |block| block.source.as_str())
                            }
                            BlockTarget::Active => active.map_or("", |block| block.buffer.as_str()),
                        })
                    };
                    match target {
                        Some((BlockTarget::Preview(index), byte)) => {
                            let is_last = index + 1 >= app.wysiwyg.blocks.len();
                            let is_code = app
                                .wysiwyg
                                .blocks
                                .get(index)
                                .is_some_and(|block| block.kind == BlockKind::Code);
                            let below_block = result
                                .geometry
                                .iter()
                                .find(|geometry| geometry.target == BlockTarget::Preview(index))
                                .is_some_and(|geometry| pointer.y > geometry.body_rect.bottom());
                            if is_last && is_code && below_block {
                                result.start_trailing = true;
                            } else {
                                result.clicked_block = Some((index, byte));
                            }
                        }
                        Some((BlockTarget::Active, byte)) => {
                            let is_last =
                                app.wysiwyg.active.as_ref().is_some_and(|active| {
                                    active.index + 1 >= app.wysiwyg.blocks.len()
                                });
                            let is_code = app
                                .wysiwyg
                                .active
                                .as_ref()
                                .is_some_and(|active| active.kind == BlockKind::Code);
                            let below_block = result
                                .geometry
                                .iter()
                                .find(|geometry| geometry.target == BlockTarget::Active)
                                .is_some_and(|geometry| pointer.y > geometry.body_rect.bottom());
                            if is_last && is_code && below_block {
                                result.start_trailing = true;
                            } else {
                                result.active_caret = Some(byte);
                            }
                        }
                        None => {}
                    }
                }
            }
        }
    }

    if let Some(byte) = result.active_caret {
        if let Some(active) = app.wysiwyg.active.as_mut() {
            active.cursor_byte = byte;
            active.focus_pending = true;
            ui.ctx().request_repaint();
        }
    }

    if result.changed {
        app.sync_active_wysiwyg_block();
    }
    if let Some((line, anchor)) = result.warning {
        app.emphasis_popup = Some(EmphasisPopup {
            target: EmphasisTarget::Active,
            line,
            anchor,
        });
    }
    if result.start_empty {
        app.start_wysiwyg_block();
    }
    if result.start_trailing {
        app.start_wysiwyg_trailing_paragraph();
    }
    if result.preview_press {
        finish_active_block(app, ui.ctx());
    }
    if let Some((index, byte)) = result.dragged_block {
        begin_selection_from_preview(app, ui.ctx(), &result.geometry, index, byte, pointer);
    } else if let Some(anchor) = result.cross_anchor {
        begin_selection_from_active(app, ui.ctx(), &result.geometry, anchor, pointer);
    } else if let Some((index, cursor_byte)) = result.clicked_block {
        app.edit_wysiwyg_block(index, cursor_byte);
    }
    let selection_dragging = app.wysiwyg.selection.is_some() && app.wysiwyg.selection_drag;
    if selection_dragging {
        if let Some(pointer) = pointer {
            let mapped = geometry_doc_point(
                &result.geometry,
                &app.wysiwyg.blocks,
                app.wysiwyg.active.as_ref(),
                pointer,
            );
            if let Some((target, doc)) = mapped {
                if target != BlockTarget::Active {
                    if let Some(selection) = &mut app.wysiwyg.selection {
                        selection.head = doc;
                    }
                }
            }
        }
        if !ui.input(|input| input.pointer.primary_down()) {
            app.wysiwyg.selection_drag = false;
        }
        ui.ctx().request_repaint();
    }
    if let Some((index, byte)) = result.extend_selection {
        if let Some(block) = app.wysiwyg.blocks.get(index) {
            let head = block.range.start + byte.min(block.source.len());
            if let Some(selection) = &mut app.wysiwyg.selection {
                selection.head = head;
            }
        }
    }
    if let Some(selection) = app.wysiwyg.selection {
        if ui.ctx().memory(|memory| memory.focused().is_none()) {
            let head = selection.head.min(app.doc.text.len());
            let caret_block = result
                .geometry
                .iter()
                .find_map(|geometry| match geometry.target {
                    BlockTarget::Preview(index) => app
                        .wysiwyg
                        .blocks
                        .get(index)
                        .filter(|block| block.range.start <= head && head <= block.range.end)
                        .map(|_| geometry.body_rect),
                    _ => None,
                });
            if let Some(rect) = caret_block {
                ui.ctx().output_mut(|output| {
                    output.ime = Some(egui::output::IMEOutput {
                        rect,
                        cursor_rect: Rect::from_min_size(
                            rect.left_top(),
                            egui::vec2(1.0, editor::BODY_SIZE),
                        ),
                        should_interrupt_composition: false,
                    });
                });
            }
        }
    }
    if let Some((index, cursor_byte)) = result.context_menu_block {
        app.edit_wysiwyg_block_with_menu(index, cursor_byte);
    }
    if result.open_find {
        app.actions.push(Action::OpenFind);
    }
    if let Some(markdown) = result.copy_to_word.take() {
        app.actions.push(Action::CopyToWord(markdown));
    }
    if let Some(code) = result.copy_code.take() {
        ui.ctx().copy_text(code);
        app.toast_info(crate::tr!("已复制代码", "Code copied"));
    }
    if let Some(cursor_byte) = result.split {
        app.split_wysiwyg_block(cursor_byte);
    }
    if result.merge_previous {
        app.merge_wysiwyg_block_previous();
    }
    if result.merge_next {
        app.merge_wysiwyg_block_next();
    }
    if let Some(column) = result.focus_previous {
        app.focus_previous_wysiwyg_block(column);
    }
    if let Some(column) = result.focus_next {
        app.focus_next_wysiwyg_block(column);
    }
    if let Some((line_start, line_end)) = result.exit_list {
        app.exit_wysiwyg_list(line_start, line_end);
    }
    if let Some(link) = result.footnote_link.take() {
        let index = match link {
            FootnoteLink::Definition(label) => app.wysiwyg.blocks.iter().position(|block| {
                block.kind == BlockKind::Footnote
                    && parse_footnote_block(&block.source).is_some_and(|(name, _, _)| name == label)
            }),
            FootnoteLink::Reference(label) => {
                let needle = format!("[^{label}]");
                app.wysiwyg.blocks.iter().position(|block| {
                    block.kind != BlockKind::Footnote && block.source.contains(&needle)
                })
            }
        };
        if let Some(index) = index {
            if let Some(block) = app.wysiwyg.blocks.get(index) {
                app.wysiwyg.scroll_to = Some(block.range.start);
                ui.ctx().request_repaint();
            }
        }
    }
    if let Some(command) = format_command {
        if let Some(selection) = result.format_selection.clone() {
            app.apply_inline_format(
                ui.ctx(),
                command,
                &SelectionTarget {
                    scope: selection.scope,
                    range: selection.range,
                },
            );
        }
    }

    result.geometry
}

fn format_toolbar(
    ui: &mut egui::Ui,
    palette: &Palette,
    version: u64,
    selection: Option<&FormatSelection>,
) -> (Option<editor::InlineFormat>, Option<Rect>) {
    let Some(selection) = selection else {
        return (None, None);
    };
    let screen = ui.ctx().content_rect();
    let width = 300.0;
    let x = (selection.anchor.center().x - width * 0.5).clamp(
        screen.left() + 8.0,
        (screen.right() - width - 8.0).max(screen.left() + 8.0),
    );
    let above = selection.anchor.top() - 38.0;
    let y = if above >= screen.top() + 8.0 {
        above
    } else {
        (selection.anchor.bottom() + 8.0).min(screen.bottom() - 40.0)
    };

    let mut command = None;
    let area = egui::Area::new(egui::Id::new(("stilus_format_toolbar", version)))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(x, y))
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(palette.window_bg)
                .stroke(Stroke::new(1.0, palette.border))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(4, 3))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (format, label, tip) in [
                            (
                                editor::InlineFormat::Bold,
                                egui::RichText::new("B").size(13.0).strong(),
                                crate::tr!("加粗", "Bold"),
                            ),
                            (
                                editor::InlineFormat::Italic,
                                egui::RichText::new("I").size(13.0).italics(),
                                crate::tr!("斜体", "Italic"),
                            ),
                            (
                                editor::InlineFormat::Underline,
                                egui::RichText::new("U").size(13.0).underline(),
                                crate::tr!("下划线", "Underline"),
                            ),
                            (
                                editor::InlineFormat::Strike,
                                egui::RichText::new("S").size(13.0).strikethrough(),
                                crate::tr!("删除线", "Strikethrough"),
                            ),
                            (
                                editor::InlineFormat::Superscript,
                                egui::RichText::new("x²").size(12.0),
                                crate::tr!("上标", "Superscript"),
                            ),
                            (
                                editor::InlineFormat::Subscript,
                                egui::RichText::new("x₂").size(12.0),
                                crate::tr!("下标", "Subscript"),
                            ),
                            (
                                editor::InlineFormat::Code,
                                egui::RichText::new("</>").size(11.0).monospace(),
                                crate::tr!("行内代码", "Inline code"),
                            ),
                        ] {
                            if format == editor::InlineFormat::Code {
                                ui.separator();
                            }
                            if hover_tip(
                                ui.add(
                                    egui::Button::new(label)
                                        .frame(false)
                                        .min_size(egui::vec2(26.0, 24.0)),
                                ),
                                tip,
                            )
                            .clicked()
                            {
                                command = Some(format);
                            }
                        }
                    });
                });
        });
    (command, Some(area.response.rect))
}

fn render_wysiwyg_blocks(
    app: &mut StilusApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    content_width: f32,
    version: u64,
    scroll_to: Option<usize>,
) -> WysiwygUiResult {
    let mut result = WysiwygUiResult::default();
    let doc_selection = app.wysiwyg.selection.map(|selection| {
        let range = selection.range();
        let len = app.doc.text.len();
        (range.start.min(len), range.end.min(len))
    });
    let (find_ranges, find_active) = if app.find.open {
        (app.find.matches.as_slice(), app.find.active)
    } else {
        (&[][..], None)
    };
    let selection_drag = app.wysiwyg.selection_drag;
    let image_base_uri = app
        .doc
        .path
        .as_ref()
        .and_then(|path| path.parent())
        .map(document_image_base_uri);
    let layout = WysiwygLayout {
        palette,
        content_width,
        version,
        doc_selection,
        find_ranges,
        find_active,
        image_base_uri: image_base_uri.as_deref(),
    };
    let WysiwygState {
        blocks,
        active,
        cache,
        math_cache,
        drawio_cache,
        context_menu_pending,
        ..
    } = &mut app.wysiwyg;
    let context_menu_pending = std::mem::take(context_menu_pending);
    let active_index = active.as_ref().map(|active| active.index);

    let placeholder = active.as_ref().is_some_and(|block| block.placeholder);
    let mut active_rendered = false;
    let math_cache = Rc::clone(math_cache);
    let drawio_cache = Rc::clone(drawio_cache);
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            ui.add_space(crate::doc_style::gap_after_px(&blocks[index - 1].kind));
        }
        if block.kind == BlockKind::Footnote
            && (index == 0 || blocks[index - 1].kind != BlockKind::Footnote)
        {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(editor::CONTENT_GUTTER);
                ui.label(
                    egui::RichText::new(crate::tr!("脚注", "Footnotes"))
                        .size(10.5)
                        .color(palette.faint),
                );
            });
            ui.add_space(2.0);
        }
        if let Some(active_block) = active.as_mut() {
            if active_index == Some(index) {
                render_wysiwyg_active(
                    ui,
                    active_block,
                    layout,
                    &mut result,
                    &math_cache,
                    &drawio_cache,
                    cache,
                    context_menu_pending,
                );
                active_rendered = true;
                if !placeholder {
                    continue;
                }
                ui.add_space(crate::doc_style::gap_after_px(&block.kind));
            }
        }
        render_wysiwyg_block(
            ui,
            cache,
            &math_cache,
            &drawio_cache,
            block,
            index,
            layout,
            &mut result,
        );
    }

    if !active_rendered {
        if let Some(active_block) = active.as_mut() {
            if !blocks.is_empty() {
                ui.add_space(14.0);
            }
            render_wysiwyg_active(
                ui,
                active_block,
                layout,
                &mut result,
                &math_cache,
                &drawio_cache,
                cache,
                context_menu_pending,
            );
        }
    }

    let press_id = egui::Id::new(("stilus_wysiwyg_press", version));
    let primary_down = ui.input(|input| input.pointer.primary_down());
    if primary_down && ui.input(|input| input.pointer.is_decidedly_dragging()) {
        if let Some(press) = ui.memory(|memory| memory.data.get_temp::<(usize, usize)>(press_id)) {
            ui.memory_mut(|memory| {
                memory.data.remove_temp::<(usize, usize)>(press_id);
            });
            result.dragged_block = Some(press);
        }
    } else if !primary_down {
        ui.memory_mut(|memory| {
            memory.data.remove_temp::<(usize, usize)>(press_id);
        });
    }

    if selection_drag && primary_down {
        if let Some(pointer) = ui.input(|input| input.pointer.interact_pos()) {
            let speed = auto_scroll_speed(pointer.y, ui.clip_rect());
            if speed != 0.0 {
                ui.scroll_with_delta(egui::vec2(0.0, -speed));
                ui.ctx().request_repaint();
            }
        }
    }

    if let Some(offset) = scroll_to {
        if let Some(rect) = result
            .geometry
            .iter()
            .find_map(|geometry| match geometry.target {
                BlockTarget::Preview(index) => blocks
                    .get(index)
                    .filter(|block| block.range.start <= offset && offset < block.range.end)
                    .map(|_| geometry.body_rect),
                BlockTarget::Active => active_index
                    .and_then(|index| blocks.get(index))
                    .filter(|block| block.range.start <= offset && offset < block.range.end)
                    .map(|_| geometry.body_rect),
            })
        {
            ui.scroll_to_rect(rect, Some(Align::Center));
        }
    }

    result
}

fn is_plain_block(kind: &BlockKind) -> bool {
    matches!(kind, BlockKind::Paragraph | BlockKind::Heading(_))
}

fn document_image_base_uri(directory: &Path) -> String {
    let directory = std::fs::canonicalize(directory).unwrap_or_else(|_| directory.to_path_buf());
    let directory = directory.to_string_lossy().replace('\\', "/");
    let directory = directory.trim_end_matches('/');
    if directory.is_empty() {
        return "file:///".to_owned();
    }
    if directory.starts_with('/') {
        format!("file://{directory}/")
    } else {
        format!("file:///{directory}/")
    }
}

fn alert_bundle(dark: bool) -> egui_commonmark::AlertBundle {
    use egui_commonmark::Alert;
    let (note, tip, important, warning, caution) = if dark {
        (
            egui::Color32::from_rgb(0x44, 0x93, 0xF8),
            egui::Color32::from_rgb(0x3F, 0xB9, 0x50),
            egui::Color32::from_rgb(0xAB, 0x7D, 0xF8),
            egui::Color32::from_rgb(0xD2, 0x99, 0x22),
            egui::Color32::from_rgb(0xF8, 0x51, 0x49),
        )
    } else {
        (
            egui::Color32::from_rgb(0x09, 0x69, 0xDA),
            egui::Color32::from_rgb(0x1F, 0x88, 0x3D),
            egui::Color32::from_rgb(0x82, 0x50, 0xDF),
            egui::Color32::from_rgb(0x9A, 0x67, 0x00),
            egui::Color32::from_rgb(0xCF, 0x22, 0x2E),
        )
    };
    egui_commonmark::AlertBundle::from_alerts(vec![
        Alert {
            accent_color: note,
            icon: 'i',
            identifier: "NOTE".to_owned(),
            identifier_rendered: crate::i18n::pick("注意", "Note").to_owned(),
        },
        Alert {
            accent_color: tip,
            icon: '★',
            identifier: "TIP".to_owned(),
            identifier_rendered: crate::i18n::pick("提示", "Tip").to_owned(),
        },
        Alert {
            accent_color: important,
            icon: '!',
            identifier: "IMPORTANT".to_owned(),
            identifier_rendered: crate::i18n::pick("重要", "Important").to_owned(),
        },
        Alert {
            accent_color: warning,
            icon: '▲',
            identifier: "WARNING".to_owned(),
            identifier_rendered: crate::i18n::pick("警告", "Warning").to_owned(),
        },
        Alert {
            accent_color: caution,
            icon: '×',
            identifier: "CAUTION".to_owned(),
            identifier_rendered: crate::i18n::pick("谨慎", "Caution").to_owned(),
        },
    ])
}

fn parse_footnote_block(source: &str) -> Option<(&str, &str, usize)> {
    let body_start = source.len() - source.trim_start().len();
    let body = &source[body_start..];
    let rest = body.strip_prefix("[^")?;
    let label_end = rest.find("]:")?;
    let label = &rest[..label_end];
    if label.is_empty() || label.contains('\n') {
        return None;
    }
    let content_start = 2 + label_end + 2;
    let raw_content = &body[content_start..];
    let leading = raw_content.len() - raw_content.trim_start().len();
    let content = &raw_content[leading..];
    Some((label, content, body_start + content_start + leading))
}

fn footnote_label_at(source: &str, byte: usize) -> Option<&str> {
    let mut byte = byte.min(source.len());
    while byte > 0 && !source.is_char_boundary(byte) {
        byte -= 1;
    }
    let before = &source[..byte];
    let open = before.rfind("[^")?;
    let after = &source[open + 2..];
    let end = after.find(']')?;
    let label = &after[..end];
    if label.is_empty() || label.contains('\n') {
        return None;
    }
    let close = open + 2 + end;
    (byte <= close).then_some(label)
}

fn render_wysiwyg_footnote_block(
    ui: &mut egui::Ui,
    block: &Block,
    index: usize,
    layout: WysiwygLayout<'_>,
    result: &mut WysiwygUiResult,
) -> bool {
    let Some((label, content, content_offset)) = parse_footnote_block(&block.source) else {
        return false;
    };
    let WysiwygLayout {
        palette,
        content_width,
        doc_selection,
        ..
    } = layout;
    let body_width = (content_width - editor::CONTENT_GUTTER).max(220.0);
    let mut content_rect = None;
    ui.horizontal_top(|ui| {
        ui.add_space(editor::CONTENT_GUTTER);
        ui.vertical(|ui| {
            ui.set_width(body_width);
            ui.horizontal_top(|ui| {
                ui.label(
                    egui::RichText::new(format!("{label}."))
                        .size(editor::BODY_SIZE - 1.0)
                        .color(palette.accent)
                        .strong(),
                );
                ui.add_space(4.0);
                let mut job =
                    editor::preview_layout_job(content, palette, editor::LayoutSizes::editor());
                job.wrap.max_width = (body_width - 56.0).max(120.0);
                let galley = ui.ctx().fonts_mut(|fonts| fonts.layout_job(job));
                let response = ui
                    .add(egui::Label::new(galley).sense(Sense::click()))
                    .on_hover_cursor(CursorIcon::Text);
                if response.clicked() {
                    result.clicked_block = Some((index, content_offset.min(block.source.len())));
                }
                ui.add_space(4.0);
                let backlink = hover_tip(
                    ui.add(egui::Button::new(egui::RichText::new("↩").size(11.0)).frame(false)),
                    crate::tr!("回到引用", "Back to reference"),
                );
                if backlink.clicked() {
                    result.footnote_link = Some(FootnoteLink::Reference(label.to_owned()));
                }
                content_rect = Some(response.rect.union(backlink.rect));
            });
        });
    });
    let Some(body_rect) = content_rect else {
        return false;
    };
    if let Some(selection_rect) =
        paint_block_selection(ui, layout, block, body_rect, &BlockHit::Start)
    {
        result.selection_rect = Some(
            result
                .selection_rect
                .map_or(selection_rect, |existing| existing.union(selection_rect)),
        );
    }
    let _ = doc_selection;
    result.geometry.push(BlockGeometry {
        target: BlockTarget::Preview(index),
        body_rect,
        hit: BlockHit::Start,
    });
    true
}

#[allow(clippy::too_many_arguments)]
fn render_wysiwyg_block(
    ui: &mut egui::Ui,
    cache: &mut egui_commonmark::CommonMarkCache,
    math_cache: &Rc<RefCell<math::MathCache>>,
    drawio_cache: &Rc<RefCell<drawio::DrawioCache>>,
    block: &Block,
    index: usize,
    layout: WysiwygLayout<'_>,
    result: &mut WysiwygUiResult,
) {
    let WysiwygLayout {
        palette,
        content_width,
        version,
        doc_selection,
        image_base_uri,
        ..
    } = layout;
    let body_width = (content_width - editor::CONTENT_GUTTER).max(220.0);

    if block.kind == BlockKind::Footnote
        && render_wysiwyg_footnote_block(ui, block, index, layout, result)
    {
        return;
    }

    if let Some(latex) = math::display_math_source(&block.source) {
        render_wysiwyg_math_block(ui, math_cache, block, index, layout, latex, result);
        return;
    }

    if block.kind == BlockKind::Code {
        if let Some(xml) = drawio::block_xml(&block.source) {
            render_wysiwyg_drawio_block(ui, drawio_cache, block, index, layout, &xml, result);
            return;
        }
        if let Some(source) = crate::mermaid::block_source(&block.source) {
            if render_wysiwyg_mermaid_block(ui, block, index, layout, source, result) {
                return;
            }
        }
        render_wysiwyg_code_block(ui, block, index, layout, result);
        return;
    }

    let has_math = math::contains_math(&block.source);
    let has_image = block.source.contains("![");
    let plain = is_plain_block(&block.kind) && !has_math && !has_image;
    let sizes = if plain {
        editor::LayoutSizes::editor()
    } else {
        editor::LayoutSizes::commonmark(ui)
    };
    let math_size = match block.kind {
        BlockKind::Heading(level) => editor::LayoutSizes::commonmark(ui).heading(level),
        _ => editor::BODY_SIZE,
    };
    let math_color = match block.kind {
        BlockKind::Heading(_) => palette.strong,
        _ => palette.text,
    };
    let math_fn_cache = Rc::clone(math_cache);
    let error_color = palette.danger;
    let math_fn = move |ui: &mut egui::Ui, latex: &str, inline: bool| {
        math::render_math(
            ui,
            math_fn_cache.as_ref(),
            latex,
            inline,
            math_size,
            math_color,
            error_color,
        );
    };
    let mut gutter_rect = None;
    let mut body_rect = None;
    let mut block_hit = BlockHit::Start;

    let row = ui.horizontal_top(|ui| {
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(editor::CONTENT_GUTTER, 1.0), Sense::hover());
        gutter_rect = Some(rect);
        ui.vertical(|ui| {
            ui.set_width(body_width);
            ui.style_mut().interaction.selectable_labels = false;
            let body = if plain {
                let mut job = editor::preview_layout_job(&block.source, palette, sizes);
                job.wrap.max_width = body_width;
                let galley = ui.ctx().fonts_mut(|fonts| fonts.layout_job(job));
                let body = ui.add(egui::Label::new(galley.clone()));
                block_hit = BlockHit::Galley {
                    galley,
                    origin: body.rect.min,
                };
                body
            } else {
                let body = ui
                    .scope(|ui| {
                        ui.visuals_mut().widgets.active.fg_stroke.color = palette.strong;
                        ui.spacing_mut().item_spacing.y = 8.0;
                        egui_commonmark::CommonMarkViewer::new()
                            .default_width(Some(body_width as usize))
                            .max_image_width(Some(body_width as usize))
                            .default_implicit_uri_scheme(image_base_uri.unwrap_or("file://"))
                            .alerts(alert_bundle(ui.visuals().dark_mode))
                            .syntax_theme_light("InspiredGitHub")
                            .render_math_fn(Some(&math_fn))
                            .show(ui, cache, &block.source)
                            .response
                    })
                    .inner;
                let (regions, spans) = cache.take_source_hit_regions();
                block_hit = BlockHit::Commonmark { regions, spans };
                body
            };
            let mut rect = body.rect;
            if plain || matches!(block.kind, BlockKind::Heading(_)) {
                rect.max.x = rect.min.x + body_width;
            }
            body_rect = Some(rect);
        });
    });

    let row_rect = row.response.rect;
    let Some(gutter_rect) = gutter_rect else {
        return;
    };
    let Some(body_rect) = body_rect else {
        return;
    };
    let gutter_hit = Rect::from_min_max(
        egui::pos2(gutter_rect.left(), row_rect.top()),
        egui::pos2(gutter_rect.right(), row_rect.bottom()),
    );
    let gutter_id = egui::Id::new(("stilus_wysiwyg_edit", version, index));
    let gutter = ui
        .interact(gutter_hit, gutter_id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);

    let pointer = ui.input(|input| input.pointer.hover_pos());
    let hover_byte = pointer
        .filter(|pos| body_rect.contains(*pos))
        .map(|pos| block_hit.byte_at(&block.source, body_rect, pos));
    let hover_link = hover_byte.and_then(|byte| editor::link_target_at(&block.source, byte));
    let body_id = egui::Id::new(("stilus_wysiwyg_body", version, index));
    let body = ui
        .interact(body_rect, body_id, Sense::click())
        .on_hover_cursor(if hover_link.is_some() {
            CursorIcon::PointingHand
        } else {
            CursorIcon::Text
        });
    if let Some(target) = &hover_link {
        hover_tip(body.clone(), target);
    }

    if ui.input(|input| input.pointer.primary_pressed()) && (body.hovered() || gutter.hovered()) {
        result.preview_press = true;
        if body.hovered() {
            if let Some(pos) = ui.input(|input| input.pointer.interact_pos()) {
                let byte = block_hit.byte_at(&block.source, body_rect, pos);
                ui.memory_mut(|memory| {
                    memory.data.insert_temp(
                        egui::Id::new(("stilus_wysiwyg_press", version)),
                        (index, byte),
                    );
                });
            }
        }
    }

    if body.secondary_clicked() {
        if let Some(pos) = body.interact_pointer_pos() {
            let byte = block_hit.byte_at(&block.source, body_rect, pos);
            result.context_menu_block = Some((index, byte));
        }
    }

    if gutter.clicked() {
        if doc_selection.is_some() && ui.input(|input| input.modifiers.shift) {
            result.extend_selection = Some((index, 0));
        } else {
            result.clicked_block = Some((index, 0));
        }
    } else if body.clicked() {
        if let Some(pos) = body.interact_pointer_pos() {
            let byte = block_hit.byte_at(&block.source, body_rect, pos);
            if doc_selection.is_some() && ui.input(|input| input.modifiers.shift) {
                result.extend_selection = Some((index, byte));
            } else if let Some(label) = footnote_label_at(&block.source, byte) {
                result.footnote_link = Some(FootnoteLink::Definition(label.to_owned()));
            } else if let Some(target) = editor::link_target_at(&block.source, byte) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(target));
            } else {
                result.clicked_block = Some((index, byte));
            }
        }
    }

    if let Some(selection_rect) = paint_block_selection(ui, layout, block, body_rect, &block_hit) {
        result.selection_rect = Some(
            result
                .selection_rect
                .map_or(selection_rect, |existing| existing.union(selection_rect)),
        );
    }
    paint_block_matches(ui, layout, block, body_rect, &block_hit);
    result.geometry.push(BlockGeometry {
        target: BlockTarget::Preview(index),
        body_rect,
        hit: block_hit,
    });
}

fn code_fence_parts(source: &str) -> (Option<&str>, &str) {
    let first_end = source.find('\n').map(|index| index + 1);
    let first = &source[..first_end.map_or(source.len(), |end| end - 1)];
    let trimmed = first.trim_start();
    let Some(rest) = trimmed
        .strip_prefix("```")
        .or_else(|| trimmed.strip_prefix("~~~"))
    else {
        return (None, source);
    };
    let language = rest
        .trim()
        .split(|ch: char| ch.is_whitespace() || ch == ',')
        .next()
        .filter(|language| !language.is_empty());
    let Some(body_start) = first_end else {
        return (language, "");
    };
    let body = &source[body_start..];
    let trimmed_end = body.trim_end_matches(['\n', '\r']);
    let last_line_start = trimmed_end.rfind('\n').map_or(0, |index| index + 1);
    let last_line = trimmed_end[last_line_start..].trim_start();
    if last_line.starts_with("```") || last_line.starts_with("~~~") {
        let cut = if last_line_start == 0 {
            0
        } else {
            last_line_start - 1
        };
        (language, &body[..cut])
    } else {
        (language, body)
    }
}

fn render_wysiwyg_code_block(
    ui: &mut egui::Ui,
    block: &Block,
    index: usize,
    layout: WysiwygLayout<'_>,
    result: &mut WysiwygUiResult,
) {
    let WysiwygLayout {
        palette,
        content_width,
        version,
        ..
    } = layout;
    let body_width = (content_width - editor::CONTENT_GUTTER).max(220.0);
    let (language, code) = code_fence_parts(&block.source);
    let sizes = editor::LayoutSizes::commonmark(ui);

    let row = ui.horizontal_top(|ui| {
        ui.add_space(editor::CONTENT_GUTTER);
        ui.vertical(|ui| {
            ui.set_width(body_width);
            ui.style_mut().interaction.selectable_labels = false;
            let frame = egui::Frame::new()
                .fill(palette.code_bg)
                .stroke(Stroke::new(1.0, palette.border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 8));
            let framed = frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(language.unwrap_or("text"))
                            .monospace()
                            .size(10.5)
                            .color(palette.muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let button = ui.add(
                            egui::Button::new(
                                egui::RichText::new(crate::tr!("复制", "Copy"))
                                    .size(10.0)
                                    .color(palette.muted),
                            )
                            .frame(false),
                        );
                        if hover_tip(button, crate::tr!("复制代码", "Copy code")).clicked() {
                            result.copy_code = Some(code.to_owned());
                        }
                    });
                });
                ui.add_space(4.0);
                let mut job = editor::code_preview_layout_job(code, language, palette, sizes);
                job.wrap.max_width = ui.available_width();
                let galley = ui.ctx().fonts_mut(|fonts| fonts.layout_job(job));
                let label = ui.add(egui::Label::new(galley));
                label.rect
            });
            let label_rect = framed.inner;
            let frame_rect = framed.response.rect;
            let body_rect = Rect::from_min_max(
                egui::pos2(frame_rect.left() + 1.0, label_rect.top()),
                egui::pos2(frame_rect.right() - 1.0, frame_rect.bottom()),
            );
            body_rect
        })
        .inner
    });

    let row_rect = row.response.rect;
    if row_rect.height() <= 0.0 {
        return;
    }
    let body_rect = row.inner;
    if let Some(selection_rect) =
        paint_block_selection(ui, layout, block, body_rect, &BlockHit::Start)
    {
        result.selection_rect = Some(
            result
                .selection_rect
                .map_or(selection_rect, |existing| existing.union(selection_rect)),
        );
    }
    paint_block_matches(ui, layout, block, body_rect, &BlockHit::Start);
    result.geometry.push(BlockGeometry {
        target: BlockTarget::Preview(index),
        body_rect,
        hit: BlockHit::Start,
    });
    let hit = ui
        .interact(
            body_rect,
            egui::Id::new(("stilus_wysiwyg_code", version, index)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::Text);
    if hit.clicked() {
        result.clicked_block = Some((index, 0));
    }
    if hit.secondary_clicked() {
        result.context_menu_block = Some((index, 0));
    }
}

fn render_wysiwyg_mermaid_block(
    ui: &mut egui::Ui,
    block: &Block,
    index: usize,
    layout: WysiwygLayout<'_>,
    source: &str,
    result: &mut WysiwygUiResult,
) -> bool {
    let Ok(rendered) = crate::mermaid::render(ui.ctx(), source) else {
        return false;
    };
    let WysiwygLayout {
        content_width,
        version,
        ..
    } = layout;
    let body_width = (content_width - editor::CONTENT_GUTTER).max(220.0);
    let mut width = rendered.size.x.max(1.0);
    let mut height = rendered.size.y.max(1.0);
    if width > body_width {
        let scale = body_width / width;
        width *= scale;
        height *= scale;
    }
    let max_height = 640.0;
    if height > max_height {
        let scale = max_height / height;
        width *= scale;
        height *= scale;
    }

    let mut image_rect = None;
    ui.horizontal_top(|ui| {
        ui.add_space(editor::CONTENT_GUTTER);
        ui.vertical(|ui| {
            ui.set_width(body_width);
            ui.vertical_centered(|ui| {
                let response = ui.add(
                    egui::Image::new(&rendered.texture)
                        .fit_to_exact_size(egui::vec2(width, height))
                        .corner_radius(CornerRadius::same(6)),
                );
                image_rect = Some(response.rect);
            });
        });
    });
    let Some(body_rect) = image_rect else {
        return true;
    };
    if body_rect.height() <= 0.0 {
        return true;
    }
    if let Some(selection_rect) =
        paint_block_selection(ui, layout, block, body_rect, &BlockHit::Start)
    {
        result.selection_rect = Some(
            result
                .selection_rect
                .map_or(selection_rect, |existing| existing.union(selection_rect)),
        );
    }
    paint_block_matches(ui, layout, block, body_rect, &BlockHit::Start);
    result.geometry.push(BlockGeometry {
        target: BlockTarget::Preview(index),
        body_rect,
        hit: BlockHit::Start,
    });
    let hit = ui
        .interact(
            body_rect,
            egui::Id::new(("stilus_wysiwyg_mermaid", version, index)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::Text);
    if hit.clicked() {
        result.clicked_block = Some((index, 0));
    }
    if hit.secondary_clicked() {
        result.context_menu_block = Some((index, 0));
    }
    true
}

fn render_wysiwyg_math_block(
    ui: &mut egui::Ui,
    math_cache: &Rc<RefCell<math::MathCache>>,
    block: &Block,
    index: usize,
    layout: WysiwygLayout<'_>,
    latex: &str,
    result: &mut WysiwygUiResult,
) {
    let WysiwygLayout {
        palette,
        content_width,
        version,
        doc_selection: _,
        ..
    } = layout;
    let body_width = (content_width - editor::CONTENT_GUTTER).max(220.0);
    let row = ui.horizontal_top(|ui| {
        ui.add_space(editor::CONTENT_GUTTER);
        ui.vertical(|ui| {
            ui.set_width(body_width);
            ui.vertical_centered(|ui| {
                math::render_math(
                    ui,
                    math_cache.as_ref(),
                    latex,
                    false,
                    math::DISPLAY_MATH_SIZE,
                    palette.text,
                    palette.danger,
                );
            });
        });
    });

    let row_rect = row.response.rect;
    if row_rect.height() <= 0.0 {
        return;
    }
    if let Some(selection_rect) =
        paint_block_selection(ui, layout, block, row_rect, &BlockHit::Start)
    {
        result.selection_rect = Some(
            result
                .selection_rect
                .map_or(selection_rect, |existing| existing.union(selection_rect)),
        );
    }
    paint_block_matches(ui, layout, block, row_rect, &BlockHit::Start);
    result.geometry.push(BlockGeometry {
        target: BlockTarget::Preview(index),
        body_rect: row_rect,
        hit: BlockHit::Start,
    });
    let hit = ui
        .interact(
            row_rect,
            egui::Id::new(("stilus_wysiwyg_math", version, index)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::Text);
    if hit.clicked() {
        result.clicked_block = Some((index, 0));
    }
    if hit.secondary_clicked() {
        result.context_menu_block = Some((index, 0));
    }
}

fn render_wysiwyg_drawio_block(
    ui: &mut egui::Ui,
    drawio_cache: &Rc<RefCell<drawio::DrawioCache>>,
    block: &Block,
    index: usize,
    layout: WysiwygLayout<'_>,
    xml: &str,
    result: &mut WysiwygUiResult,
) {
    let WysiwygLayout {
        palette,
        content_width,
        version,
        ..
    } = layout;
    let body_width = (content_width - editor::CONTENT_GUTTER).max(220.0);
    let parsed = drawio_cache.borrow_mut().diagram(xml);
    let mut body_rect = None;
    let mut shown = None;
    ui.horizontal_top(|ui| {
        ui.add_space(editor::CONTENT_GUTTER);
        ui.vertical(|ui| {
            ui.set_width(body_width);
            match parsed.as_ref() {
                Ok(diagram) => {
                    let response = drawio::show(ui, diagram, body_width, palette, Sense::click());
                    body_rect = Some(response.rect);
                    shown = Some(response);
                }
                Err(err) => {
                    let message = crate::tf!(
                        "draw.io 图表渲染失败：{}",
                        "Failed to render draw.io diagram: {}",
                        err
                    );
                    body_rect = Some(drawio::show_error(ui, body_width, &message, palette));
                }
            }
        });
    });
    let Some(body_rect) = body_rect else {
        return;
    };
    if let Some(selection_rect) =
        paint_block_selection(ui, layout, block, body_rect, &BlockHit::Start)
    {
        result.selection_rect = Some(
            result
                .selection_rect
                .map_or(selection_rect, |existing| existing.union(selection_rect)),
        );
    }
    paint_block_matches(ui, layout, block, body_rect, &BlockHit::Start);
    result.geometry.push(BlockGeometry {
        target: BlockTarget::Preview(index),
        body_rect,
        hit: BlockHit::Start,
    });
    let hit = match shown {
        Some(response) => response,
        None => ui.interact(
            body_rect,
            egui::Id::new(("stilus_wysiwyg_drawio", version, index)),
            Sense::click(),
        ),
    }
    .on_hover_cursor(CursorIcon::Text);
    if hit.clicked() {
        let cursor = block.source.find('\n').map(|index| index + 1).unwrap_or(0);
        result.clicked_block = Some((index, cursor));
    }
    if hit.secondary_clicked() {
        let cursor = block.source.find('\n').map(|index| index + 1).unwrap_or(0);
        result.context_menu_block = Some((index, cursor));
    }
}

#[allow(clippy::too_many_arguments)]
fn render_wysiwyg_active(
    ui: &mut egui::Ui,
    active: &mut ActiveBlock,
    layout: WysiwygLayout<'_>,
    result: &mut WysiwygUiResult,
    math_cache: &Rc<RefCell<math::MathCache>>,
    drawio_cache: &Rc<RefCell<drawio::DrawioCache>>,
    cache: &mut egui_commonmark::CommonMarkCache,
    show_context_menu: bool,
) {
    let WysiwygLayout {
        palette,
        content_width,
        version,
        doc_selection: _,
        ..
    } = layout;
    let body_width = (content_width - editor::CONTENT_GUTTER).max(220.0);
    if active.kind == BlockKind::Table {
        let mut table_edit = active.table_edit.take();
        if let Some(table) = table_edit.as_mut() {
            let (rect, format_selection) = render_wysiwyg_table(
                ui,
                table,
                palette,
                body_width,
                version,
                active.index,
                active.range.start,
            );
            if let Some(selection) = format_selection {
                result.format_selection = Some(selection);
            }
            if table.dirty {
                let markdown = table.source();
                table.dirty = false;
                if markdown != active.buffer {
                    active.buffer = markdown;
                    result.changed = true;
                }
            }
            active.table_edit = table_edit;
            active.focus_pending = false;
            active.cursor_byte = 0;
            result.geometry.push(BlockGeometry {
                target: BlockTarget::Active,
                body_rect: rect,
                hit: BlockHit::Start,
            });
            if result.changed {
                ui.ctx().request_repaint();
            }
            return;
        }
        active.table_edit = table_edit;
    }
    let mut body_rect = None;
    let mut editor_galley = None;
    let mut editor_galley_pos = egui::Pos2::ZERO;
    let mut editor_dragged = false;
    let mut drag_items = Vec::new();
    let editor_id = egui::Id::new((
        "stilus_wysiwyg_active_editor",
        version,
        active.index,
        active.range.start,
    ));

    ui.horizontal_top(|ui| {
        ui.add_space(editor::CONTENT_GUTTER);
        ui.vertical(|ui| {
            ui.set_width(body_width);
            let focus = active.focus_pending;
            let enter = match active.kind {
                BlockKind::Paragraph | BlockKind::Heading(_) => editor::EnterAction::SplitBlock,
                BlockKind::List => editor::EnterAction::ContinueList,
                BlockKind::Code => editor::EnterAction::ExitFence,
                _ => editor::EnterAction::Newline,
            };
            let replace = active.pending_replace.take();
            let options = editor::BlockEditOptions {
                focus,
                cursor_byte: active.cursor_byte,
                enter,
                replace,
                show_context_menu,
            };
            let code_block = active.kind == BlockKind::Code;
            let mut show_editor = |ui: &mut egui::Ui| {
                editor::show_block(ui, &mut active.buffer, palette, editor_id, options.clone())
            };
            let output = if code_block {
                let inner_width = (body_width - 26.0).max(160.0);
                egui::Frame::new()
                    .fill(palette.code_bg)
                    .stroke(Stroke::new(1.0, palette.border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width(inner_width);
                        show_editor(ui)
                    })
                    .inner
            } else {
                show_editor(ui)
            };
            active.focus_pending = false;
            active.cursor_byte = output.cursor_byte;
            if matches!(
                active.kind,
                BlockKind::Paragraph | BlockKind::Heading(_) | BlockKind::List | BlockKind::Quote
            ) {
                if let Some(selection) = output.selection.clone() {
                    result.format_selection = Some(FormatSelection {
                        scope: SelectionScope::Active,
                        anchor: inline_selection_anchor(
                            &output.galley,
                            output.galley_pos,
                            &active.buffer,
                            &selection,
                        ),
                        range: selection,
                    });
                }
            }
            editor_dragged = output.response.dragged();

            if output.response.changed() {
                result.changed = true;
            }
            if output.context.open_find {
                result.open_find = true;
            }
            if let Some(markdown) = output.context.copy_to_word {
                result.copy_to_word = Some(markdown);
            }
            if let Some(warning) = output.warning {
                result.warning = Some((
                    emphasis::line_bounds(&active.buffer, warning.issue.range.start),
                    warning.rect,
                ));
            }
            match output.nav {
                Some(editor::BlockNav::Split(cursor_byte)) => {
                    result.split = Some(cursor_byte);
                }
                Some(editor::BlockNav::MergePrevious) => {
                    result.merge_previous = true;
                }
                Some(editor::BlockNav::MergeNext) => {
                    result.merge_next = true;
                }
                Some(editor::BlockNav::FocusPrevious { column }) => {
                    result.focus_previous = Some(column);
                }
                Some(editor::BlockNav::FocusNext { column }) => {
                    result.focus_next = Some(column);
                }
                Some(editor::BlockNav::ExitList {
                    line_start,
                    line_end,
                }) => {
                    result.exit_list = Some((line_start, line_end));
                }
                None => {}
            }

            if active.kind == BlockKind::List {
                drag_items = editor::list_drag_items(&active.buffer);
            }
            let previews = math::extract_math(&active.buffer);
            if !previews.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(crate::tr!("公式预览", "Formula preview"))
                        .size(9.5)
                        .color(palette.faint),
                );
                ui.add_space(2.0);

                let inline: Vec<&String> = previews
                    .iter()
                    .filter(|(_, display)| !display)
                    .map(|(latex, _)| latex)
                    .collect();
                if !inline.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for latex in inline {
                            math::render_math(
                                ui,
                                math_cache.as_ref(),
                                latex,
                                true,
                                editor::BODY_SIZE,
                                palette.text,
                                palette.danger,
                            );
                            ui.add_space(10.0);
                        }
                    });
                    ui.add_space(2.0);
                }

                for (latex, _) in previews.iter().filter(|(_, display)| *display) {
                    ui.vertical_centered(|ui| {
                        math::render_math(
                            ui,
                            math_cache.as_ref(),
                            latex,
                            false,
                            math::DISPLAY_MATH_SIZE,
                            palette.text,
                            palette.danger,
                        );
                    });
                    ui.add_space(2.0);
                }
            }
            if active.kind == BlockKind::Code {
                if let Some(xml) = drawio::block_xml(&active.buffer) {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(crate::tr!("图表预览", "Diagram preview"))
                            .size(9.5)
                            .color(palette.faint),
                    );
                    ui.add_space(2.0);
                    let parsed = drawio_cache.borrow_mut().diagram(&xml);
                    match parsed.as_ref() {
                        Ok(diagram) => {
                            drawio::show(ui, diagram, body_width, palette, Sense::hover());
                        }
                        Err(err) => {
                            let message = crate::tf!(
                                "draw.io 图表预览失败：{}",
                                "draw.io preview failed: {}",
                                err
                            );
                            drawio::show_error(ui, body_width, &message, palette);
                        }
                    }
                }
            }
            if active.kind == BlockKind::Table {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(crate::tr!("表格预览", "Table preview"))
                        .size(9.5)
                        .color(palette.faint),
                );
                ui.add_space(2.0);
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    egui_commonmark::CommonMarkViewer::new()
                        .default_width(Some(body_width as usize))
                        .syntax_theme_light("InspiredGitHub")
                        .show(ui, cache, &active.buffer);
                });
                cache.clear_source_hit_regions();
            }
            editor_galley = Some(output.galley);
            editor_galley_pos = output.galley_pos;
            body_rect = Some(output.response.rect);
        });
    });

    if let (Some(body_rect), Some(galley)) = (body_rect, editor_galley) {
        if result.cross_anchor.is_none()
            && editor_dragged
            && active.list_drag.is_none()
            && ui.input(|input| input.pointer.primary_down())
            && ui.input(|input| input.pointer.is_decidedly_dragging())
        {
            if let Some(pointer) = ui.input(|input| input.pointer.interact_pos()) {
                let outside_vertical =
                    pointer.y < body_rect.top() - 4.0 || pointer.y > body_rect.bottom() + 4.0;
                if outside_vertical {
                    if let Some(range) = egui::text_edit::TextEditState::load(ui.ctx(), editor_id)
                        .and_then(|state| state.cursor.char_range())
                    {
                        let anchor_byte =
                            editor::byte_index_at_char(&active.buffer, range.secondary.index.0);
                        result.cross_anchor = Some(active.range.start + anchor_byte);
                    }
                }
            }
        }
        if active.kind == BlockKind::List {
            render_list_drag_handles(
                ui,
                active,
                ListDragLayout {
                    palette,
                    version,
                    body_rect,
                    galley: &galley,
                    galley_pos: editor_galley_pos,
                    items: &drag_items,
                },
            );
        }
        result.geometry.push(BlockGeometry {
            target: BlockTarget::Active,
            body_rect,
            hit: BlockHit::Galley {
                galley,
                origin: editor_galley_pos,
            },
        });
    }
}

#[derive(Clone, Copy)]
enum TableCommand {
    InsertRow,
    InsertColumn,
    RemoveRow,
    RemoveColumn,
    Align(TableAlign),
}

fn render_wysiwyg_table(
    ui: &mut egui::Ui,
    table: &mut TableEditor,
    palette: &Palette,
    body_width: f32,
    version: u64,
    block_index: usize,
    block_start: usize,
) -> (Rect, Option<FormatSelection>) {
    let columns = table.table.column_count().max(1);
    let cell_width = ((body_width - 20.0) / columns as f32).clamp(110.0, 240.0);
    let mut clicked = None;
    let mut next = false;
    let mut previous = false;
    let mut down = false;
    let mut command = None;
    let mut rect = Rect::NOTHING;
    let mut active_selection = None;
    let mut active_cell_rect = None;
    let mut active_cell_pos = None;

    ui.horizontal_top(|ui| {
        ui.add_space(editor::CONTENT_GUTTER);
        ui.vertical(|ui| {
            ui.set_width(body_width);
            egui::ScrollArea::horizontal()
                .id_salt(("stilus_table_scroll", version, block_index, block_start))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let grid =
                        egui::Grid::new(("stilus_table_grid", version, block_index, block_start))
                            .spacing(egui::Vec2::ZERO)
                            .show(ui, |ui| {
                                for row in 0..table.table.visual_row_count() {
                                    for col in 0..columns {
                                        let position = CellPos { row, col };
                                        let active = table.active == position;
                                        let header = row == 0;
                                        let cell_id = egui::Id::new((
                                            "stilus_table_cell",
                                            version,
                                            block_index,
                                            block_start,
                                            row,
                                            col,
                                        ));
                                        let cell_text = table.table.cell_text(row, col).to_owned();
                                        let align = match table
                                            .table
                                            .aligns
                                            .get(col)
                                            .copied()
                                            .unwrap_or_default()
                                        {
                                            TableAlign::Center => egui::Align::Center,
                                            TableAlign::Right => egui::Align::RIGHT,
                                            TableAlign::None | TableAlign::Left => {
                                                egui::Align::LEFT
                                            }
                                        };
                                        let fill = if active {
                                            palette.hover
                                        } else if header {
                                            palette.sidebar_bg
                                        } else {
                                            Color32::TRANSPARENT
                                        };
                                        let stroke = if active {
                                            Stroke::new(1.0, palette.accent)
                                        } else {
                                            Stroke::new(0.5, palette.border)
                                        };
                                        let frame = egui::Frame::NONE
                                            .fill(fill)
                                            .stroke(stroke)
                                            .inner_margin(Margin::symmetric(8, 5))
                                            .show(ui, |ui| {
                                                ui.set_width(cell_width);
                                                ui.set_min_height(22.0);
                                                if active {
                                                    if ui.memory(|memory| memory.has_focus(cell_id))
                                                    {
                                                        next = ui.input_mut(|input| {
                                                            input.consume_key(
                                                                egui::Modifiers::NONE,
                                                                egui::Key::Tab,
                                                            )
                                                        });
                                                        if !next {
                                                            previous = ui.input_mut(|input| {
                                                                input.consume_key(
                                                                    egui::Modifiers::SHIFT,
                                                                    egui::Key::Tab,
                                                                )
                                                            });
                                                        }
                                                        if !next && !previous {
                                                            down = ui.input_mut(|input| {
                                                                input.consume_key(
                                                                    egui::Modifiers::NONE,
                                                                    egui::Key::Enter,
                                                                )
                                                            });
                                                        }
                                                    }
                                                    let family = if header {
                                                        crate::fonts::document_strong_family()
                                                    } else {
                                                        crate::fonts::document_family()
                                                    };
                                                    let response = ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut table.buffer,
                                                        )
                                                        .id(cell_id)
                                                        .frame(egui::Frame::NONE)
                                                        .margin(Margin::ZERO)
                                                        .desired_width(cell_width)
                                                        .horizontal_align(align)
                                                        .font(egui::FontId::new(
                                                            editor::BODY_SIZE,
                                                            family,
                                                        ))
                                                        .text_color(if header {
                                                            palette.strong
                                                        } else {
                                                            palette.text
                                                        }),
                                                    );
                                                    if table.focus_pending {
                                                        let mut state =
                                                            egui::text_edit::TextEditState::load(
                                                                ui.ctx(),
                                                                cell_id,
                                                            )
                                                            .unwrap_or_default();
                                                        state.cursor.set_char_range(Some(
                                                            egui::text::CCursorRange::one(
                                                                egui::text::CCursor::new(
                                                                    table.buffer.chars().count(),
                                                                ),
                                                            ),
                                                        ));
                                                        state.store(ui.ctx(), cell_id);
                                                        response.request_focus();
                                                        table.focus_pending = false;
                                                    }
                                                    if response.changed() {
                                                        table.sync_buffer();
                                                        table.dirty = true;
                                                    }
                                                    if response.lost_focus() {
                                                        table.commit();
                                                    }
                                                    if let Some(state) =
                                                        egui::text_edit::TextEditState::load(
                                                            ui.ctx(),
                                                            cell_id,
                                                        )
                                                    {
                                                        if let Some(range) =
                                                            state.cursor.char_range()
                                                        {
                                                            if range.primary != range.secondary {
                                                                let (start, end) =
                                                                    if range.primary.index.0
                                                                        <= range.secondary.index.0
                                                                    {
                                                                        (
                                                                            range.primary.index.0,
                                                                            range.secondary.index.0,
                                                                        )
                                                                    } else {
                                                                        (
                                                                            range.secondary.index.0,
                                                                            range.primary.index.0,
                                                                        )
                                                                    };
                                                                let start =
                                                                    editor::byte_index_at_char(
                                                                        &table.buffer,
                                                                        start,
                                                                    );
                                                                let end =
                                                                    editor::byte_index_at_char(
                                                                        &table.buffer,
                                                                        end,
                                                                    );
                                                                if start < end {
                                                                    active_selection =
                                                                        Some(start..end);
                                                                    active_cell_pos =
                                                                        Some(position);
                                                                }
                                                            }
                                                        }
                                                    }
                                                } else if cell_text.is_empty() {
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(" ")
                                                                .size(editor::BODY_SIZE),
                                                        )
                                                        .halign(align),
                                                    );
                                                } else {
                                                    let galley = table_cell_galley(
                                                        ui, &cell_text, palette, cell_width, header,
                                                    );
                                                    ui.add(
                                                        egui::Label::new(galley)
                                                            .truncate()
                                                            .halign(align),
                                                    );
                                                }
                                            });
                                        if active {
                                            active_cell_rect = Some(frame.response.rect);
                                        }
                                        rect = rect.union(frame.response.rect);
                                        if !active {
                                            let click_id = egui::Id::new((
                                                "stilus_table_cell_click",
                                                version,
                                                block_index,
                                                block_start,
                                                row,
                                                col,
                                            ));
                                            if ui
                                                .interact(
                                                    frame.response.rect,
                                                    click_id,
                                                    Sense::click(),
                                                )
                                                .clicked()
                                            {
                                                clicked = Some(position);
                                            }
                                        }
                                    }
                                    ui.end_row();
                                }
                            });
                    rect = rect.union(grid.response.rect);
                });

            let toolbar = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if table_toolbar_button(ui, crate::tr!("＋ 行", "+ Row"), true, palette) {
                    command = Some(TableCommand::InsertRow);
                }
                if table_toolbar_button(ui, crate::tr!("＋ 列", "+ Column"), true, palette) {
                    command = Some(TableCommand::InsertColumn);
                }
                if table_toolbar_button(
                    ui,
                    crate::tr!("－ 行", "− Row"),
                    table.active.row != 0,
                    palette,
                ) {
                    command = Some(TableCommand::RemoveRow);
                }
                if table_toolbar_button(ui, crate::tr!("－ 列", "− Column"), columns > 1, palette)
                {
                    command = Some(TableCommand::RemoveColumn);
                }
                ui.separator();
                let current = table
                    .table
                    .aligns
                    .get(table.active.col)
                    .copied()
                    .unwrap_or_default();
                for (label, align) in [
                    (crate::tr!("默认", "Default"), TableAlign::None),
                    (crate::tr!("左", "Left"), TableAlign::Left),
                    (crate::tr!("中", "Center"), TableAlign::Center),
                    (crate::tr!("右", "Right"), TableAlign::Right),
                ] {
                    if table_align_button(ui, label, current == align, palette) {
                        command = Some(TableCommand::Align(align));
                    }
                }
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(crate::tr!(
                        "Tab 下一格 · Enter 下一行 · Esc 完成",
                        "Tab next cell · Enter next row · Esc done"
                    ))
                    .size(9.5)
                    .color(palette.faint),
                );
            });
            rect = rect.union(toolbar.response.rect);
        });
    });

    let keep_selection = !next && !previous && !down && clicked.is_none() && command.is_none();
    if next {
        table.move_next(true);
    } else if previous {
        table.move_next(false);
    } else if down {
        table.move_down();
    } else if let Some(position) = clicked {
        table.activate(position);
    } else if let Some(command) = command {
        match command {
            TableCommand::InsertRow => table.insert_row_after_active(),
            TableCommand::InsertColumn => table.insert_column_after_active(),
            TableCommand::RemoveRow => {
                table.remove_active_row();
            }
            TableCommand::RemoveColumn => {
                table.remove_active_column();
            }
            TableCommand::Align(align) => {
                table.table.set_alignment(table.active.col, align);
                table.dirty = true;
            }
        }
    }

    let format_selection = if keep_selection {
        active_selection
            .zip(active_cell_pos)
            .zip(active_cell_rect)
            .map(|((range, pos), cell_rect)| FormatSelection {
                scope: SelectionScope::TableCell {
                    row: pos.row,
                    col: pos.col,
                },
                range,
                anchor: Rect::from_min_size(
                    egui::pos2(cell_rect.center().x, cell_rect.top()),
                    egui::vec2(1.0, editor::BODY_SIZE),
                ),
            })
    } else {
        None
    };

    (rect, format_selection)
}

fn table_cell_galley(
    ui: &egui::Ui,
    text: &str,
    palette: &Palette,
    width: f32,
    header: bool,
) -> Arc<egui::Galley> {
    let mut job = editor::preview_layout_job(text, palette, editor::LayoutSizes::editor());
    if header {
        for section in &mut job.sections {
            if section.format.font_id.size < 1.0 {
                continue;
            }
            if section.format.color == palette.text || section.format.color == palette.strong {
                section.format.font_id.family = crate::fonts::document_strong_family();
                section.format.color = palette.strong;
            }
        }
    }
    job.wrap.max_width = width;
    ui.ctx().fonts_mut(|fonts| fonts.layout_job(job))
}

fn table_align_button(ui: &mut egui::Ui, label: &str, selected: bool, palette: &Palette) -> bool {
    ui.add(
        egui::Button::new(egui::RichText::new(label).size(10.0).color(if selected {
            palette.accent
        } else {
            palette.muted
        }))
        .fill(if selected {
            palette.active
        } else {
            palette.sidebar_bg
        })
        .stroke(Stroke::new(
            1.0,
            if selected {
                palette.accent
            } else {
                palette.border
            },
        ))
        .corner_radius(CornerRadius::same(4))
        .min_size(egui::vec2(0.0, 20.0))
        .selected(selected),
    )
    .clicked()
}

fn table_toolbar_button(ui: &mut egui::Ui, label: &str, enabled: bool, palette: &Palette) -> bool {
    ui.add_enabled(
        enabled,
        egui::Button::new(egui::RichText::new(label).size(10.0).color(palette.muted))
            .fill(palette.sidebar_bg)
            .stroke(Stroke::new(1.0, palette.border))
            .corner_radius(CornerRadius::same(4))
            .min_size(egui::vec2(0.0, 20.0)),
    )
    .clicked()
}

#[derive(Clone, Copy)]
struct ListDragLayout<'a> {
    palette: &'a Palette,
    version: u64,
    body_rect: Rect,
    galley: &'a egui::Galley,
    galley_pos: egui::Pos2,
    items: &'a [editor::ListDragItem],
}

#[derive(Clone, Copy)]
struct DragLineGeometry {
    item: editor::ListDragItem,
    line_rect: Rect,
    subtree_bottom: f32,
}

#[derive(Clone, Copy)]
struct ReorderTarget {
    anchor: editor::ListDragItem,
    slot: editor::ListInsertSlot,
    indent: usize,
    y: f32,
}

fn reorder_target_for(
    geometry: &[DragLineGeometry],
    drag: &ListDragState,
    pointer: egui::Pos2,
) -> Option<ReorderTarget> {
    let level = drag_target_indent(drag.original_indent, drag.start_x, pointer.x);
    let dragged = geometry
        .iter()
        .find(|line| line.item.line_start == drag.line_start)?;
    let inside_dragged = |item: &editor::ListDragItem| {
        item.line_start >= dragged.item.line_start && item.line_start <= dragged.item.subtree_end
    };

    let anchor_index = geometry
        .iter()
        .rposition(|line| line.line_rect.top() <= pointer.y)
        .unwrap_or(0);
    let anchor = geometry.get(anchor_index)?;

    if !inside_dragged(&anchor.item) {
        if level == anchor.item.indent {
            if pointer.y < anchor.line_rect.center().y {
                return Some(ReorderTarget {
                    anchor: anchor.item,
                    slot: editor::ListInsertSlot::BeforeLine,
                    indent: level,
                    y: anchor.line_rect.top(),
                });
            }
            return Some(ReorderTarget {
                anchor: anchor.item,
                slot: editor::ListInsertSlot::AfterSubtree,
                indent: level,
                y: anchor.subtree_bottom,
            });
        }
        if level == anchor.item.indent + 2 {
            let first_child = geometry.get(anchor_index + 1).filter(|next| {
                next.item.indent > anchor.item.indent
                    && next.item.line_start < anchor.item.subtree_end
            });
            if first_child.is_none_or(|child| child.item.indent == level) {
                return Some(ReorderTarget {
                    anchor: anchor.item,
                    slot: editor::ListInsertSlot::AsFirstChild,
                    indent: level,
                    y: anchor.line_rect.bottom(),
                });
            }
        }
    }

    let mut best: Option<(f32, ReorderTarget)> = None;
    for line in geometry {
        if inside_dragged(&line.item) || line.item.indent != level {
            continue;
        }
        for (slot, y) in [
            (editor::ListInsertSlot::BeforeLine, line.line_rect.top()),
            (editor::ListInsertSlot::AfterSubtree, line.subtree_bottom),
        ] {
            let distance = (y - pointer.y).abs();
            if best
                .as_ref()
                .is_none_or(|(best_distance, _)| distance < *best_distance)
            {
                best = Some((
                    distance,
                    ReorderTarget {
                        anchor: line.item,
                        slot,
                        indent: level,
                        y,
                    },
                ));
            }
        }
    }
    best.map(|(_, target)| target)
}

fn auto_scroll_speed(pointer_y: f32, clip: Rect) -> f32 {
    const MAX_SPEED: f32 = 18.0;
    let edge = (clip.height() * 0.22).clamp(1.0, 40.0);
    let top = clip.top() + edge;
    let bottom = clip.bottom() - edge;
    if pointer_y < top {
        -((top - pointer_y) / edge).min(1.0) * MAX_SPEED
    } else if pointer_y > bottom {
        ((pointer_y - bottom) / edge).min(1.0) * MAX_SPEED
    } else {
        0.0
    }
}

fn render_list_drag_handles(
    ui: &mut egui::Ui,
    active: &mut ActiveBlock,
    layout: ListDragLayout<'_>,
) {
    let ListDragLayout {
        palette,
        version,
        body_rect,
        galley,
        galley_pos,
        items,
    } = layout;
    let pointer = ui.input(|input| input.pointer.interact_pos());
    let space = ui.fonts_mut(|fonts| fonts.glyph_width(&FontId::proportional(16.0), ' '));
    let dragged_line = active.list_drag.as_ref().map(|drag| drag.line_start);
    let mut geometry = Vec::with_capacity(items.len());

    for item in items {
        let char_index = active.buffer[..item.line_start].chars().count();
        let line_rect = galley
            .pos_from_cursor(egui::text::CCursor::new(char_index))
            .translate(galley_pos.to_vec2());
        let subtree_end_char = active.buffer[..item.subtree_end].chars().count();
        let subtree_bottom = galley
            .pos_from_cursor(egui::text::CCursor::new(subtree_end_char))
            .translate(galley_pos.to_vec2())
            .bottom();
        geometry.push(DragLineGeometry {
            item: *item,
            line_rect,
            subtree_bottom,
        });

        let handle_rect = Rect::from_center_size(
            egui::pos2(body_rect.left() - 15.0, line_rect.center().y),
            Vec2::splat(18.0),
        );
        let response = hover_tip(
            ui.interact(
                handle_rect,
                egui::Id::new((
                    "stilus_list_drag",
                    version,
                    active.range.start,
                    item.line_start,
                )),
                Sense::drag(),
            )
            .on_hover_cursor(CursorIcon::Grab),
            crate::tr!(
                "左右拖动调层级，上下拖动排序或跨层级移动，靠近边缘自动滚动",
                "Drag left/right to change level; up/down to reorder or move across levels; auto-scroll near edges"
            ),
        );
        let active_handle = dragged_line == Some(item.line_start);
        if response.hovered() || active_handle {
            ui.painter()
                .rect_filled(handle_rect, CornerRadius::same(5), palette.hover);
        }
        let color = if active_handle {
            palette.accent
        } else {
            palette.muted
        };
        let center = handle_rect.center();
        for offset in [-3.0, 0.0, 3.0] {
            ui.painter().line_segment(
                [
                    egui::pos2(center.x - 3.0, center.y + offset),
                    egui::pos2(center.x + 3.0, center.y + offset),
                ],
                Stroke::new(1.0, color),
            );
        }
        if response.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        if response.drag_started() {
            if let Some(pointer) = pointer {
                active.list_drag = Some(ListDragState {
                    line_start: item.line_start,
                    original_indent: item.indent,
                    target_indent: item.indent,
                    start_x: pointer.x,
                    start_y: pointer.y,
                });
            }
        }
    }

    let Some(mut drag) = active.list_drag.take() else {
        return;
    };
    ui.ctx().request_repaint();
    if pointer.is_some() && ui.input(|input| input.pointer.primary_down()) {
        if let Some(pointer) = pointer {
            let speed = auto_scroll_speed(pointer.y, ui.clip_rect());
            if speed != 0.0 {
                ui.scroll_with_delta(egui::vec2(0.0, -speed));
                ui.ctx().request_repaint();
            }
        }
    }
    let (dx, dy) = pointer
        .map(|pointer| (pointer.x - drag.start_x, pointer.y - drag.start_y))
        .unwrap_or((0.0, 0.0));
    let reorder_mode = dy.abs() > 10.0 && dy.abs() > dx.abs();
    let reorder_target = if reorder_mode {
        pointer.and_then(|pointer| reorder_target_for(&geometry, &drag, pointer))
    } else {
        if let Some(pointer) = pointer {
            drag.target_indent = drag_target_indent(drag.original_indent, drag.start_x, pointer.x);
        }
        None
    };

    if reorder_mode {
        if let Some(target) = reorder_target {
            let x0 = galley_pos.x + target.indent as f32 * space;
            let x1 = body_rect.right() - 12.0;
            ui.painter().line_segment(
                [egui::pos2(x0, target.y), egui::pos2(x1, target.y)],
                Stroke::new(2.0, palette.accent),
            );
            ui.painter()
                .circle_filled(egui::pos2(x0, target.y), 2.5, palette.accent);
            if let Some(pointer) = pointer {
                let label = if target.indent == drag.original_indent {
                    crate::tr!("排序", "Reorder").to_owned()
                } else {
                    crate::tf!("排序 · 层级 {}", "Reorder · level {}", target.indent / 2)
                };
                ui.painter().text(
                    egui::pos2(pointer.x + 12.0, pointer.y - 10.0),
                    Align2::LEFT_CENTER,
                    label,
                    FontId::proportional(9.5),
                    palette.accent,
                );
            }
        }
    } else if let Some(line) = geometry
        .iter()
        .find(|line| line.item.line_start == drag.line_start)
    {
        let guide_x = galley_pos.x + drag.target_indent as f32 * space;
        ui.painter().line_segment(
            [
                egui::pos2(guide_x, line.line_rect.top()),
                egui::pos2(guide_x, line.line_rect.bottom()),
            ],
            Stroke::new(1.5, palette.accent),
        );
        if let Some(pointer) = pointer {
            ui.painter().text(
                egui::pos2(pointer.x + 12.0, pointer.y - 10.0),
                Align2::LEFT_CENTER,
                crate::tf!("层级 {}", "Level {}", drag.target_indent / 2),
                FontId::proportional(9.5),
                palette.accent,
            );
        }
    }

    if ui.input(|input| input.pointer.any_released()) {
        if let Some(target) = reorder_target {
            if let Some((text, cursor_byte)) = editor::move_list_item(
                &active.buffer,
                drag.line_start,
                target.anchor.line_start,
                target.slot,
                target.indent,
            ) {
                active.pending_replace = Some(editor::BlockReplace { text, cursor_byte });
            }
        } else if !reorder_mode && drag.target_indent != drag.original_indent {
            if let Some((text, cursor_byte)) =
                editor::reindent_list_item(&active.buffer, drag.line_start, drag.target_indent)
            {
                active.pending_replace = Some(editor::BlockReplace { text, cursor_byte });
            }
        }
        ui.ctx().request_repaint();
    } else {
        active.list_drag = Some(drag);
    }
}

fn drag_target_indent(original_indent: usize, start_x: f32, pointer_x: f32) -> usize {
    let levels = ((pointer_x - start_x) / 24.0).round() as isize;
    (original_indent as isize + levels * 2).clamp(0, 24) as usize
}

fn emphasis_popup(app: &mut StilusApp, ctx: &egui::Context, palette: &Palette) {
    let Some(popup) = app.emphasis_popup.clone() else {
        return;
    };
    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        app.emphasis_popup = None;
        return;
    }

    let screen = ctx.content_rect();
    let width = 330.0;
    let height = 128.0;
    let mut pos = egui::pos2(popup.anchor.left(), popup.anchor.bottom() + 6.0);
    if pos.y + height > screen.bottom() {
        pos.y = popup.anchor.top() - height - 6.0;
    }
    pos.x = pos
        .x
        .min(screen.right() - width - 8.0)
        .max(screen.left() + 8.0);
    pos.y = pos
        .y
        .min(screen.bottom() - height - 8.0)
        .max(screen.top() + 8.0);

    let mut fix = false;
    let mut close = false;
    egui::Area::new(egui::Id::new("stilus_emphasis_popup"))
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(palette.sidebar_bg)
                .stroke(Stroke::new(1.0, palette.warning))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_max_width(width);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(crate::tr!(
                                "强调标记可能失效",
                                "Emphasis may not render"
                            ))
                            .size(12.5)
                            .family(crate::fonts::strong_family())
                            .strong()
                            .color(palette.warning),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("×").size(13.0).color(palette.muted),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(crate::tr!(
                            "中文标点紧邻 ** 时，CommonMark 不会识别为强调。修复会在失效的边界补一个空格。",
                            "CommonMark does not recognize ** next to CJK punctuation. The fix inserts a space at the broken boundary."
                        ))
                        .size(11.5)
                        .color(palette.text),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(crate::tr!("修复本行", "Fix this line"))
                                        .size(11.5),
                                )
                                .fill(palette.warning.gamma_multiply(0.14))
                                .stroke(Stroke::new(1.0, palette.warning)),
                            )
                            .clicked()
                        {
                            fix = true;
                        }
                        if ui
                            .add(egui::Button::new(
                                egui::RichText::new(crate::tr!("关闭", "Close")).size(11.5),
                            ))
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
        });

    if fix {
        let fixed = app.fix_emphasis_line(popup.target, popup.line);
        if fixed == 0 {
            app.emphasis_popup = None;
        }
    } else if close {
        app.emphasis_popup = None;
    }
}

fn about_window(app: &mut StilusApp, ctx: &egui::Context, palette: &Palette) {
    if !app.about_open {
        return;
    }
    let mut open = true;
    let mut close_clicked = false;
    egui::Window::new(crate::tr!("关于 Stilus", "About Stilus"))
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .open(&mut open)
        .show(ctx, |ui| {
            ui.set_min_width(340.0);
            ui.label(
                egui::RichText::new("Stilus")
                    .size(20.0)
                    .color(palette.strong),
            );
            ui.label(
                egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                    .size(11.5)
                    .color(palette.muted),
            );
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(crate::tr!(
                    "一个用纯 Rust 编写的快速、原生、跨平台 Markdown 编辑器。",
                    "A fast, native, cross-platform Markdown editor built in pure Rust."
                ))
                .size(12.0)
                .color(palette.text),
            );
            ui.add_space(8.0);
            ui.hyperlink_to(
                "github.com/awxiaoxian2020/stilus",
                "https://github.com/awxiaoxian2020/stilus",
            );
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new("AGPL-3.0-only")
                    .size(11.0)
                    .color(palette.muted),
            );
            ui.add_space(12.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(egui::Button::new(
                        egui::RichText::new(crate::tr!("关闭", "Close")).size(12.0),
                    ))
                    .clicked()
                {
                    close_clicked = true;
                }
            });
        });
    if !open || close_clicked {
        app.about_open = false;
    }
}

fn disk_conflict_modal(app: &mut StilusApp, ctx: &egui::Context, palette: &Palette) {
    if !app.disk_conflict || app.confirm.is_some() {
        return;
    }
    let mut decision: Option<bool> = None;
    egui::Modal::new(egui::Id::new("stilus_disk_conflict"))
        .frame(
            egui::Frame::new()
                .fill(palette.sidebar_bg)
                .inner_margin(Margin::symmetric(20, 16))
                .corner_radius(CornerRadius::same(10)),
        )
        .show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.label(
                egui::RichText::new(crate::tr!("文件已在外部被修改", "File Changed on Disk"))
                    .size(15.0)
                    .color(palette.strong),
            );
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(crate::tr!(
                    "该文件已被其他程序修改。重新加载会丢弃当前未保存的修改；保留则会继续使用当前内容，下次保存将覆盖磁盘上的版本。",
                    "This file was changed by another program. Reloading discards your unsaved edits; keeping them lets you continue, and the next save will overwrite the file on disk."
                ))
                .size(12.5)
                .color(palette.muted),
            );
            ui.add_space(16.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(egui::Button::new(
                        egui::RichText::new(crate::tr!("重新加载", "Reload")).size(12.0),
                    ))
                    .clicked()
                {
                    decision = Some(true);
                }
                if ui
                    .add(egui::Button::new(
                        egui::RichText::new(crate::tr!(
                            "保留我的修改",
                            "Keep My Changes"
                        ))
                        .size(12.0),
                    ))
                    .clicked()
                {
                    decision = Some(false);
                }
            });
        });
    match decision {
        Some(true) => app.reload_from_disk(),
        Some(false) => app.keep_local_version(),
        None => {}
    }
}

fn file_op_modal(app: &mut StilusApp, ctx: &egui::Context, palette: &Palette) {
    let mut delete: Option<PathBuf> = None;
    let mut cancel = false;

    let Some(op) = app.file_op.as_mut() else {
        return;
    };
    match op {
        FileOpDialog::Delete { path } => {
            let is_current = app.doc.path.as_deref() == Some(path.as_path());
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            egui::Modal::new(egui::Id::new("stilus_delete_file"))
                .frame(
                    egui::Frame::new()
                        .fill(palette.sidebar_bg)
                        .inner_margin(Margin::symmetric(20, 16))
                        .corner_radius(CornerRadius::same(10)),
                )
                .show(ctx, |ui| {
                    ui.set_max_width(400.0);
                    ui.label(
                        egui::RichText::new(crate::tr!("删除文件", "Delete File"))
                            .size(15.0)
                            .color(palette.strong),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(crate::tf!(
                            "确定要删除“{}”吗？此操作无法撤销。",
                            "Delete \"{}\"? This cannot be undone.",
                            name
                        ))
                        .size(12.5)
                        .color(palette.muted),
                    );
                    if is_current {
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(crate::tr!(
                                "这是当前打开的文档，删除后内容会保留为未命名文档。",
                                "This is the open document; its content will stay open as an untitled document."
                            ))
                            .size(11.5)
                            .color(palette.warning),
                        );
                    }
                    if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                        cancel = true;
                    }
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(egui::Button::new(
                                egui::RichText::new(crate::tr!("删除", "Delete"))
                                    .size(12.0)
                                    .color(palette.danger),
                            ))
                            .clicked()
                        {
                            delete = Some(path.clone());
                        }
                        if ui
                            .add(egui::Button::new(
                                egui::RichText::new(crate::tr!("取消", "Cancel")).size(12.0),
                            ))
                            .clicked()
                        {
                            cancel = true;
                        }
                    });
                });
        }
    }

    if let Some(path) = delete {
        app.delete_file(path);
    }
    if cancel {
        app.file_op = None;
    }
}

fn settings_section(ui: &mut egui::Ui, palette: &Palette, label: &str) {
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new(label)
            .size(10.5)
            .color(palette.muted)
            .strong(),
    );
    ui.add_space(4.0);
}

fn capture_shortcut(app: &mut StilusApp, ctx: &egui::Context, action: KeyAction) {
    let pressed = ctx.input(|input| {
        input.events.iter().find_map(|event| match event {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                repeat: false,
                ..
            } => Some((*key, *modifiers)),
            _ => None,
        })
    });
    let Some((key, modifiers)) = pressed else {
        return;
    };
    if key == egui::Key::Escape {
        app.key_capture = None;
        app.key_capture_error = None;
        return;
    }
    if key == egui::Key::Backspace && !modifiers.command && !modifiers.alt {
        app.keymap.set(action, None);
        app.key_capture = None;
        app.key_capture_error = None;
        app.apply_keymap_change(ctx);
        return;
    }
    let Some(name) = KeyName::from_egui(key) else {
        app.key_capture_error =
            Some(crate::tr!("不支持该按键", "That key is not supported").to_owned());
        ctx.request_repaint();
        return;
    };
    let binding = KeyBinding {
        command: modifiers.command,
        alt: modifiers.alt,
        shift: modifiers.shift,
        key: name,
    };
    if !binding.command && !binding.alt {
        app.key_capture_error = Some(
            crate::tr!(
                "请使用 Ctrl/⌘ 或 Alt 组合键",
                "Use Ctrl/⌘ or Alt in the shortcut"
            )
            .to_owned(),
        );
    } else if binding.is_reserved() {
        app.key_capture_error = Some(
            crate::tr!(
                "与编辑器内建快捷键冲突",
                "Conflicts with a built-in editor shortcut"
            )
            .to_owned(),
        );
    } else if let Some(other) = app.keymap.conflict(binding, action) {
        app.key_capture_error = Some(crate::tf!(
            "与「{}」冲突",
            "Conflicts with \"{}\"",
            other.label()
        ));
    } else {
        app.keymap.set(action, Some(binding));
        app.key_capture = None;
        app.key_capture_error = None;
        app.apply_keymap_change(ctx);
    }
    ctx.request_repaint();
}

fn settings_modal(app: &mut StilusApp, ctx: &egui::Context, palette: &Palette) {
    if !app.settings_open {
        return;
    }
    let mut close = false;
    egui::Modal::new(egui::Id::new("stilus_settings"))
        .frame(
            egui::Frame::new()
                .fill(palette.sidebar_bg)
                .inner_margin(Margin::symmetric(22, 18))
                .corner_radius(CornerRadius::same(10)),
        )
        .show(ctx, |ui| {
            ui.set_max_width(520.0);
            ui.label(
                egui::RichText::new(crate::tr!("设置", "Settings"))
                    .size(15.0)
                    .color(palette.strong),
            );
            ui.add_space(8.0);

            settings_section(ui, palette, crate::tr!("外观", "Appearance"));
            ui.horizontal(|ui| {
                for pref in [ThemePref::System, ThemePref::Light, ThemePref::Dark] {
                    let selected = app.theme_pref == pref;
                    if ui.selectable_label(selected, pref.label()).clicked() && !selected {
                        app.actions.push(Action::SetTheme(pref));
                    }
                }
            });

            settings_section(ui, palette, crate::tr!("语言", "Language"));
            ui.horizontal(|ui| {
                for pref in [
                    LanguagePref::System,
                    LanguagePref::Chinese,
                    LanguagePref::English,
                ] {
                    let selected = app.language_pref == pref;
                    if ui
                        .selectable_label(selected, i18n::pref_label(pref))
                        .clicked()
                        && !selected
                    {
                        app.actions.push(Action::SetLanguage(pref));
                    }
                }
            });

            settings_section(ui, palette, crate::tr!("更新", "Updates"));
            let mut auto_check = app.auto_check_updates();
            if ui
                .checkbox(
                    &mut auto_check,
                    egui::RichText::new(crate::tr!(
                        "自动检查更新（每天一次）",
                        "Check for updates automatically (daily)"
                    ))
                    .size(12.0),
                )
                .changed()
            {
                app.set_auto_update_check(auto_check, ctx);
            }
            ui.horizontal(|ui| {
                if ui
                    .button(
                        egui::RichText::new(crate::tr!("立即检查更新", "Check for Updates Now"))
                            .size(11.5),
                    )
                    .clicked()
                {
                    app.actions.push(Action::CheckUpdates);
                }
                ui.label(
                    egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .size(11.0)
                        .color(palette.muted),
                );
            });

            ui.add_space(6.0);
            ui.separator();
            settings_section(ui, palette, crate::tr!("快捷键", "Keyboard Shortcuts"));
            ui.label(
                egui::RichText::new(crate::tr!(
                    "点击“修改”后按下新的组合键；Esc 取消，Backspace 清除绑定。",
                    "Click \"Change\" then press a shortcut; Esc cancels, Backspace clears."
                ))
                .size(10.5)
                .color(palette.muted),
            );
            ui.add_space(6.0);
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for action in KeyAction::ALL {
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [150.0, 22.0],
                                egui::Label::new(
                                    egui::RichText::new(action.label())
                                        .size(12.0)
                                        .color(palette.text),
                                ),
                            );
                            let binding = app.keymap.get(action);
                            let text = match binding {
                                Some(binding) => binding.display(ctx),
                                None => crate::tr!("未绑定", "Unbound").to_owned(),
                            };
                            ui.add_sized(
                                [130.0, 22.0],
                                egui::Label::new(egui::RichText::new(text).size(12.0).color(
                                    if binding.is_some() {
                                        palette.strong
                                    } else {
                                        palette.faint
                                    },
                                ))
                                .truncate(),
                            );
                            if app.key_capture == Some(action) {
                                ui.label(
                                    egui::RichText::new(crate::tr!(
                                        "按下组合键…",
                                        "Press a shortcut…"
                                    ))
                                    .size(11.0)
                                    .color(palette.accent),
                                );
                                if ui
                                    .button(
                                        egui::RichText::new(crate::tr!("取消", "Cancel"))
                                            .size(11.0),
                                    )
                                    .clicked()
                                {
                                    app.key_capture = None;
                                    app.key_capture_error = None;
                                }
                            } else {
                                if ui
                                    .button(
                                        egui::RichText::new(crate::tr!("修改", "Change"))
                                            .size(11.0),
                                    )
                                    .clicked()
                                {
                                    app.key_capture = Some(action);
                                    app.key_capture_error = None;
                                }
                                if binding.is_some()
                                    && ui
                                        .button(
                                            egui::RichText::new(crate::tr!("清除", "Clear"))
                                                .size(11.0),
                                        )
                                        .clicked()
                                {
                                    app.keymap.set(action, None);
                                    app.apply_keymap_change(ctx);
                                }
                            }
                        });
                        if app.key_capture == Some(action) {
                            if let Some(error) = &app.key_capture_error {
                                ui.label(
                                    egui::RichText::new(error.as_str())
                                        .size(10.5)
                                        .color(palette.danger),
                                );
                            }
                        }
                        ui.add_space(2.0);
                    }
                });

            if let Some(action) = app.key_capture {
                capture_shortcut(app, ctx, action);
            } else if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
                close = true;
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui
                    .button(egui::RichText::new(crate::tr!(
                        "恢复默认快捷键",
                        "Reset Shortcuts"
                    )))
                    .clicked()
                {
                    app.keymap.reset();
                    app.key_capture = None;
                    app.key_capture_error = None;
                    app.apply_keymap_change(ctx);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button(egui::RichText::new(crate::tr!("关闭", "Close")).size(12.0))
                        .clicked()
                    {
                        close = true;
                    }
                });
            });
        });
    if close {
        app.settings_open = false;
        app.key_capture = None;
        app.key_capture_error = None;
    }
}

fn format_megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

fn update_banner(app: &mut StilusApp, ctx: &egui::Context, palette: &Palette) {
    if !app.update_banner_open {
        return;
    }
    let Some(version) = app
        .update_available
        .as_ref()
        .map(|available| available.version.clone())
    else {
        app.update_banner_open = false;
        return;
    };
    let state = app.update_download;
    let auto_install = update::auto_install_supported();
    let mut download = false;
    let mut cancel = false;
    let mut restart = false;
    let mut defer = false;
    let mut skip = false;
    let mut open = false;
    let mut reveal = false;
    let top_offset = if cfg!(target_os = "macos") {
        10.0
    } else {
        46.0
    };
    egui::Area::new(egui::Id::new("stilus_update_banner"))
        .anchor(Align2::CENTER_TOP, Vec2::new(0.0, top_offset))
        .order(egui::Order::Foreground)
        .movable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(palette.sidebar_bg)
                .stroke(Stroke::new(1.0, palette.accent))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    ui.set_max_width(680.0);
                    ui.horizontal(|ui| match state {
                        None => {
                            let download_label = if auto_install {
                                crate::tr!("下载并安装", "Download & Install")
                            } else {
                                crate::tr!("下载更新", "Download Update")
                            };
                            ui.label(
                                egui::RichText::new(crate::tf!(
                                    "发现新版本 {}",
                                    "Version {} is available",
                                    version
                                ))
                                .size(12.0)
                                .color(palette.strong),
                            );
                            ui.add_space(6.0);
                            if ui
                                .button(egui::RichText::new(download_label).size(11.5))
                                .clicked()
                            {
                                download = true;
                            }
                            if ui
                                .button(egui::RichText::new(crate::tr!("稍后", "Later")).size(11.5))
                                .clicked()
                            {
                                defer = true;
                            }
                            if ui
                                .button(
                                    egui::RichText::new(crate::tr!(
                                        "跳过此版本",
                                        "Skip This Version"
                                    ))
                                    .size(11.5),
                                )
                                .clicked()
                            {
                                skip = true;
                            }
                        }
                        Some(UpdateDownloadState::Downloading { received, total }) => {
                            ui.label(
                                egui::RichText::new(crate::tr!(
                                    "正在下载更新…",
                                    "Downloading update…"
                                ))
                                .size(12.0)
                                .color(palette.strong),
                            );
                            if let Some(total) = total.filter(|total| *total > 0) {
                                let fraction = (received as f32 / total as f32).clamp(0.0, 1.0);
                                ui.add(
                                    egui::ProgressBar::new(fraction)
                                        .desired_width(150.0)
                                        .text(format!("{:.0}%", fraction * 100.0)),
                                );
                            } else {
                                ui.add(egui::Spinner::new().size(13.0));
                                ui.label(
                                    egui::RichText::new(format_megabytes(received))
                                        .size(11.0)
                                        .color(palette.muted),
                                );
                            }
                            if ui
                                .button(
                                    egui::RichText::new(crate::tr!("取消", "Cancel")).size(11.5),
                                )
                                .clicked()
                            {
                                cancel = true;
                            }
                        }
                        Some(UpdateDownloadState::Verifying) => {
                            ui.add(egui::Spinner::new().size(13.0));
                            ui.label(
                                egui::RichText::new(crate::tr!(
                                    "正在校验更新包…",
                                    "Verifying the update package…"
                                ))
                                .size(12.0)
                                .color(palette.strong),
                            );
                        }
                        Some(UpdateDownloadState::Cancelling) => {
                            ui.label(
                                egui::RichText::new(crate::tr!(
                                    "正在取消下载…",
                                    "Cancelling the download…"
                                ))
                                .size(12.0)
                                .color(palette.muted),
                            );
                        }
                        Some(UpdateDownloadState::Ready) => {
                            ui.label(
                                egui::RichText::new(crate::tf!(
                                    "更新 {} 已就绪",
                                    "Update {} is ready",
                                    version
                                ))
                                .size(12.0)
                                .color(palette.strong),
                            );
                            if auto_install {
                                if ui
                                    .button(
                                        egui::RichText::new(crate::tr!(
                                            "立即重启并安装",
                                            "Restart & Install"
                                        ))
                                        .size(11.5),
                                    )
                                    .clicked()
                                {
                                    restart = true;
                                }
                            } else {
                                if ui
                                    .button(
                                        egui::RichText::new(crate::tr!(
                                            "打开安装包",
                                            "Open Package"
                                        ))
                                        .size(11.5),
                                    )
                                    .clicked()
                                {
                                    open = true;
                                }
                                if ui
                                    .button(
                                        egui::RichText::new(crate::tr!(
                                            "打开所在文件夹",
                                            "Show in Folder"
                                        ))
                                        .size(11.5),
                                    )
                                    .clicked()
                                {
                                    reveal = true;
                                }
                            }
                            if ui
                                .button(egui::RichText::new(crate::tr!("稍后", "Later")).size(11.5))
                                .clicked()
                            {
                                defer = true;
                            }
                        }
                    });
                });
        });
    if download {
        app.start_update_download(ctx);
    } else if cancel {
        app.cancel_update_download();
    } else if restart {
        app.request_update_restart(ctx);
    } else if open {
        app.open_update_package();
    } else if reveal {
        app.reveal_update_package();
    } else if skip {
        app.skip_available_update();
    } else if defer {
        if matches!(state, Some(UpdateDownloadState::Ready)) {
            app.defer_update_until_exit();
        } else {
            app.dismiss_update_notice();
        }
    }
}

fn update_dialog(app: &mut StilusApp, ctx: &egui::Context, palette: &Palette) {
    if !app.update_dialog_open {
        return;
    }
    let Some((version, release_url)) = app
        .update_available
        .as_ref()
        .map(|available| (available.version.clone(), available.url.clone()))
    else {
        app.update_dialog_open = false;
        return;
    };
    let state = app.update_download;
    let auto_install = update::auto_install_supported();
    let mut download = false;
    let mut cancel = false;
    let mut restart = false;
    let mut defer = false;
    let mut skip = false;
    let mut open = false;
    let mut reveal = false;
    egui::Modal::new(egui::Id::new("stilus_update_dialog"))
        .frame(
            egui::Frame::new()
                .fill(palette.sidebar_bg)
                .inner_margin(Margin::symmetric(20, 16))
                .corner_radius(CornerRadius::same(10)),
        )
        .show(ctx, |ui| {
            ui.set_max_width(420.0);
            match state {
                None => {
                    ui.label(
                        egui::RichText::new(crate::tr!("发现新版本", "Update Available"))
                            .size(15.0)
                            .color(palette.strong),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(crate::tf!(
                            "当前版本 v{}，最新版本 {}。",
                            "Current version v{}, latest version {}.",
                            env!("CARGO_PKG_VERSION"),
                            version
                        ))
                        .size(12.5)
                        .color(palette.text),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(if auto_install {
                            crate::tr!(
                                "下载并校验完成后，可以直接重启安装。",
                                "After downloading and verifying, Stilus can restart to install it."
                            )
                        } else {
                            crate::tr!(
                                "下载并校验完成后，请运行安装包完成安装。",
                                "After downloading and verifying, run the package to install it."
                            )
                        })
                        .size(11.5)
                        .color(palette.muted),
                    );
                    ui.add_space(2.0);
                    ui.hyperlink_to(
                        crate::tr!("查看发布说明", "View release notes"),
                        &release_url,
                    );
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let download_label = if auto_install {
                            crate::tr!("下载并安装", "Download & Install")
                        } else {
                            crate::tr!("下载更新", "Download Update")
                        };
                        if ui
                            .button(egui::RichText::new(download_label).size(12.0))
                            .clicked()
                        {
                            download = true;
                        }
                        if ui
                            .button(
                                egui::RichText::new(crate::tr!(
                                    "稍后提醒",
                                    "Remind Me Later"
                                ))
                                .size(12.0),
                            )
                            .clicked()
                        {
                            defer = true;
                        }
                        if ui
                            .button(
                                egui::RichText::new(crate::tr!(
                                    "跳过此版本",
                                    "Skip This Version"
                                ))
                                .size(12.0),
                            )
                            .clicked()
                        {
                            skip = true;
                        }
                    });
                }
                Some(UpdateDownloadState::Downloading { received, total }) => {
                    ui.label(
                        egui::RichText::new(crate::tr!("正在下载更新", "Downloading Update"))
                            .size(15.0)
                            .color(palette.strong),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(crate::tf!(
                            "正在下载版本 {}…",
                            "Downloading version {}…",
                            version
                        ))
                        .size(12.0)
                        .color(palette.text),
                    );
                    ui.add_space(8.0);
                    if let Some(total) = total.filter(|total| *total > 0) {
                        let fraction = (received as f32 / total as f32).clamp(0.0, 1.0);
                        ui.add(
                            egui::ProgressBar::new(fraction)
                                .desired_width(320.0)
                                .text(format!(
                                    "{:.0}% · {} / {}",
                                    fraction * 100.0,
                                    format_megabytes(received),
                                    format_megabytes(total)
                                )),
                        );
                    } else {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(14.0));
                            ui.label(
                                egui::RichText::new(format_megabytes(received))
                                    .size(12.0)
                                    .color(palette.text),
                            );
                        });
                    }
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(
                                egui::RichText::new(crate::tr!("取消下载", "Cancel")).size(12.0),
                            )
                            .clicked()
                        {
                            cancel = true;
                        }
                    });
                }
                Some(UpdateDownloadState::Verifying) => {
                    ui.label(
                        egui::RichText::new(crate::tr!(
                            "正在校验更新包",
                            "Verifying the Update"
                        ))
                        .size(15.0)
                        .color(palette.strong),
                    );
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.0));
                        ui.label(
                            egui::RichText::new(crate::tr!(
                                "正在校验 SHA-256…",
                                "Checking the SHA-256 checksum…"
                            ))
                            .size(12.0)
                            .color(palette.text),
                        );
                    });
                }
                Some(UpdateDownloadState::Cancelling) => {
                    ui.label(
                        egui::RichText::new(crate::tr!(
                            "正在取消下载…",
                            "Cancelling the Download…"
                        ))
                        .size(15.0)
                        .color(palette.strong),
                    );
                }
                Some(UpdateDownloadState::Ready) => {
                    ui.label(
                        egui::RichText::new(crate::tr!("更新已就绪", "Update Ready"))
                            .size(15.0)
                            .color(palette.strong),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(if auto_install {
                            crate::tr!(
                                "重启 Stilus 即可完成安装；退出后也会自动安装。",
                                "Restart Stilus to finish installing; it will also install when Stilus quits."
                            )
                        } else {
                            crate::tr!(
                                "更新包已下载并校验完成，请运行安装包完成安装。",
                                "The update package was downloaded and verified. Run it to finish installing."
                            )
                        })
                        .size(12.0)
                        .color(palette.text),
                    );
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if auto_install {
                            if ui
                                .button(
                                    egui::RichText::new(crate::tr!(
                                        "立即重启并安装",
                                        "Restart & Install"
                                    ))
                                    .size(12.0),
                                )
                                .clicked()
                            {
                                restart = true;
                            }
                        } else {
                            if ui
                                .button(
                                    egui::RichText::new(crate::tr!(
                                        "打开安装包",
                                        "Open Package"
                                    ))
                                    .size(12.0),
                                )
                                .clicked()
                            {
                                open = true;
                            }
                            if ui
                                .button(
                                    egui::RichText::new(crate::tr!(
                                        "打开所在文件夹",
                                        "Show in Folder"
                                    ))
                                    .size(12.0),
                                )
                                .clicked()
                            {
                                reveal = true;
                            }
                        }
                        if ui
                            .button(
                                egui::RichText::new(crate::tr!("稍后", "Later")).size(12.0),
                            )
                            .clicked()
                        {
                            defer = true;
                        }
                    });
                }
            }
        });
    if download {
        app.start_update_download(ctx);
    } else if cancel {
        app.cancel_update_download();
    } else if restart {
        app.request_update_restart(ctx);
    } else if open {
        app.open_update_package();
    } else if reveal {
        app.reveal_update_package();
    } else if skip {
        app.skip_available_update();
    } else if defer {
        if matches!(state, Some(UpdateDownloadState::Ready)) {
            app.defer_update_until_exit();
        } else {
            app.dismiss_update_notice();
        }
    }
}

fn update_network_modal(app: &mut StilusApp, ctx: &egui::Context, palette: &Palette) {
    let Some(message) = app.update_network_error.clone() else {
        return;
    };
    let mut close = false;
    egui::Modal::new(egui::Id::new("stilus_update_network"))
        .frame(
            egui::Frame::new()
                .fill(palette.sidebar_bg)
                .inner_margin(Margin::symmetric(20, 16))
                .corner_radius(CornerRadius::same(10)),
        )
        .show(ctx, |ui| {
            ui.set_max_width(400.0);
            ui.label(
                egui::RichText::new(crate::tr!("无法检查更新", "Can't Check for Updates"))
                    .size(15.0)
                    .color(palette.strong),
            );
            ui.add_space(8.0);
            ui.label(egui::RichText::new(message).size(12.5).color(palette.text));
            ui.add_space(16.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(egui::RichText::new(crate::tr!("关闭", "Close")).size(12.0))
                    .clicked()
                {
                    close = true;
                }
            });
        });
    if close {
        app.update_network_error = None;
    }
}

fn overlays(app: &mut StilusApp, ctx: &egui::Context, palette: &Palette) {
    if let Some(toast) = app.toast.take() {
        let ttl = match toast.kind {
            ToastKind::Info => Duration::from_secs(3),
            ToastKind::Error => Duration::from_secs(7),
        };
        if toast.created.elapsed() <= ttl {
            let (text_color, border) = match toast.kind {
                ToastKind::Info => (palette.text, palette.border),
                ToastKind::Error => (palette.danger, palette.danger),
            };
            egui::Area::new(egui::Id::new("stilus_toast"))
                .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -46.0))
                .order(egui::Order::Foreground)
                .interactable(false)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(palette.sidebar_bg)
                        .stroke(Stroke::new(1.0, border))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.set_max_width(520.0);
                            ui.label(
                                egui::RichText::new(&toast.text)
                                    .size(12.0)
                                    .color(text_color),
                            );
                        });
                });
            app.toast = Some(toast);
        }
    }

    about_window(app, ctx, palette);
    update_banner(app, ctx, palette);
    disk_conflict_modal(app, ctx, palette);
    file_op_modal(app, ctx, palette);
    settings_modal(app, ctx, palette);
    update_dialog(app, ctx, palette);
    update_network_modal(app, ctx, palette);
    emphasis_popup(app, ctx, palette);

    let Some(confirm) = app.confirm.take() else {
        return;
    };

    let mut decision: Option<bool> = None;
    egui::Modal::new(egui::Id::new("stilus_confirm"))
        .frame(
            egui::Frame::new()
                .fill(palette.sidebar_bg)
                .inner_margin(Margin::symmetric(20, 16))
                .corner_radius(CornerRadius::same(10)),
        )
        .show(ctx, |ui| {
            ui.set_max_width(360.0);
            ui.label(
                egui::RichText::new(crate::tr!("未保存的修改", "Unsaved changes"))
                    .size(15.0)
                    .color(palette.strong),
            );
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(confirm.message)
                    .size(12.5)
                    .color(palette.muted),
            );
            ui.add_space(16.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(egui::Button::new(
                        egui::RichText::new(crate::tr!("放弃修改", "Discard"))
                            .size(12.0)
                            .color(palette.danger),
                    ))
                    .clicked()
                {
                    decision = Some(true);
                }
                if ui
                    .add(egui::Button::new(
                        egui::RichText::new(crate::tr!("取消", "Cancel")).size(12.0),
                    ))
                    .clicked()
                {
                    decision = Some(false);
                }
            });
        });

    if decision.is_none() && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        decision = Some(false);
    }

    match decision {
        Some(true) => app.execute_pending(confirm.pending, ctx),
        Some(false) => {}
        None => app.confirm = Some(confirm),
    }
}

pub(crate) fn install_remote_image_loader(ctx: &egui::Context) {
    remote_image_loader::install(ctx);
}

mod remote_image_loader {
    use std::collections::HashMap;
    use std::io::Read as _;
    use std::sync::{Arc, Mutex};
    use std::task::Poll;
    use std::time::Duration;

    use egui::load::{Bytes, BytesLoadResult, BytesLoader, BytesPoll, LoadError};

    const MAX_BYTES: usize = 32 * 1024 * 1024;

    #[derive(Clone)]
    struct RemoteBytes {
        bytes: Arc<[u8]>,
        mime: Option<String>,
    }

    type Entry = Poll<Result<RemoteBytes, String>>;

    struct HttpImageLoader {
        cache: Arc<Mutex<HashMap<String, Entry>>>,
        language: crate::i18n::Language,
    }

    pub(super) fn install(ctx: &egui::Context) {
        ctx.add_bytes_loader(Arc::new(HttpImageLoader {
            cache: Default::default(),
            language: crate::i18n::current(),
        }));
    }

    impl BytesLoader for HttpImageLoader {
        fn id(&self) -> &str {
            concat!(module_path!(), "::HttpImageLoader")
        }

        fn load(&self, ctx: &egui::Context, uri: &str) -> BytesLoadResult {
            let scheme = uri.to_ascii_lowercase();
            if !(scheme.starts_with("http://") || scheme.starts_with("https://")) {
                return Err(LoadError::NotSupported);
            }
            let mut cache = self
                .cache
                .lock()
                .map_err(|_| LoadError::Loading("image cache is unavailable".to_owned()))?;
            if let Some(entry) = cache.get(uri).cloned() {
                return match entry {
                    Poll::Ready(Ok(file)) => Ok(BytesPoll::Ready {
                        size: None,
                        bytes: Bytes::Shared(file.bytes),
                        mime: file.mime,
                    }),
                    Poll::Ready(Err(err)) => Err(LoadError::Loading(err)),
                    Poll::Pending => Ok(BytesPoll::Pending { size: None }),
                };
            }
            cache.insert(uri.to_owned(), Poll::Pending);
            drop(cache);

            let cache = Arc::clone(&self.cache);
            let ctx = ctx.clone();
            let uri_owned = uri.to_owned();
            let language = self.language;
            let spawned = std::thread::Builder::new()
                .name("stilus-remote-image".to_owned())
                .spawn(move || {
                    crate::i18n::set(language);
                    let result = fetch(&uri_owned);
                    let Ok(mut cache) = cache.lock() else {
                        return;
                    };
                    if let Some(entry) = cache.get_mut(&uri_owned) {
                        *entry = Poll::Ready(result);
                        drop(cache);
                        ctx.request_repaint();
                    }
                });
            if let Err(err) = spawned {
                if let Ok(mut cache) = self.cache.lock() {
                    cache.remove(uri);
                }
                return Err(LoadError::Loading(crate::tf!(
                    "无法启动图片下载：{}",
                    "Could not start the image download: {}",
                    err
                )));
            }
            Ok(BytesPoll::Pending { size: None })
        }

        fn forget(&self, uri: &str) {
            if let Ok(mut cache) = self.cache.lock() {
                cache.remove(uri);
            }
        }

        fn forget_all(&self) {
            if let Ok(mut cache) = self.cache.lock() {
                cache.clear();
            }
        }

        fn byte_size(&self) -> usize {
            self.cache
                .lock()
                .map(|cache| {
                    cache
                        .values()
                        .map(|entry| match entry {
                            Poll::Ready(Ok(file)) => {
                                file.bytes.len() + file.mime.as_ref().map_or(0, String::len)
                            }
                            Poll::Ready(Err(err)) => err.len(),
                            Poll::Pending => 0,
                        })
                        .sum()
                })
                .unwrap_or(0)
        }

        fn has_pending(&self) -> bool {
            self.cache
                .lock()
                .map(|cache| cache.values().any(|entry| matches!(entry, Poll::Pending)))
                .unwrap_or(false)
        }
    }

    fn fetch(uri: &str) -> Result<RemoteBytes, String> {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(20))
            .build();
        let response = agent
            .get(uri)
            .set(
                "User-Agent",
                &format!("Stilus/{}", env!("CARGO_PKG_VERSION")),
            )
            .set("Accept", "image/*")
            .call()
            .map_err(|err| crate::tf!("图片请求失败：{}", "Image request failed: {}", err))?;
        let mime = response.header("Content-Type").map(str::to_owned);
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take((MAX_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|err| crate::tf!("读取图片失败：{}", "Could not read the image: {}", err))?;
        if bytes.len() > MAX_BYTES {
            return Err(crate::tr!(
                "远程图片过大（上限 32 MB）",
                "Remote image is too large (max 32 MB)"
            )
            .to_owned());
        }
        Ok(RemoteBytes {
            bytes: Arc::from(bytes),
            mime,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_a_list_grip_reindents_the_item() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let buffer = "- one\n- two".to_owned();
        let mut active = ActiveBlock {
            index: 0,
            range: 0..buffer.len(),
            buffer,
            focus_pending: false,
            cursor_byte: 0,
            kind: BlockKind::List,
            placeholder: false,
            list_drag: None,
            pending_replace: None,
            table_edit: None,
        };
        let mut galley = None;
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let mut job = editor::layout_job(&active.buffer, &palette, None, None);
                job.wrap.max_width = 300.0;
                galley = Some(ui.ctx().fonts_mut(|fonts| fonts.layout_job(job)));
            },
        );
        let galley = galley.expect("galley");
        let frame_rect = Rect::from_min_size(egui::pos2(80.0, 20.0), egui::vec2(320.0, 120.0));
        let galley_pos = egui::pos2(92.0, 36.0);
        let line_rect = galley
            .pos_from_cursor(egui::text::CCursor::new(0))
            .translate(galley_pos.to_vec2());
        let handle = egui::pos2(frame_rect.left() - 15.0, line_rect.center().y);
        let items = editor::list_drag_items(&active.buffer);

        {
            let mut run = |events: Vec<egui::Event>| {
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                };
                let layout = ListDragLayout {
                    palette: &palette,
                    version: 1,
                    body_rect: frame_rect,
                    galley: &galley,
                    galley_pos,
                    items: &items,
                };
                let _ = context.run_ui(raw, |ui| render_list_drag_handles(ui, &mut active, layout));
            };

            run(vec![egui::Event::PointerMoved(handle)]);
            run(vec![egui::Event::PointerButton {
                pos: handle,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }]);
            run(vec![egui::Event::PointerMoved(
                handle + egui::vec2(48.0, 0.0),
            )]);
            run(vec![egui::Event::PointerButton {
                pos: handle + egui::vec2(48.0, 0.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]);
        }

        let replace = active.pending_replace.expect("pending replacement");
        assert_eq!(replace.text, "    - one\n- two");
        assert_eq!(replace.cursor_byte, 6);
    }

    #[test]
    fn dragging_a_list_grip_vertically_reorders_siblings() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let buffer = "- one\n- two\n- three".to_owned();
        let mut active = ActiveBlock {
            index: 0,
            range: 0..buffer.len(),
            buffer,
            focus_pending: false,
            cursor_byte: 0,
            kind: BlockKind::List,
            placeholder: false,
            list_drag: None,
            pending_replace: None,
            table_edit: None,
        };
        let mut galley = None;
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let mut job = editor::layout_job(&active.buffer, &palette, None, None);
                job.wrap.max_width = 300.0;
                galley = Some(ui.ctx().fonts_mut(|fonts| fonts.layout_job(job)));
            },
        );
        let galley = galley.expect("galley");
        let frame_rect = Rect::from_min_size(egui::pos2(80.0, 20.0), egui::vec2(320.0, 120.0));
        let galley_pos = egui::pos2(92.0, 36.0);
        let line_rect = galley
            .pos_from_cursor(egui::text::CCursor::new(0))
            .translate(galley_pos.to_vec2());
        let handle = egui::pos2(frame_rect.left() - 15.0, line_rect.center().y);
        let items = editor::list_drag_items(&active.buffer);
        let last_line_start = items.last().expect("last item").line_start;
        let last_char = active.buffer[..last_line_start].chars().count();
        let last_rect = galley
            .pos_from_cursor(egui::text::CCursor::new(last_char))
            .translate(galley_pos.to_vec2());
        let target = egui::pos2(handle.x, last_rect.center().y + 30.0);

        {
            let mut run = |events: Vec<egui::Event>| {
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                };
                let layout = ListDragLayout {
                    palette: &palette,
                    version: 1,
                    body_rect: frame_rect,
                    galley: &galley,
                    galley_pos,
                    items: &items,
                };
                let _ = context.run_ui(raw, |ui| render_list_drag_handles(ui, &mut active, layout));
            };

            run(vec![egui::Event::PointerMoved(handle)]);
            run(vec![egui::Event::PointerButton {
                pos: handle,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }]);
            run(vec![egui::Event::PointerMoved(target)]);
            run(vec![egui::Event::PointerButton {
                pos: target,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]);
        }

        let replace = active.pending_replace.expect("pending replacement");
        assert_eq!(replace.text, "- two\n- three\n- one");
        assert_eq!(replace.cursor_byte, 16);
    }

    #[test]
    fn dragging_a_list_grip_vertically_moves_across_parents() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let buffer = "- one\n- two\n  - two-a\n- three".to_owned();
        let mut active = ActiveBlock {
            index: 0,
            range: 0..buffer.len(),
            buffer,
            focus_pending: false,
            cursor_byte: 0,
            kind: BlockKind::List,
            placeholder: false,
            list_drag: None,
            pending_replace: None,
            table_edit: None,
        };
        let mut galley = None;
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let mut job = editor::layout_job(&active.buffer, &palette, None, None);
                job.wrap.max_width = 300.0;
                galley = Some(ui.ctx().fonts_mut(|fonts| fonts.layout_job(job)));
            },
        );
        let galley = galley.expect("galley");
        let frame_rect = Rect::from_min_size(egui::pos2(80.0, 20.0), egui::vec2(320.0, 120.0));
        let galley_pos = egui::pos2(92.0, 36.0);
        let row_rect = |char_index: usize| {
            galley
                .pos_from_cursor(egui::text::CCursor::new(char_index))
                .translate(galley_pos.to_vec2())
        };
        let items = editor::list_drag_items(&active.buffer);
        let handle = egui::pos2(frame_rect.left() - 15.0, row_rect(22).center().y);
        let target = egui::pos2(handle.x + 24.0, row_rect(6).center().y);

        {
            let mut run = |events: Vec<egui::Event>| {
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                };
                let layout = ListDragLayout {
                    palette: &palette,
                    version: 1,
                    body_rect: frame_rect,
                    galley: &galley,
                    galley_pos,
                    items: &items,
                };
                let _ = context.run_ui(raw, |ui| render_list_drag_handles(ui, &mut active, layout));
            };

            run(vec![egui::Event::PointerMoved(handle)]);
            run(vec![egui::Event::PointerButton {
                pos: handle,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }]);
            run(vec![egui::Event::PointerMoved(target)]);
            run(vec![egui::Event::PointerButton {
                pos: target,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]);
        }

        let replace = active.pending_replace.expect("pending replacement");
        assert_eq!(replace.text, "- one\n- two\n  - three\n  - two-a");
        assert_eq!(replace.cursor_byte, 16);
    }

    #[test]
    fn dragging_a_list_grip_left_outdents_across_parents() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let buffer = "- one\n- two\n  - two-a\n- three".to_owned();
        let mut active = ActiveBlock {
            index: 0,
            range: 0..buffer.len(),
            buffer,
            focus_pending: false,
            cursor_byte: 0,
            kind: BlockKind::List,
            placeholder: false,
            list_drag: None,
            pending_replace: None,
            table_edit: None,
        };
        let mut galley = None;
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let mut job = editor::layout_job(&active.buffer, &palette, None, None);
                job.wrap.max_width = 300.0;
                galley = Some(ui.ctx().fonts_mut(|fonts| fonts.layout_job(job)));
            },
        );
        let galley = galley.expect("galley");
        let frame_rect = Rect::from_min_size(egui::pos2(80.0, 20.0), egui::vec2(320.0, 120.0));
        let galley_pos = egui::pos2(92.0, 36.0);
        let row_rect = |char_index: usize| {
            galley
                .pos_from_cursor(egui::text::CCursor::new(char_index))
                .translate(galley_pos.to_vec2())
        };
        let items = editor::list_drag_items(&active.buffer);
        let handle = egui::pos2(frame_rect.left() - 15.0, row_rect(12).center().y);
        let target = egui::pos2(handle.x - 24.0, row_rect(22).center().y + 30.0);

        {
            let mut run = |events: Vec<egui::Event>| {
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                };
                let layout = ListDragLayout {
                    palette: &palette,
                    version: 1,
                    body_rect: frame_rect,
                    galley: &galley,
                    galley_pos,
                    items: &items,
                };
                let _ = context.run_ui(raw, |ui| render_list_drag_handles(ui, &mut active, layout));
            };

            run(vec![egui::Event::PointerMoved(handle)]);
            run(vec![egui::Event::PointerButton {
                pos: handle,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }]);
            run(vec![egui::Event::PointerMoved(target)]);
            run(vec![egui::Event::PointerButton {
                pos: target,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]);
        }

        let replace = active.pending_replace.expect("pending replacement");
        assert_eq!(replace.text, "- one\n- two\n- three\n- two-a");
        assert_eq!(replace.cursor_byte, 22);
    }

    #[test]
    fn dragging_near_the_viewport_edge_scrolls_the_list() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let buffer = "- one\n- two".to_owned();
        let mut active = ActiveBlock {
            index: 0,
            range: 0..buffer.len(),
            buffer,
            focus_pending: false,
            cursor_byte: 0,
            kind: BlockKind::List,
            placeholder: false,
            list_drag: None,
            pending_replace: None,
            table_edit: None,
        };
        let mut galley = None;
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let mut job = editor::layout_job(&active.buffer, &palette, None, None);
                job.wrap.max_width = 300.0;
                galley = Some(ui.ctx().fonts_mut(|fonts| fonts.layout_job(job)));
            },
        );
        let galley = galley.expect("galley");
        let frame_rect = Rect::from_min_size(egui::pos2(80.0, 20.0), egui::vec2(320.0, 120.0));
        let galley_pos = egui::pos2(92.0, 36.0);
        let line_rect = galley
            .pos_from_cursor(egui::text::CCursor::new(0))
            .translate(galley_pos.to_vec2());
        let handle = egui::pos2(frame_rect.left() - 15.0, line_rect.center().y);
        let items = editor::list_drag_items(&active.buffer);
        let mut offset = 0.0;

        {
            let mut run = |events: Vec<egui::Event>| {
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                };
                let _ = context.run_ui(raw, |ui| {
                    let output = egui::ScrollArea::vertical()
                        .max_height(120.0)
                        .show(ui, |ui| {
                            ui.set_min_height(400.0);
                            let layout = ListDragLayout {
                                palette: &palette,
                                version: 1,
                                body_rect: frame_rect,
                                galley: &galley,
                                galley_pos,
                                items: &items,
                            };
                            render_list_drag_handles(ui, &mut active, layout);
                        });
                    offset = output.state.offset.y;
                });
            };

            run(vec![egui::Event::PointerMoved(handle)]);
            run(vec![egui::Event::PointerButton {
                pos: handle,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }]);
            run(vec![egui::Event::PointerMoved(egui::pos2(handle.x, 115.0))]);
            for _ in 0..4 {
                run(Vec::new());
            }
        }

        assert!(offset > 0.0, "offset was {offset}");
    }

    #[test]
    fn clicking_below_the_document_places_the_caret_at_the_last_block_end() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let mut app = crate::app::test_app("one\n\ntwo");
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let palette = Palette::light();
        let pointer = egui::pos2(450.0, 600.0);
        let frames = [
            Vec::new(),
            vec![egui::Event::PointerMoved(pointer)],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            });
        }

        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.index, 1);
        assert_eq!(active.cursor_byte, app.wysiwyg.blocks[1].source.len());
    }

    #[test]
    fn typing_a_fence_and_enter_enters_a_live_code_block() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("");
        app.start_wysiwyg_block();

        {
            let mut run = |events: Vec<egui::Event>| {
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                };
                let _ = context.run_ui(raw, |ui| {
                    let _ = wysiwyg_area(&mut app, ui, &palette);
                });
            };

            run(Vec::new());
            run(vec![egui::Event::Text("```rust".to_owned())]);
            run(vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
        }

        assert_eq!(app.doc.text, "```rust\n");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.kind, BlockKind::Code);
        assert_eq!(active.buffer, "```rust\n");

        {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::Text("fn main() {}".to_owned())],
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            });
        }
        assert_eq!(app.doc.text, "```rust\nfn main() {}");
    }

    #[test]
    fn enter_on_a_closing_fence_leaves_the_code_block() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("```rust\nfn main() {}\n```");
        let end = app.doc.text.len();
        app.edit_wysiwyg_block(0, end);

        let frames = [
            Vec::new(),
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            });
        }

        assert_eq!(app.doc.text, "```rust\nfn main() {}\n```\n\n");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert!(active.placeholder);
        assert_eq!(active.kind, BlockKind::Paragraph);
        assert_eq!(active.range, 26..26);
    }

    #[test]
    fn escape_finishes_code_block_editing() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("```rust\nfn main() {}\n```");
        let end = app.doc.text.len();
        app.edit_wysiwyg_block(0, end);

        let frames = [
            Vec::new(),
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                app.handle_shortcuts(ui.ctx());
                let _ = wysiwyg_area(&mut app, ui, &palette);
            });
        }

        assert!(app.wysiwyg.active.is_none());
        assert_eq!(app.doc.text, "```rust\nfn main() {}\n```");
    }

    #[test]
    fn arrow_down_at_the_end_of_a_trailing_code_block_starts_a_paragraph() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("```rust\nfn main() {}\n```");
        let end = app.doc.text.len();
        app.edit_wysiwyg_block(0, end);

        let frames = [
            Vec::new(),
            vec![egui::Event::Key {
                key: egui::Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            });
        }

        assert_eq!(app.doc.text, "```rust\nfn main() {}\n```\n\n");
        let active = app.wysiwyg.active.as_ref().expect("trailing paragraph");
        assert!(active.placeholder);
        assert_eq!(active.kind, BlockKind::Paragraph);
    }

    #[test]
    fn leaving_an_unclosed_code_block_inserts_the_closing_fence() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("```rust\nfn main() {");
        let end = app.doc.text.len();
        app.edit_wysiwyg_block(0, end);

        let frames = [
            Vec::new(),
            vec![egui::Event::Key {
                key: egui::Key::ArrowDown,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            });
        }

        assert_eq!(app.doc.text, "```rust\nfn main() {\n```\n\n");
        let active = app.wysiwyg.active.as_ref().expect("trailing paragraph");
        assert!(active.placeholder);
        assert_eq!(active.kind, BlockKind::Paragraph);
    }

    #[test]
    fn clicking_below_a_trailing_code_block_starts_a_paragraph() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("```rust\nfn main() {}\n```");
        let pointer = egui::pos2(450.0, 600.0);

        let frames = [
            Vec::new(),
            vec![egui::Event::PointerMoved(pointer)],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            });
        }

        assert_eq!(app.doc.text, "```rust\nfn main() {}\n```\n\n");
        let active = app.wysiwyg.active.as_ref().expect("trailing paragraph");
        assert!(active.placeholder);
        assert_eq!(active.kind, BlockKind::Paragraph);
    }

    #[test]
    fn editing_an_inline_table_cell_updates_markdown_and_navigates() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("| A | B |\n| --- | --- |\n| 1 | 2 |");
        app.edit_wysiwyg_block(0, 3);

        let run = |events: Vec<egui::Event>, app: &mut crate::app::StilusApp| {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(app, ui, &palette);
            });
        };

        run(Vec::new(), &mut app);
        run(vec![egui::Event::Text("X".to_owned())], &mut app);

        assert!(
            app.doc.text.contains("| AX | B |"),
            "document was {}",
            app.doc.text
        );
        let active = app.wysiwyg.active.as_ref().expect("active table");
        let editor = active.table_edit.as_ref().expect("table editor");
        assert_eq!(editor.active, CellPos { row: 0, col: 0 });
        assert_eq!(editor.table.cell_text(0, 0), "AX");

        run(
            vec![egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            &mut app,
        );
        let active = app.wysiwyg.active.as_ref().expect("active table");
        let editor = active.table_edit.as_ref().expect("table editor");
        assert_eq!(editor.active, CellPos { row: 0, col: 1 });
        assert_eq!(editor.buffer, "B");
    }

    #[test]
    fn inline_format_command_updates_the_active_block_and_selection() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let mut app = crate::app::test_app("hello");
        app.edit_wysiwyg_block(0, 0);
        let active = app.wysiwyg.active.as_ref().expect("active block");
        let editor_id = egui::Id::new((
            "stilus_wysiwyg_active_editor",
            app.doc.version,
            active.index,
            active.range.start,
        ));
        let selection = SelectionTarget {
            scope: SelectionScope::Active,
            range: 0..5,
        };

        app.apply_inline_format(&context, editor::InlineFormat::Underline, &selection);

        assert_eq!(app.doc.text, "<u>hello</u>");
        assert_eq!(
            app.wysiwyg.active.as_ref().expect("active block").buffer,
            "<u>hello</u>"
        );
        let state =
            egui::text_edit::TextEditState::load(&context, editor_id).expect("text edit state");
        let range = state.cursor.char_range().expect("selection");
        assert_eq!(range.primary.index.0, 8);
        assert_eq!(range.secondary.index.0, 3);
    }

    #[test]
    fn inline_format_command_updates_a_table_cell() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let mut app = crate::app::test_app("| A | B |\n| --- | --- |\n| 1 | 2 |");
        app.edit_wysiwyg_block(0, 2);
        let active = app.wysiwyg.active.as_ref().expect("active table");
        assert_eq!(
            active.table_edit.as_ref().expect("table editor").active,
            CellPos { row: 0, col: 0 }
        );
        let selection = SelectionTarget {
            scope: SelectionScope::TableCell { row: 0, col: 0 },
            range: 0..1,
        };

        app.apply_inline_format(&context, editor::InlineFormat::Bold, &selection);

        assert_eq!(app.doc.text, "| **A** | B |\n| --- | --- |\n| 1 | 2 |");
        let active = app.wysiwyg.active.as_ref().expect("active table");
        assert_eq!(
            active
                .table_edit
                .as_ref()
                .expect("table editor")
                .table
                .cell_text(0, 0),
            "**A**"
        );
    }

    #[test]
    fn footnote_helpers_parse_labels_and_click_targets() {
        let source = "[^1]: 来源一";
        let (label, content, offset) = parse_footnote_block(source).expect("footnote");
        assert_eq!(label, "1");
        assert_eq!(content, "来源一");
        assert_eq!(&source[offset..], "来源一");

        let paragraph = "正文[^note] 结束";
        let byte = paragraph.find("note").expect("label") + 1;
        assert_eq!(footnote_label_at(paragraph, byte), Some("note"));
        assert_eq!(footnote_label_at(paragraph, paragraph.len() - 1), None);
    }

    #[test]
    fn clicking_a_list_preview_opens_the_clicked_item() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let mut app = crate::app::test_app("- alpha\n- beta");
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let palette = Palette::light();
        let raw = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let mut geometry = Vec::new();
        let _ = context.run_ui(raw, |ui| {
            geometry = wysiwyg_area(&mut app, ui, &palette);
        });

        let block = geometry.first().expect("block geometry");
        let source = block_source(&app, block).to_owned();
        let beta_start = source.find("beta").expect("beta in source");
        let region = match &block.hit {
            BlockHit::Commonmark { regions, .. } => regions
                .iter()
                .find(|region| source[region.source.clone()].contains("beta"))
                .expect("beta region"),
            _ => panic!("expected a commonmark block"),
        };
        let pointer = region.rect.center();
        let frames = [
            vec![egui::Event::PointerMoved(pointer)],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            });
        }

        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.index, 0);
        assert!(
            active.cursor_byte >= beta_start && active.cursor_byte <= beta_start + "beta".len(),
            "cursor {} outside beta at {beta_start}",
            active.cursor_byte
        );
    }

    fn block_source<'a>(app: &'a crate::app::StilusApp, block: &BlockGeometry) -> &'a str {
        match block.target {
            BlockTarget::Preview(index) => app
                .wysiwyg
                .blocks
                .get(index)
                .map_or("", |block| block.source.as_str()),
            BlockTarget::Active => app
                .wysiwyg
                .active
                .as_ref()
                .map_or("", |active| active.buffer.as_str()),
        }
    }

    #[test]
    fn clicking_a_preview_paragraph_lands_on_the_clicked_character() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let mut app = crate::app::test_app("alpha **bold** omega");
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let palette = Palette::light();
        let mut geometry = Vec::new();
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                geometry = wysiwyg_area(&mut app, ui, &palette);
            },
        );

        let source = "alpha **bold** omega";
        let block = geometry.first().expect("block geometry");
        let (galley, origin) = match &block.hit {
            BlockHit::Galley { galley, origin } => (galley, *origin),
            _ => panic!("expected a plain paragraph"),
        };
        let o_char = source.chars().position(|ch| ch == 'o').expect("o in bold");
        let cursor = galley.pos_from_cursor(egui::text::CCursor::new(o_char));
        let pointer = origin + cursor.center().to_vec2();
        let frames = [
            vec![egui::Event::PointerMoved(pointer)],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            });
        }

        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.index, 0);
        assert_eq!(active.cursor_byte, source.find("bold").unwrap() + 1);
    }

    #[test]
    fn clicking_the_right_margin_maps_to_the_nearest_row_end() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let mut app = crate::app::test_app("- alpha\n- beta");
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let palette = Palette::light();
        let mut geometry = Vec::new();
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                geometry = wysiwyg_area(&mut app, ui, &palette);
            },
        );

        let source = "- alpha\n- beta";
        let region = match &geometry.first().expect("geometry").hit {
            BlockHit::Commonmark { regions, .. } => regions
                .iter()
                .find(|region| source[region.source.clone()].contains("alpha"))
                .expect("alpha region"),
            _ => panic!("expected a commonmark block"),
        };
        let pointer = egui::pos2(screen.right() - 40.0, region.rect.center().y);
        let frames = [
            vec![egui::Event::PointerMoved(pointer)],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            });
        }

        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.index, 0);
        assert_eq!(
            active.cursor_byte,
            source.find("alpha").unwrap() + "alpha".len()
        );
    }

    #[test]
    fn clicking_next_to_a_link_in_an_alert_does_not_open_it() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let source = "> [!NOTE]\n> 支持 [链接](https://example.com) 以及后续文字。";
        let mut app = crate::app::test_app(source);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let palette = Palette::light();
        let mut geometry = Vec::new();
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                geometry = wysiwyg_area(&mut app, ui, &palette);
            },
        );

        let link = geometry
            .iter()
            .find_map(|block| match &block.hit {
                BlockHit::Commonmark { spans, .. } => spans
                    .iter()
                    .find(|span| source[span.source_start..].starts_with("链接")),
                _ => None,
            })
            .expect("link span");
        let pointer = egui::pos2(link.rect.left() - 1.0, link.rect.center().y);
        let frames = [
            vec![egui::Event::PointerMoved(pointer)],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        let mut output = None;
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            output = Some(context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            }));
        }

        let output = output.expect("release frame");
        assert!(
            !output
                .platform_output
                .commands
                .iter()
                .any(|command| matches!(command, egui::OutputCommand::OpenUrl(_))),
            "clicking next to the link opened it"
        );
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.index, 0);
        assert!(
            active.cursor_byte < link.source_start,
            "cursor {} landed inside the link label",
            active.cursor_byte
        );
    }

    #[test]
    fn clicking_a_link_label_in_an_alert_opens_it() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let source = "> [!NOTE]\n> 支持 [链接](https://example.com) 以及后续文字。";
        let mut app = crate::app::test_app(source);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let palette = Palette::light();
        let mut geometry = Vec::new();
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                geometry = wysiwyg_area(&mut app, ui, &palette);
            },
        );

        let link = geometry
            .iter()
            .find_map(|block| match &block.hit {
                BlockHit::Commonmark { spans, .. } => spans
                    .iter()
                    .find(|span| source[span.source_start..].starts_with("链接")),
                _ => None,
            })
            .expect("link span");
        let pointer = link.rect.center();
        let frames = [
            vec![egui::Event::PointerMoved(pointer)],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        let mut output = None;
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            output = Some(context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            }));
        }

        let opened = output
            .expect("release frame")
            .platform_output
            .commands
            .iter()
            .any(|command| {
                matches!(command, egui::OutputCommand::OpenUrl(url) if url.url == "https://example.com")
            });
        assert!(opened, "clicking the link label did not open it");
    }

    #[test]
    fn dragging_a_preview_block_starts_cross_block_selection() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("hello world");
        let mut geometry = Vec::new();
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                geometry = wysiwyg_area(&mut app, ui, &palette);
            },
        );
        let block = geometry.first().expect("block geometry");
        let (galley, origin) = match &block.hit {
            BlockHit::Galley { galley, origin } => (galley, *origin),
            _ => panic!("expected a plain paragraph"),
        };
        let start = galley.pos_from_cursor(egui::text::CCursor::new(1)).center() + origin.to_vec2();
        let end = galley.pos_from_cursor(egui::text::CCursor::new(6)).center() + origin.to_vec2();

        let frames = [
            vec![egui::Event::PointerMoved(start)],
            vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerMoved(end)],
            vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            });
        }

        assert!(app.wysiwyg.active.is_none());
        assert_eq!(
            app.wysiwyg.selection.map(|selection| selection.range()),
            Some(1..6)
        );
        assert_eq!(
            app.wysiwyg_selection_range()
                .map(|range| app.doc.text[range].to_owned()),
            Some("ello ".to_owned())
        );
    }

    #[test]
    fn dragging_across_blocks_selects_the_document_range() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("alpha beta\n\ngamma delta");
        let mut geometry = Vec::new();
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                geometry = wysiwyg_area(&mut app, ui, &palette);
            },
        );
        assert_eq!(geometry.len(), 2);

        let start = egui::pos2(
            geometry[0].body_rect.left() + 16.0,
            geometry[0].body_rect.center().y,
        );
        let end = geometry[1].body_rect.center();
        let anchor_local = {
            let block = &app.wysiwyg.blocks[0];
            geometry[0]
                .hit
                .byte_at(&block.source, geometry[0].body_rect, start)
        };
        let head_local = {
            let block = &app.wysiwyg.blocks[1];
            geometry[1]
                .hit
                .byte_at(&block.source, geometry[1].body_rect, end)
        };
        let anchor = app.wysiwyg.blocks[0].range.start + anchor_local;
        let head = app.wysiwyg.blocks[1].range.start + head_local;
        let expected = anchor.min(head)..anchor.max(head);
        assert!(expected.start < app.wysiwyg.blocks[0].range.end);
        assert!(expected.end > app.wysiwyg.blocks[1].range.start);

        let frames = [
            vec![egui::Event::PointerMoved(start)],
            vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerMoved(end)],
            vec![egui::Event::PointerMoved(end)],
            vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            });
        }

        let expected_text = app.doc.text[expected.clone()].to_owned();
        assert!(app.wysiwyg.active.is_none());
        assert_eq!(
            app.wysiwyg.selection.map(|selection| selection.range()),
            Some(expected)
        );
        assert_eq!(
            app.wysiwyg_selection_range()
                .map(|range| app.doc.text[range].to_owned()),
            Some(expected_text)
        );
    }

    #[test]
    fn dragging_out_of_the_active_block_starts_cross_block_selection() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("alpha beta\n\ngamma delta");
        app.edit_wysiwyg_block(0, 2);
        assert!(app.wysiwyg.active.is_some());

        let mut geometry = Vec::new();
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                geometry = wysiwyg_area(&mut app, ui, &palette);
            },
        );
        assert!(geometry.len() >= 2, "geometry: {}", geometry.len());
        let start = egui::pos2(
            geometry[0].body_rect.left() + 8.0,
            geometry[0].body_rect.center().y,
        );
        let end = geometry[1].body_rect.center();

        let frames = [
            vec![egui::Event::PointerMoved(start)],
            vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerMoved(end)],
            vec![egui::Event::PointerMoved(end)],
            vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            });
        }

        assert!(app.wysiwyg.active.is_none());
        let range = app
            .wysiwyg
            .selection
            .map(|selection| selection.range())
            .expect("cross selection");
        assert!(range.start < app.wysiwyg.blocks[0].range.end);
        assert!(range.end > app.wysiwyg.blocks[1].range.start);
    }

    #[test]
    fn selection_highlight_follows_glyph_columns() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("abcdef\n\nghijkl");
        app.wysiwyg.selection = Some(CrossSelection { anchor: 2, head: 5 });

        let mut geometry = Vec::new();
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                geometry = wysiwyg_area(&mut app, ui, &palette);
            },
        );

        let block = geometry.first().expect("first block");
        let (galley, origin) = match &block.hit {
            BlockHit::Galley { galley, origin } => (galley, *origin),
            _ => panic!("expected a plain paragraph"),
        };
        let expected_left = origin.x + galley.pos_from_cursor(egui::text::CCursor::new(2)).left();
        let expected_right = origin.x + galley.pos_from_cursor(egui::text::CCursor::new(5)).left();

        let rect = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Rect(rect) if rect.fill == palette.selection => Some(rect.rect),
                _ => None,
            })
            .find(|rect| (rect.left() - expected_left).abs() < 1.0)
            .expect("selection rect at the anchor column");
        assert!(
            (rect.right() - expected_right).abs() < 1.0,
            "selection right {} != glyph {}",
            rect.right(),
            expected_right
        );
    }

    #[test]
    fn shift_click_extends_the_cross_block_selection() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("alpha beta\n\ngamma delta");
        app.wysiwyg.selection = Some(CrossSelection { anchor: 1, head: 3 });

        let mut geometry = Vec::new();
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                geometry = wysiwyg_area(&mut app, ui, &palette);
            },
        );
        let target = geometry[1].body_rect.center();
        let frames = [
            vec![egui::Event::PointerMoved(target)],
            vec![egui::Event::PointerButton {
                pos: target,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::SHIFT,
            }],
            vec![egui::Event::PointerButton {
                pos: target,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::SHIFT,
            }],
        ];
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                modifiers: egui::Modifiers::SHIFT,
                events,
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            });
        }

        assert!(app.wysiwyg.active.is_none());
        let selection = app.wysiwyg.selection.expect("selection");
        assert_eq!(selection.anchor, 1);
        assert!(selection.head > app.wysiwyg.blocks[1].range.start);
    }

    #[test]
    fn cross_block_selection_paints_highlight_rects() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("alpha beta\n\ngamma delta");
        app.wysiwyg.selection = Some(CrossSelection {
            anchor: 3,
            head: 14,
        });

        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            },
        );

        let highlight_rects = output
            .shapes
            .iter()
            .filter(|clipped| match &clipped.shape {
                egui::Shape::Rect(rect) => rect.fill == palette.selection,
                _ => false,
            })
            .count();
        assert!(
            highlight_rects >= 2,
            "expected per-line selection rects, got {highlight_rects}"
        );
    }

    #[test]
    fn sidebar_blank_area_context_menu_offers_new_file() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("hello");
        let point = egui::pos2(120.0, 620.0);

        let frames = [
            vec![egui::Event::PointerMoved(point)],
            vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        let mut output = None;
        for events in frames {
            output = Some(context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| sidebar(&mut app, ui, &palette),
            ));
        }
        output = Some(context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| sidebar(&mut app, ui, &palette),
        ));

        let output = output.expect("last frame output");
        let has_new_file_entry = output.shapes.iter().any(|clipped| match &clipped.shape {
            egui::Shape::Text(text) => {
                let label = &text.galley.job.text;
                label.contains("新建文件") || label.contains("New File")
            }
            _ => false,
        });
        assert!(
            has_new_file_entry,
            "blank-area context menu should offer a New File entry"
        );
    }

    #[test]
    fn inline_rename_renders_focused_editor_in_tree() {
        let root = std::env::temp_dir().join(format!(
            "stilus-inline-rename-ui-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).expect("create workspace");
        std::fs::write(root.join("note.md"), "x").expect("write note");
        let root = std::fs::canonicalize(&root).expect("canonicalize workspace");
        let path = root.join("note.md");

        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("x");
        app.workspace = Some(workspace::scan_workspace(&root).expect("scan workspace"));
        app.expanded_dirs.insert(root.clone());
        app.inline_rename = Some(InlineRename {
            path: path.clone(),
            buffer: "note.md".to_owned(),
            focus_pending: true,
        });

        let mut focused = None;
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                sidebar(&mut app, ui, &palette);
                focused = ui.ctx().memory(|memory| memory.focused());
            },
        );

        let rename = app.inline_rename.as_ref().expect("inline rename state");
        assert!(
            !rename.focus_pending,
            "the inline editor should render and take focus"
        );
        assert_eq!(
            focused,
            Some(egui::Id::new(("stilus_inline_rename", &path))),
            "the inline editor should hold keyboard focus"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn typing_over_a_cross_block_selection_replaces_it() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("alpha beta\n\ngamma delta");
        app.wysiwyg.selection = Some(CrossSelection {
            anchor: 2,
            head: 16,
        });

        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::Text("X".to_owned())],
                ..Default::default()
            },
            |ui| {
                app.handle_shortcuts(&context);
                let _ = wysiwyg_area(&mut app, ui, &palette);
            },
        );

        assert_eq!(app.doc.text, "alXa delta");
        assert!(app.wysiwyg.selection.is_none());
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.buffer, "alXa delta");
        assert_eq!(active.cursor_byte, 3);
    }

    #[test]
    fn backspace_over_a_cross_block_selection_deletes_it() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("alpha beta\n\ngamma delta");
        app.wysiwyg.selection = Some(CrossSelection {
            anchor: 2,
            head: 16,
        });

        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::Key {
                    key: egui::Key::Backspace,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                app.handle_shortcuts(&context);
                let _ = wysiwyg_area(&mut app, ui, &palette);
            },
        );

        assert_eq!(app.doc.text, "ala delta");
        assert!(app.wysiwyg.selection.is_none());
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.buffer, "ala delta");
        assert_eq!(active.cursor_byte, 2);
    }

    #[test]
    fn enter_over_a_cross_block_selection_splits_at_the_join() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("alpha beta\n\ngamma delta");
        app.wysiwyg.selection = Some(CrossSelection {
            anchor: 2,
            head: 16,
        });

        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                app.handle_shortcuts(&context);
                let _ = wysiwyg_area(&mut app, ui, &palette);
            },
        );

        assert_eq!(app.doc.text, "al\n\na delta");
        assert_eq!(app.wysiwyg.blocks.len(), 2);
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.buffer, "a delta");
        assert_eq!(active.cursor_byte, 0);
    }

    #[test]
    fn cut_over_a_cross_block_selection_copies_and_deletes() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("alpha beta\n\ngamma delta");
        app.wysiwyg.selection = Some(CrossSelection {
            anchor: 2,
            head: 16,
        });

        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::Cut],
                ..Default::default()
            },
            |ui| {
                app.handle_shortcuts(&context);
                let _ = wysiwyg_area(&mut app, ui, &palette);
            },
        );

        let copied = output
            .platform_output
            .commands
            .iter()
            .find_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            });
        assert_eq!(copied.as_deref(), Some("pha beta\n\ngamm"));
        assert_eq!(app.doc.text, "ala delta");
        assert!(app.wysiwyg.selection.is_none());
    }

    #[test]
    fn code_fence_parts_strips_fences_and_reads_language() {
        assert_eq!(
            code_fence_parts("```rust\nfn main() {}\n```"),
            (Some("rust"), "fn main() {}")
        );
        assert_eq!(
            code_fence_parts("~~~js\nlet x = 1;\n~~~\n"),
            (Some("js"), "let x = 1;")
        );
        assert_eq!(code_fence_parts("```\nplain\n```"), (None, "plain"));
        assert_eq!(code_fence_parts("```"), (None, ""));
    }

    #[test]
    fn code_blocks_render_a_language_header_and_rounded_frame() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("```rust\nfn main() {}\n```");

        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            },
        );

        let texts: Vec<String> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            texts.iter().any(|text| text == "rust"),
            "expected a language label, got {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text == "复制" || text == "Copy"),
            "expected a copy action, got {texts:?}"
        );
        let has_code_frame = output.shapes.iter().any(|clipped| {
            matches!(
                &clipped.shape,
                egui::Shape::Rect(rect) if rect.fill == palette.code_bg
            )
        });
        assert!(has_code_frame, "expected a code block background frame");
    }

    #[test]
    fn clicking_a_rendered_code_block_edits_it() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("```rust\nfn main() {}\n```");
        let mut geometry = Vec::new();
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                geometry = wysiwyg_area(&mut app, ui, &palette);
            },
        );
        let point = geometry.first().expect("code geometry").body_rect.center();
        let frames = [
            vec![egui::Event::PointerMoved(point)],
            vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for events in frames {
            let _ = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = wysiwyg_area(&mut app, ui, &palette);
                },
            );
        }

        let active = app.wysiwyg.active.as_ref().expect("active code block");
        assert_eq!(active.kind, BlockKind::Code);
        assert!(active.buffer.starts_with("```rust"));
    }

    #[test]
    fn invalid_mermaid_falls_back_to_the_code_block() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("```mermaid\ndefinitely not mermaid\n```");

        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            },
        );

        let texts: Vec<String> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            texts
                .iter()
                .any(|text| text.contains("definitely not mermaid")),
            "invalid mermaid should fall back to the code block, got {texts:?}"
        );
    }

    #[test]
    fn emptied_code_block_no_longer_paints_the_gray_background() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("alpha\n\n```\ncode\n```");
        app.edit_wysiwyg_block(1, 12);
        app.wysiwyg.active.as_mut().expect("active").buffer.clear();
        app.sync_active_wysiwyg_block();

        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            },
        );

        let gray_rects = output
            .shapes
            .iter()
            .filter(|clipped| match &clipped.shape {
                egui::Shape::Rect(rect) => rect.fill == palette.code_bg,
                _ => false,
            })
            .count();
        assert_eq!(
            gray_rects, 0,
            "an emptied code block should not paint its code background"
        );
    }

    #[test]
    fn paste_over_a_cross_block_selection_replaces_it() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("alpha beta\n\ngamma delta");
        app.wysiwyg.selection = Some(CrossSelection {
            anchor: 2,
            head: 16,
        });

        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events: vec![egui::Event::Paste("Z".to_owned())],
                ..Default::default()
            },
            |ui| {
                app.handle_shortcuts(&context);
                let _ = wysiwyg_area(&mut app, ui, &palette);
            },
        );

        assert_eq!(app.doc.text, "alZa delta");
    }

    #[test]
    fn wysiwyg_find_highlights_matches() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("alpha beta\n\ngamma delta");
        app.find.open = true;
        app.find.query = "gamma".to_owned();
        app.find_query_changed();

        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            },
        );

        let highlighted = output
            .shapes
            .iter()
            .filter(|clipped| match &clipped.shape {
                egui::Shape::Rect(rect) => {
                    rect.fill == palette.find_active || rect.fill == palette.find_match
                }
                _ => false,
            })
            .count();
        assert!(highlighted >= 1, "expected find highlight rects");
    }

    #[test]
    fn settings_modal_applies_and_rejects_shortcuts() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut app = crate::app::test_app("x");
        app.settings_open = true;

        let run = |app: &mut crate::app::StilusApp, events: Vec<egui::Event>| {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                settings_modal(app, ui.ctx(), &palette);
            });
        };
        let key = |key: egui::Key, modifiers: egui::Modifiers| {
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]
        };

        run(&mut app, Vec::new());
        app.key_capture = Some(KeyAction::Find);
        run(&mut app, key(egui::Key::G, egui::Modifiers::COMMAND));
        assert_eq!(
            app.keymap.get(KeyAction::Find),
            Some(KeyBinding::command(KeyName::G))
        );
        assert!(app.key_capture.is_none());

        app.key_capture = Some(KeyAction::Save);
        run(&mut app, key(egui::Key::N, egui::Modifiers::COMMAND));
        assert_eq!(app.key_capture, Some(KeyAction::Save));
        assert!(app
            .key_capture_error
            .as_ref()
            .is_some_and(|error| error.contains("冲突")));
        assert_ne!(
            app.keymap.get(KeyAction::Save),
            Some(KeyBinding::command(KeyName::N))
        );
    }

    #[test]
    fn nested_list_bullet_centers_on_its_text_line() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let source = "- 第一项\n- 第二项\n  - 嵌套项";
        let mut cache = egui_commonmark::CommonMarkCache::default();
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 400.0),
                )),
                ..Default::default()
            },
            |ui| {
                ui.style_mut().text_styles.insert(
                    TextStyle::Body,
                    FontId::new(editor::BODY_SIZE, crate::fonts::document_family()),
                );
                ui.style_mut().interaction.selectable_labels = false;
                ui.spacing_mut().item_spacing.y = 8.0;
                egui_commonmark::CommonMarkViewer::new()
                    .default_width(Some(500))
                    .show(ui, &mut cache, source);
            },
        );

        let mut hollow_center = None;
        let mut text_center = None;
        for clipped in &output.shapes {
            match &clipped.shape {
                egui::epaint::Shape::Circle(circle)
                    if circle.fill == Color32::TRANSPARENT && circle.stroke.width > 0.0 =>
                {
                    hollow_center = Some(circle.center);
                }
                egui::epaint::Shape::Text(text) if text.galley.text().contains("嵌套项") => {
                    if let Some(placed) = text.galley.rows.first() {
                        if let Some(glyph) =
                            placed.row.glyphs.iter().find(|glyph| glyph.chr == '嵌')
                        {
                            let ink = Rect::from_min_size(
                                text.pos
                                    + placed.pos.to_vec2()
                                    + glyph.pos.to_vec2()
                                    + glyph.uv_rect.offset,
                                glyph.uv_rect.size,
                            );
                            text_center = Some(ink.center());
                        }
                    }
                }
                _ => {}
            }
        }
        let hollow = hollow_center.expect("hollow nested bullet");
        let text = text_center.expect("nested item text");
        // The sampled glyph's ink box varies slightly across system CJK fonts.
        assert!(
            (hollow.y - text.y).abs() <= 1.5,
            "bullet center {} vs text center {}",
            hollow.y,
            text.y
        );
    }

    #[test]
    fn inline_code_shares_the_body_baseline_in_lists() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let source = "- 正文 `code` 正文";
        let mut cache = egui_commonmark::CommonMarkCache::default();
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 400.0),
                )),
                ..Default::default()
            },
            |ui| {
                ui.style_mut().text_styles.insert(
                    TextStyle::Body,
                    FontId::new(editor::BODY_SIZE, crate::fonts::document_family()),
                );
                ui.style_mut().text_styles.insert(
                    TextStyle::Monospace,
                    FontId::new(editor::CODE_SIZE, FontFamily::Monospace),
                );
                ui.style_mut().interaction.selectable_labels = false;
                egui_commonmark::CommonMarkViewer::new()
                    .default_width(Some(500))
                    .show(ui, &mut cache, source);
            },
        );

        let mut body_baseline = None;
        let mut code_baseline = None;
        for clipped in &output.shapes {
            let egui::epaint::Shape::Text(text) = &clipped.shape else {
                continue;
            };
            let baseline = text.pos.y + text.galley.rows[0].glyphs[0].pos.y;
            if text.galley.text().contains("code") {
                code_baseline = Some(baseline);
            } else if text.galley.text().contains("正文") {
                body_baseline = Some(baseline);
            }
        }
        let body = body_baseline.expect("body line");
        let code = code_baseline.expect("inline code line");
        // Centered smaller fonts sit within a few px of the baseline,
        // depending on system font ascent metrics.
        assert!(
            (body - code).abs() <= 4.0,
            "body baseline {body} vs inline code baseline {code}"
        );
    }

    #[test]
    fn commonmark_text_regions_map_clicked_cells_to_their_source() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let source = "| 城市 | 人口 |\n| --- | --- |\n| 上海 | 2487 |\n| 北京 | 2189 |";
        let mut cache = egui_commonmark::CommonMarkCache::default();
        let mut regions = Vec::new();
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            },
            |ui| {
                ui.style_mut().interaction.selectable_labels = false;
                egui_commonmark::CommonMarkViewer::new()
                    .default_width(Some(400))
                    .show(ui, &mut cache, source);
                (regions, _) = cache.take_source_hit_regions();
            },
        );

        let region = regions
            .iter()
            .find(|region| source[region.source.clone()].contains("2487"))
            .expect("cell region");
        let byte = region.byte_at(source, region.rect.center());
        assert!(
            region.source.contains(&byte),
            "clicked byte {byte} escaped {:?}",
            region.source
        );
        assert!(source[region.source.clone()].contains("2487"));

        let beta = regions
            .iter()
            .find(|region| source[region.source.clone()].contains("2189"))
            .expect("second cell region");
        let far_right = egui::pos2(beta.rect.right() + 200.0, beta.rect.center().y);
        assert_eq!(beta.byte_at(source, far_right), beta.source.end);
    }

    #[test]
    fn commonmark_text_regions_map_list_and_code_clicks() {
        let context = egui::Context::default();
        crate::fonts::install(&context);

        let cases = [
            ("- alpha\n- beta", "beta"),
            ("> quoted paragraph", "quoted"),
            ("> [!NOTE]\n> alert body", "body"),
            ("```rust\nfn main() {}\n```", "main"),
        ];
        for (source, needle) in cases {
            let mut cache = egui_commonmark::CommonMarkCache::default();
            let mut regions = Vec::new();
            let _ = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640.0, 480.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    ui.style_mut().interaction.selectable_labels = false;
                    egui_commonmark::CommonMarkViewer::new()
                        .default_width(Some(400))
                        .alerts(alert_bundle(false))
                        .show(ui, &mut cache, source);
                    (regions, _) = cache.take_source_hit_regions();
                },
            );

            let region = regions
                .iter()
                .find(|region| source[region.source.clone()].contains(needle))
                .unwrap_or_else(|| panic!("missing region for {needle}"));
            let byte = region.byte_at(source, region.rect.center());
            assert!(
                region.source.contains(&byte),
                "{needle}: byte {byte} escaped {:?}",
                region.source
            );
        }
    }

    #[test]
    fn wysiwyg_block_geometry_maps_list_clicks() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let source = "- alpha\n- beta";
        let block = Block {
            kind: BlockKind::List,
            source: source.to_owned(),
            range: 0..source.len(),
        };
        let mut cache = egui_commonmark::CommonMarkCache::default();
        let math_cache = Rc::new(RefCell::new(math::MathCache::default()));
        let drawio_cache = Rc::new(RefCell::new(drawio::DrawioCache::default()));
        let mut result = WysiwygUiResult::default();
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            },
            |ui| {
                ui.set_width(600.0);
                render_wysiwyg_block(
                    ui,
                    &mut cache,
                    &math_cache,
                    &drawio_cache,
                    &block,
                    0,
                    WysiwygLayout {
                        palette: &palette,
                        content_width: 600.0,
                        version: 1,
                        doc_selection: None,
                        find_ranges: &[],
                        find_active: None,
                        image_base_uri: None,
                    },
                    &mut result,
                );
            },
        );

        let geometry = result.geometry.first().expect("block geometry");
        let region = match &geometry.hit {
            BlockHit::Commonmark { regions, .. } => regions
                .iter()
                .find(|region| block.source[region.source.clone()].contains("beta"))
                .expect("beta region"),
            _ => panic!("expected a commonmark block"),
        };
        let byte = geometry
            .hit
            .byte_at(&block.source, geometry.body_rect, region.rect.center());
        assert!(
            region.source.contains(&byte),
            "clicked byte {byte} escaped {:?}",
            region.source
        );
    }

    #[test]
    fn blank_clicks_pick_the_nearest_block_edge() {
        let geometry = vec![
            BlockGeometry {
                target: BlockTarget::Preview(0),
                body_rect: Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(600.0, 120.0)),
                hit: BlockHit::Start,
            },
            BlockGeometry {
                target: BlockTarget::Preview(1),
                body_rect: Rect::from_min_max(egui::pos2(100.0, 200.0), egui::pos2(600.0, 220.0)),
                hit: BlockHit::Start,
            },
        ];
        let source_for = |target: BlockTarget| match target {
            BlockTarget::Preview(0) => "one",
            BlockTarget::Preview(1) => "two",
            BlockTarget::Preview(_) | BlockTarget::Active => "",
        };

        assert_eq!(
            blank_click_target(&geometry, egui::pos2(300.0, 80.0), source_for),
            Some((BlockTarget::Preview(0), 0))
        );
        assert_eq!(
            blank_click_target(&geometry, egui::pos2(300.0, 140.0), source_for),
            Some((BlockTarget::Preview(0), 3))
        );
        assert_eq!(
            blank_click_target(&geometry, egui::pos2(300.0, 190.0), source_for),
            Some((BlockTarget::Preview(1), 0))
        );
        assert_eq!(
            blank_click_target(&geometry, egui::pos2(300.0, 400.0), source_for),
            Some((BlockTarget::Preview(1), 3))
        );
    }

    #[test]
    fn drag_auto_scroll_speed_follows_screen_edges() {
        let clip = Rect::from_min_size(egui::pos2(0.0, 100.0), egui::vec2(600.0, 400.0));
        assert_eq!(auto_scroll_speed(300.0, clip), 0.0);
        assert!(auto_scroll_speed(110.0, clip) < 0.0);
        assert!(auto_scroll_speed(490.0, clip) > 0.0);
        assert_eq!(auto_scroll_speed(0.0, clip), -18.0);
        assert_eq!(auto_scroll_speed(1000.0, clip), 18.0);
    }

    #[test]
    fn drawio_code_blocks_render_and_click_to_edit() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let source = "```drawio\n<mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/><mxCell id=\"a\" value=\"Box\" style=\"rounded=1;whiteSpace=wrap;html=1;\" vertex=\"1\" parent=\"1\"><mxGeometry x=\"40\" y=\"40\" width=\"120\" height=\"60\" as=\"geometry\"/></mxCell></root></mxGraphModel>\n```";
        let block = Block {
            kind: BlockKind::Code,
            source: source.to_owned(),
            range: 0..source.len(),
        };
        let layout = WysiwygLayout {
            palette: &palette,
            content_width: 700.0,
            version: 1,
            doc_selection: None,
            find_ranges: &[],
            find_active: None,
            image_base_uri: None,
        };
        let mut cache = egui_commonmark::CommonMarkCache::default();
        let math_cache = Rc::new(RefCell::new(math::MathCache::default()));
        let drawio_cache = Rc::new(RefCell::new(drawio::DrawioCache::default()));
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let mut result = WysiwygUiResult::default();
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                ui.set_width(700.0);
                render_wysiwyg_block(
                    ui,
                    &mut cache,
                    &math_cache,
                    &drawio_cache,
                    &block,
                    0,
                    layout,
                    &mut result,
                );
            },
        );
        let body_rect = result.geometry.first().expect("diagram geometry").body_rect;
        assert!(body_rect.height() > 40.0, "diagram has no height");

        let pointer = body_rect.center();
        let frames = [
            vec![egui::Event::PointerMoved(pointer)],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        let mut clicked = None;
        for events in frames {
            let mut result = WysiwygUiResult::default();
            let _ = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.set_width(700.0);
                    render_wysiwyg_block(
                        ui,
                        &mut cache,
                        &math_cache,
                        &drawio_cache,
                        &block,
                        0,
                        layout,
                        &mut result,
                    );
                },
            );
            clicked = result.clicked_block.or(clicked);
        }
        let cursor = source.find('\n').map(|index| index + 1).unwrap_or(0);
        assert_eq!(clicked, Some((0, cursor)));
    }

    #[test]
    fn editing_a_drawio_block_shows_a_live_preview() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let buffer = "```drawio\n<mxGraphModel><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/><mxCell id=\"a\" value=\"Preview\" style=\"ellipse;\" vertex=\"1\" parent=\"1\"><mxGeometry x=\"20\" y=\"20\" width=\"100\" height=\"60\" as=\"geometry\"/></mxCell></root></mxGraphModel>\n```";
        let mut active = ActiveBlock {
            index: 0,
            range: 0..buffer.len(),
            buffer: buffer.to_owned(),
            focus_pending: false,
            cursor_byte: 0,
            kind: BlockKind::Code,
            placeholder: false,
            list_drag: None,
            pending_replace: None,
            table_edit: None,
        };
        let layout = WysiwygLayout {
            palette: &palette,
            content_width: 700.0,
            version: 1,
            doc_selection: None,
            find_ranges: &[],
            find_active: None,
            image_base_uri: None,
        };
        let mut cache = egui_commonmark::CommonMarkCache::default();
        let math_cache = Rc::new(RefCell::new(math::MathCache::default()));
        let drawio_cache = Rc::new(RefCell::new(drawio::DrawioCache::default()));
        let mut result = WysiwygUiResult::default();
        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                ..Default::default()
            },
            |ui| {
                ui.set_width(700.0);
                render_wysiwyg_active(
                    ui,
                    &mut active,
                    layout,
                    &mut result,
                    &math_cache,
                    &drawio_cache,
                    &mut cache,
                    false,
                );
            },
        );
        assert!(result
            .geometry
            .iter()
            .any(|geometry| geometry.target == BlockTarget::Active));
        assert!(drawio::block_xml(&active.buffer).is_some());
    }

    #[test]
    fn drag_targets_snap_to_two_space_levels() {
        assert_eq!(drag_target_indent(0, 0.0, 0.0), 0);
        assert_eq!(drag_target_indent(0, 0.0, 24.0), 2);
        assert_eq!(drag_target_indent(4, 100.0, 148.0), 8);
        assert_eq!(drag_target_indent(4, 100.0, 112.0), 6);
        assert_eq!(drag_target_indent(2, 100.0, 0.0), 0);
        assert_eq!(drag_target_indent(0, 0.0, 1000.0), 24);
    }

    #[test]
    fn builds_a_file_uri_for_the_document_directory() {
        let base = document_image_base_uri(&std::env::temp_dir());
        assert!(base.starts_with("file://"));
        assert!(base.ends_with('/'));
    }

    #[test]
    fn outline_jump_keeps_wysiwyg_mode_and_caret_after_heading() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let text = "# First\n\nBody\n\n## Second\n\nMore";
        let mut app = crate::app::test_app(text);
        let offset = text.find("Second").expect("heading");
        app.actions.push(Action::JumpToHeading(offset));
        app.process_actions(&context);
        for _ in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                let _ = wysiwyg_area(&mut app, ui, &palette);
            });
        }
        assert_eq!(app.mode, ViewMode::Wysiwyg);
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(app.wysiwyg.blocks[active.index].kind, BlockKind::Heading(2));
        assert_eq!(
            active.cursor_byte,
            app.wysiwyg.blocks[active.index].source.len()
        );
    }

    #[test]
    fn outline_jump_in_source_mode_places_caret_after_heading() {
        let context = egui::Context::default();
        crate::fonts::install(&context);
        let palette = Palette::light();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let text = "# First\n\nBody\n\n## Second\n\nMore";
        let mut app = crate::app::test_app(text);
        app.mode = ViewMode::Edit;
        let offset = text.find("Second").expect("heading");
        app.actions.push(Action::JumpToHeading(offset));
        app.process_actions(&context);
        for _ in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let _ = context.run_ui(raw, |ui| {
                edit_area(&mut app, ui, &palette);
            });
        }
        assert_eq!(app.mode, ViewMode::Edit);
        let line_end = offset + text[offset..].find('\n').expect("line end");
        let id = egui::Id::new(("markdown_editor", app.doc.version));
        let state = egui::text_edit::TextEditState::load(&context, id).expect("editor state");
        assert_eq!(
            state.cursor.char_range().expect("cursor").primary.index.0,
            text[..line_end].chars().count()
        );
    }
}
