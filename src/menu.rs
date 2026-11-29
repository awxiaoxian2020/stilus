use std::sync::{Arc, LazyLock, Mutex};

use eframe::egui;
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};

use crate::app::Action;
use crate::format::MarkdownCommand;
use crate::i18n::{self, LanguagePref};
use crate::keymap::{KeyAction, KeyBinding, KeyName, Keymap};
use crate::theme::ThemePref;

static MENU_ACTIONS: LazyLock<Mutex<Vec<Action>>> = LazyLock::new(|| Mutex::new(Vec::new()));

pub fn install(
    ctx: &egui::Context,
    language_pref: LanguagePref,
    theme_pref: ThemePref,
    keymap: &Keymap,
) {
    i18n::set(i18n::resolve(language_pref));
    let Some(menu) = build_menu(language_pref, theme_pref, keymap) else {
        return;
    };

    let ctx = ctx.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        if let Some(action) = action_for(event.id().as_ref()) {
            if let Ok(mut actions) = MENU_ACTIONS.lock() {
                actions.push(action);
            }
            ctx.request_repaint();
        }
    })));
    menu.init_for_nsapp();
    std::mem::forget(menu);
}

pub fn drain_actions() -> Vec<Action> {
    MENU_ACTIONS
        .lock()
        .map(|mut actions| std::mem::take(&mut *actions))
        .unwrap_or_default()
}

fn build_menu(language_pref: LanguagePref, theme_pref: ThemePref, keymap: &Keymap) -> Option<Menu> {
    let app = Submenu::new("Stilus", true);
    app.append_items(&[
        &MenuItem::with_id(
            "check-updates",
            crate::tr!("检查更新…", "Check for Updates…"),
            true,
            None,
        ),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id(
            "settings",
            crate::tr!("设置 Stilus…", "Settings…"),
            true,
            Some(Accelerator::new(Modifiers::META, Code::Comma)),
        ),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id(
            "quit",
            crate::tr!("退出 Stilus", "Quit Stilus"),
            true,
            shortcut(keymap, KeyAction::Quit),
        ),
    ])
    .ok()?;

    let file = Submenu::new(crate::tr!("文件", "File"), true);
    file.append_items(&[
        &MenuItem::with_id(
            "open-file",
            crate::tr!("打开文件…", "Open File…"),
            true,
            None,
        ),
        &MenuItem::with_id(
            "open-folder",
            crate::tr!("打开文件夹…", "Open Folder…"),
            true,
            shortcut(keymap, KeyAction::OpenFolder),
        ),
        &MenuItem::with_id(
            "new-file",
            crate::tr!("新建文件", "New File"),
            true,
            shortcut(keymap, KeyAction::NewFile),
        ),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id(
            "save",
            crate::tr!("保存", "Save"),
            true,
            shortcut(keymap, KeyAction::Save),
        ),
        &MenuItem::with_id(
            "save-as",
            crate::tr!("另存为…", "Save As…"),
            true,
            shortcut(keymap, KeyAction::SaveAs),
        ),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id(
            "export-pdf",
            crate::tr!("导出 PDF…", "Export PDF…"),
            true,
            shortcut(keymap, KeyAction::ExportPdf),
        ),
        &MenuItem::with_id(
            "export-word",
            crate::tr!("导出 Word…", "Export Word…"),
            true,
            None,
        ),
        &MenuItem::with_id(
            "export-zip",
            crate::tr!("导出 ZIP（含图片）…", "Export ZIP (with Images)…"),
            true,
            None,
        ),
    ])
    .ok()?;

    let edit = Submenu::new(crate::tr!("编辑", "Edit"), true);
    edit.append_items(&[
        &MenuItem::with_id("undo", crate::tr!("撤销", "Undo"), true, None),
        &MenuItem::with_id("redo", crate::tr!("重做", "Redo"), true, None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("cut", crate::tr!("剪切", "Cut"), true, None),
        &MenuItem::with_id("copy", crate::tr!("复制", "Copy"), true, None),
        &MenuItem::with_id("paste", crate::tr!("粘贴", "Paste"), true, None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id(
            "find",
            crate::tr!("查找与替换…", "Find and Replace…"),
            true,
            shortcut(keymap, KeyAction::Find),
        ),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id(
            "fix-emphasis",
            crate::tr!("修复强调标记", "Fix Emphasis"),
            true,
            None,
        ),
    ])
    .ok()?;

    let theme = Submenu::new(crate::tr!("主题", "Theme"), true);
    theme
        .append_items(&[
            &CheckMenuItem::with_id(
                "theme-system",
                crate::tr!("跟随系统", "System"),
                true,
                theme_pref == ThemePref::System,
                None,
            ),
            &CheckMenuItem::with_id(
                "theme-light",
                crate::tr!("浅色", "Light"),
                true,
                theme_pref == ThemePref::Light,
                None,
            ),
            &CheckMenuItem::with_id(
                "theme-dark",
                crate::tr!("深色", "Dark"),
                true,
                theme_pref == ThemePref::Dark,
                None,
            ),
        ])
        .ok()?;

    let language = Submenu::new(crate::tr!("语言", "Language"), true);
    language
        .append_items(&[
            &CheckMenuItem::with_id(
                "language-system",
                crate::tr!("跟随系统", "System"),
                true,
                language_pref == LanguagePref::System,
                None,
            ),
            &CheckMenuItem::with_id(
                "language-zh",
                "中文",
                true,
                language_pref == LanguagePref::Chinese,
                None,
            ),
            &CheckMenuItem::with_id(
                "language-en",
                "English",
                true,
                language_pref == LanguagePref::English,
                None,
            ),
        ])
        .ok()?;

    let view = Submenu::new(crate::tr!("视图", "View"), true);
    view.append_items(&[
        &MenuItem::with_id(
            "toggle-sidebar",
            crate::tr!("显示/隐藏侧边栏", "Show/Hide Sidebar"),
            true,
            shortcut(keymap, KeyAction::ToggleSidebar),
        ),
        &MenuItem::with_id(
            "toggle-source",
            crate::tr!("源码视图", "Source View"),
            true,
            shortcut(keymap, KeyAction::ToggleMode),
        ),
        &PredefinedMenuItem::separator(),
        &theme,
        &language,
    ])
    .ok()?;

    let format = Submenu::new(crate::tr!("格式", "Format"), true);
    format
        .append_items(&[
            &MenuItem::with_id("md-bold", crate::tr!("加粗", "Bold"), true, None),
            &MenuItem::with_id("md-italic", crate::tr!("斜体", "Italic"), true, None),
            &MenuItem::with_id(
                "md-underline",
                crate::tr!("下划线", "Underline"),
                true,
                None,
            ),
            &MenuItem::with_id(
                "md-strike",
                crate::tr!("删除线", "Strikethrough"),
                true,
                None,
            ),
            &MenuItem::with_id(
                "md-inline-code",
                crate::tr!("行内代码", "Inline Code"),
                true,
                None,
            ),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(
                "md-inline-math",
                crate::tr!("行内公式", "Inline Math"),
                true,
                None,
            ),
            &MenuItem::with_id(
                "md-superscript",
                crate::tr!("上标", "Superscript"),
                true,
                None,
            ),
            &MenuItem::with_id("md-subscript", crate::tr!("下标", "Subscript"), true, None),
            &MenuItem::with_id("md-link", crate::tr!("超链接", "Hyperlink"), true, None),
            &MenuItem::with_id("md-image", crate::tr!("图片", "Image"), true, None),
            &MenuItem::with_id("md-footnote", crate::tr!("脚注", "Footnote"), true, None),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(
                "md-clear",
                crate::tr!("清除格式", "Clear Formatting"),
                true,
                None,
            ),
        ])
        .ok()?;

    let headings = Submenu::new(crate::tr!("标题", "Heading"), true);
    headings
        .append_items(&[
            &MenuItem::with_id("md-h1", crate::tr!("一级标题", "Heading 1"), true, None),
            &MenuItem::with_id("md-h2", crate::tr!("二级标题", "Heading 2"), true, None),
            &MenuItem::with_id("md-h3", crate::tr!("三级标题", "Heading 3"), true, None),
            &MenuItem::with_id("md-h4", crate::tr!("四级标题", "Heading 4"), true, None),
            &MenuItem::with_id("md-h5", crate::tr!("五级标题", "Heading 5"), true, None),
            &MenuItem::with_id("md-h6", crate::tr!("六级标题", "Heading 6"), true, None),
        ])
        .ok()?;

    let paragraph = Submenu::new(crate::tr!("段落", "Paragraph"), true);
    paragraph
        .append_items(&[
            &MenuItem::with_id("md-paragraph", crate::tr!("正文", "Paragraph"), true, None),
            &headings,
            &MenuItem::with_id("md-quote", crate::tr!("引用", "Quote"), true, None),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(
                "md-bullet-list",
                crate::tr!("无序列表", "Unordered List"),
                true,
                None,
            ),
            &MenuItem::with_id(
                "md-ordered-list",
                crate::tr!("有序列表", "Ordered List"),
                true,
                None,
            ),
            &MenuItem::with_id(
                "md-task-list",
                crate::tr!("任务列表", "Task List"),
                true,
                None,
            ),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(
                "md-code-block",
                crate::tr!("代码块", "Code Block"),
                true,
                None,
            ),
            &MenuItem::with_id(
                "md-math-block",
                crate::tr!("公式块", "Math Block"),
                true,
                None,
            ),
            &MenuItem::with_id("md-table", crate::tr!("表格", "Table"), true, None),
            &MenuItem::with_id(
                "md-rule",
                crate::tr!("分隔线", "Horizontal Rule"),
                true,
                None,
            ),
        ])
        .ok()?;

    let help = Submenu::new(crate::tr!("帮助", "Help"), true);
    help.append_items(&[&MenuItem::with_id(
        "about",
        crate::tr!("关于 Stilus", "About Stilus"),
        true,
        None,
    )])
    .ok()?;

    let menu = Menu::new();
    menu.append_items(&[&app, &file, &edit, &format, &paragraph, &view, &help])
        .ok()?;
    Some(menu)
}

fn shortcut(keymap: &Keymap, action: KeyAction) -> Option<Accelerator> {
    keymap.get(action).and_then(accelerator)
}

fn accelerator(binding: KeyBinding) -> Option<Accelerator> {
    let code = key_code(binding.key);
    let mut modifiers = Modifiers::empty();
    if binding.command {
        modifiers |= Modifiers::META;
    }
    if binding.alt {
        modifiers |= Modifiers::ALT;
    }
    if binding.shift {
        modifiers |= Modifiers::SHIFT;
    }
    Some(Accelerator::new(modifiers, code))
}

fn key_code(key: KeyName) -> Code {
    use KeyName::*;
    match key {
        A => Code::KeyA,
        B => Code::KeyB,
        C => Code::KeyC,
        D => Code::KeyD,
        E => Code::KeyE,
        F => Code::KeyF,
        G => Code::KeyG,
        H => Code::KeyH,
        I => Code::KeyI,
        J => Code::KeyJ,
        K => Code::KeyK,
        L => Code::KeyL,
        M => Code::KeyM,
        N => Code::KeyN,
        O => Code::KeyO,
        P => Code::KeyP,
        Q => Code::KeyQ,
        R => Code::KeyR,
        S => Code::KeyS,
        T => Code::KeyT,
        U => Code::KeyU,
        V => Code::KeyV,
        W => Code::KeyW,
        X => Code::KeyX,
        Y => Code::KeyY,
        Z => Code::KeyZ,
        Num0 => Code::Digit0,
        Num1 => Code::Digit1,
        Num2 => Code::Digit2,
        Num3 => Code::Digit3,
        Num4 => Code::Digit4,
        Num5 => Code::Digit5,
        Num6 => Code::Digit6,
        Num7 => Code::Digit7,
        Num8 => Code::Digit8,
        Num9 => Code::Digit9,
        Slash => Code::Slash,
        Backslash => Code::Backslash,
        Comma => Code::Comma,
        Period => Code::Period,
        Semicolon => Code::Semicolon,
        Quote => Code::Quote,
        OpenBracket => Code::BracketLeft,
        CloseBracket => Code::BracketRight,
        Backtick => Code::Backquote,
        Minus => Code::Minus,
        Equals => Code::Equal,
        Space => Code::Space,
        F1 => Code::F1,
        F2 => Code::F2,
        F3 => Code::F3,
        F4 => Code::F4,
        F5 => Code::F5,
        F6 => Code::F6,
        F7 => Code::F7,
        F8 => Code::F8,
        F9 => Code::F9,
        F10 => Code::F10,
        F11 => Code::F11,
        F12 => Code::F12,
    }
}

fn action_for(id: &str) -> Option<Action> {
    Some(match id {
        "settings" => Action::ShowSettings,
        "undo" => Action::Undo,
        "redo" => Action::Redo,
        "cut" => Action::Cut,
        "copy" => Action::Copy,
        "paste" => Action::Paste,
        "about" => Action::ShowAbout,
        "check-updates" => Action::CheckUpdates,
        "open-folder" => Action::OpenFolderDialog,
        "open-file" => Action::OpenFileDialog,
        "new-file" => Action::NewFile,
        "save" => Action::Save,
        "save-as" => Action::SaveAs,
        "export-pdf" => Action::ExportPdf,
        "export-word" => Action::ExportWord,
        "export-zip" => Action::ExportZip,
        "find" => Action::OpenFind,
        "fix-emphasis" => Action::FixEmphasis,
        "md-bold" => Action::Markdown(MarkdownCommand::Bold),
        "md-italic" => Action::Markdown(MarkdownCommand::Italic),
        "md-underline" => Action::Markdown(MarkdownCommand::Underline),
        "md-strike" => Action::Markdown(MarkdownCommand::Strike),
        "md-inline-code" => Action::Markdown(MarkdownCommand::InlineCode),
        "md-inline-math" => Action::Markdown(MarkdownCommand::InlineMath),
        "md-superscript" => Action::Markdown(MarkdownCommand::Superscript),
        "md-subscript" => Action::Markdown(MarkdownCommand::Subscript),
        "md-link" => Action::Markdown(MarkdownCommand::Link),
        "md-image" => Action::Markdown(MarkdownCommand::Image),
        "md-footnote" => Action::Markdown(MarkdownCommand::Footnote),
        "md-clear" => Action::Markdown(MarkdownCommand::ClearFormat),
        "md-paragraph" => Action::Markdown(MarkdownCommand::Paragraph),
        "md-h1" => Action::Markdown(MarkdownCommand::Heading(1)),
        "md-h2" => Action::Markdown(MarkdownCommand::Heading(2)),
        "md-h3" => Action::Markdown(MarkdownCommand::Heading(3)),
        "md-h4" => Action::Markdown(MarkdownCommand::Heading(4)),
        "md-h5" => Action::Markdown(MarkdownCommand::Heading(5)),
        "md-h6" => Action::Markdown(MarkdownCommand::Heading(6)),
        "md-quote" => Action::Markdown(MarkdownCommand::Quote),
        "md-bullet-list" => Action::Markdown(MarkdownCommand::BulletList),
        "md-ordered-list" => Action::Markdown(MarkdownCommand::OrderedList),
        "md-task-list" => Action::Markdown(MarkdownCommand::TaskList),
        "md-code-block" => Action::Markdown(MarkdownCommand::CodeBlock),
        "md-math-block" => Action::Markdown(MarkdownCommand::MathBlock),
        "md-table" => Action::Markdown(MarkdownCommand::Table),
        "md-rule" => Action::Markdown(MarkdownCommand::Rule),
        "toggle-sidebar" => Action::ToggleSidebar,
        "toggle-source" => Action::ToggleMode,
        "theme-system" => Action::SetTheme(ThemePref::System),
        "theme-light" => Action::SetTheme(ThemePref::Light),
        "theme-dark" => Action::SetTheme(ThemePref::Dark),
        "language-system" => Action::SetLanguage(LanguagePref::System),
        "language-zh" => Action::SetLanguage(LanguagePref::Chinese),
        "language-en" => Action::SetLanguage(LanguagePref::English),
        "quit" => Action::Quit,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_menu_ids_to_actions() {
        assert!(matches!(action_for("settings"), Some(Action::ShowSettings)));
        assert!(matches!(action_for("undo"), Some(Action::Undo)));
        assert!(matches!(action_for("redo"), Some(Action::Redo)));
        assert!(matches!(action_for("cut"), Some(Action::Cut)));
        assert!(matches!(action_for("copy"), Some(Action::Copy)));
        assert!(matches!(action_for("paste"), Some(Action::Paste)));
        assert!(matches!(action_for("about"), Some(Action::ShowAbout)));
        assert!(matches!(
            action_for("check-updates"),
            Some(Action::CheckUpdates)
        ));
        assert!(matches!(
            action_for("open-file"),
            Some(Action::OpenFileDialog)
        ));
        assert!(matches!(
            action_for("open-folder"),
            Some(Action::OpenFolderDialog)
        ));
        assert!(matches!(action_for("save"), Some(Action::Save)));
        assert!(matches!(action_for("export-pdf"), Some(Action::ExportPdf)));
        assert!(matches!(
            action_for("export-word"),
            Some(Action::ExportWord)
        ));
        assert!(matches!(action_for("export-zip"), Some(Action::ExportZip)));
        assert!(matches!(
            action_for("fix-emphasis"),
            Some(Action::FixEmphasis)
        ));
        assert!(matches!(
            action_for("md-bold"),
            Some(Action::Markdown(MarkdownCommand::Bold))
        ));
        assert!(matches!(
            action_for("md-h2"),
            Some(Action::Markdown(MarkdownCommand::Heading(2)))
        ));
        assert!(matches!(
            action_for("md-table"),
            Some(Action::Markdown(MarkdownCommand::Table))
        ));
        assert!(matches!(
            action_for("md-superscript"),
            Some(Action::Markdown(MarkdownCommand::Superscript))
        ));
        assert!(matches!(
            action_for("md-subscript"),
            Some(Action::Markdown(MarkdownCommand::Subscript))
        ));
        assert!(matches!(
            action_for("md-footnote"),
            Some(Action::Markdown(MarkdownCommand::Footnote))
        ));
        assert!(matches!(
            action_for("theme-dark"),
            Some(Action::SetTheme(ThemePref::Dark))
        ));
        assert!(matches!(
            action_for("language-en"),
            Some(Action::SetLanguage(LanguagePref::English))
        ));
        assert!(matches!(action_for("quit"), Some(Action::Quit)));
        assert!(action_for("unknown").is_none());
    }
}
