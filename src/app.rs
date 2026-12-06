use std::cell::RefCell;
use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::document::{self, Block, BlockKind};
use crate::editor;
use crate::emphasis::{self, Issue};
use crate::fonts;
use crate::format::{MarkdownCommand, SelectionScope, SelectionTarget, TextEditResult};
use crate::i18n::{self, LanguagePref};
use crate::keymap::{KeyAction, KeyBinding, Keymap};
use crate::markdown::{self, DocStats};
use crate::math::MathCache;
use crate::table::{CellPos, TableEditor};
use crate::theme::{self, ThemePref};
use crate::ui;
use crate::update;
use crate::workspace::{self, Workspace};

pub const AUTOSAVE_DELAY: Duration = Duration::from_millis(900);
const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const UPDATE_STARTUP_DELAY: Duration = Duration::from_secs(4);
const STATE_KEY: &str = "stilus.state.v1";
const AUTO_EXPAND_MAX_NODES: usize = 600;
pub(crate) const TREE_PAGE: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    Edit,
    Wysiwyg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiskStamp {
    Missing,
    Present {
        modified: Option<std::time::SystemTime>,
        len: u64,
    },
}

fn disk_stamp(path: &Path) -> DiskStamp {
    match std::fs::metadata(path) {
        Ok(metadata) => DiskStamp::Present {
            modified: metadata.modified().ok(),
            len: metadata.len(),
        },
        Err(_) => DiskStamp::Missing,
    }
}

pub struct ListDragState {
    pub line_start: usize,
    pub original_indent: usize,
    pub target_indent: usize,
    pub start_x: f32,
    pub start_y: f32,
}

pub struct ActiveBlock {
    pub index: usize,
    pub range: Range<usize>,
    pub buffer: String,
    pub focus_pending: bool,
    pub cursor_byte: usize,
    pub kind: BlockKind,
    pub placeholder: bool,
    pub list_drag: Option<ListDragState>,
    pub pending_replace: Option<editor::BlockReplace>,
    pub table_edit: Option<TableEditor>,
}

pub struct BlockSession {
    pub start: usize,
    pub original: String,
}

#[derive(Clone, Debug)]
struct DocEdit {
    start: usize,
    removed: String,
    inserted: String,
}

#[derive(Default)]
pub struct UndoHistory {
    undo: Vec<DocEdit>,
    redo: Vec<DocEdit>,
    bytes: usize,
}

const UNDO_ENTRY_LIMIT: usize = 120;
const UNDO_BYTE_LIMIT: usize = 16 * 1024 * 1024;

impl UndoHistory {
    fn push(&mut self, edit: DocEdit) {
        if edit.removed == edit.inserted {
            return;
        }
        self.bytes += edit.removed.len() + edit.inserted.len();
        self.redo.clear();
        self.undo.push(edit);
        while self.undo.len() > UNDO_ENTRY_LIMIT || self.bytes > UNDO_BYTE_LIMIT {
            if let Some(old) = self.undo.first() {
                self.bytes = self
                    .bytes
                    .saturating_sub(old.removed.len() + old.inserted.len());
            } else {
                break;
            }
            self.undo.remove(0);
        }
    }

    fn undo(&mut self) -> Option<DocEdit> {
        let edit = self.undo.pop()?;
        self.bytes = self
            .bytes
            .saturating_sub(edit.removed.len() + edit.inserted.len());
        self.redo.push(edit.clone());
        Some(edit)
    }

    fn redo(&mut self) -> Option<DocEdit> {
        let edit = self.redo.pop()?;
        self.bytes += edit.removed.len() + edit.inserted.len();
        self.undo.push(edit.clone());
        Some(edit)
    }

    fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.bytes = 0;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CrossSelection {
    pub anchor: usize,
    pub head: usize,
}

impl CrossSelection {
    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

#[derive(Default)]
pub struct WysiwygState {
    pub blocks: Vec<Block>,
    pub active: Option<ActiveBlock>,
    pub block_session: Option<BlockSession>,
    pub cache: egui_commonmark::CommonMarkCache,
    pub math_cache: Rc<RefCell<MathCache>>,
    pub drawio_cache: Rc<RefCell<crate::drawio::DrawioCache>>,
    pub context_menu_pending: bool,
    pub selection: Option<CrossSelection>,
    pub selection_drag: bool,
    pub scroll_to: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SidebarTab {
    #[default]
    Files,
    Outline,
}

#[derive(Default)]
pub struct FindState {
    pub open: bool,
    pub replace_visible: bool,
    pub query: String,
    pub replacement: String,
    pub case_sensitive: bool,
    pub matches: Vec<Range<usize>>,
    pub active: Option<usize>,
    pub focus_pending: bool,
}

#[derive(Clone, Debug)]
pub enum Action {
    OpenFolderDialog,
    OpenFileDialog,
    OpenFile(PathBuf),
    OpenFolderInFileManager(PathBuf),
    RevealFileInFileManager(PathBuf),
    OpenFileWithDefault(PathBuf),
    CopyPath(PathBuf),
    RenameFile(PathBuf),
    CommitInlineRename,
    CancelInlineRename,
    DeleteFile(PathBuf),
    ToggleDir(PathBuf),
    JumpToHeading(usize),
    NewFile,
    NewFileInWorkspace,
    Save,
    SaveAs,
    ExportPdf,
    ExportWord,
    ExportZip,
    ShowSettings,
    CopyToWord(String),
    Markdown(MarkdownCommand),
    OpenFind,
    FixEmphasis,
    ToggleSidebar,
    ToggleMode,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SetTheme(ThemePref),
    SetLanguage(LanguagePref),
    ShowAbout,
    CheckUpdates,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmphasisTarget {
    Source,
    Active,
}

#[derive(Clone, Debug)]
pub struct EmphasisPopup {
    pub target: EmphasisTarget,
    pub line: Range<usize>,
    pub anchor: egui::Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateDownloadState {
    Downloading { received: u64, total: Option<u64> },
    Verifying,
    Cancelling,
    Ready,
}

#[derive(Clone, Debug)]
pub enum PendingAction {
    OpenFile(PathBuf),
    NewFile,
    CreateFileInWorkspace,
    Close,
    RestartForUpdate,
}

pub struct Confirm {
    pub message: &'static str,
    pub pending: PendingAction,
}

pub enum FileOpDialog {
    Delete { path: PathBuf },
}

pub struct InlineRename {
    pub path: PathBuf,
    pub buffer: String,
    pub focus_pending: bool,
}

impl Confirm {
    fn discard(pending: PendingAction, message: &'static str) -> Self {
        Self { message, pending }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Error,
}

pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub created: Instant,
}

impl Toast {
    fn new(text: String, kind: ToastKind) -> Self {
        Self {
            text,
            kind,
            created: Instant::now(),
        }
    }
}

pub struct Document {
    pub(crate) path: Option<PathBuf>,
    pub(crate) title: String,
    pub(crate) text: String,
    pub(crate) dirty: bool,
    pub(crate) version: u64,
}

impl Document {
    fn blank(version: u64) -> Self {
        Self {
            path: None,
            title: i18n::pick("未命名", "Untitled").to_owned(),
            text: String::new(),
            dirty: false,
            version,
        }
    }

    fn from_file(path: PathBuf, text: String, version: u64) -> Self {
        let title = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .filter(|stem| !stem.is_empty())
            .unwrap_or_else(|| i18n::pick("未命名", "Untitled").to_owned());
        Self {
            path: Some(path),
            title,
            text,
            dirty: false,
            version,
        }
    }

    pub(crate) fn display_name(&self) -> &str {
        &self.title
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct PersistedState {
    theme: ThemePref,
    language: LanguagePref,
    show_sidebar: bool,
    sidebar_width: Option<f32>,
    sidebar_tab: SidebarTab,
    keybindings: Vec<(KeyAction, Option<KeyBinding>)>,
    auto_check_updates: bool,
    last_update_check: Option<u64>,
    skipped_update: Option<String>,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            theme: ThemePref::System,
            language: LanguagePref::System,
            show_sidebar: true,
            sidebar_width: None,
            sidebar_tab: SidebarTab::Files,
            keybindings: Vec::new(),
            auto_check_updates: true,
            last_update_check: None,
            skipped_update: None,
        }
    }
}

struct WorkspaceWatch {
    _watcher: notify::RecommendedWatcher,
    events: std::sync::mpsc::Receiver<()>,
}

pub struct StilusApp {
    pub(crate) doc: Document,
    pub(crate) workspace: Option<Workspace>,
    pub(crate) expanded_dirs: HashSet<PathBuf>,
    pub(crate) mode: ViewMode,
    pub(crate) theme_pref: ThemePref,
    pub(crate) language_pref: LanguagePref,
    pub(crate) keymap: Keymap,
    pub(crate) settings_open: bool,
    pub(crate) key_capture: Option<KeyAction>,
    pub(crate) key_capture_error: Option<String>,
    pub(crate) show_sidebar: bool,
    pub(crate) sidebar_width: f32,
    pub(crate) tree_limit: usize,
    pub(crate) sidebar_tab: SidebarTab,
    pub(crate) actions: Vec<Action>,
    pub(crate) pending_events: Vec<egui::Event>,
    pub(crate) about_open: bool,
    auto_check_updates: bool,
    last_update_check: Option<u64>,
    skipped_update: Option<String>,
    next_update_check: Option<Instant>,
    update_check: Option<std::sync::mpsc::Receiver<update::CheckResult>>,
    update_check_manual: bool,
    pub(crate) update_available: Option<update::AvailableUpdate>,
    pub(crate) update_banner_open: bool,
    pub(crate) update_dialog_open: bool,
    pub(crate) update_network_error: Option<String>,
    pub(crate) update_download: Option<UpdateDownloadState>,
    update_download_rx: Option<std::sync::mpsc::Receiver<update::DownloadEvent>>,
    update_cancel: Option<Arc<AtomicBool>>,
    pub(crate) update_package: Option<PathBuf>,
    update_install_on_exit: bool,
    update_exit_prepared: bool,
    pub(crate) toast: Option<Toast>,
    pub(crate) confirm: Option<Confirm>,
    pub(crate) file_op: Option<FileOpDialog>,
    pub(crate) inline_rename: Option<InlineRename>,
    pub(crate) find: FindState,
    pub(crate) editor_scroll_to: Option<usize>,
    pub(crate) emphasis_issues: Vec<Issue>,
    pub(crate) emphasis_popup: Option<EmphasisPopup>,
    pub(crate) wysiwyg: WysiwygState,
    pub(crate) stats: DocStats,
    pub(crate) cursor_line: usize,
    pub(crate) cursor_col: usize,
    pub(crate) undo: UndoHistory,
    source_session: Option<String>,
    pub(crate) autosave_at: Option<Instant>,
    pub(crate) disk_conflict: bool,
    disk_stamp: DiskStamp,
    next_disk_poll: Instant,
    workspace_watch: Option<WorkspaceWatch>,
    workspace_refresh_due: Option<Instant>,
    pub(crate) focus_editor: bool,
    last_file: Option<PathBuf>,
    last_title: String,
    allow_close: bool,
    doc_version_counter: u64,
}

impl StilusApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_path: Option<PathBuf>) -> Self {
        let persisted = cc
            .storage
            .and_then(|storage| eframe::get_value::<PersistedState>(storage, STATE_KEY))
            .unwrap_or_default();

        let doc_version = session_seed();
        let theme_pref = persisted.theme;
        let language_pref = persisted.language;
        let language = i18n::resolve(language_pref);
        i18n::set(language);
        let keymap = Keymap::from_persisted(&persisted.keybindings);
        let auto_check_updates = persisted.auto_check_updates;
        let last_update_check = persisted.last_update_check;
        let skipped_update = persisted.skipped_update;

        fonts::install(&cc.egui_ctx);
        ui::install_remote_image_loader(&cc.egui_ctx);
        #[cfg(target_os = "macos")]
        crate::menu::install(&cc.egui_ctx, language_pref, theme_pref, &keymap);
        theme::apply(&cc.egui_ctx, theme_pref);

        let mut app = Self {
            doc: Document::blank(doc_version),
            workspace: None,
            expanded_dirs: HashSet::new(),
            mode: ViewMode::Wysiwyg,
            theme_pref,
            language_pref,
            keymap,
            settings_open: false,
            key_capture: None,
            key_capture_error: None,
            show_sidebar: persisted.show_sidebar,
            sidebar_width: persisted.sidebar_width.unwrap_or(248.0).clamp(200.0, 380.0),
            tree_limit: TREE_PAGE,
            sidebar_tab: persisted.sidebar_tab,
            actions: Vec::new(),
            pending_events: Vec::new(),
            about_open: false,
            auto_check_updates,
            last_update_check,
            skipped_update,
            next_update_check: initial_update_due(auto_check_updates, last_update_check),
            update_check: None,
            update_check_manual: false,
            update_available: None,
            update_banner_open: false,
            update_dialog_open: false,
            update_network_error: None,
            update_download: None,
            update_download_rx: None,
            update_cancel: None,
            update_package: None,
            update_install_on_exit: false,
            update_exit_prepared: false,
            toast: None,
            confirm: None,
            file_op: None,
            inline_rename: None,
            find: FindState::default(),
            editor_scroll_to: None,
            emphasis_issues: Vec::new(),
            emphasis_popup: None,
            wysiwyg: WysiwygState::default(),
            stats: markdown::stats(""),
            cursor_line: 1,
            cursor_col: 1,
            undo: UndoHistory::default(),
            source_session: None,
            autosave_at: None,
            disk_conflict: false,
            disk_stamp: DiskStamp::Missing,
            next_disk_poll: Instant::now(),
            workspace_watch: None,
            workspace_refresh_due: None,
            focus_editor: true,
            last_file: None,
            last_title: String::new(),
            allow_close: false,
            doc_version_counter: doc_version,
        };

        if let Some(path) = initial_path {
            app.open_startup_path(path);
        } else {
            app.open_default_workspace();
        }

        if app.mode == ViewMode::Wysiwyg && app.wysiwyg.blocks.is_empty() {
            app.wysiwyg.blocks = document::parse_blocks(&app.doc.text);
        }

        #[cfg(target_os = "macos")]
        {
            macos_open::set_context(cc.egui_ctx.clone());
            app.process_native_open_events(&cc.egui_ctx);
        }

        app
    }

    fn open_startup_path(&mut self, path: PathBuf) {
        if path.is_dir() {
            match workspace::scan_workspace(&path) {
                Ok(workspace) => {
                    self.install_workspace(workspace);
                    if let Some(file) = self.best_file_in_workspace() {
                        self.load_file(file);
                    } else {
                        self.toast_info(crate::tr!(
                            "这个文件夹中还没有 Markdown 文件",
                            "No Markdown files in this folder yet"
                        ));
                    }
                }
                Err(err) => {
                    self.toast_error(crate::tf!(
                        "无法打开文件夹：{}",
                        "Could not open folder: {}",
                        err
                    ));
                    self.open_default_workspace();
                }
            }
        } else if path.is_file() {
            let file = std::fs::canonicalize(&path).unwrap_or(path);
            let mut folder_opened = false;
            if let Some(parent) = file.parent() {
                let folder = if parent.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    parent
                };
                match workspace::scan_workspace(folder) {
                    Ok(workspace) => {
                        self.install_workspace(workspace);
                        folder_opened = true;
                    }
                    Err(err) => {
                        self.toast_error(crate::tf!(
                            "无法打开文件所在的文件夹：{}",
                            "Could not open the file's folder: {}",
                            err
                        ));
                    }
                }
            }
            if !self.load_file(file) && !folder_opened {
                self.open_default_workspace();
            }
        } else {
            self.toast_error(crate::tf!(
                "路径不存在或不是文件 / 文件夹：{}",
                "Path does not exist or is not a file/folder: {}",
                path.display()
            ));
            self.open_default_workspace();
        }
    }

    fn open_default_workspace(&mut self) {
        let root = match workspace::default_workspace_root() {
            Ok(root) => root,
            Err(err) => {
                self.toast_error(err);
                return;
            }
        };
        self.open_default_workspace_at(root);
    }

    fn open_default_workspace_at(&mut self, root: PathBuf) {
        let workspace = match workspace::scan_workspace(&root) {
            Ok(workspace) => workspace,
            Err(err) => {
                self.toast_error(crate::tf!(
                    "无法读取默认工作区：{}",
                    "Could not read default workspace: {}",
                    err
                ));
                return;
            }
        };
        self.install_workspace(workspace);

        // Launches from the app launcher always start a fresh untitled document;
        // files in the folder stay untouched until the user saves.
        self.start_untitled_document();
    }

    fn start_untitled_document(&mut self) {
        self.doc_version_counter += 1;
        self.doc = Document::blank(self.doc_version_counter);
        self.disk_conflict = false;
        self.disk_stamp = DiskStamp::Missing;
        self.stats = markdown::stats("");
        self.emphasis_issues.clear();
        self.emphasis_popup = None;
        self.undo.clear();
        self.source_session = None;
        self.autosave_at = None;
        self.find.open = false;
        self.find.matches.clear();
        self.find.active = None;
        self.editor_scroll_to = None;
        self.wysiwyg.active = None;
        self.wysiwyg.block_session = None;
        self.wysiwyg.selection = None;
        self.wysiwyg.selection_drag = false;
        self.wysiwyg.scroll_to = None;
        self.wysiwyg.blocks = document::parse_blocks("");
        self.wysiwyg.cache = Default::default();
        self.cursor_line = 1;
        self.cursor_col = 1;
        self.last_file = None;
        if self.mode == ViewMode::Wysiwyg {
            self.start_wysiwyg_block();
        } else {
            self.focus_editor = true;
        }
    }

    fn install_workspace(&mut self, workspace: Workspace) {
        self.tree_limit = TREE_PAGE;
        self.expanded_dirs.clear();
        self.expanded_dirs.insert(workspace.root.clone());
        if workspace::node_count(&workspace.nodes) <= AUTO_EXPAND_MAX_NODES {
            workspace::collect_dir_paths(&workspace.nodes, &mut self.expanded_dirs);
        }
        self.workspace = Some(workspace);
        self.start_workspace_watch();
    }

    fn start_workspace_watch(&mut self) {
        use notify::Watcher as _;

        self.workspace_watch = None;
        self.workspace_refresh_due = None;
        let Some(root) = self
            .workspace
            .as_ref()
            .map(|workspace| workspace.root.clone())
        else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let handler = move |result: Result<notify::Event, notify::Error>| {
            let Ok(event) = result else {
                return;
            };
            let relevant = event
                .paths
                .iter()
                .any(|path| workspace::is_markdown_path(path))
                || matches!(
                    event.kind,
                    notify::EventKind::Create(notify::event::CreateKind::Folder)
                        | notify::EventKind::Remove(_)
                );
            if relevant {
                let _ = tx.send(());
            }
        };
        let Ok(mut watcher) = notify::recommended_watcher(handler) else {
            return;
        };
        if watcher
            .watch(&root, notify::RecursiveMode::Recursive)
            .is_ok()
        {
            self.workspace_watch = Some(WorkspaceWatch {
                _watcher: watcher,
                events: rx,
            });
        }
    }

    fn poll_workspace_watch(&mut self, ctx: &egui::Context) {
        let mut saw_event = false;
        if let Some(watch) = &self.workspace_watch {
            while watch.events.try_recv().is_ok() {
                saw_event = true;
            }
        }
        if saw_event {
            self.workspace_refresh_due = Some(Instant::now() + Duration::from_millis(300));
        }
        let Some(due) = self.workspace_refresh_due else {
            return;
        };
        let now = Instant::now();
        if now < due {
            ctx.request_repaint_after(due - now);
            return;
        }
        self.workspace_refresh_due = None;
        self.refresh_workspace();
    }

    fn reveal_file_in_tree(&mut self, path: &Path) {
        let Some(root) = self
            .workspace
            .as_ref()
            .map(|workspace| workspace.root.clone())
        else {
            return;
        };
        let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if !resolved.starts_with(&root) {
            return;
        }
        let mut parent = resolved.parent();
        while let Some(dir) = parent {
            if dir == root {
                break;
            }
            if dir.starts_with(&root) {
                self.expanded_dirs.insert(dir.to_path_buf());
            }
            parent = dir.parent();
        }
    }

    fn best_file_in_workspace(&self) -> Option<PathBuf> {
        let workspace = self.workspace.as_ref()?;
        if let Some(file) = &self.last_file {
            if file.starts_with(&workspace.root) && file.is_file() {
                return Some(file.clone());
            }
        }
        workspace::first_markdown_file(&workspace.nodes)
    }

    fn remember_file(&mut self, path: &Path) {
        self.last_file = Some(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()));
    }

    pub(crate) fn load_file(&mut self, path: PathBuf) -> bool {
        match workspace::read_text(&path) {
            Ok(text) => {
                let large = text.len() as u64 > workspace::LARGE_FILE_BYTES;
                self.doc_version_counter += 1;
                self.doc = Document::from_file(path.clone(), text, self.doc_version_counter);
                self.disk_conflict = false;
                self.disk_stamp = disk_stamp(&path);
                self.stats = markdown::stats(&self.doc.text);
                self.emphasis_issues = emphasis::scan(&self.doc.text);
                self.emphasis_popup = None;
                self.remember_file(&path);
                self.reveal_file_in_tree(&path);
                self.autosave_at = None;
                self.cursor_line = 1;
                self.cursor_col = 1;
                self.focus_editor = true;
                self.find.open = false;
                self.find.matches.clear();
                self.find.active = None;
                self.editor_scroll_to = None;
                self.wysiwyg.active = None;
                self.wysiwyg.block_session = None;
                self.wysiwyg.selection = None;
                self.wysiwyg.selection_drag = false;
                self.wysiwyg.scroll_to = None;
                self.wysiwyg.blocks.clear();
                self.wysiwyg.cache = Default::default();
                self.undo.clear();
                self.source_session = None;
                if large {
                    self.set_mode(ViewMode::Edit);
                    self.toast_info(crate::tf!(
                        "文件较大（{} MB），已用源码模式打开",
                        "Large file ({} MB); opened in source mode",
                        format!("{:.1}", self.doc.text.len() as f64 / (1024.0 * 1024.0))
                    ));
                }
                if self.mode == ViewMode::Wysiwyg {
                    self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
                }
                true
            }
            Err(err) => {
                self.toast_error(err);
                false
            }
        }
    }

    pub(crate) fn open_folder_dialog(&mut self) {
        self.flush_pending_autosave();
        let Some(directory) = rfd::FileDialog::new()
            .set_title(crate::tr!(
                "选择 Markdown 笔记文件夹",
                "Choose Markdown Notes Folder"
            ))
            .pick_folder()
        else {
            return;
        };

        match workspace::scan_workspace(&directory) {
            Ok(workspace) => {
                self.install_workspace(workspace);
                if self.needs_discard_confirm() {
                    self.toast_info(crate::tr!(
                        "已打开文件夹；当前文档尚未保存，未自动切换文档",
                        "Folder opened; current document has unsaved changes, so it was not switched"
                    ));
                } else if let Some(file) = self.best_file_in_workspace() {
                    self.load_file(file);
                } else {
                    self.toast_info(crate::tr!(
                        "这个文件夹中还没有 Markdown 文件",
                        "No Markdown files in this folder yet"
                    ));
                }
            }
            Err(err) => self.toast_error(err),
        }
    }

    pub(crate) fn open_file_dialog(&mut self) {
        self.flush_pending_autosave();
        let mut dialog = rfd::FileDialog::new()
            .set_title(crate::tr!("打开 Markdown 文件", "Open Markdown File"))
            .add_filter(
                "Markdown",
                &["md", "markdown", "mdown", "mkdn", "mdwn", "mkd"],
            );
        if let Some(workspace) = &self.workspace {
            dialog = dialog.set_directory(workspace::native_path(&workspace.root));
        }
        let Some(file) = dialog.pick_file() else {
            return;
        };
        self.open_file_and_folder(file);
    }

    fn open_file_and_folder(&mut self, file: PathBuf) {
        let file = std::fs::canonicalize(&file).unwrap_or(file);
        if self.doc.path.as_deref() == Some(file.as_path()) {
            return;
        }
        let Some(parent) = file.parent().map(Path::to_path_buf) else {
            self.toast_error(crate::tr!("无效的文件路径", "Invalid file path"));
            return;
        };
        let folder = if parent.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            parent
        };
        match workspace::scan_workspace(&folder) {
            Ok(workspace) => self.install_workspace(workspace),
            Err(err) => {
                self.toast_error(crate::tf!(
                    "无法打开文件所在的文件夹：{}",
                    "Could not open the file's folder: {}",
                    err
                ));
                return;
            }
        }
        self.request_open_file(file);
    }

    pub(crate) fn process_native_open_events(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "macos")]
        {
            if self.confirm.is_some() {
                return;
            }
            let mut paths = macos_open::take_open_paths();
            if paths.is_empty() {
                return;
            }
            let path = paths.remove(0);
            if !paths.is_empty() {
                self.toast_info(crate::tr!(
                    "一次只能打开一个文件，已打开第一个",
                    "Only one file can be opened at a time; opened the first"
                ));
            }
            self.open_file_and_folder(path);
            ctx.request_repaint();
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = ctx;
        }
    }

    pub(crate) fn refresh_workspace(&mut self) {
        let Some(root) = self
            .workspace
            .as_ref()
            .map(|workspace| workspace.root.clone())
        else {
            return;
        };
        match workspace::scan_workspace(&root) {
            Ok(workspace) => self.workspace = Some(workspace),
            Err(err) => self.toast_error(err),
        }
        if self
            .inline_rename
            .as_ref()
            .is_some_and(|rename| !rename.path.exists())
        {
            self.inline_rename = None;
        }
    }

    fn open_path_externally(&mut self, path: PathBuf, reveal: bool) {
        match std::fs::metadata(&path) {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                self.toast_error(crate::tr!(
                    "文件或文件夹已不存在，可能已被移动或删除",
                    "The file or folder no longer exists; it may have been moved or deleted"
                ));
                self.refresh_workspace();
                return;
            }
            Err(err) => {
                self.report_path_error(&path, &err);
                return;
            }
        }
        if let Err(err) = workspace::open_in_file_manager(&path, reveal) {
            self.toast_error(crate::tf!(
                "无法打开文件资源管理器：{}",
                "Could not open the file manager: {}",
                err
            ));
        }
    }

    pub(crate) fn rename_file(&mut self, path: PathBuf, new_name: &str) -> bool {
        let new_name = new_name.trim();
        if new_name.is_empty() {
            self.toast_error(crate::tr!(
                "文件名不能为空",
                "The file name cannot be empty"
            ));
            return false;
        }
        if new_name.contains(['/', '\\']) || new_name == "." || new_name == ".." {
            self.toast_error(crate::tr!(
                "文件名不能包含路径分隔符",
                "The file name cannot contain path separators"
            ));
            return false;
        }
        let Some(parent) = path.parent().map(Path::to_path_buf) else {
            self.toast_error(crate::tr!("无效的文件路径", "Invalid file path"));
            return false;
        };
        let mut target = parent.join(new_name);
        if target.extension().is_none() {
            target.set_extension("md");
        }
        if target == path {
            return true;
        }
        if target.exists()
            && std::fs::canonicalize(&target).ok() != std::fs::canonicalize(&path).ok()
        {
            self.toast_error(crate::tr!(
                "同名文件已存在",
                "A file with that name already exists"
            ));
            return false;
        }
        match std::fs::rename(&path, &target) {
            Ok(()) => {
                if self.doc.path.as_deref() == Some(path.as_path()) {
                    self.doc.path = Some(target.clone());
                    self.doc.title = target
                        .file_stem()
                        .map(|stem| stem.to_string_lossy().into_owned())
                        .unwrap_or_else(|| i18n::pick("未命名", "Untitled").to_owned());
                    self.remember_file(&target);
                    self.disk_stamp = disk_stamp(&target);
                }
                self.refresh_workspace();
                self.toast_info(crate::tr!("已重命名", "Renamed"));
                true
            }
            Err(err) => {
                self.report_file_op_error(&path, &err);
                false
            }
        }
    }

    fn commit_inline_rename(&mut self) {
        let Some(mut rename) = self.inline_rename.take() else {
            return;
        };
        if !self.rename_file(rename.path.clone(), &rename.buffer) {
            rename.focus_pending = true;
            self.inline_rename = Some(rename);
        }
    }

    pub(crate) fn delete_file(&mut self, path: PathBuf) {
        match std::fs::remove_file(&path) {
            Ok(()) => {
                self.refresh_workspace();
                self.file_op = None;
                if self.doc.path.as_deref() == Some(path.as_path()) {
                    self.doc.path = None;
                    self.doc.title = i18n::pick("未命名", "Untitled").to_owned();
                    self.doc.dirty = false;
                    self.autosave_at = None;
                    self.undo.clear();
                    self.source_session = None;
                    self.disk_conflict = false;
                    self.disk_stamp = DiskStamp::Missing;
                    self.last_file = None;
                    self.toast_info(crate::tr!(
                        "已删除；当前内容保留为未命名文档",
                        "Deleted; the content stays open as an untitled document"
                    ));
                } else {
                    self.toast_info(crate::tr!("已删除", "Deleted"));
                }
            }
            Err(err) => self.report_file_op_error(&path, &err),
        }
    }

    fn report_file_op_error(&mut self, path: &Path, err: &std::io::Error) {
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            self.toast_error(crate::tf!(
                "没有权限操作该文件：{}",
                "Permission denied: {}",
                path.display()
            ));
        } else {
            self.toast_error(crate::tf!(
                "文件操作失败：{}",
                "File operation failed: {}",
                err
            ));
        }
    }

    fn report_path_error(&mut self, path: &Path, err: &std::io::Error) {
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            self.toast_error(crate::tf!(
                "没有权限访问该路径：{}",
                "Permission denied: {}",
                path.display()
            ));
        } else {
            self.toast_error(crate::tf!(
                "无法访问该路径：{}",
                "Could not access the path: {}",
                err
            ));
        }
    }

    fn request_open_file(&mut self, path: PathBuf) {
        if self.doc.path.as_deref() == Some(path.as_path()) {
            return;
        }
        if self.needs_discard_confirm() {
            self.confirm = Some(Confirm::discard(
                PendingAction::OpenFile(path),
                crate::tr!(
                    "当前文档尚未保存。打开其他文件会丢失这些修改。",
                    "Current document has unsaved changes. Opening another file will discard them."
                ),
            ));
            return;
        }
        self.flush_pending_autosave();
        self.load_file(path);
    }

    fn needs_discard_confirm(&self) -> bool {
        self.doc.dirty && self.doc.path.is_none()
    }

    fn default_file_name(&self) -> String {
        if let Some(path) = &self.doc.path {
            if let Some(name) = path.file_name() {
                return name.to_string_lossy().into_owned();
            }
        }
        let title = self.doc.title.trim();
        let untitled = i18n::pick("未命名", "Untitled");
        let title = if title.is_empty() { untitled } else { title };
        format!("{title}.md")
    }

    fn choose_save_path(&self, suggested_name: String) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title(crate::tr!("保存 Markdown 文件", "Save Markdown File"))
            .add_filter("Markdown", &["md", "markdown", "mdown", "mkdn"])
            .set_file_name(suggested_name);
        if let Some(workspace) = &self.workspace {
            dialog = dialog.set_directory(workspace::native_path(&workspace.root));
        }
        dialog.save_file().map(workspace::ensure_markdown_extension)
    }

    pub(crate) fn save_now(&mut self) {
        let Some(path) = self.doc.path.clone() else {
            self.save_as();
            return;
        };
        match workspace::write_text_atomic(&path, &self.doc.text) {
            Ok(()) => {
                self.doc.dirty = false;
                self.autosave_at = None;
                self.disk_conflict = false;
                self.disk_stamp = disk_stamp(&path);
                self.toast_info(crate::tr!("已保存", "Saved"));
            }
            Err(err) => self.toast_error(err),
        }
    }

    pub(crate) fn save_as(&mut self) {
        let Some(path) = self.choose_save_path(self.default_file_name()) else {
            return;
        };
        match workspace::write_text_atomic(&path, &self.doc.text) {
            Ok(()) => {
                let path = std::fs::canonicalize(&path).unwrap_or(path);
                self.doc.title = path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| i18n::pick("未命名", "Untitled").to_owned());
                self.doc.path = Some(path.clone());
                self.doc.dirty = false;
                self.autosave_at = None;
                self.disk_conflict = false;
                self.disk_stamp = disk_stamp(&path);
                self.remember_file(&path);
                self.show_saved_in_workspace(&path);
                self.toast_info(crate::tr!("已保存", "Saved"));
            }
            Err(err) => self.toast_error(err),
        }
    }

    pub(crate) fn export_pdf(&mut self) {
        self.flush_pending_autosave();
        let name = self
            .doc
            .path
            .as_ref()
            .and_then(|path| path.file_stem())
            .map(|stem| format!("{}.pdf", stem.to_string_lossy()))
            .unwrap_or_else(|| {
                let title = self.doc.title.trim();
                let untitled = i18n::pick("未命名", "Untitled");
                let title = if title.is_empty() { untitled } else { title };
                format!("{title}.pdf")
            });
        let mut dialog = rfd::FileDialog::new()
            .set_title(crate::tr!("导出 PDF", "Export PDF"))
            .add_filter("PDF", &["pdf"])
            .set_file_name(name);
        if let Some(dir) = self
            .doc
            .path
            .as_ref()
            .and_then(|path| path.parent())
            .map(Path::to_path_buf)
            .or_else(|| {
                self.workspace
                    .as_ref()
                    .map(|workspace| workspace.root.clone())
            })
        {
            dialog = dialog.set_directory(workspace::native_path(&dir));
        }
        let Some(path) = dialog.save_file() else {
            return;
        };
        let path = if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
        {
            path
        } else {
            path.with_extension("pdf")
        };
        match crate::pdf::export(&self.doc.text, self.doc.path.as_deref(), &path) {
            Ok(()) => self.toast_info(crate::tf!(
                "已导出 PDF：{}",
                "Exported PDF: {}",
                path.display()
            )),
            Err(err) => self.toast_error(crate::tf!(
                "导出 PDF 失败：{}",
                "Could not export PDF: {}",
                err
            )),
        }
    }

    pub(crate) fn export_word(&mut self) {
        self.flush_pending_autosave();
        let name = self
            .doc
            .path
            .as_ref()
            .and_then(|path| path.file_stem())
            .map(|stem| format!("{}.docx", stem.to_string_lossy()))
            .unwrap_or_else(|| {
                let title = self.doc.title.trim();
                let untitled = i18n::pick("未命名", "Untitled");
                let title = if title.is_empty() { untitled } else { title };
                format!("{title}.docx")
            });
        let mut dialog = rfd::FileDialog::new()
            .set_title(crate::tr!("导出 Word", "Export Word"))
            .add_filter("Word", &["docx"])
            .set_file_name(name);
        if let Some(dir) = self
            .doc
            .path
            .as_ref()
            .and_then(|path| path.parent())
            .map(Path::to_path_buf)
            .or_else(|| {
                self.workspace
                    .as_ref()
                    .map(|workspace| workspace.root.clone())
            })
        {
            dialog = dialog.set_directory(workspace::native_path(&dir));
        }
        let Some(path) = dialog.save_file() else {
            return;
        };
        let path = if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("docx"))
        {
            path
        } else {
            path.with_extension("docx")
        };
        match crate::word::export(&self.doc.text, self.doc.path.as_deref(), &path) {
            Ok(()) => self.toast_info(crate::tf!(
                "已导出 Word：{}",
                "Exported Word: {}",
                path.display()
            )),
            Err(err) => self.toast_error(crate::tf!(
                "导出 Word 失败：{}",
                "Could not export Word: {}",
                err
            )),
        }
    }

    pub(crate) fn export_zip(&mut self) {
        self.flush_pending_autosave();
        use crate::zip_export::{self, ZipExportOutcome};

        match zip_export::build_export_zip(
            &self.doc.text,
            self.doc.path.as_deref(),
            &self.doc.title,
        ) {
            Ok(ZipExportOutcome::NoImages) => {
                self.toast_info(crate::tr!(
                    "无需导出 ZIP：文档中没有本地图片",
                    "Nothing to export: the document has no local images"
                ));
            }
            Ok(ZipExportOutcome::Ready {
                bytes,
                images,
                skipped,
            }) => {
                let stem = self
                    .doc
                    .path
                    .as_ref()
                    .and_then(|path| path.file_stem())
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| {
                        let title = self.doc.title.trim();
                        let untitled = i18n::pick("未命名", "Untitled");
                        let title = if title.is_empty() { untitled } else { title };
                        title.to_owned()
                    });
                let mut dialog = rfd::FileDialog::new()
                    .set_title(crate::tr!("导出 ZIP（含图片）", "Export ZIP (with Images)"))
                    .add_filter("ZIP", &["zip"])
                    .set_file_name(format!("{stem}.zip"));
                if let Some(dir) = self
                    .doc
                    .path
                    .as_ref()
                    .and_then(|path| path.parent())
                    .map(Path::to_path_buf)
                    .or_else(|| {
                        self.workspace
                            .as_ref()
                            .map(|workspace| workspace.root.clone())
                    })
                {
                    dialog = dialog.set_directory(workspace::native_path(&dir));
                }
                let Some(path) = dialog.save_file() else {
                    return;
                };
                let path = if path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
                {
                    path
                } else {
                    path.with_extension("zip")
                };
                match workspace::write_bytes_atomic(&path, &bytes) {
                    Ok(()) => {
                        let message = if skipped > 0 {
                            crate::tf!(
                                "已导出 ZIP：{}（含 {} 张图片，跳过 {} 张无法读取的图片）",
                                "Exported ZIP: {} ({} images, {} skipped)",
                                path.display(),
                                images,
                                skipped
                            )
                        } else {
                            crate::tf!(
                                "已导出 ZIP：{}（含 {} 张图片）",
                                "Exported ZIP: {} ({} images)",
                                path.display(),
                                images
                            )
                        };
                        self.toast_info(message);
                    }
                    Err(err) => self.toast_error(err),
                }
            }
            Err(err) => self.toast_error(err),
        }
    }

    pub(crate) fn copy_to_word(&mut self, markdown: &str) {
        match crate::word::copy_to_word(markdown, self.doc.path.as_deref()) {
            Ok(()) => self.toast_info(crate::tr!(
                "已复制 Word 兼容内容，可直接粘贴到 Word",
                "Copied for Word; paste it into Word"
            )),
            Err(err) => self.toast_error(crate::tf!(
                "复制到 Word 失败：{}",
                "Could not copy for Word: {}",
                err
            )),
        }
    }

    fn copy_word_scope(&self, ctx: &egui::Context) -> String {
        match self.mode {
            ViewMode::Edit => {
                let id = egui::Id::new(("markdown_editor", self.doc.version));
                let range = egui::text_edit::TextEditState::load(ctx, id)
                    .and_then(|state| state.cursor.char_range());
                crate::editor::markdown_for_word(&self.doc.text, range)
            }
            ViewMode::Wysiwyg => {
                let Some(active) = &self.wysiwyg.active else {
                    return self.doc.text.clone();
                };
                let id = egui::Id::new((
                    "stilus_wysiwyg_active_editor",
                    self.doc.version,
                    active.index,
                    active.range.start,
                ));
                let range = egui::text_edit::TextEditState::load(ctx, id)
                    .and_then(|state| state.cursor.char_range());
                crate::editor::markdown_for_word(&active.buffer, range)
            }
        }
    }

    pub(crate) fn create_file_in_workspace(&mut self, force: bool) {
        if !force && self.needs_discard_confirm() {
            self.confirm = Some(Confirm::discard(
                PendingAction::CreateFileInWorkspace,
                crate::tr!(
                    "当前文档尚未保存。新建文件会替换当前内容，这些修改将丢失。",
                    "Current document has unsaved changes. Creating a new file will replace it and discard them."
                ),
            ));
            return;
        }
        self.flush_pending_autosave();
        let Some(root) = self
            .workspace
            .as_ref()
            .map(|workspace| workspace.root.clone())
        else {
            self.start_untitled_document();
            return;
        };
        match workspace::create_note(&root) {
            Ok(path) => {
                self.refresh_workspace();
                self.load_file(path);
                self.toast_info(crate::tr!("已创建新文件", "New file created"));
            }
            Err(err) => self.toast_error(err),
        }
    }

    pub(crate) fn new_untitled_document(&mut self, force: bool) {
        if !force && self.needs_discard_confirm() {
            self.confirm = Some(Confirm::discard(
                PendingAction::NewFile,
                crate::tr!(
                    "当前文档尚未保存。新建文件会替换当前内容，这些修改将丢失。",
                    "Current document has unsaved changes. Creating a new file will replace it and discard them."
                ),
            ));
            return;
        }
        self.flush_pending_autosave();
        self.start_untitled_document();
    }

    fn show_saved_in_workspace(&mut self, path: &Path) {
        let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let inside = self
            .workspace
            .as_ref()
            .is_some_and(|workspace| resolved.starts_with(&workspace.root));
        if inside {
            self.refresh_workspace();
        } else if let Some(parent) = resolved.parent() {
            match workspace::scan_workspace(parent) {
                Ok(workspace) => self.install_workspace(workspace),
                Err(err) => {
                    self.toast_error(crate::tf!(
                        "已保存，但无法打开文件所在的文件夹：{}",
                        "Saved, but could not open the file's folder: {}",
                        err
                    ));
                    return;
                }
            }
        }
        self.reveal_file_in_tree(&resolved);
    }

    pub(crate) fn flush_pending_autosave(&mut self) {
        self.autosave_at = None;
        if !self.doc.dirty {
            return;
        }
        let Some(path) = self.doc.path.clone() else {
            return;
        };
        if self.disk_conflict {
            return;
        }
        match workspace::write_text_atomic(&path, &self.doc.text) {
            Ok(()) => {
                self.doc.dirty = false;
                self.disk_stamp = disk_stamp(&path);
            }
            Err(err) => self.toast_error(crate::tf!("保存失败：{}", "Could not save: {}", err)),
        }
    }

    pub(crate) fn maybe_autosave(&mut self) {
        let Some(deadline) = self.autosave_at else {
            return;
        };
        if Instant::now() < deadline {
            return;
        }
        self.autosave_at = None;
        if !self.doc.dirty || self.disk_conflict {
            return;
        }
        let Some(path) = self.doc.path.clone() else {
            return;
        };
        match workspace::write_text_atomic(&path, &self.doc.text) {
            Ok(()) => {
                self.doc.dirty = false;
                self.disk_stamp = disk_stamp(&path);
            }
            Err(err) => {
                self.toast_error(crate::tf!("自动保存失败：{}", "Autosave failed: {}", err))
            }
        }
    }

    pub(crate) fn poll_disk_changes(&mut self, ctx: &egui::Context) {
        self.poll_workspace_watch(ctx);
        if self.workspace_watch.is_some() {
            ctx.request_repaint_after(Duration::from_millis(1000));
        }

        let Some(path) = self.doc.path.clone() else {
            self.disk_stamp = DiskStamp::Missing;
            return;
        };
        let now = Instant::now();
        if now < self.next_disk_poll {
            ctx.request_repaint_after(self.next_disk_poll - now);
            return;
        }
        self.next_disk_poll = now + Duration::from_millis(1000);
        ctx.request_repaint_after(Duration::from_millis(1000));

        if self.disk_conflict || self.confirm.is_some() {
            return;
        }

        let stamp = disk_stamp(&path);
        if stamp == self.disk_stamp {
            return;
        }

        let Ok(disk_text) = workspace::read_text(&path) else {
            self.disk_stamp = stamp;
            self.toast_error(crate::tr!(
                "文件已在外部被删除或无法读取；保存时将重新创建",
                "The file was deleted or became unreadable; saving will recreate it"
            ));
            return;
        };

        if disk_text == self.doc.text {
            self.disk_stamp = stamp;
            return;
        }

        if self.doc.dirty {
            self.disk_conflict = true;
            return;
        }

        self.apply_external_reload(disk_text);
        self.disk_stamp = stamp;
        self.toast_info(crate::tr!(
            "检测到外部修改，已重新加载文件",
            "External changes detected; file reloaded"
        ));
    }

    fn apply_external_reload(&mut self, text: String) {
        self.doc_version_counter += 1;
        self.doc.version = self.doc_version_counter;
        self.doc.text = text;
        self.doc.dirty = false;
        self.stats = markdown::stats(&self.doc.text);
        self.emphasis_issues = emphasis::scan(&self.doc.text);
        self.emphasis_popup = None;
        self.autosave_at = None;
        self.undo.clear();
        self.source_session = None;
        self.wysiwyg.active = None;
        self.wysiwyg.block_session = None;
        self.wysiwyg.selection = None;
        self.wysiwyg.selection_drag = false;
        self.wysiwyg.scroll_to = None;
        self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
        self.wysiwyg.cache = Default::default();
        self.editor_scroll_to = None;
        self.cursor_line = 1;
        self.cursor_col = 1;
        if self.find.open {
            self.refresh_find(false);
        } else {
            self.find.matches.clear();
            self.find.active = None;
        }
    }

    pub(crate) fn reload_from_disk(&mut self) {
        self.disk_conflict = false;
        let Some(path) = self.doc.path.clone() else {
            return;
        };
        match workspace::read_text(&path) {
            Ok(text) => {
                self.apply_external_reload(text);
                self.disk_stamp = disk_stamp(&path);
                self.toast_info(crate::tr!(
                    "已重新加载磁盘上的版本",
                    "Reloaded the version from disk"
                ));
            }
            Err(err) => {
                self.toast_error(crate::tf!("重新加载失败：{}", "Could not reload: {}", err))
            }
        }
    }

    pub(crate) fn keep_local_version(&mut self) {
        self.disk_conflict = false;
        if let Some(path) = self.doc.path.clone() {
            self.disk_stamp = disk_stamp(&path);
        }
        self.toast_info(crate::tr!(
            "已保留当前内容，保存时会覆盖磁盘版本",
            "Kept your version; saving will overwrite the file on disk"
        ));
    }

    pub(crate) fn toast_info(&mut self, message: impl Into<String>) {
        self.toast = Some(Toast::new(message.into(), ToastKind::Info));
    }

    pub(crate) fn toast_error(&mut self, message: impl Into<String>) {
        self.toast = Some(Toast::new(message.into(), ToastKind::Error));
    }

    pub(crate) fn check_for_updates(&mut self, ctx: &egui::Context) {
        self.settings_open = false;
        if self.update_download.is_some() {
            self.update_banner_open = false;
            self.update_dialog_open = true;
            return;
        }
        self.start_update_check(ctx, true);
    }

    fn start_update_check(&mut self, ctx: &egui::Context, manual: bool) {
        if self.update_check.is_some() || self.update_download.is_some() {
            self.update_check_manual |= manual;
            return;
        }
        self.update_check_manual = manual;
        self.update_check = Some(update::spawn(ctx.clone()));
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    pub(crate) fn poll_update_check(&mut self, ctx: &egui::Context) {
        if let Some(receiver) = self.update_check.take() {
            match receiver.try_recv() {
                Ok(result) => {
                    let manual = self.update_check_manual;
                    self.finish_update_check(result, manual);
                    ctx.request_repaint();
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.update_check = Some(receiver);
                    ctx.request_repaint_after(Duration::from_millis(250));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    let manual = self.update_check_manual;
                    self.finish_update_check(
                        update::CheckResult::Failed(
                            crate::tr!("后台任务异常退出", "The background task stopped")
                                .to_owned(),
                        ),
                        manual,
                    );
                    ctx.request_repaint();
                }
            }
            return;
        }
        let Some(due) = self.next_update_check else {
            return;
        };
        let now = Instant::now();
        if now >= due {
            if self.update_download.is_some() {
                self.next_update_check = Some(now + UPDATE_CHECK_INTERVAL);
            } else {
                self.start_update_check(ctx, false);
            }
        } else {
            ctx.request_repaint_after(due - now);
        }
    }

    pub(crate) fn poll_update_download(&mut self, ctx: &egui::Context) {
        let Some(receiver) = self.update_download_rx.take() else {
            return;
        };
        match receiver.try_recv() {
            Ok(update::DownloadEvent::Progress { received, total }) => {
                if matches!(self.update_download, Some(UpdateDownloadState::Cancelling)) {
                    self.update_download_rx = Some(receiver);
                } else {
                    self.update_download =
                        Some(UpdateDownloadState::Downloading { received, total });
                    self.update_download_rx = Some(receiver);
                }
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Ok(update::DownloadEvent::Verifying) => {
                if !matches!(self.update_download, Some(UpdateDownloadState::Cancelling)) {
                    self.update_download = Some(UpdateDownloadState::Verifying);
                }
                self.update_download_rx = Some(receiver);
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Ok(update::DownloadEvent::Ready) => {
                self.update_download = Some(UpdateDownloadState::Ready);
                self.update_cancel = None;
                if update::auto_install_supported() {
                    self.update_install_on_exit = true;
                }
                ctx.request_repaint();
            }
            Ok(update::DownloadEvent::Unreachable(message)) => {
                self.clear_update_download();
                self.toast_error(message);
            }
            Ok(update::DownloadEvent::Failed(message)) => {
                self.clear_update_download();
                self.toast_error(message);
            }
            Ok(update::DownloadEvent::Cancelled) => {
                self.clear_update_download();
                self.toast_info(crate::tr!("已取消更新下载", "Update download cancelled"));
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.update_download_rx = Some(receiver);
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.clear_update_download();
                self.toast_error(crate::tr!(
                    "更新下载任务异常退出",
                    "The update download stopped unexpectedly"
                ));
            }
        }
    }

    fn clear_update_download(&mut self) {
        self.update_download = None;
        self.update_download_rx = None;
        self.update_cancel = None;
        self.update_package = None;
    }

    pub(crate) fn start_update_download(&mut self, ctx: &egui::Context) {
        if self.update_download.is_some() {
            return;
        }
        let Some(available) = self.update_available.clone() else {
            return;
        };
        match update::spawn_download(available, ctx.clone()) {
            Ok(handle) => {
                self.update_download = Some(UpdateDownloadState::Downloading {
                    received: 0,
                    total: None,
                });
                self.update_download_rx = Some(handle.receiver);
                self.update_cancel = Some(handle.cancel);
                self.update_package = Some(handle.package_path);
                self.update_dialog_open = false;
                self.update_banner_open = true;
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Err(message) => self.toast_error(message),
        }
    }

    pub(crate) fn cancel_update_download(&mut self) {
        if let Some(cancel) = &self.update_cancel {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if matches!(
            self.update_download,
            Some(UpdateDownloadState::Downloading { .. }) | Some(UpdateDownloadState::Verifying)
        ) {
            self.update_download = Some(UpdateDownloadState::Cancelling);
        }
    }

    pub(crate) fn request_update_restart(&mut self, ctx: &egui::Context) {
        if !matches!(self.update_download, Some(UpdateDownloadState::Ready)) {
            return;
        }
        if self.doc.dirty {
            if self.doc.path.is_some() {
                self.flush_pending_autosave();
                if self.doc.dirty {
                    self.toast_error(crate::tr!(
                        "当前修改未能保存，请保存后再重启安装",
                        "Could not save your changes; save them before restarting"
                    ));
                    return;
                }
            } else {
                self.confirm = Some(Confirm::discard(
                    PendingAction::RestartForUpdate,
                    crate::tr!(
                        "更新已下载。重启安装会丢失当前未保存的文档。",
                        "The update is ready. Restarting to install it will discard the unsaved document."
                    ),
                ));
                return;
            }
        }
        self.apply_update_and_restart(ctx);
    }

    fn apply_update_and_restart(&mut self, ctx: &egui::Context) -> bool {
        let Some(path) = self.update_package.clone() else {
            return false;
        };
        if let Err(message) = update::install_package(&path, true) {
            self.toast_error(crate::tf!(
                "安装更新失败：{}",
                "Could not install the update: {}",
                message
            ));
            return false;
        }
        self.update_exit_prepared = true;
        self.allow_close = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        true
    }

    pub(crate) fn defer_update_until_exit(&mut self) {
        if update::auto_install_supported()
            && matches!(self.update_download, Some(UpdateDownloadState::Ready))
        {
            self.update_install_on_exit = true;
        }
        self.update_banner_open = false;
        self.update_dialog_open = false;
    }

    fn prepare_update_on_exit(&mut self) {
        if self.update_exit_prepared || !self.update_install_on_exit {
            return;
        }
        if !matches!(self.update_download, Some(UpdateDownloadState::Ready)) {
            return;
        }
        let Some(path) = self.update_package.clone() else {
            return;
        };
        self.update_exit_prepared = true;
        if let Err(message) = update::install_package(&path, false) {
            self.update_exit_prepared = false;
            eprintln!("install update on exit failed: {message}");
        }
    }

    pub(crate) fn open_update_package(&mut self) {
        let Some(path) = self.update_package.clone() else {
            return;
        };
        if let Err(message) = update::open_package(&path) {
            self.toast_error(message);
        }
    }

    pub(crate) fn reveal_update_package(&mut self) {
        let Some(path) = self.update_package.clone() else {
            return;
        };
        if let Err(message) = update::reveal_package(&path) {
            self.toast_error(message);
        }
    }

    fn finish_update_check(&mut self, result: update::CheckResult, manual: bool) {
        self.update_check = None;
        self.update_check_manual = false;
        self.last_update_check = Some(now_unix());
        self.next_update_check = self
            .auto_check_updates
            .then(|| Instant::now() + UPDATE_CHECK_INTERVAL);
        match result {
            update::CheckResult::UpToDate { version } => {
                self.update_network_error = None;
                if manual {
                    self.toast_info(crate::tf!(
                        "已是最新版本（{}）",
                        "You're up to date ({})",
                        version
                    ));
                }
            }
            update::CheckResult::Available(available) => {
                self.update_network_error = None;
                if manual {
                    self.update_available = Some(available);
                    self.update_banner_open = false;
                    self.update_dialog_open = true;
                } else if self.auto_check_updates
                    && !self.update_dialog_open
                    && self.skipped_update.as_deref() != Some(available.version.as_str())
                {
                    self.update_available = Some(available);
                    self.update_banner_open = true;
                }
            }
            update::CheckResult::Unreachable(message) => {
                if manual {
                    self.update_network_error = Some(message);
                }
            }
            update::CheckResult::Failed(message) => {
                if manual {
                    self.toast_error(crate::tf!(
                        "检查更新失败：{}",
                        "Could not check for updates: {}",
                        message
                    ));
                }
            }
        }
    }

    pub(crate) fn auto_check_updates(&self) -> bool {
        self.auto_check_updates
    }

    pub(crate) fn set_auto_update_check(&mut self, enabled: bool, ctx: &egui::Context) {
        self.auto_check_updates = enabled;
        self.next_update_check = initial_update_due(enabled, self.last_update_check);
        if let Some(due) = self.next_update_check {
            ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
        }
    }

    pub(crate) fn dismiss_update_notice(&mut self) {
        self.update_available = None;
        self.update_banner_open = false;
        self.update_dialog_open = false;
    }

    pub(crate) fn skip_available_update(&mut self) {
        if let Some(available) = self.update_available.take() {
            self.skipped_update = Some(available.version);
        }
        self.update_banner_open = false;
        self.update_dialog_open = false;
    }

    pub(crate) fn status_path(&self) -> (String, Option<String>) {
        if let Some(path) = &self.doc.path {
            let relative = self
                .workspace
                .as_ref()
                .and_then(|workspace| path.strip_prefix(&workspace.root).ok())
                .map(|relative| relative.display().to_string())
                .unwrap_or_else(|| path.display().to_string());
            (relative, Some(workspace::display_path(path)))
        } else {
            (self.doc.title.clone(), None)
        }
    }

    pub(crate) fn open_find(&mut self) {
        self.finish_wysiwyg_editors();
        self.find.open = true;
        self.find.focus_pending = true;
        self.focus_editor = false;
        self.refresh_find(true);
        self.scroll_to_active_match();
    }

    pub(crate) fn open_replace(&mut self) {
        self.open_find();
        self.find.replace_visible = true;
    }

    pub(crate) fn close_find(&mut self) {
        self.find.open = false;
        self.find.focus_pending = false;
        self.editor_scroll_to = None;
        self.wysiwyg.scroll_to = None;
        if self.mode == ViewMode::Edit {
            self.focus_editor = true;
        }
    }

    pub(crate) fn find_query_changed(&mut self) {
        self.find.active = None;
        self.refresh_find(true);
        self.scroll_to_active_match();
    }

    fn find_input_has_focus(&self, ctx: &egui::Context) -> bool {
        ctx.memory(|memory| {
            memory.has_focus(egui::Id::new("stilus_find_search"))
                || memory.has_focus(egui::Id::new("stilus_find_replace"))
        })
    }

    pub(crate) fn find_case_toggled(&mut self) {
        self.find.case_sensitive = !self.find.case_sensitive;
        self.find_query_changed();
    }

    fn refresh_find(&mut self, select_first: bool) {
        self.find.matches =
            markdown::find_matches(&self.doc.text, &self.find.query, self.find.case_sensitive);
        let count = self.find.matches.len();
        if count == 0 {
            self.find.active = None;
            self.editor_scroll_to = None;
            return;
        }
        if select_first || self.find.active.is_none_or(|index| index >= count) {
            self.find.active = Some(0);
        }
        self.scroll_to_active_match();
    }

    pub(crate) fn find_step(&mut self, forward: bool) {
        let count = self.find.matches.len();
        if count == 0 {
            return;
        }
        let current = self.find.active.unwrap_or(0);
        let next = if forward {
            (current + 1) % count
        } else {
            (current + count - 1) % count
        };
        self.find.active = Some(next);
        self.scroll_to_active_match();
    }

    fn scroll_to_active_match(&mut self) {
        if let Some(index) = self.find.active {
            if let Some(range) = self.find.matches.get(index) {
                if self.mode == ViewMode::Edit {
                    self.editor_scroll_to =
                        Some(markdown::byte_to_char_index(&self.doc.text, range.start));
                } else {
                    self.wysiwyg.scroll_to = Some(range.start);
                }
            }
        }
    }

    fn sync_find_after_edit(&mut self) {
        if !self.find.open {
            return;
        }
        let previous = self.find.active;
        self.find.matches =
            markdown::find_matches(&self.doc.text, &self.find.query, self.find.case_sensitive);
        self.find.active = previous.filter(|index| *index < self.find.matches.len());
        if self.find.active.is_none() && !self.find.matches.is_empty() {
            self.find.active = Some(0);
        }
    }

    pub(crate) fn mark_document_changed(&mut self) {
        self.wysiwyg.selection = None;
        self.wysiwyg.selection_drag = false;
        self.doc.dirty = true;
        self.stats = markdown::stats(&self.doc.text);
        self.emphasis_issues = emphasis::scan(&self.doc.text);
        self.emphasis_popup = None;
        if self.doc.path.is_some() {
            self.autosave_at = Some(Instant::now() + AUTOSAVE_DELAY);
        }
        self.sync_find_after_edit();
    }

    fn activate_wysiwyg_block(&mut self, index: usize, cursor_byte: usize) {
        let Some(block) = self.wysiwyg.blocks.get(index).cloned() else {
            return;
        };
        let cursor_byte = clamp_to_char_boundary(&block.source, cursor_byte);
        let table_edit = if block.kind == BlockKind::Table {
            TableEditor::new(&block.source, cursor_byte)
        } else {
            None
        };
        self.focus_editor = false;
        self.wysiwyg.context_menu_pending = false;
        self.wysiwyg.selection = None;
        self.wysiwyg.selection_drag = false;
        self.wysiwyg.active = Some(ActiveBlock {
            index,
            range: block.range,
            buffer: block.source.clone(),
            focus_pending: true,
            cursor_byte,
            kind: block.kind,
            placeholder: false,
            list_drag: None,
            pending_replace: None,
            table_edit,
        });
        self.track_active_block_session();
    }

    pub(crate) fn start_wysiwyg_block(&mut self) {
        if self.mode != ViewMode::Wysiwyg || self.wysiwyg.active.is_some() {
            return;
        }
        let start = self.doc.text.len();
        self.focus_editor = false;
        self.wysiwyg.selection = None;
        self.wysiwyg.selection_drag = false;
        self.wysiwyg.active = Some(ActiveBlock {
            index: self.wysiwyg.blocks.len(),
            range: start..start,
            buffer: String::new(),
            focus_pending: true,
            cursor_byte: 0,
            kind: BlockKind::Paragraph,
            placeholder: true,
            list_drag: None,
            pending_replace: None,
            table_edit: None,
        });
        self.track_active_block_session();
    }

    fn track_active_block_session(&mut self) {
        let Some(active) = self.wysiwyg.active.as_ref() else {
            self.wysiwyg.block_session = None;
            return;
        };
        let original = self
            .doc
            .text
            .get(active.range.clone())
            .unwrap_or("")
            .to_owned();
        self.wysiwyg.block_session = Some(BlockSession {
            start: active.range.start,
            original,
        });
    }

    fn close_active_block_session(&mut self) {
        let Some(session) = self.wysiwyg.block_session.take() else {
            return;
        };
        let Some(active) = self.wysiwyg.active.as_ref() else {
            return;
        };
        let current = self
            .doc
            .text
            .get(active.range.clone())
            .unwrap_or("")
            .to_owned();
        self.record_doc_edit(session.start, session.original, current);
    }

    pub(crate) fn sync_active_wysiwyg_block(&mut self) {
        let Some(active) = self.wysiwyg.active.as_ref() else {
            return;
        };
        let range = active.range.clone();
        let buffer = active.buffer.clone();
        match self.doc.text.get(range.clone()) {
            Some(current) if current == buffer => return,
            Some(_) => {}
            None => return,
        }
        self.doc.text.replace_range(range.clone(), &buffer);
        let new_end = range.start + buffer.len();
        if let Some(active) = &mut self.wysiwyg.active {
            active.range = range.start..new_end;
            if active.kind == BlockKind::Code {
                let still_code = document::parse_blocks(&active.buffer)
                    .first()
                    .is_some_and(|block| block.kind == BlockKind::Code);
                if !still_code {
                    active.kind = BlockKind::Paragraph;
                }
            }
        }
        self.mark_document_changed();
    }

    pub(crate) fn finish_wysiwyg_block(&mut self) {
        self.wysiwyg.context_menu_pending = false;
        if self.wysiwyg.active.is_none() {
            self.wysiwyg.block_session = None;
            return;
        }
        self.sync_active_wysiwyg_block();
        self.close_active_block_session();
        if self.wysiwyg.active.take().is_some() {
            self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
        }
    }

    pub(crate) fn finish_wysiwyg_editors(&mut self) {
        if self.wysiwyg.active.is_some() {
            self.finish_wysiwyg_block();
        }
    }

    fn wysiwyg_editor_id(&self) -> Option<egui::Id> {
        let active = self.wysiwyg.active.as_ref()?;
        Some(egui::Id::new((
            "stilus_wysiwyg_active_editor",
            self.doc.version,
            active.index,
            active.range.start,
        )))
    }

    fn restore_editor_focus(&self, ctx: &egui::Context) {
        let id = match self.mode {
            ViewMode::Edit => Some(egui::Id::new(("markdown_editor", self.doc.version))),
            ViewMode::Wysiwyg => self.wysiwyg_editor_id(),
        };
        if let Some(id) = id {
            ctx.memory_mut(|memory| memory.request_focus(id));
        }
    }

    fn record_doc_edit(&mut self, start: usize, removed: String, inserted: String) {
        self.undo.push(DocEdit {
            start,
            removed,
            inserted,
        });
    }

    fn record_doc_snapshot(&mut self, before: &str) {
        let after = self.doc.text.clone();
        if before == after {
            return;
        }
        let prefix = common_prefix_len(before, &after);
        let suffix = common_suffix_len(&before[prefix..], &after[prefix..]);
        let start = prefix;
        let removed = before[prefix..before.len() - suffix].to_owned();
        let inserted = after[prefix..after.len() - suffix].to_owned();
        self.record_doc_edit(start, removed, inserted);
    }

    fn close_source_session(&mut self) {
        let Some(before) = self.source_session.take() else {
            return;
        };
        self.record_doc_snapshot(&before);
    }

    fn restart_source_session(&mut self) {
        if self.mode == ViewMode::Edit {
            self.source_session = Some(self.doc.text.clone());
        }
    }

    pub(crate) fn undo_document(&mut self) -> bool {
        let Some(edit) = self.undo.undo() else {
            return false;
        };
        let start = edit.start.min(self.doc.text.len());
        let end = (start + edit.inserted.len()).min(self.doc.text.len());
        if !self.doc.text.is_char_boundary(start) || !self.doc.text.is_char_boundary(end) {
            return false;
        }
        self.doc.text.replace_range(start..end, &edit.removed);
        self.after_history_navigation();
        let end = start + edit.removed.len();
        if end > start {
            self.wysiwyg.selection = Some(CrossSelection {
                anchor: start,
                head: end,
            });
        }
        true
    }

    pub(crate) fn redo_document(&mut self) -> bool {
        let Some(edit) = self.undo.redo() else {
            return false;
        };
        let start = edit.start.min(self.doc.text.len());
        let end = (start + edit.removed.len()).min(self.doc.text.len());
        if !self.doc.text.is_char_boundary(start) || !self.doc.text.is_char_boundary(end) {
            return false;
        }
        self.doc.text.replace_range(start..end, &edit.inserted);
        self.after_history_navigation();
        let end = start + edit.inserted.len();
        if end > start {
            self.wysiwyg.selection = Some(CrossSelection {
                anchor: start,
                head: end,
            });
        }
        true
    }

    fn after_history_navigation(&mut self) {
        self.doc.dirty = true;
        self.stats = markdown::stats(&self.doc.text);
        self.emphasis_issues = emphasis::scan(&self.doc.text);
        self.emphasis_popup = None;
        self.wysiwyg.active = None;
        self.wysiwyg.block_session = None;
        self.wysiwyg.selection = None;
        self.wysiwyg.selection_drag = false;
        if self.mode == ViewMode::Wysiwyg {
            self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
        }
        self.sync_find_after_edit();
        if self.doc.path.is_some() {
            self.autosave_at = Some(Instant::now() + AUTOSAVE_DELAY);
        }
    }

    pub(crate) fn wysiwyg_selection_range(&self) -> Option<Range<usize>> {
        let range = self.wysiwyg.selection?.range();
        if range.is_empty() {
            return None;
        }
        let text = &self.doc.text;
        let start = clamp_to_char_boundary(text, range.start.min(text.len()));
        let end = clamp_to_char_boundary(text, range.end.min(text.len()));
        (start < end).then_some(start..end)
    }

    fn active_editor_id(&self, active: &ActiveBlock) -> egui::Id {
        egui::Id::new((
            "stilus_wysiwyg_active_editor",
            self.doc.version,
            active.index,
            active.range.start,
        ))
    }

    fn table_cell_editor_id(&self, active: &ActiveBlock, row: usize, col: usize) -> egui::Id {
        egui::Id::new((
            "stilus_table_cell",
            self.doc.version,
            active.index,
            active.range.start,
            row,
            col,
        ))
    }

    fn current_edit_target(&self, ctx: &egui::Context) -> Option<SelectionTarget> {
        if let Some(selection) = self.wysiwyg.selection {
            let range = selection.range();
            if !range.is_empty() {
                return Some(SelectionTarget {
                    scope: SelectionScope::Document,
                    range,
                });
            }
        }
        let active = self.wysiwyg.active.as_ref()?;
        if let Some(table) = &active.table_edit {
            let row = table.active.row;
            let col = table.active.col;
            let id = self.table_cell_editor_id(active, row, col);
            let range = text_selection_range(ctx, id, &table.buffer)
                .unwrap_or(table.buffer.len()..table.buffer.len());
            return Some(SelectionTarget {
                scope: SelectionScope::TableCell { row, col },
                range,
            });
        }
        if !matches!(
            active.kind,
            BlockKind::Paragraph | BlockKind::Heading(_) | BlockKind::List | BlockKind::Quote
        ) {
            return None;
        }
        let id = self.active_editor_id(active);
        if let Some(range) = text_selection_range(ctx, id, &active.buffer) {
            return Some(SelectionTarget {
                scope: SelectionScope::Active,
                range,
            });
        }
        let cursor = active.cursor_byte.min(active.buffer.len());
        let range = word_range_at(&active.buffer, cursor).unwrap_or(cursor..cursor);
        Some(SelectionTarget {
            scope: SelectionScope::Active,
            range,
        })
    }

    fn current_block_target(&self) -> Option<SelectionTarget> {
        if let Some(selection) = self.wysiwyg.selection {
            let range = selection.range();
            if !range.is_empty() {
                return Some(SelectionTarget {
                    scope: SelectionScope::Document,
                    range,
                });
            }
        }
        let active = self.wysiwyg.active.as_ref()?;
        if active.kind == BlockKind::Table {
            return None;
        }
        Some(SelectionTarget {
            scope: SelectionScope::Active,
            range: 0..active.buffer.len(),
        })
    }

    fn target_text(&self, target: &SelectionTarget) -> Option<String> {
        match target.scope {
            SelectionScope::Active => self
                .wysiwyg
                .active
                .as_ref()
                .map(|active| active.buffer.clone()),
            SelectionScope::TableCell { row, col } => {
                let active = self.wysiwyg.active.as_ref()?;
                let table = active.table_edit.as_ref()?;
                (table.active == CellPos { row, col }).then(|| table.buffer.clone())
            }
            SelectionScope::Document => Some(self.doc.text.clone()),
        }
    }

    pub(crate) fn apply_inline_format(
        &mut self,
        ctx: &egui::Context,
        format: editor::InlineFormat,
        target: &SelectionTarget,
    ) -> bool {
        let Some(text) = self.target_text(target) else {
            return false;
        };
        let Some(result) = editor::toggle_inline_format(&text, target.range.clone(), format) else {
            return false;
        };
        self.apply_target_text(
            ctx,
            target,
            TextEditResult {
                text: result.text,
                selection: result.selection,
            },
        )
    }

    pub(crate) fn apply_markdown_command(
        &mut self,
        ctx: &egui::Context,
        command: MarkdownCommand,
    ) -> bool {
        if let Some(format) = command.inline_format() {
            let Some(target) = self.current_edit_target(ctx) else {
                return false;
            };
            return self.apply_inline_format(ctx, format, &target);
        }

        match command {
            MarkdownCommand::Link | MarkdownCommand::Image => {
                let Some(target) = self.current_edit_target(ctx) else {
                    return false;
                };
                let Some(text) = self.target_text(&target) else {
                    return false;
                };
                let Some(result) = crate::format::wrap_link(
                    &text,
                    target.range.clone(),
                    command == MarkdownCommand::Image,
                ) else {
                    return false;
                };
                self.apply_target_text(ctx, &target, result)
            }
            MarkdownCommand::ClearFormat => {
                let Some(target) = self.current_edit_target(ctx) else {
                    return false;
                };
                let Some(text) = self.target_text(&target) else {
                    return false;
                };
                let Some(result) = crate::format::clear_inline_format(&text, target.range.clone())
                else {
                    return false;
                };
                self.apply_target_text(ctx, &target, result)
            }
            MarkdownCommand::Table => {
                let template = crate::tr!(
                    "| 列 1 | 列 2 |\n| --- | --- |\n|  |  |",
                    "| Column 1 | Column 2 |\n| --- | --- |\n|  |  |"
                );
                self.insert_markdown_block(ctx, template, true)
            }
            MarkdownCommand::Rule => self.insert_markdown_block(ctx, "---", false),
            MarkdownCommand::Footnote => self.insert_footnote(ctx),
            _ => self.apply_block_command(ctx, command),
        }
    }

    fn current_cursor_target(&self, ctx: &egui::Context) -> Option<SelectionTarget> {
        if let Some(selection) = self.wysiwyg.selection {
            let end = selection.range().end;
            return Some(SelectionTarget {
                scope: SelectionScope::Document,
                range: end..end,
            });
        }
        let active = self.wysiwyg.active.as_ref()?;
        if let Some(table) = &active.table_edit {
            let row = table.active.row;
            let col = table.active.col;
            let id = self.table_cell_editor_id(active, row, col);
            let cursor = text_cursor_byte(ctx, id, &table.buffer)
                .unwrap_or(table.buffer.len())
                .min(table.buffer.len());
            return Some(SelectionTarget {
                scope: SelectionScope::TableCell { row, col },
                range: cursor..cursor,
            });
        }
        if !matches!(
            active.kind,
            BlockKind::Paragraph | BlockKind::Heading(_) | BlockKind::List | BlockKind::Quote
        ) {
            return None;
        }
        let id = self.active_editor_id(active);
        let cursor = text_cursor_byte(ctx, id, &active.buffer)
            .unwrap_or(active.cursor_byte)
            .min(active.buffer.len());
        Some(SelectionTarget {
            scope: SelectionScope::Active,
            range: cursor..cursor,
        })
    }

    fn insert_footnote(&mut self, ctx: &egui::Context) -> bool {
        let label = next_footnote_label(&self.doc.text);
        let reference = format!("[^{label}]");
        let Some(target) = self.current_cursor_target(ctx) else {
            return false;
        };
        let Some(text) = self.target_text(&target) else {
            return false;
        };
        let at = target.range.start.min(text.len());
        let mut new_text = String::with_capacity(text.len() + reference.len());
        new_text.push_str(&text[..at]);
        new_text.push_str(&reference);
        new_text.push_str(&text[at..]);
        let cursor = at + reference.len();
        if !self.apply_target_text(
            ctx,
            &target,
            TextEditResult {
                text: new_text,
                selection: cursor..cursor,
            },
        ) {
            return false;
        }
        self.finish_wysiwyg_editors();

        let before = self.doc.text.clone();
        let prefix = if self.doc.text.is_empty() || self.doc.text.ends_with("\n\n") {
            ""
        } else if self.doc.text.ends_with('\n') {
            "\n"
        } else {
            "\n\n"
        };
        let definition = format!("[^{label}]: ");
        let definition_start = self.doc.text.len() + prefix.len();
        self.doc.text.push_str(prefix);
        self.doc.text.push_str(&definition);
        self.record_doc_snapshot(&before);
        self.mark_document_changed();
        self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);

        let index = self
            .wysiwyg
            .blocks
            .iter()
            .position(|block| {
                block.kind == BlockKind::Footnote
                    && block.range.start <= definition_start
                    && definition_start <= block.range.end
            })
            .or_else(|| {
                self.wysiwyg.blocks.iter().position(|block| {
                    block.kind == BlockKind::Footnote && block.range.start >= definition_start
                })
            });
        if let Some(index) = index {
            let cursor = self.wysiwyg.blocks[index].source.len();
            self.activate_wysiwyg_block(index, cursor);
        }
        ctx.request_repaint();
        true
    }

    fn apply_block_command(&mut self, ctx: &egui::Context, command: MarkdownCommand) -> bool {
        let Some(target) = self.current_block_target() else {
            return false;
        };
        let Some(text) = self.target_text(&target) else {
            return false;
        };
        let start = target.range.start.min(text.len());
        let end = target.range.end.min(text.len());
        if start > end {
            return false;
        }
        let transformed = crate::format::apply_block_command(&text[start..end], command);
        let mut new_text = String::with_capacity(text.len() + transformed.len());
        new_text.push_str(&text[..start]);
        new_text.push_str(&transformed);
        new_text.push_str(&text[end..]);
        let cursor = start + transformed.len();
        if target.scope == SelectionScope::Active {
            if let Some(active) = self.wysiwyg.active.as_mut() {
                active.kind = markdown_block_kind(&new_text);
                active.table_edit = None;
                active.list_drag = None;
            }
        }
        self.apply_target_text(
            ctx,
            &target,
            TextEditResult {
                text: new_text,
                selection: cursor..cursor,
            },
        )
    }

    fn apply_target_text(
        &mut self,
        ctx: &egui::Context,
        target: &SelectionTarget,
        result: TextEditResult,
    ) -> bool {
        let version = self.doc.version;
        match target.scope {
            SelectionScope::Active => {
                let Some(active) = self.wysiwyg.active.as_mut() else {
                    return false;
                };
                active.buffer = result.text;
                active.cursor_byte = result.selection.end;
                active.focus_pending = false;
                let id = egui::Id::new((
                    "stilus_wysiwyg_active_editor",
                    version,
                    active.index,
                    active.range.start,
                ));
                set_editor_selection(ctx, id, &active.buffer, &result.selection);
                ctx.memory_mut(|memory| memory.request_focus(id));
                self.sync_active_wysiwyg_block();
            }
            SelectionScope::TableCell { row, col } => {
                let mut changed = false;
                {
                    let Some(active) = self.wysiwyg.active.as_mut() else {
                        return false;
                    };
                    let Some(table) = active.table_edit.as_mut() else {
                        return false;
                    };
                    if table.active != (CellPos { row, col }) {
                        return false;
                    }
                    table.buffer = result.text;
                    let id = egui::Id::new((
                        "stilus_table_cell",
                        version,
                        active.index,
                        active.range.start,
                        row,
                        col,
                    ));
                    set_editor_selection(ctx, id, &table.buffer, &result.selection);
                    ctx.memory_mut(|memory| memory.request_focus(id));
                    table.sync_buffer();
                    table.dirty = true;
                    let markdown = table.source();
                    table.dirty = false;
                    if markdown != active.buffer {
                        active.buffer = markdown;
                        changed = true;
                    }
                }
                if changed {
                    self.sync_active_wysiwyg_block();
                }
            }
            SelectionScope::Document => {
                let before = self.doc.text.clone();
                self.doc.text = result.text;
                self.record_doc_snapshot(&before);
                self.mark_document_changed();
                self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
                let len = self.doc.text.len();
                let start = result.selection.start.min(len);
                let end = result.selection.end.min(len);
                self.wysiwyg.selection = (start < end).then_some(CrossSelection {
                    anchor: start,
                    head: end,
                });
                self.wysiwyg.selection_drag = false;
            }
        }
        ctx.request_repaint();
        true
    }

    fn insert_markdown_block(
        &mut self,
        ctx: &egui::Context,
        template: &str,
        activate_table: bool,
    ) -> bool {
        let mut insert_at = self.doc.text.len();
        if let Some(selection) = self.wysiwyg.selection {
            insert_at = selection.range().end;
        }
        if self.wysiwyg.active.is_some() {
            self.sync_active_wysiwyg_block();
            if let Some(active) = self.wysiwyg.active.as_ref() {
                insert_at = active.range.end;
            }
        }
        self.finish_wysiwyg_editors();
        let insert_at = insert_at.min(self.doc.text.len());
        let before = self.doc.text.clone();
        let prefix = if insert_at == 0 { "" } else { "\n\n" };
        let suffix = if insert_at >= self.doc.text.len() {
            ""
        } else {
            "\n\n"
        };
        let insertion = format!("{prefix}{template}{suffix}");
        let start = insert_at + prefix.len();
        self.doc.text.insert_str(insert_at, &insertion);
        self.record_doc_snapshot(&before);
        self.mark_document_changed();
        self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
        if activate_table {
            let index = self
                .wysiwyg
                .blocks
                .iter()
                .position(|block| {
                    block.kind == BlockKind::Table
                        && block.range.start <= start
                        && start <= block.range.end
                })
                .or_else(|| {
                    self.wysiwyg.blocks.iter().position(|block| {
                        block.kind == BlockKind::Table && block.range.start >= insert_at
                    })
                });
            if let Some(index) = index {
                self.activate_wysiwyg_block(index, 0);
            }
        }
        ctx.request_repaint();
        true
    }

    pub(crate) fn edit_wysiwyg_block(&mut self, target_index: usize, target_byte: usize) {
        if self.wysiwyg.active.is_none() {
            self.activate_wysiwyg_block(target_index, target_byte);
            return;
        }

        let Some(active) = self.wysiwyg.active.as_ref() else {
            return;
        };
        let active_index = active.index;
        let inserted_block =
            active.placeholder && active.buffer.chars().any(|ch| !ch.is_whitespace());
        self.finish_wysiwyg_block();
        let target_index = if inserted_block && target_index >= active_index {
            target_index + 1
        } else {
            target_index
        };
        self.activate_wysiwyg_block(target_index, target_byte);
    }

    pub(crate) fn edit_wysiwyg_block_with_menu(&mut self, target_index: usize, target_byte: usize) {
        self.edit_wysiwyg_block(target_index, target_byte);
        if self.wysiwyg.active.is_some() {
            self.wysiwyg.context_menu_pending = true;
        }
    }

    pub(crate) fn split_wysiwyg_block(&mut self, cursor_byte: usize) {
        self.sync_active_wysiwyg_block();
        self.close_active_block_session();
        let before = self.doc.text.clone();
        self.split_wysiwyg_block_inner(cursor_byte);
        self.record_doc_snapshot(&before);
        self.track_active_block_session();
    }

    pub(crate) fn start_wysiwyg_trailing_paragraph(&mut self) {
        if self.mode != ViewMode::Wysiwyg {
            return;
        }
        let before = self.doc.text.clone();

        // Close an unterminated fence, otherwise the paragraph below would be
        // swallowed into the code block.
        if let Some(active) = self.wysiwyg.active.as_mut() {
            if active.kind == BlockKind::Code && !code_fences_balanced(&active.buffer) {
                if !active.buffer.ends_with('\n') {
                    active.buffer.push('\n');
                }
                active.buffer.push_str("```");
            }
        } else if self.wysiwyg.blocks.last().is_some_and(|block| {
            block.kind == BlockKind::Code && !code_fences_balanced(&block.source)
        }) {
            if let Some(block) = self.wysiwyg.blocks.last() {
                let end = block.range.end;
                let insert = if self.doc.text[..end].ends_with('\n') {
                    "```"
                } else {
                    "\n```"
                };
                self.doc.text.insert_str(end, insert);
            }
        }

        self.finish_wysiwyg_editors();
        if !self.doc.text.is_empty() && !self.doc.text.ends_with("\n\n") {
            if self.doc.text.ends_with('\n') {
                self.doc.text.push('\n');
            } else {
                self.doc.text.push_str("\n\n");
            }
        }
        if self.doc.text != before {
            self.mark_document_changed();
            self.record_doc_snapshot(&before);
        }
        self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
        let start = self.doc.text.len();
        self.focus_editor = false;
        self.wysiwyg.selection = None;
        self.wysiwyg.selection_drag = false;
        self.wysiwyg.active = Some(ActiveBlock {
            index: self.wysiwyg.blocks.len(),
            range: start..start,
            buffer: String::new(),
            focus_pending: true,
            cursor_byte: 0,
            kind: BlockKind::Paragraph,
            placeholder: true,
            list_drag: None,
            pending_replace: None,
            table_edit: None,
        });
        self.track_active_block_session();
    }

    fn split_wysiwyg_block_inner(&mut self, cursor_byte: usize) {
        self.sync_active_wysiwyg_block();
        let Some(active) = self.wysiwyg.active.as_ref() else {
            return;
        };
        let range = active.range.clone();
        let buffer = active.buffer.clone();
        let cursor = clamp_to_char_boundary(&buffer, cursor_byte);
        if cursor == 0 {
            let insert_at = range.start;
            self.doc.text.insert_str(insert_at, "\n\n");
            self.mark_document_changed();
            self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
            let index = self
                .wysiwyg
                .blocks
                .iter()
                .filter(|block| block.range.start < insert_at)
                .count();
            self.focus_editor = false;
            self.wysiwyg.active = Some(ActiveBlock {
                index,
                range: insert_at..insert_at,
                buffer: String::new(),
                focus_pending: true,
                cursor_byte: 0,
                kind: BlockKind::Paragraph,
                placeholder: true,
                list_drag: None,
                pending_replace: None,
                table_edit: None,
            });
            return;
        }

        let left = &buffer[..cursor];
        let right = &buffer[cursor..];
        let opening_fence = active.kind == BlockKind::Paragraph
            && !left.contains('\n')
            && (left.trim_start().starts_with("```") || left.trim_start().starts_with("~~~"));
        if opening_fence && right.is_empty() {
            let insert_at = range.end;
            self.doc.text.insert(insert_at, '\n');
            let mut buffer = buffer;
            buffer.push('\n');
            self.mark_document_changed();
            self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
            let index = document::block_index_at(&self.wysiwyg.blocks, range.start).unwrap_or(0);
            self.focus_editor = false;
            self.wysiwyg.active = Some(ActiveBlock {
                index,
                range: range.start..insert_at + 1,
                buffer,
                focus_pending: true,
                cursor_byte: insert_at + 1 - range.start,
                kind: BlockKind::Code,
                placeholder: false,
                list_drag: None,
                pending_replace: None,
                table_edit: None,
            });
            return;
        }
        if right.is_empty() {
            let insert_at = range.end;
            self.doc.text.insert_str(insert_at, "\n\n");
            self.mark_document_changed();
            self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
            let placeholder_start = insert_at + 2;
            let index = document::block_index_at(&self.wysiwyg.blocks, placeholder_start)
                .map(|index| index + 1)
                .unwrap_or(0);
            self.focus_editor = false;
            self.wysiwyg.active = Some(ActiveBlock {
                index,
                range: placeholder_start..placeholder_start,
                buffer: String::new(),
                focus_pending: true,
                cursor_byte: 0,
                kind: BlockKind::Paragraph,
                placeholder: true,
                list_drag: None,
                pending_replace: None,
                table_edit: None,
            });
            return;
        }

        let replacement = format!("{left}\n\n{right}");
        self.doc.text.replace_range(range.clone(), &replacement);
        self.mark_document_changed();
        self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
        let right_start = range.start + left.len() + 2;
        if let Some(index) = self
            .wysiwyg
            .blocks
            .iter()
            .position(|block| block.range.start >= right_start)
        {
            self.activate_wysiwyg_block(index, 0);
        } else {
            let start = self.doc.text.len();
            self.focus_editor = false;
            self.wysiwyg.active = Some(ActiveBlock {
                index: self.wysiwyg.blocks.len(),
                range: start..start,
                buffer: String::new(),
                focus_pending: true,
                cursor_byte: 0,
                kind: BlockKind::Paragraph,
                placeholder: true,
                list_drag: None,
                pending_replace: None,
                table_edit: None,
            });
        }
    }

    fn handle_wysiwyg_selection_edit(&mut self, ctx: &egui::Context) -> bool {
        if self.wysiwyg_selection_range().is_none() {
            return false;
        }
        if ctx.memory(|memory| memory.focused()).is_some() {
            return false;
        }
        use egui::{Key, Modifiers};

        let backspace = ctx.input_mut(|input| {
            input.consume_key(Modifiers::NONE, Key::Backspace)
                || input.consume_key(Modifiers::NONE, Key::Delete)
        });
        if backspace {
            self.replace_wysiwyg_selection("");
            return true;
        }
        if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter)) {
            self.replace_wysiwyg_selection("");
            let cursor = self
                .wysiwyg
                .active
                .as_ref()
                .map(|active| active.cursor_byte);
            if let Some(cursor) = cursor {
                self.split_wysiwyg_block(cursor);
            }
            return true;
        }

        let mut replacement: Option<String> = None;
        let mut cut = false;
        ctx.input_mut(|input| {
            let mut kept = Vec::with_capacity(input.events.len());
            for event in input.events.drain(..) {
                match &event {
                    egui::Event::Cut => cut = true,
                    egui::Event::Text(text) | egui::Event::Paste(text)
                        if replacement.is_none() && !text.is_empty() =>
                    {
                        replacement = Some(text.clone());
                    }
                    egui::Event::Ime(egui::ImeEvent::Commit(text))
                        if replacement.is_none() && !text.is_empty() =>
                    {
                        replacement = Some(text.clone());
                    }
                    _ => kept.push(event),
                }
            }
            input.events = kept;
        });
        if cut {
            if let Some(range) = self.wysiwyg_selection_range() {
                ctx.copy_text(self.doc.text[range].to_owned());
            }
            self.replace_wysiwyg_selection("");
            return true;
        }
        if replacement.is_none()
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Space))
        {
            replacement = Some(" ".to_owned());
        }
        if let Some(text) = replacement {
            self.replace_wysiwyg_selection(&text);
            return true;
        }

        // Composition over a document selection: drop the selection so the IME
        // continues in the block at the join point.
        let preedit = ctx.input(|input| {
            input.events.iter().any(|event| {
                matches!(
                    event,
                    egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) if !text.is_empty()
                )
            })
        });
        if preedit {
            self.replace_wysiwyg_selection("");
            return true;
        }
        false
    }

    pub(crate) fn replace_wysiwyg_selection(&mut self, insert: &str) {
        let Some(range) = self.wysiwyg_selection_range() else {
            self.wysiwyg.selection = None;
            self.wysiwyg.selection_drag = false;
            return;
        };
        let before = self.doc.text.clone();
        self.doc.text.replace_range(range.clone(), insert);
        self.wysiwyg.selection = None;
        self.wysiwyg.selection_drag = false;
        self.mark_document_changed();
        self.record_doc_snapshot(&before);
        self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
        self.wysiwyg.cache = Default::default();
        self.activate_wysiwyg_at_document_offset(range.start + insert.len());
    }

    fn activate_wysiwyg_at_document_offset(&mut self, offset: usize) {
        let cursor = offset.min(self.doc.text.len());
        if self.wysiwyg.blocks.is_empty() {
            self.start_wysiwyg_block();
            return;
        }
        let index = document::block_index_at(&self.wysiwyg.blocks, cursor)
            .unwrap_or(self.wysiwyg.blocks.len() - 1);
        let block = &self.wysiwyg.blocks[index];
        let relative = cursor
            .saturating_sub(block.range.start)
            .min(block.source.len());
        self.activate_wysiwyg_block(index, relative);
    }

    pub(crate) fn merge_wysiwyg_block_previous(&mut self) {
        self.sync_active_wysiwyg_block();
        self.close_active_block_session();
        let before = self.doc.text.clone();
        self.merge_wysiwyg_block_previous_inner();
        self.record_doc_snapshot(&before);
        self.track_active_block_session();
    }

    fn merge_wysiwyg_block_previous_inner(&mut self) {
        self.sync_active_wysiwyg_block();
        let Some(active) = self.wysiwyg.active.as_ref() else {
            return;
        };
        let Some(previous_index) = active.index.checked_sub(1) else {
            return;
        };
        let Some(previous) = self.wysiwyg.blocks.get(previous_index).cloned() else {
            return;
        };

        let active_range = active.range.clone();
        let active_buffer = active.buffer.clone();
        if active_buffer.is_empty() {
            if previous.range.end > active_range.start {
                return;
            }
            let remove_range = previous.range.end..active_range.start;
            self.doc.text.replace_range(remove_range, "");
            let cursor = previous.source.len();
            self.mark_document_changed();
            self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
            self.activate_wysiwyg_block(previous_index, cursor);
            return;
        }
        if !mergeable_previous_kind(previous.kind) || !mergeable_active_kind(active.kind) {
            return;
        }

        let (merged, cursor) = match previous.kind {
            BlockKind::Code => append_into_fenced_block(&previous.source, &active_buffer),
            BlockKind::Math => append_into_math_block(&previous.source, &active_buffer),
            _ => (
                format!("{}{}", previous.source, active_buffer),
                previous.source.len(),
            ),
        };
        self.doc
            .text
            .replace_range(previous.range.start..active_range.end, &merged);
        self.mark_document_changed();
        self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
        if let Some(index) = document::block_index_at(&self.wysiwyg.blocks, previous.range.start) {
            self.activate_wysiwyg_block(index, cursor);
        }
    }

    pub(crate) fn merge_wysiwyg_block_next(&mut self) {
        self.sync_active_wysiwyg_block();
        self.close_active_block_session();
        let before = self.doc.text.clone();
        self.merge_wysiwyg_block_next_inner();
        self.record_doc_snapshot(&before);
        self.track_active_block_session();
    }

    fn merge_wysiwyg_block_next_inner(&mut self) {
        self.sync_active_wysiwyg_block();
        let Some(active) = self.wysiwyg.active.as_ref() else {
            return;
        };
        if !mergeable_active_kind(active.kind) {
            return;
        }
        let next_index = active.index + 1;
        let Some(next) = self.wysiwyg.blocks.get(next_index).cloned() else {
            return;
        };
        if !matches!(
            next.kind,
            BlockKind::Paragraph | BlockKind::List | BlockKind::Quote | BlockKind::Heading(_)
        ) {
            return;
        }
        let active_range = active.range.clone();
        let active_buffer = active.buffer.clone();
        let cursor = active_buffer.len();
        let merged = format!("{}{}", active_buffer, next.source);
        self.doc
            .text
            .replace_range(active_range.start..next.range.end, &merged);
        self.mark_document_changed();
        self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
        if let Some(index) = document::block_index_at(&self.wysiwyg.blocks, active_range.start) {
            self.activate_wysiwyg_block(index, cursor);
        }
    }

    pub(crate) fn exit_wysiwyg_list(&mut self, line_start: usize, line_end: usize) {
        self.sync_active_wysiwyg_block();
        self.close_active_block_session();
        let before = self.doc.text.clone();
        self.exit_wysiwyg_list_inner(line_start, line_end);
        self.record_doc_snapshot(&before);
        self.track_active_block_session();
    }

    fn exit_wysiwyg_list_inner(&mut self, line_start: usize, line_end: usize) {
        self.sync_active_wysiwyg_block();
        let Some(active) = self.wysiwyg.active.as_ref() else {
            return;
        };
        let range = active.range.clone();
        let buffer = active.buffer.clone();
        let line_end = line_end.min(buffer.len());
        let line_start = line_start.min(line_end);
        let before_end = if line_start > 0 && buffer.as_bytes()[line_start - 1] == b'\n' {
            line_start - 1
        } else {
            line_start
        };
        let after_start = if line_end < buffer.len() && buffer.as_bytes()[line_end] == b'\n' {
            line_end + 1
        } else {
            line_end
        };
        let before = &buffer[..before_end];
        let after = &buffer[after_start..];
        let (replacement, placeholder_offset) = match (before.is_empty(), after.is_empty()) {
            (true, true) => (String::new(), 0),
            (true, false) => (format!("\n\n{after}"), 0),
            (false, true) => (format!("{before}\n\n"), before.len() + 2),
            (false, false) => (format!("{before}\n\n\n\n{after}"), before.len() + 2),
        };

        self.doc.text.replace_range(range.clone(), &replacement);
        self.mark_document_changed();
        let mut blocks = document::parse_blocks(&self.doc.text);
        let start = range.start + placeholder_offset;
        let mut index = blocks
            .iter()
            .filter(|block| block.range.end <= start)
            .count();
        if !before.is_empty() && !after.is_empty() {
            if let Some(position) = blocks
                .iter()
                .position(|block| block.range.start <= start && start < block.range.end)
            {
                let after_start = range.start + before.len() + 4;
                blocks.remove(position);
                blocks.insert(
                    position,
                    Block {
                        kind: BlockKind::List,
                        source: after.to_owned(),
                        range: after_start..after_start + after.len(),
                    },
                );
                blocks.insert(
                    position,
                    Block {
                        kind: BlockKind::List,
                        source: before.to_owned(),
                        range: range.start..range.start + before.len(),
                    },
                );
                index = position + 1;
            }
        }
        self.wysiwyg.blocks = blocks;
        self.focus_editor = false;
        self.wysiwyg.active = Some(ActiveBlock {
            index,
            range: start..start,
            buffer: String::new(),
            focus_pending: true,
            cursor_byte: 0,
            kind: BlockKind::Paragraph,
            placeholder: true,
            list_drag: None,
            pending_replace: None,
            table_edit: None,
        });
    }

    pub(crate) fn focus_previous_wysiwyg_block(&mut self, column: Option<usize>) {
        self.move_wysiwyg_focus(true, column);
    }

    pub(crate) fn focus_next_wysiwyg_block(&mut self, column: Option<usize>) {
        self.move_wysiwyg_focus(false, column);
    }

    fn move_wysiwyg_focus(&mut self, previous: bool, column: Option<usize>) {
        self.sync_active_wysiwyg_block();
        let anchor = {
            let Some(active) = self.wysiwyg.active.as_ref() else {
                return;
            };
            if previous {
                active.range.start
            } else {
                active.range.end
            }
        };
        let current_blocks = document::parse_blocks(&self.doc.text);
        let has_neighbor = if previous {
            current_blocks.iter().any(|block| block.range.end <= anchor)
        } else {
            current_blocks
                .iter()
                .any(|block| block.range.start > anchor)
        };
        if !has_neighbor {
            let exit_code_block = !previous
                && column.is_some()
                && self
                    .wysiwyg
                    .active
                    .as_ref()
                    .is_some_and(|active| active.kind == BlockKind::Code);
            if exit_code_block {
                self.start_wysiwyg_trailing_paragraph();
            }
            return;
        }
        self.finish_wysiwyg_block();
        let target = if previous {
            self.wysiwyg
                .blocks
                .iter()
                .rposition(|block| block.range.end <= anchor)
        } else {
            self.wysiwyg
                .blocks
                .iter()
                .position(|block| block.range.start > anchor)
        };
        let Some(target) = target else {
            return;
        };
        let Some(block) = self.wysiwyg.blocks.get(target) else {
            return;
        };
        let cursor = if previous {
            column.map_or(block.source.len(), |column| {
                byte_on_line_at_column(&block.source, true, column)
            })
        } else {
            column.map_or(0, |column| {
                byte_on_line_at_column(&block.source, false, column)
            })
        };
        self.activate_wysiwyg_block(target, cursor);
    }

    pub(crate) fn replace_current(&mut self, ctx: &egui::Context) {
        self.finish_wysiwyg_editors();
        self.refresh_find(false);
        let Some(index) = self.find.active else {
            return;
        };
        let Some(range) = self.find.matches.get(index).cloned() else {
            return;
        };
        let replacement = self.find.replacement.clone();
        let removed = self.doc.text[range.clone()].to_owned();
        if self.mode == ViewMode::Edit {
            self.close_source_session();
        }
        self.record_doc_edit(range.start, removed, replacement.clone());
        self.doc.text.replace_range(range, &replacement);
        self.mark_document_changed();
        if self.mode == ViewMode::Wysiwyg {
            self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
        }
        self.find.active = Some(index);
        self.refresh_find(false);
        self.clear_editor_undo(ctx);
        self.find.focus_pending = true;
        self.scroll_to_active_match();
        self.restart_source_session();
    }

    pub(crate) fn replace_all(&mut self, ctx: &egui::Context) {
        self.finish_wysiwyg_editors();
        let count = self.find.matches.len();
        if count == 0 {
            return;
        }
        let before = self.doc.text.clone();
        let replacement = self.find.replacement.clone();
        let ranges = self.find.matches.clone();
        if self.mode == ViewMode::Edit {
            self.close_source_session();
        }
        self.doc.text = markdown::replace_ranges(&self.doc.text, &ranges, &replacement);
        self.record_doc_snapshot(&before);
        self.find.active = None;
        self.mark_document_changed();
        if self.mode == ViewMode::Wysiwyg {
            self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
        }
        self.refresh_find(true);
        self.clear_editor_undo(ctx);
        self.find.focus_pending = true;
        self.scroll_to_active_match();
        self.restart_source_session();
        self.toast_info(crate::tf!("已替换 {} 处", "Replaced {} occurrences", count));
    }

    fn clear_editor_undo(&self, ctx: &egui::Context) {
        let id = egui::Id::new(("markdown_editor", self.doc.version));
        if let Some(mut state) = egui::text_edit::TextEditState::load(ctx, id) {
            state.clear_undoer();
            state.store(ctx, id);
        }
    }

    fn jump_to_heading(&mut self, ctx: &egui::Context, byte_offset: usize) {
        let mut offset = byte_offset.min(self.doc.text.len());
        while !self.doc.text.is_char_boundary(offset) {
            offset -= 1;
        }
        let line_end = self.doc.text[offset..]
            .find('\n')
            .map_or(self.doc.text.len(), |index| offset + index);
        match self.mode {
            ViewMode::Wysiwyg => {
                self.finish_wysiwyg_editors();
                let Some(index) = document::block_index_at(&self.wysiwyg.blocks, offset) else {
                    return;
                };
                let (block_start, block_len) = {
                    let block = &self.wysiwyg.blocks[index];
                    (block.range.start, block.source.len())
                };
                let cursor = line_end.saturating_sub(block_start).min(block_len);
                self.activate_wysiwyg_block(index, cursor);
                self.wysiwyg.scroll_to = Some(offset);
            }
            ViewMode::Edit => {
                let char_index = markdown::byte_to_char_index(&self.doc.text, line_end);
                self.focus_editor = true;
                self.editor_scroll_to = Some(char_index);
                let id = egui::Id::new(("markdown_editor", self.doc.version));
                let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::one(
                        egui::text::CCursor::new(char_index),
                    )));
                state.store(ctx, id);
            }
        }
        ctx.request_repaint();
    }

    pub(crate) fn apply_keymap_change(&self, ctx: &egui::Context) {
        #[cfg(all(target_os = "macos", not(test)))]
        crate::menu::install(ctx, self.language_pref, self.theme_pref, &self.keymap);
        #[cfg(not(all(target_os = "macos", not(test))))]
        let _ = ctx;
    }

    pub(crate) fn flush_pending_input(&mut self, ctx: &egui::Context) {
        if self.pending_events.is_empty() {
            return;
        }
        let events = std::mem::take(&mut self.pending_events);
        ctx.input_mut(|input| input.events.extend(events));
        ctx.request_repaint();
    }

    pub(crate) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.settings_open || self.confirm.is_some() {
            return;
        }
        use egui::{Id, Key, KeyboardShortcut, Modifiers};

        if self.mode == ViewMode::Wysiwyg
            && self.wysiwyg.active.is_some()
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        {
            let editor_id = self.wysiwyg_editor_id();
            self.finish_wysiwyg_editors();
            if let Some(editor_id) = editor_id {
                ctx.memory_mut(|memory| memory.surrender_focus(editor_id));
            }
            return;
        }

        if self.find.open {
            if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
                self.close_find();
                return;
            }
            if ctx.memory(|memory| memory.has_focus(Id::new("stilus_find_search"))) {
                let forward = !ctx.input(|input| input.modifiers.shift);
                if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter)) {
                    self.find_step(forward);
                    return;
                }
            }
        }

        let find_focused = self.find_input_has_focus(ctx);
        if self.mode == ViewMode::Wysiwyg && self.wysiwyg.active.is_none() && !find_focused {
            if ctx.input_mut(|input| {
                input.consume_shortcut(&KeyboardShortcut::new(
                    Modifiers::COMMAND | Modifiers::SHIFT,
                    Key::Z,
                ))
            }) {
                self.redo_document();
                ctx.request_repaint();
                return;
            }
            if ctx.input_mut(|input| {
                input.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Z))
            }) {
                self.undo_document();
                ctx.request_repaint();
                return;
            }
            if self.wysiwyg.selection.is_some()
                && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
            {
                self.wysiwyg.selection = None;
                self.wysiwyg.selection_drag = false;
                return;
            }
            if let Some(range) = self.wysiwyg_selection_range() {
                let copy = ctx.input_mut(|input| {
                    let mut copy =
                        input.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::C));
                    if let Some(index) = input
                        .events
                        .iter()
                        .position(|event| matches!(event, egui::Event::Copy))
                    {
                        input.events.remove(index);
                        copy = true;
                    }
                    copy
                });
                if copy {
                    ctx.copy_text(self.doc.text[range].to_owned());
                    return;
                }
            }
            if ctx.input_mut(|input| {
                input.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::A))
            }) {
                self.wysiwyg.selection = Some(CrossSelection {
                    anchor: 0,
                    head: self.doc.text.len(),
                });
                self.wysiwyg.selection_drag = false;
                ctx.request_repaint();
                return;
            }
            if self.handle_wysiwyg_selection_edit(ctx) {
                ctx.request_repaint();
                return;
            }
        }

        if ctx.input_mut(|input| {
            input.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Comma))
        }) {
            self.actions.push(Action::ShowSettings);
            return;
        }

        for action in KeyAction::ALL {
            let Some(binding) = self.keymap.get(action) else {
                continue;
            };
            if !ctx.input_mut(|input| input.consume_shortcut(&binding.to_egui())) {
                continue;
            }
            match action {
                KeyAction::Save => self.actions.push(Action::Save),
                KeyAction::SaveAs => self.actions.push(Action::SaveAs),
                KeyAction::OpenFolder => self.actions.push(Action::OpenFolderDialog),
                KeyAction::NewFile => self.actions.push(Action::NewFile),
                KeyAction::Find => self.open_find(),
                KeyAction::Replace => self.open_replace(),
                KeyAction::ExportPdf => self.actions.push(Action::ExportPdf),
                KeyAction::ToggleSidebar => self.actions.push(Action::ToggleSidebar),
                KeyAction::ToggleMode => self.actions.push(Action::ToggleMode),
                KeyAction::Quit => self.actions.push(Action::Quit),
            }
            return;
        }

        if ctx.input_mut(|input| {
            input.consume_shortcut(&KeyboardShortcut::new(
                Modifiers::COMMAND | Modifiers::ALT,
                Key::C,
            ))
        }) {
            let markdown = self.copy_word_scope(ctx);
            self.actions.push(Action::CopyToWord(markdown));
            return;
        }
    }

    pub(crate) fn handle_close_request(&mut self, ctx: &egui::Context) {
        if self.allow_close || self.confirm.is_some() {
            return;
        }
        if !ctx.input(|input| input.viewport().close_requested()) {
            return;
        }

        let mut closing = true;
        if self.doc.dirty {
            if self.doc.path.is_some() {
                self.flush_pending_autosave();
                if self.doc.dirty {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    self.toast_error(crate::tr!(
                        "保存失败，已取消关闭窗口",
                        "Save failed; close cancelled"
                    ));
                    closing = false;
                }
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.confirm = Some(Confirm::discard(
                    PendingAction::Close,
                    crate::tr!(
                        "当前文档尚未保存，关闭窗口会丢失全部修改。",
                        "Current document has unsaved changes. Closing will discard them."
                    ),
                ));
                closing = false;
            }
        }
        if closing {
            self.prepare_update_on_exit();
        }
    }

    pub(crate) fn process_actions(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "macos")]
        self.actions.extend(crate::menu::drain_actions());
        let actions = std::mem::take(&mut self.actions);
        for action in actions {
            match action {
                Action::OpenFolderDialog => self.open_folder_dialog(),
                Action::OpenFileDialog => self.open_file_dialog(),
                Action::OpenFile(path) => self.request_open_file(path),
                Action::OpenFolderInFileManager(path) => self.open_path_externally(path, false),
                Action::RevealFileInFileManager(path) => self.open_path_externally(path, true),
                Action::OpenFileWithDefault(path) => self.open_path_externally(path, false),
                Action::CopyPath(path) => {
                    ctx.copy_text(workspace::display_path(&path));
                    self.toast_info(crate::tr!("路径已复制", "Path copied"));
                }
                Action::RenameFile(path) => {
                    let buffer = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    self.inline_rename = Some(InlineRename {
                        path,
                        buffer,
                        focus_pending: true,
                    });
                }
                Action::CommitInlineRename => self.commit_inline_rename(),
                Action::CancelInlineRename => self.inline_rename = None,
                Action::DeleteFile(path) => {
                    self.file_op = Some(FileOpDialog::Delete { path });
                }
                Action::ToggleDir(path) => {
                    if !self.expanded_dirs.remove(&path) {
                        self.expanded_dirs.insert(path);
                    }
                }
                Action::JumpToHeading(byte_offset) => self.jump_to_heading(ctx, byte_offset),
                Action::NewFile => self.new_untitled_document(false),
                Action::NewFileInWorkspace => self.create_file_in_workspace(false),
                Action::Save => self.save_now(),
                Action::SaveAs => self.save_as(),
                Action::ExportPdf => self.export_pdf(),
                Action::ExportWord => self.export_word(),
                Action::ExportZip => self.export_zip(),
                Action::CopyToWord(markdown) => self.copy_to_word(&markdown),
                Action::Markdown(command) => {
                    if !self.apply_markdown_command(ctx, command) {
                        self.toast_info(crate::tr!(
                            "请先点击段落或选择文本",
                            "Click a block or select text first"
                        ));
                    }
                }
                Action::OpenFind => self.open_find(),
                Action::FixEmphasis => self.fix_all_emphasis(),
                Action::ToggleSidebar => self.show_sidebar = !self.show_sidebar,
                Action::ToggleMode => match self.mode {
                    ViewMode::Wysiwyg => self.set_mode(ViewMode::Edit),
                    ViewMode::Edit if self.doc.text.len() as u64 > workspace::LARGE_FILE_BYTES => {
                        self.toast_info(crate::tr!(
                            "文件较大，请继续使用源码模式",
                            "File is large; keep using source mode"
                        ));
                    }
                    ViewMode::Edit => self.set_mode(ViewMode::Wysiwyg),
                },
                Action::Undo => {
                    self.restore_editor_focus(ctx);
                    self.pending_events.push(egui::Event::Key {
                        key: egui::Key::Z,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND,
                    });
                }
                Action::Redo => {
                    self.restore_editor_focus(ctx);
                    self.pending_events.push(egui::Event::Key {
                        key: egui::Key::Z,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    });
                }
                Action::Cut => {
                    self.restore_editor_focus(ctx);
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestCut);
                }
                Action::Copy => {
                    self.restore_editor_focus(ctx);
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestCopy);
                }
                Action::Paste => {
                    self.restore_editor_focus(ctx);
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                }
                Action::SetTheme(pref) => {
                    self.theme_pref = pref;
                    theme::apply(ctx, pref);
                    #[cfg(target_os = "macos")]
                    crate::menu::install(ctx, self.language_pref, pref, &self.keymap);
                }
                Action::SetLanguage(pref) => {
                    self.set_language(pref, ctx);
                }
                Action::ShowAbout => self.about_open = true,
                Action::CheckUpdates => self.check_for_updates(ctx),
                Action::ShowSettings => self.settings_open = true,
                Action::Quit => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn set_language(&mut self, pref: LanguagePref, ctx: &egui::Context) {
        self.language_pref = pref;
        let language = i18n::resolve(pref);
        i18n::set(language);
        #[cfg(target_os = "macos")]
        crate::menu::install(ctx, self.language_pref, self.theme_pref, &self.keymap);
        #[cfg(not(target_os = "macos"))]
        let _ = ctx;

        if self.doc.path.is_none() && self.doc.text.is_empty() && !self.doc.dirty {
            self.doc.title = i18n::pick("未命名", "Untitled").to_owned();
            self.last_title.clear();
        }
        self.toast_info(crate::tr!("语言已切换", "Language switched"));
    }

    pub(crate) fn fix_all_emphasis(&mut self) {
        self.finish_wysiwyg_editors();
        let before = self.doc.text.clone();
        let issues = emphasis::scan(&self.doc.text);
        if self.mode == ViewMode::Edit {
            self.close_source_session();
        }
        let fixed = emphasis::fix(&mut self.doc.text, &issues);
        if fixed == 0 {
            self.emphasis_issues = issues;
            self.emphasis_popup = None;
            self.restart_source_session();
            return;
        }
        self.record_doc_snapshot(&before);
        self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
        self.mark_document_changed();
        self.restart_source_session();
        self.toast_info(crate::tf!(
            "已修复 {} 处强调标记",
            "Fixed {} emphasis spans",
            fixed
        ));
    }

    pub(crate) fn fix_emphasis_line(
        &mut self,
        target: EmphasisTarget,
        line: Range<usize>,
    ) -> usize {
        let fixed = match target {
            EmphasisTarget::Source => {
                let issues: Vec<Issue> = self
                    .emphasis_issues
                    .iter()
                    .filter(|issue| ranges_overlap(&issue.range, &line))
                    .cloned()
                    .collect();
                let before = self.doc.text.clone();
                if self.mode == ViewMode::Edit {
                    self.close_source_session();
                }
                let fixed = emphasis::fix(&mut self.doc.text, &issues);
                if fixed > 0 {
                    self.record_doc_snapshot(&before);
                    self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
                    self.mark_document_changed();
                }
                self.restart_source_session();
                fixed
            }
            EmphasisTarget::Active => {
                let fixed = if let Some(active) = self.wysiwyg.active.as_mut() {
                    let issues: Vec<Issue> = emphasis::scan(&active.buffer)
                        .into_iter()
                        .filter(|issue| ranges_overlap(&issue.range, &line))
                        .collect();
                    let fixed = emphasis::fix(&mut active.buffer, &issues);
                    if fixed > 0 {
                        active.cursor_byte = active.cursor_byte.min(active.buffer.len());
                    }
                    fixed
                } else {
                    0
                };
                if fixed > 0 {
                    self.sync_active_wysiwyg_block();
                }
                fixed
            }
        };
        self.emphasis_popup = None;
        if fixed > 0 {
            self.toast_info(crate::tf!(
                "已修复本行 {} 处强调标记",
                "Fixed {} emphasis spans on this line",
                fixed
            ));
        }
        fixed
    }

    fn set_mode(&mut self, mode: ViewMode) {
        if self.mode == mode {
            return;
        }
        if self.mode == ViewMode::Edit {
            self.close_source_session();
        }
        if self.mode == ViewMode::Wysiwyg {
            self.finish_wysiwyg_editors();
        }
        self.emphasis_popup = None;
        self.wysiwyg.selection = None;
        self.wysiwyg.selection_drag = false;
        if self.mode == ViewMode::Wysiwyg {
            self.wysiwyg.active = None;
        }
        self.mode = mode;
        match mode {
            ViewMode::Edit => {
                self.focus_editor = true;
                self.source_session = Some(self.doc.text.clone());
            }
            ViewMode::Wysiwyg => {
                self.focus_editor = false;
                self.wysiwyg.blocks = document::parse_blocks(&self.doc.text);
                self.wysiwyg.active = None;
                self.wysiwyg.block_session = None;
                self.wysiwyg.cache = Default::default();
            }
        }
        self.editor_scroll_to = None;
        self.wysiwyg.scroll_to = None;
    }

    pub(crate) fn execute_pending(&mut self, pending: PendingAction, ctx: &egui::Context) {
        match pending {
            PendingAction::OpenFile(path) => {
                self.load_file(path);
            }
            PendingAction::NewFile => self.new_untitled_document(true),
            PendingAction::CreateFileInWorkspace => self.create_file_in_workspace(true),
            PendingAction::Close => {
                self.prepare_update_on_exit();
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            PendingAction::RestartForUpdate => {
                self.apply_update_and_restart(ctx);
            }
        }
    }

    pub(crate) fn update_title(&mut self, ctx: &egui::Context) {
        let name = self.doc.display_name();
        let marker = if self.doc.dirty { "● " } else { "" };
        let title = format!("{marker}{name}");
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
    }

    fn persisted(&self) -> PersistedState {
        PersistedState {
            theme: self.theme_pref,
            language: self.language_pref,
            show_sidebar: self.show_sidebar,
            sidebar_width: Some(self.sidebar_width),
            sidebar_tab: self.sidebar_tab,
            keybindings: self.keymap.to_persisted(),
            auto_check_updates: self.auto_check_updates,
            last_update_check: self.last_update_check,
            skipped_update: self.skipped_update.clone(),
        }
    }
}

impl eframe::App for StilusApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui::render(self, ui);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, STATE_KEY, &self.persisted());
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

fn initial_update_due(auto: bool, last: Option<u64>) -> Option<Instant> {
    if !auto {
        return None;
    }
    let elapsed = now_unix().saturating_sub(last.unwrap_or(0));
    let wait = UPDATE_CHECK_INTERVAL
        .as_secs()
        .saturating_sub(elapsed)
        .max(UPDATE_STARTUP_DELAY.as_secs());
    Some(Instant::now() + Duration::from_secs(wait))
}

fn ranges_overlap(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

fn code_fences_balanced(text: &str) -> bool {
    let fences = text
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            trimmed.starts_with("```") || trimmed.starts_with("~~~")
        })
        .count();
    fences % 2 == 0
}

fn text_cursor_byte(ctx: &egui::Context, id: egui::Id, text: &str) -> Option<usize> {
    let state = egui::text_edit::TextEditState::load(ctx, id)?;
    let range = state.cursor.char_range()?;
    Some(editor::byte_index_at_char(text, range.primary.index.0))
}

fn next_footnote_label(text: &str) -> String {
    let mut max = 0usize;
    let mut index = 0usize;
    while let Some(position) = text[index..].find("[^") {
        let start = index + position + 2;
        let rest = &text[start..];
        let Some(end) = rest.find(']') else {
            break;
        };
        if let Ok(number) = rest[..end].parse::<usize>() {
            max = max.max(number);
        }
        index = start + end + 1;
        if index >= text.len() {
            break;
        }
    }
    (max + 1).to_string()
}

fn text_selection_range(ctx: &egui::Context, id: egui::Id, text: &str) -> Option<Range<usize>> {
    let state = egui::text_edit::TextEditState::load(ctx, id)?;
    let range = state.cursor.char_range()?;
    if range.primary == range.secondary {
        return None;
    }
    let (start, end) = if range.primary.index.0 <= range.secondary.index.0 {
        (range.primary.index.0, range.secondary.index.0)
    } else {
        (range.secondary.index.0, range.primary.index.0)
    };
    Some(editor::byte_index_at_char(text, start)..editor::byte_index_at_char(text, end))
}

fn word_range_at(text: &str, byte: usize) -> Option<Range<usize>> {
    let byte = clamp_to_char_boundary(text, byte);
    let is_word = |ch: char| ch.is_alphanumeric();
    let mut start = byte;
    while start > 0 {
        let (index, ch) = text[..start].char_indices().next_back()?;
        if is_word(ch) {
            start = index;
        } else {
            break;
        }
    }
    let mut end = byte;
    for (index, ch) in text[byte..].char_indices() {
        if is_word(ch) {
            end = byte + index + ch.len_utf8();
        } else {
            break;
        }
    }
    (start < end).then_some(start..end)
}

fn set_editor_selection(ctx: &egui::Context, id: egui::Id, text: &str, range: &Range<usize>) {
    let start = editor::char_index_at_byte(text, range.start);
    let end = editor::char_index_at_byte(text, range.end);
    let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(start),
            egui::text::CCursor::new(end),
        )));
    state.store(ctx, id);
}

fn markdown_block_kind(text: &str) -> BlockKind {
    let blocks = document::parse_blocks(text);
    if blocks.len() == 1 {
        blocks[0].kind
    } else {
        BlockKind::Paragraph
    }
}

fn clamp_to_char_boundary(text: &str, byte: usize) -> usize {
    let mut byte = byte.min(text.len());
    while byte > 0 && !text.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

fn common_prefix_len(a: &str, b: &str) -> usize {
    let mut index = 0;
    let max = a.len().min(b.len());
    while index < max {
        let (Some(left), Some(right)) = (a[index..].chars().next(), b[index..].chars().next())
        else {
            break;
        };
        if left != right {
            break;
        }
        index += left.len_utf8();
    }
    index
}

fn common_suffix_len(a: &str, b: &str) -> usize {
    let mut index = 0;
    let max = a.len().min(b.len());
    while index < max {
        let (Some(left), Some(right)) = (
            a[..a.len() - index].chars().next_back(),
            b[..b.len() - index].chars().next_back(),
        ) else {
            break;
        };
        if left != right {
            break;
        }
        index += left.len_utf8();
    }
    index
}

fn byte_on_line_at_column(source: &str, last_line: bool, column: usize) -> usize {
    let (line_start, line) = if last_line {
        let start = source.rfind('\n').map(|index| index + 1).unwrap_or(0);
        (start, &source[start..])
    } else {
        let end = source.find('\n').unwrap_or(source.len());
        (0, &source[..end])
    };
    line_start
        + line
            .char_indices()
            .nth(column)
            .map(|(byte, _)| byte)
            .unwrap_or(line.len())
}

fn mergeable_active_kind(kind: BlockKind) -> bool {
    matches!(
        kind,
        BlockKind::Paragraph | BlockKind::List | BlockKind::Quote
    )
}

fn mergeable_previous_kind(kind: BlockKind) -> bool {
    matches!(
        kind,
        BlockKind::Paragraph
            | BlockKind::List
            | BlockKind::Quote
            | BlockKind::Heading(_)
            | BlockKind::Code
            | BlockKind::Math
    )
}

fn append_into_fenced_block(source: &str, text: &str) -> (String, usize) {
    let mut lines = source.split('\n');
    let first = lines.next().unwrap_or("");
    let fence_char = first.trim_start().chars().next().unwrap_or('`');
    let mut line_start = first.len() + 1;
    let content_start = line_start;
    let mut closing_start = None;
    for line in lines {
        let trimmed = line.trim_start();
        let fence_like = trimmed.chars().take_while(|ch| *ch == fence_char).count() >= 3
            && trimmed
                .chars()
                .all(|ch| ch == fence_char || ch.is_whitespace());
        if fence_like {
            closing_start = Some(line_start);
        }
        line_start += line.len() + 1;
    }
    let insert_at = match closing_start {
        Some(closing) if closing > content_start => closing - 1,
        Some(closing) => closing,
        None => source.len(),
    };
    let mut merged = String::with_capacity(source.len() + text.len() + 1);
    merged.push_str(&source[..insert_at]);
    merged.push_str(text);
    let cursor = insert_at + text.len();
    if closing_start == Some(insert_at) && !text.ends_with('\n') {
        merged.push('\n');
    }
    merged.push_str(&source[insert_at..]);
    (merged, cursor)
}

fn append_into_math_block(source: &str, text: &str) -> (String, usize) {
    if let Some(body) = source.strip_suffix("$$") {
        let cursor = body.len() + text.len();
        let mut merged = String::with_capacity(source.len() + text.len() + 1);
        merged.push_str(body);
        merged.push_str(text);
        if body.ends_with('\n') {
            merged.push('\n');
        }
        merged.push_str("$$");
        (merged, cursor)
    } else {
        let mut merged = String::with_capacity(source.len() + text.len());
        merged.push_str(source);
        merged.push_str(text);
        let cursor = merged.len();
        (merged, cursor)
    }
}

fn session_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos() as u64)
        .unwrap_or(0)
}

#[cfg(target_os = "macos")]
pub(crate) fn observe_native_open_launch() {
    macos_open::observe_launch();
}

#[cfg(target_os = "macos")]
mod macos_open {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use eframe::egui;
    use objc2::rc::Retained;
    use objc2::{define_class, msg_send, sel, AllocAnyThread};
    use objc2_foundation::{
        NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter,
        NSObject, NSObjectProtocol, NSString,
    };

    const CORE_EVENT_CLASS: u32 = 0x6165_7674; // 'aevt'
    const OPEN_DOCUMENTS_EVENT: u32 = 0x6f64_6f63; // 'odoc'
    const DIRECT_OBJECT_KEYWORD: u32 = 0x2d2d_2d2d; // '----'
    const FILE_URL_TYPE: u32 = 0x6675_726c; // 'furl'

    static OPEN_PATHS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    static CONTEXT: Mutex<Option<egui::Context>> = Mutex::new(None);

    thread_local! {
        static HANDLER: std::cell::RefCell<Option<Retained<OpenDocumentsHandler>>> =
            const { std::cell::RefCell::new(None) };
        static OBSERVER: std::cell::RefCell<Option<Retained<LaunchObserver>>> =
            const { std::cell::RefCell::new(None) };
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "StilusOpenDocumentsHandler"]
        struct OpenDocumentsHandler;

        impl OpenDocumentsHandler {
            #[unsafe(method(handleOpenDocumentsEvent:withReplyEvent:))]
            fn handle_open_documents_event(
                &self,
                event: &NSAppleEventDescriptor,
                _reply: &NSAppleEventDescriptor,
            ) {
                let mut paths = Vec::new();
                let direct = event.paramDescriptorForKeyword(DIRECT_OBJECT_KEYWORD);
                match &direct {
                    Some(descriptor) => collect_paths(descriptor, &mut paths),
                    None => collect_paths(event, &mut paths),
                }
                if paths.is_empty() {
                    return;
                }
                if let Ok(mut queue) = OPEN_PATHS.lock() {
                    queue.extend(paths);
                }
                if let Ok(context) = CONTEXT.lock() {
                    if let Some(context) = context.as_ref() {
                        context.request_repaint();
                    }
                }
            }
        }

        unsafe impl NSObjectProtocol for OpenDocumentsHandler {}
    );

    impl OpenDocumentsHandler {
        fn new() -> Retained<Self> {
            unsafe { msg_send![Self::alloc(), init] }
        }
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "StilusLaunchObserver"]
        struct LaunchObserver;

        impl LaunchObserver {
            #[unsafe(method(applicationWillFinishLaunching:))]
            fn will_finish_launching(&self, _notification: &NSNotification) {
                install();
            }

            #[unsafe(method(applicationDidFinishLaunching:))]
            fn did_finish_launching(&self, _notification: &NSNotification) {
                install();
            }
        }

        unsafe impl NSObjectProtocol for LaunchObserver {}
    );

    impl LaunchObserver {
        fn new() -> Retained<Self> {
            unsafe { msg_send![Self::alloc(), init] }
        }
    }

    pub(super) fn observe_launch() {
        OBSERVER.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_some() {
                return;
            }
            let observer = LaunchObserver::new();
            let center = NSNotificationCenter::defaultCenter();
            for (selector, name) in [
                (
                    sel!(applicationWillFinishLaunching:),
                    "NSApplicationWillFinishLaunchingNotification",
                ),
                (
                    sel!(applicationDidFinishLaunching:),
                    "NSApplicationDidFinishLaunchingNotification",
                ),
            ] {
                let name = NSString::from_str(name);
                unsafe {
                    let _: () = msg_send![
                        &*center,
                        addObserver: &*observer,
                        selector: selector,
                        name: &*name,
                        object: None::<&objc2::runtime::AnyObject>,
                    ];
                }
            }
            *slot = Some(observer);
        });
    }

    fn install() {
        HANDLER.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_none() {
                *slot = Some(OpenDocumentsHandler::new());
            }
            let handler = slot.as_ref().expect("handler");
            let manager = NSAppleEventManager::sharedAppleEventManager();
            unsafe {
                let _: () = msg_send![
                    &*manager,
                    setEventHandler: &**handler,
                    andSelector: sel!(handleOpenDocumentsEvent:withReplyEvent:),
                    forEventClass: CORE_EVENT_CLASS,
                    andEventID: OPEN_DOCUMENTS_EVENT,
                ];
            }
        });
    }

    pub(super) fn set_context(context: egui::Context) {
        if let Ok(mut slot) = CONTEXT.lock() {
            *slot = Some(context);
        }
    }

    pub(super) fn take_open_paths() -> Vec<PathBuf> {
        OPEN_PATHS
            .lock()
            .map(|mut paths| std::mem::take(&mut *paths))
            .unwrap_or_default()
    }

    fn collect_paths(descriptor: &NSAppleEventDescriptor, paths: &mut Vec<PathBuf>) {
        if let Some(path) = descriptor_path(descriptor) {
            paths.push(path);
            return;
        }
        for index in 0..descriptor.numberOfItems() {
            if let Some(item) = descriptor.descriptorAtIndex(index) {
                if let Some(path) = descriptor_path(&item) {
                    paths.push(path);
                }
            }
        }
    }

    fn descriptor_path(descriptor: &NSAppleEventDescriptor) -> Option<PathBuf> {
        let url = descriptor.fileURLValue().or_else(|| {
            descriptor
                .coerceToDescriptorType(FILE_URL_TYPE)
                .and_then(|coerced| coerced.fileURLValue())
        })?;
        url.path().map(|path| PathBuf::from(path.to_string()))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use objc2_foundation::NSURL;

        #[test]
        fn collects_file_urls_from_a_list_descriptor() {
            let list = NSAppleEventDescriptor::listDescriptor();
            let url = NSURL::fileURLWithPath(&NSString::from_str("/tmp/stilus-test.md"));
            let item = NSAppleEventDescriptor::descriptorWithFileURL(&url);
            list.insertDescriptor_atIndex(&item, list.numberOfItems());
            let mut paths = Vec::new();
            collect_paths(&list, &mut paths);
            assert_eq!(paths, vec![PathBuf::from("/tmp/stilus-test.md")]);
        }
    }
}

#[cfg(test)]
pub(crate) fn test_app(text: &str) -> StilusApp {
    StilusApp {
        doc: Document {
            path: None,
            title: "test".to_owned(),
            text: text.to_owned(),
            dirty: false,
            version: 1,
        },
        workspace: None,
        expanded_dirs: HashSet::new(),
        mode: ViewMode::Wysiwyg,
        theme_pref: ThemePref::System,
        language_pref: LanguagePref::Chinese,
        keymap: Keymap::defaults(),
        settings_open: false,
        key_capture: None,
        key_capture_error: None,
        show_sidebar: false,
        sidebar_width: 248.0,
        tree_limit: TREE_PAGE,
        sidebar_tab: SidebarTab::Files,
        actions: Vec::new(),
        pending_events: Vec::new(),
        about_open: false,
        auto_check_updates: true,
        last_update_check: None,
        skipped_update: None,
        next_update_check: None,
        update_check: None,
        update_check_manual: false,
        update_available: None,
        update_banner_open: false,
        update_dialog_open: false,
        update_network_error: None,
        update_download: None,
        update_download_rx: None,
        update_cancel: None,
        update_package: None,
        update_install_on_exit: false,
        update_exit_prepared: false,
        toast: None,
        confirm: None,
        file_op: None,
        inline_rename: None,
        find: FindState::default(),
        editor_scroll_to: None,
        emphasis_issues: Vec::new(),
        emphasis_popup: None,
        wysiwyg: WysiwygState {
            blocks: document::parse_blocks(text),
            active: None,
            block_session: None,
            cache: Default::default(),
            math_cache: Default::default(),
            drawio_cache: Default::default(),
            context_menu_pending: false,
            selection: None,
            selection_drag: false,
            scroll_to: None,
        },
        stats: markdown::stats(text),
        cursor_line: 1,
        cursor_col: 1,
        undo: UndoHistory::default(),
        source_session: None,
        autosave_at: None,
        disk_conflict: false,
        disk_stamp: DiskStamp::Missing,
        next_disk_poll: Instant::now(),
        workspace_watch: None,
        workspace_refresh_due: None,
        focus_editor: false,
        last_file: None,
        last_title: String::new(),
        allow_close: false,
        doc_version_counter: 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_with(text: &str) -> StilusApp {
        test_app(text)
    }

    fn available_update(version: &str) -> update::AvailableUpdate {
        update::AvailableUpdate {
            version: version.to_owned(),
            url: format!("https://github.com/awxiaoxian2020/stilus/releases/tag/{version}"),
            assets: Vec::new(),
        }
    }

    #[test]
    fn manual_update_check_reports_an_unreachable_network() {
        let mut app = app_with("");
        app.finish_update_check(
            update::CheckResult::Unreachable("GitHub unreachable".to_owned()),
            true,
        );
        assert_eq!(
            app.update_network_error.as_deref(),
            Some("GitHub unreachable")
        );
    }

    #[test]
    fn automatic_update_check_ignores_an_unreachable_network() {
        let mut app = app_with("");
        app.finish_update_check(
            update::CheckResult::Unreachable("GitHub unreachable".to_owned()),
            false,
        );
        assert!(app.update_network_error.is_none());
        assert!(app.toast.is_none());
        assert!(!app.update_banner_open);
    }

    #[test]
    fn downloading_requires_a_platform_package() {
        let context = egui::Context::default();
        let result = update::spawn_download(available_update("v0.0.2-alpha"), context);
        assert!(result.is_err());
    }

    #[test]
    fn manual_check_reopens_a_ready_download() {
        let context = egui::Context::default();
        let mut app = app_with("");
        app.update_available = Some(available_update("v0.0.2-alpha"));
        app.update_download = Some(UpdateDownloadState::Ready);
        app.update_package = Some(PathBuf::from("/tmp/stilus-update.zip"));
        app.check_for_updates(&context);
        assert!(app.update_dialog_open);
        assert!(!app.update_banner_open);
        assert!(app.update_check.is_none());
    }

    #[test]
    fn automatic_update_notice_uses_a_banner() {
        let mut app = app_with("");
        app.finish_update_check(
            update::CheckResult::Available(available_update("v0.0.2-alpha")),
            false,
        );
        assert!(app.update_banner_open);
        assert!(!app.update_dialog_open);
        assert_eq!(
            app.update_available
                .as_ref()
                .map(|update| update.version.as_str()),
            Some("v0.0.2-alpha")
        );
        app.dismiss_update_notice();
        assert!(app.update_available.is_none());
        assert!(!app.update_banner_open);
    }

    #[test]
    fn automatic_update_notice_skips_the_skipped_version() {
        let mut app = app_with("");
        app.skipped_update = Some("v0.0.2-alpha".to_owned());
        app.finish_update_check(
            update::CheckResult::Available(available_update("v0.0.2-alpha")),
            false,
        );
        assert!(app.update_available.is_none());
        assert!(!app.update_banner_open);
    }

    #[test]
    fn manual_update_check_prompts_even_for_a_skipped_version() {
        let mut app = app_with("");
        app.skipped_update = Some("v0.0.2-alpha".to_owned());
        app.finish_update_check(
            update::CheckResult::Available(available_update("v0.0.2-alpha")),
            true,
        );
        assert!(app.update_dialog_open);
        assert!(!app.update_banner_open);
        app.skip_available_update();
        assert!(app.update_available.is_none());
        assert!(!app.update_dialog_open);
        assert_eq!(app.skipped_update.as_deref(), Some("v0.0.2-alpha"));
    }

    #[test]
    fn fixes_all_emphasis_diagnostics() {
        let text = "这是**（重点）**内容；**加粗（注释）**后文";
        let mut app = app_with(text);
        app.emphasis_issues = emphasis::scan(&app.doc.text);
        assert_eq!(app.emphasis_issues.len(), 2);

        app.fix_all_emphasis();

        assert_eq!(
            app.doc.text,
            "这是 **（重点）** 内容；**加粗（注释）** 后文"
        );
        assert!(app.emphasis_issues.is_empty());
    }

    #[test]
    fn fixes_only_the_requested_emphasis_line() {
        let text = "这是**（重点）**内容\n**加粗（注释）**后文";
        let mut app = app_with(text);
        app.emphasis_issues = emphasis::scan(&app.doc.text);
        let line = emphasis::line_bounds(&app.doc.text, app.emphasis_issues[0].range.start);

        assert_eq!(app.fix_emphasis_line(EmphasisTarget::Source, line), 1);

        assert_eq!(app.doc.text, "这是 **（重点）** 内容\n**加粗（注释）**后文");
        assert_eq!(app.emphasis_issues.len(), 1);
    }

    #[test]
    fn cross_block_selection_range_is_ordered_and_clamped() {
        let mut app = app_with("alpha\n\nbeta");
        assert!(app.wysiwyg_selection_range().is_none());

        app.wysiwyg.selection = Some(CrossSelection { anchor: 9, head: 2 });
        assert_eq!(app.wysiwyg_selection_range(), Some(2..9));

        app.wysiwyg.selection = Some(CrossSelection { anchor: 4, head: 4 });
        assert!(app.wysiwyg_selection_range().is_none());

        app.wysiwyg.selection = Some(CrossSelection {
            anchor: 100,
            head: 3,
        });
        assert_eq!(app.wysiwyg_selection_range(), Some(3..11));
    }

    #[test]
    fn copy_shortcut_copies_the_cross_block_selection() {
        let context = egui::Context::default();
        let mut app = app_with("alpha\n\nbeta");
        app.wysiwyg.selection = Some(CrossSelection { anchor: 2, head: 9 });

        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events: vec![egui::Event::Copy],
                ..Default::default()
            },
            |_ui| {
                app.handle_shortcuts(&context);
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
        assert_eq!(copied.as_deref(), Some("pha\n\nbe"));
        assert!(app.wysiwyg.selection.is_some());
    }

    #[test]
    fn select_all_shortcut_selects_the_whole_document() {
        let context = egui::Context::default();
        let mut app = app_with("alpha\n\nbeta");

        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events: vec![egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                }],
                ..Default::default()
            },
            |_ui| {
                app.handle_shortcuts(&context);
            },
        );

        assert_eq!(
            app.wysiwyg.selection.map(|selection| selection.range()),
            Some(0..11)
        );
    }

    #[test]
    fn escape_clears_the_cross_block_selection() {
        let context = egui::Context::default();
        let mut app = app_with("alpha\n\nbeta");
        app.wysiwyg.selection = Some(CrossSelection { anchor: 2, head: 9 });

        let _ = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |_ui| {
                app.handle_shortcuts(&context);
            },
        );

        assert!(app.wysiwyg.selection.is_none());
    }

    #[test]
    fn find_stays_in_wysiwyg_and_replace_is_undoable() {
        let ctx = egui::Context::default();
        let mut app = app_with("alpha beta\n\ngamma beta");
        app.open_find();
        assert_eq!(app.mode, ViewMode::Wysiwyg);
        assert!(app.find.open);

        app.find.query = "beta".to_owned();
        app.find.replacement = "B".to_owned();
        app.refresh_find(true);
        assert_eq!(app.find.matches.len(), 2);

        app.replace_current(&ctx);
        assert_eq!(app.doc.text, "alpha B\n\ngamma beta");
        assert!(app.undo_document());
        assert_eq!(app.doc.text, "alpha beta\n\ngamma beta");
        assert!(app.redo_document());
        assert_eq!(app.doc.text, "alpha B\n\ngamma beta");
    }

    #[test]
    fn block_edits_are_recorded_in_the_document_undo_stack() {
        let mut app = app_with("alpha\n\nbeta");
        app.edit_wysiwyg_block(0, 0);
        assert!(app.wysiwyg.active.is_some());

        if let Some(active) = app.wysiwyg.active.as_mut() {
            active.buffer.push('!');
        }
        app.sync_active_wysiwyg_block();
        app.finish_wysiwyg_block();
        assert_eq!(app.doc.text, "alpha!\n\nbeta");

        assert!(app.undo_document());
        assert_eq!(app.doc.text, "alpha\n\nbeta");
        assert!(app.redo_document());
        assert_eq!(app.doc.text, "alpha!\n\nbeta");
    }

    #[test]
    fn undo_shortcut_uses_the_document_stack_in_wysiwyg() {
        let ctx = egui::Context::default();
        let mut app = app_with("alpha beta");
        app.find.open = true;
        app.find.query = "beta".to_owned();
        app.find.replacement = "B".to_owned();
        app.refresh_find(true);
        app.replace_current(&ctx);
        assert_eq!(app.doc.text, "alpha B");

        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events: vec![egui::Event::Key {
                    key: egui::Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                }],
                ..Default::default()
            },
            |_ui| {
                app.handle_shortcuts(&ctx);
            },
        );

        assert_eq!(app.doc.text, "alpha beta");
    }

    #[test]
    fn markdown_menu_applies_block_format_to_the_active_block() {
        let context = egui::Context::default();
        let mut app = app_with("hello");
        app.edit_wysiwyg_block(0, 0);

        assert!(app.apply_markdown_command(&context, MarkdownCommand::Heading(2)));
        assert_eq!(app.doc.text, "## hello");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.kind, BlockKind::Heading(2));
        assert_eq!(active.buffer, "## hello");
    }

    #[test]
    fn footnote_command_inserts_a_reference_and_definition() {
        let context = egui::Context::default();
        let mut app = app_with("hello");
        app.edit_wysiwyg_block(0, 5);
        app.wysiwyg.active.as_mut().unwrap().cursor_byte = 5;

        assert!(app.apply_markdown_command(&context, MarkdownCommand::Footnote));
        assert_eq!(
            app.doc.text,
            "hello[^1]

[^1]: "
        );
        let active = app.wysiwyg.active.as_ref().expect("definition active");
        assert_eq!(active.kind, BlockKind::Footnote);
        assert_eq!(active.cursor_byte, active.buffer.len());
    }

    #[test]
    fn markdown_menu_inserts_a_real_table_block() {
        let context = egui::Context::default();
        let mut app = app_with("hello");
        app.edit_wysiwyg_block(0, 5);

        assert!(app.apply_markdown_command(&context, MarkdownCommand::Table));
        assert!(app.doc.text.contains("| --- | --- |"));
        let active = app.wysiwyg.active.as_ref().expect("table active");
        assert_eq!(active.kind, BlockKind::Table);
        assert!(active.table_edit.is_some());
    }

    #[test]
    fn cross_selection_formatting_is_undoable() {
        let mut app = app_with("hello world");
        app.wysiwyg.selection = Some(CrossSelection {
            anchor: 6,
            head: 11,
        });

        let context = egui::Context::default();
        assert!(app.apply_markdown_command(&context, MarkdownCommand::Bold));
        assert_eq!(app.doc.text, "hello **world**");
        let selection = app.wysiwyg.selection.expect("selection");
        assert_eq!(selection.anchor, 8);
        assert_eq!(selection.head, 13);

        assert!(app.undo_document());
        assert_eq!(app.doc.text, "hello world");
    }

    #[test]
    fn source_mode_session_is_undoable_from_wysiwyg() {
        let mut app = app_with("alpha");
        app.set_mode(ViewMode::Edit);
        app.doc.text.push_str(" beta");
        app.set_mode(ViewMode::Wysiwyg);
        assert_eq!(app.doc.text, "alpha beta");

        assert!(app.undo_document());
        assert_eq!(app.doc.text, "alpha");
        assert!(app.redo_document());
        assert_eq!(app.doc.text, "alpha beta");
    }

    #[test]
    fn opening_a_file_also_opens_its_folder() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("stilus-app-folder-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(root.join("sub")).expect("create temp tree");
        std::fs::write(root.join("note-a.md"), "# A").expect("write a");
        let target = root.join("sub/note-b.md");
        std::fs::write(&target, "# B").expect("write b");

        let mut app = app_with("initial");
        app.open_startup_path(target.clone());

        let workspace = app.workspace.as_ref().expect("workspace");
        assert_eq!(
            workspace.root,
            std::fs::canonicalize(root.join("sub")).expect("canonical folder")
        );
        assert_eq!(app.doc.text, "# B");
        assert_eq!(
            app.doc.path.as_ref(),
            Some(&std::fs::canonicalize(&target).expect("canonical target"))
        );

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn invalid_utf8_is_rejected_and_control_characters_still_open() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "stilus-app-encoding-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).expect("create temp root");

        let invalid_path = root.join("invalid.md");
        std::fs::write(&invalid_path, [0x23, 0x20, 0xFF, 0xFE, 0x0A])
            .expect("write invalid fixture");
        let mut app = app_with("original");
        app.load_file(invalid_path);
        assert_eq!(app.doc.text, "original");
        assert!(app
            .toast
            .as_ref()
            .is_some_and(|toast| toast.text.contains("UTF-8")));

        let odd_path = root.join("odd.md");
        let odd_text = "# 标题\0\n\n- \u{202e}reordered\n\n组合 e\u{301} 👨‍👩‍👧‍👦";
        std::fs::write(&odd_path, odd_text).expect("write odd fixture");
        let mut app = app_with("original");
        app.load_file(odd_path);
        assert_eq!(app.doc.text, odd_text);
        assert!(!app.wysiwyg.blocks.is_empty());

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn large_files_open_in_source_mode_and_oversized_files_are_rejected() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("stilus-app-load-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&root).expect("create temp root");

        let large_path = root.join("large.md");
        let large_text = "lorem ipsum dolor sit amet\n".repeat(30_000);
        std::fs::write(&large_path, &large_text).expect("write large fixture");

        let mut app = app_with("keep");
        app.load_file(large_path);
        assert_eq!(app.mode, ViewMode::Edit);
        assert_eq!(app.doc.text, large_text);
        assert!(app
            .toast
            .as_ref()
            .is_some_and(|toast| toast.text.contains("源码模式")));

        let ctx = egui::Context::default();
        app.actions.push(Action::ToggleMode);
        app.process_actions(&ctx);
        assert_eq!(app.mode, ViewMode::Edit);
        assert!(app
            .toast
            .as_ref()
            .is_some_and(|toast| toast.text.contains("源码模式")));

        let huge_path = root.join("huge.md");
        std::fs::write(
            &huge_path,
            "a".repeat(workspace::MAX_FILE_BYTES as usize + 1),
        )
        .expect("write huge fixture");
        let mut app = app_with("keep me");
        app.load_file(huge_path);
        assert_eq!(app.doc.text, "keep me");
        assert!(app
            .toast
            .as_ref()
            .is_some_and(|toast| toast.text.contains("上限")));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn toggle_mode_switches_between_document_and_source() {
        let ctx = egui::Context::default();
        let mut app = app_with("alpha");
        assert_eq!(app.mode, ViewMode::Wysiwyg);

        app.actions.push(Action::ToggleMode);
        app.process_actions(&ctx);
        assert_eq!(app.mode, ViewMode::Edit);

        app.actions.push(Action::ToggleMode);
        app.process_actions(&ctx);
        assert_eq!(app.mode, ViewMode::Wysiwyg);
    }

    #[test]
    fn splitting_mid_paragraph_activates_the_right_half() {
        let mut app = app_with("alpha beta\n\nsecond");
        app.activate_wysiwyg_block(0, 6);
        app.split_wysiwyg_block(6);

        assert_eq!(app.doc.text, "alpha \n\nbeta\n\nsecond");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.index, 1);
        assert_eq!(active.buffer, "beta");
        assert_eq!(active.cursor_byte, 0);
        assert!(!active.placeholder);
    }

    #[test]
    fn splitting_at_the_start_inserts_an_empty_block_before() {
        let mut app = app_with("alpha\n\nbeta");
        app.activate_wysiwyg_block(1, 0);
        app.split_wysiwyg_block(0);

        assert_eq!(app.doc.text, "alpha\n\n\n\nbeta");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert!(active.placeholder);
        assert_eq!(active.index, 1);
        assert_eq!(active.range, 7..7);

        app.wysiwyg.active.as_mut().unwrap().buffer = "new".to_owned();
        app.sync_active_wysiwyg_block();
        assert_eq!(app.doc.text, "alpha\n\nnew\n\nbeta");
    }

    #[test]
    fn splitting_at_the_end_creates_an_empty_block_placeholder() {
        let mut app = app_with("alpha\n\nsecond");
        app.activate_wysiwyg_block(0, 5);
        app.split_wysiwyg_block(5);

        assert_eq!(app.doc.text, "alpha\n\n\n\nsecond");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert!(active.placeholder);
        assert_eq!(active.index, 1);
        assert_eq!(active.range, 7..7);

        app.wysiwyg.active.as_mut().unwrap().buffer = "new".to_owned();
        app.sync_active_wysiwyg_block();
        assert_eq!(app.doc.text, "alpha\n\nnew\n\nsecond");
    }

    #[test]
    fn entering_a_fence_keeps_a_live_code_block() {
        let mut app = app_with("");
        app.start_wysiwyg_block();
        app.wysiwyg.active.as_mut().unwrap().buffer = "```rust".to_owned();
        app.sync_active_wysiwyg_block();
        app.split_wysiwyg_block(7);

        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.kind, BlockKind::Code);
        assert_eq!(active.buffer, "```rust\n");
        assert_eq!(active.cursor_byte, 8);
        assert_eq!(active.range, 0..8);
        assert!(!active.placeholder);

        app.wysiwyg
            .active
            .as_mut()
            .unwrap()
            .buffer
            .push_str("fn main() {}");
        app.sync_active_wysiwyg_block();
        app.finish_wysiwyg_block();

        assert_eq!(app.doc.text, "```rust\nfn main() {}");
        assert_eq!(app.wysiwyg.blocks.len(), 1);
        assert_eq!(app.wysiwyg.blocks[0].kind, BlockKind::Code);
    }

    #[test]
    fn backspace_at_block_start_merges_with_previous_block() {
        let mut app = app_with("alpha\n\nbeta");
        app.activate_wysiwyg_block(1, 0);
        app.merge_wysiwyg_block_previous();

        assert_eq!(app.doc.text, "alphabeta");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.buffer, "alphabeta");
        assert_eq!(active.cursor_byte, 5);
    }

    #[test]
    fn backspace_in_empty_placeholder_removes_the_extra_blank_line() {
        let mut app = app_with("alpha\n\nsecond");
        app.activate_wysiwyg_block(0, 5);
        app.split_wysiwyg_block(5);
        app.merge_wysiwyg_block_previous();

        assert_eq!(app.doc.text, "alpha\n\nsecond");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.buffer, "alpha");
        assert_eq!(active.cursor_byte, 5);
    }

    #[test]
    fn backspace_from_trailing_paragraph_after_code_block_returns_up() {
        let mut app = app_with("alpha\n\n```\ncode\n```");
        app.start_wysiwyg_trailing_paragraph();
        assert_eq!(app.doc.text, "alpha\n\n```\ncode\n```\n\n");
        assert!(app
            .wysiwyg
            .active
            .as_ref()
            .is_some_and(|active| active.placeholder));

        app.merge_wysiwyg_block_previous();

        assert_eq!(app.doc.text, "alpha\n\n```\ncode\n```");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.kind, BlockKind::Code);
        assert_eq!(active.buffer, "```\ncode\n```");
        assert_eq!(active.cursor_byte, active.buffer.len());
    }

    #[test]
    fn emptying_a_code_block_restores_paragraph_editing() {
        let mut app = app_with("alpha\n\n```\ncode\n```");
        app.activate_wysiwyg_block(1, 12);
        app.wysiwyg.active.as_mut().expect("active").buffer = "code\n```".to_owned();
        app.sync_active_wysiwyg_block();

        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.kind, BlockKind::Paragraph);
    }

    #[test]
    fn emptied_code_block_backspace_returns_to_previous_block() {
        let mut app = app_with("alpha\n\n```\ncode\n```");
        app.activate_wysiwyg_block(1, 12);
        app.wysiwyg.active.as_mut().expect("active").buffer.clear();
        app.sync_active_wysiwyg_block();

        assert_eq!(app.doc.text, "alpha\n\n");
        assert_eq!(
            app.wysiwyg.active.as_ref().expect("active block").kind,
            BlockKind::Paragraph
        );

        app.merge_wysiwyg_block_previous();

        assert_eq!(app.doc.text, "alpha");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.buffer, "alpha");
        assert_eq!(active.cursor_byte, 5);
        assert!(!active.placeholder);
    }

    #[test]
    fn backspace_merges_a_paragraph_into_a_heading() {
        let mut app = app_with("## title\n\npara");
        app.activate_wysiwyg_block(1, 0);
        app.merge_wysiwyg_block_previous();

        assert_eq!(app.doc.text, "## titlepara");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.kind, BlockKind::Heading(2));
        assert_eq!(active.cursor_byte, 8);
    }

    #[test]
    fn backspace_merges_a_paragraph_into_a_code_block() {
        let mut app = app_with("```\ncode\n```\n\npara");
        app.activate_wysiwyg_block(1, 0);
        app.merge_wysiwyg_block_previous();

        assert_eq!(app.doc.text, "```\ncodepara\n```");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.kind, BlockKind::Code);
        assert_eq!(active.cursor_byte, "```\ncodepara".len());
    }

    #[test]
    fn backspace_merges_a_paragraph_into_a_math_block() {
        let mut app = app_with("$$\nx\n$$\n\npara");
        app.activate_wysiwyg_block(1, 0);
        app.merge_wysiwyg_block_previous();

        assert_eq!(app.doc.text, "$$\nx\npara\n$$");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.kind, BlockKind::Math);
        assert_eq!(active.cursor_byte, "$$\nx\npara".len());
    }

    #[test]
    fn delete_at_block_end_merges_the_next_block() {
        let mut app = app_with("alpha\n\nbeta");
        app.activate_wysiwyg_block(0, 5);
        app.merge_wysiwyg_block_next();

        assert_eq!(app.doc.text, "alphabeta");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.buffer, "alphabeta");
        assert_eq!(active.cursor_byte, 5);
    }

    #[test]
    fn exiting_a_middle_empty_list_item_splits_the_list() {
        let mut app = app_with("- one\n- \n- three");
        app.activate_wysiwyg_block(0, 8);
        app.exit_wysiwyg_list(6, 8);

        assert_eq!(app.doc.text, "- one\n\n\n\n- three");
        assert_eq!(app.wysiwyg.blocks.len(), 2);
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert!(active.placeholder);
        assert_eq!(active.index, 1);
        assert_eq!(active.range, 7..7);

        app.wysiwyg.active.as_mut().unwrap().buffer = "new".to_owned();
        app.sync_active_wysiwyg_block();
        assert_eq!(app.doc.text, "- one\n\nnew\n\n- three");
        app.finish_wysiwyg_block();
        let kinds: Vec<BlockKind> = app.wysiwyg.blocks.iter().map(|block| block.kind).collect();
        assert_eq!(
            kinds,
            vec![BlockKind::List, BlockKind::Paragraph, BlockKind::List]
        );
    }

    #[test]
    fn exiting_the_last_empty_list_item_creates_a_paragraph() {
        let mut app = app_with("- one\n- ");
        app.activate_wysiwyg_block(0, 8);
        app.exit_wysiwyg_list(6, 8);

        assert_eq!(app.doc.text, "- one\n\n");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert!(active.placeholder);
        assert_eq!(active.range, 7..7);
    }

    #[test]
    fn exiting_the_first_empty_list_item_creates_a_paragraph_before() {
        let mut app = app_with("- \n- two");
        app.activate_wysiwyg_block(0, 2);
        app.exit_wysiwyg_list(0, 2);

        assert_eq!(app.doc.text, "\n\n- two");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert!(active.placeholder);
        assert_eq!(active.range, 0..0);

        app.wysiwyg.active.as_mut().unwrap().buffer = "intro".to_owned();
        app.sync_active_wysiwyg_block();
        assert_eq!(app.doc.text, "intro\n\n- two");
    }

    #[test]
    fn exiting_the_only_empty_list_item_clears_the_block() {
        let mut app = app_with("- ");
        app.activate_wysiwyg_block(0, 2);
        app.exit_wysiwyg_list(0, 2);

        assert_eq!(app.doc.text, "");
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert!(active.placeholder);
        assert_eq!(active.range, 0..0);
    }

    #[test]
    fn clicking_after_a_new_middle_paragraph_targets_the_next_list() {
        let mut app = app_with("- one\n- \n- three");
        app.activate_wysiwyg_block(0, 8);
        app.exit_wysiwyg_list(6, 8);
        app.wysiwyg.active.as_mut().unwrap().buffer = "new".to_owned();
        app.sync_active_wysiwyg_block();

        app.edit_wysiwyg_block(1, 0);
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.buffer, "- three");
        assert_eq!(active.cursor_byte, 0);
    }

    #[test]
    fn clicking_after_typed_placeholder_content_targets_the_next_block() {
        let mut app = app_with("alpha\n\nbeta");
        app.activate_wysiwyg_block(0, 5);
        app.split_wysiwyg_block(5);
        app.wysiwyg.active.as_mut().unwrap().buffer = "new".to_owned();
        app.sync_active_wysiwyg_block();

        app.edit_wysiwyg_block(1, 0);
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.buffer, "beta");
        assert_eq!(active.cursor_byte, 0);
    }

    #[test]
    fn focus_previous_keeps_column_on_the_last_line() {
        let mut app = app_with("one\ntwo\n\nbeta");
        app.activate_wysiwyg_block(1, 2);
        app.focus_previous_wysiwyg_block(Some(2));

        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.index, 0);
        assert_eq!(active.buffer, "one\ntwo");
        assert_eq!(active.cursor_byte, 6);
    }

    #[test]
    fn focus_next_keeps_column_on_the_first_line() {
        let mut app = app_with("alpha\n\nbeta\ngamma");
        app.activate_wysiwyg_block(0, 2);
        app.focus_next_wysiwyg_block(Some(2));

        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.index, 1);
        assert_eq!(active.buffer, "beta\ngamma");
        assert_eq!(active.cursor_byte, 2);
    }

    #[test]
    fn focus_without_column_uses_block_edges() {
        let mut app = app_with("alpha\n\nbeta");
        app.activate_wysiwyg_block(1, 0);
        app.focus_previous_wysiwyg_block(None);

        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.buffer, "alpha");
        assert_eq!(active.cursor_byte, 5);

        app.focus_next_wysiwyg_block(None);
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.buffer, "beta");
        assert_eq!(active.cursor_byte, 0);
    }

    #[test]
    fn focus_at_the_document_edge_keeps_editing() {
        let mut app = app_with("alpha\n\nbeta");
        app.activate_wysiwyg_block(0, 2);
        app.focus_previous_wysiwyg_block(None);

        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.buffer, "alpha");
        assert_eq!(active.cursor_byte, 2);

        app.activate_wysiwyg_block(1, 1);
        app.focus_next_wysiwyg_block(None);
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.buffer, "beta");
        assert_eq!(active.cursor_byte, 1);
    }

    #[test]
    fn focus_next_skips_new_content_after_an_empty_block() {
        let mut app = app_with("alpha\n\nbeta");
        app.activate_wysiwyg_block(0, 5);
        app.split_wysiwyg_block(5);
        app.wysiwyg.active.as_mut().unwrap().buffer = "new".to_owned();
        app.sync_active_wysiwyg_block();

        app.focus_next_wysiwyg_block(Some(0));
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.index, 2);
        assert_eq!(active.buffer, "beta");
        assert_eq!(active.cursor_byte, 0);
    }

    #[test]
    fn focus_next_leaves_an_empty_placeholder_for_the_next_block() {
        let mut app = app_with("alpha\n\nbeta");
        app.activate_wysiwyg_block(0, 5);
        app.split_wysiwyg_block(5);
        assert!(app.wysiwyg.active.as_ref().unwrap().placeholder);

        app.focus_next_wysiwyg_block(Some(0));
        let active = app.wysiwyg.active.as_ref().expect("active block");
        assert_eq!(active.index, 1);
        assert_eq!(active.buffer, "beta");
        assert_eq!(active.cursor_byte, 0);
        assert!(!active.placeholder);
    }

    fn external_test_root(name: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "stilus-external-{name}-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).expect("create temp root");
        root
    }

    #[test]
    fn external_change_reloads_a_clean_document() {
        let root = external_test_root("reload");
        let path = root.join("note.md");
        std::fs::write(&path, "first version").expect("write fixture");

        let mut app = app_with("first version");
        app.doc.path = Some(path.clone());
        app.disk_stamp = disk_stamp(&path);

        std::fs::write(&path, "second version, changed on disk").expect("external write");
        app.next_disk_poll = std::time::Instant::now() - std::time::Duration::from_millis(1);
        let ctx = egui::Context::default();
        app.poll_disk_changes(&ctx);

        assert_eq!(app.doc.text, "second version, changed on disk");
        assert!(!app.doc.dirty);
        assert!(!app.disk_conflict);
        assert_eq!(app.disk_stamp, disk_stamp(&path));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn external_change_with_local_edits_raises_a_conflict() {
        let root = external_test_root("conflict");
        let path = root.join("note.md");
        std::fs::write(&path, "disk version").expect("write fixture");

        let mut app = app_with("disk version");
        app.doc.path = Some(path.clone());
        app.disk_stamp = disk_stamp(&path);

        app.doc.text = "local unsaved edits".to_owned();
        app.doc.dirty = true;
        std::fs::write(&path, "external rewrite").expect("external write");
        app.next_disk_poll = std::time::Instant::now() - std::time::Duration::from_millis(1);
        let ctx = egui::Context::default();
        app.poll_disk_changes(&ctx);

        assert!(app.disk_conflict);
        assert_eq!(app.doc.text, "local unsaved edits");
        assert!(app.doc.dirty);

        app.keep_local_version();
        assert!(!app.disk_conflict);
        assert_eq!(app.doc.text, "local unsaved edits");
        assert_eq!(app.disk_stamp, disk_stamp(&path));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn conflict_reload_takes_the_disk_version() {
        let root = external_test_root("conflict-reload");
        let path = root.join("note.md");
        std::fs::write(&path, "disk version").expect("write fixture");

        let mut app = app_with("disk version");
        app.doc.path = Some(path.clone());
        app.disk_stamp = disk_stamp(&path);

        app.doc.text = "local unsaved edits".to_owned();
        app.doc.dirty = true;
        std::fs::write(&path, "external rewrite").expect("external write");
        app.next_disk_poll = std::time::Instant::now() - std::time::Duration::from_millis(1);
        let ctx = egui::Context::default();
        app.poll_disk_changes(&ctx);
        assert!(app.disk_conflict);

        app.reload_from_disk();
        assert!(!app.disk_conflict);
        assert!(!app.doc.dirty);
        assert_eq!(app.doc.text, "external rewrite");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn rename_file_moves_the_open_document() {
        let root = external_test_root("rename");
        let path = root.join("old.md");
        std::fs::write(&path, "content").expect("write fixture");

        let mut app = app_with("content");
        app.doc.path = Some(path.clone());
        app.doc.title = "old".to_owned();
        app.disk_stamp = disk_stamp(&path);

        app.rename_file(path.clone(), "new name.md");

        let target = root.join("new name.md");
        assert!(!path.exists());
        assert_eq!(
            std::fs::read_to_string(&target).expect("read renamed"),
            "content"
        );
        assert_eq!(app.doc.path.as_deref(), Some(target.as_path()));
        assert_eq!(app.doc.title, "new name");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn rename_file_rejects_existing_targets() {
        let root = external_test_root("rename-exists");
        let first = root.join("a.md");
        let second = root.join("b.md");
        std::fs::write(&first, "a").expect("write a");
        std::fs::write(&second, "b").expect("write b");

        let mut app = app_with("a");
        app.doc.path = Some(first.clone());

        app.rename_file(first.clone(), "b.md");

        assert!(first.exists());
        assert_eq!(app.doc.path.as_deref(), Some(first.as_path()));
        assert!(app
            .toast
            .as_ref()
            .is_some_and(|toast| toast.text.contains("已存在")));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn inline_rename_commit_renames_and_clears_state() {
        let root = external_test_root("inline-rename");
        let path = root.join("a.md");
        std::fs::write(&path, "a").expect("write fixture");
        let mut app = app_with("a");
        app.doc.path = Some(path.clone());
        app.inline_rename = Some(InlineRename {
            path: path.clone(),
            buffer: "b.md".to_owned(),
            focus_pending: false,
        });

        app.commit_inline_rename();

        assert!(root.join("b.md").exists());
        assert!(!path.exists());
        assert!(app.inline_rename.is_none());
        assert_eq!(app.doc.path.as_deref(), Some(root.join("b.md").as_path()));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn inline_rename_keeps_editor_open_on_invalid_name() {
        let root = external_test_root("inline-rename-invalid");
        let path = root.join("a.md");
        std::fs::write(&path, "a").expect("write fixture");
        let mut app = app_with("a");
        app.inline_rename = Some(InlineRename {
            path: path.clone(),
            buffer: "bad/name.md".to_owned(),
            focus_pending: false,
        });

        app.commit_inline_rename();

        assert!(path.exists());
        assert!(app
            .inline_rename
            .as_ref()
            .is_some_and(|rename| { rename.focus_pending && rename.buffer == "bad/name.md" }));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn opening_a_file_loads_its_folder_as_workspace() {
        let root = external_test_root("open-file-folder");
        let file = root.join("note.md");
        std::fs::write(&file, "hello").expect("write fixture");
        let canonical = std::fs::canonicalize(&file).expect("canonicalize file");
        let canonical_root = canonical.parent().expect("parent").to_path_buf();

        let mut app = app_with("other");
        app.open_file_and_folder(file.clone());

        assert_eq!(app.doc.path.as_deref(), Some(canonical.as_path()));
        assert_eq!(app.doc.text, "hello");
        assert_eq!(
            app.workspace
                .as_ref()
                .map(|workspace| workspace.root.as_path()),
            Some(canonical_root.as_path())
        );

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn new_document_stays_in_memory_until_saved() {
        let root = external_test_root("untitled-memory");
        let mut app = app_with("hello");
        app.install_workspace(workspace::scan_workspace(&root).expect("scan workspace"));

        app.new_untitled_document(true);

        assert!(app.doc.path.is_none());
        assert_eq!(app.doc.title, i18n::pick("未命名", "Untitled"));
        assert!(app.doc.text.is_empty());
        assert!(!app.doc.dirty);
        assert!(app
            .wysiwyg
            .active
            .as_ref()
            .is_some_and(|active| active.placeholder));
        let files = std::fs::read_dir(&root).expect("read dir").count();
        assert_eq!(files, 0, "an untitled document must not touch the disk");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn saving_into_another_folder_switches_the_workspace() {
        let old_root = external_test_root("save-switch-old");
        let new_root = external_test_root("save-switch-new");
        let target = new_root.join("note.md");
        std::fs::write(&target, "hello").expect("write saved file");
        let canonical_target = std::fs::canonicalize(&target).expect("canonicalize target");
        let canonical_new_root = canonical_target.parent().expect("parent").to_path_buf();

        let mut app = app_with("hello");
        app.install_workspace(workspace::scan_workspace(&old_root).expect("old workspace"));
        app.doc.path = Some(canonical_target.clone());
        app.doc.title = "note".to_owned();
        app.show_saved_in_workspace(&canonical_target);

        assert_eq!(
            app.workspace
                .as_ref()
                .map(|workspace| workspace.root.as_path()),
            Some(canonical_new_root.as_path())
        );
        assert!(app
            .workspace
            .as_ref()
            .expect("workspace")
            .nodes
            .iter()
            .any(|node| node.name == "note.md"));

        std::fs::remove_dir_all(&old_root).ok();
        std::fs::remove_dir_all(&new_root).ok();
    }

    #[test]
    fn saving_inside_the_workspace_keeps_the_same_root() {
        let root = external_test_root("save-same");
        let target = root.join("note.md");
        std::fs::write(&target, "hello").expect("write saved file");
        let canonical_root = std::fs::canonicalize(&root).expect("canonicalize root");

        let mut app = app_with("hello");
        app.install_workspace(workspace::scan_workspace(&root).expect("workspace"));
        app.show_saved_in_workspace(&target);

        assert_eq!(
            app.workspace
                .as_ref()
                .map(|workspace| workspace.root.clone()),
            Some(canonical_root)
        );
        assert!(app
            .workspace
            .as_ref()
            .expect("workspace")
            .nodes
            .iter()
            .any(|node| node.name == "note.md"));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn sidebar_new_file_is_written_to_the_workspace() {
        let root = external_test_root("sidebar-new");
        let mut app = app_with("draft");
        app.install_workspace(workspace::scan_workspace(&root).expect("workspace"));

        app.create_file_in_workspace(true);

        let canonical_root = std::fs::canonicalize(&root).expect("canonicalize");
        let created = canonical_root.join(format!("{}.md", crate::tr!("未命名", "Untitled")));
        assert!(created.is_file());
        assert_eq!(std::fs::read_to_string(&created).expect("read"), "");
        assert_eq!(app.doc.path.as_deref(), Some(created.as_path()));
        assert!(!app.doc.dirty);
        assert!(app
            .workspace
            .as_ref()
            .expect("workspace")
            .nodes
            .iter()
            .any(|node| node.name == format!("{}.md", crate::tr!("未命名", "Untitled"))));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn launcher_start_opens_default_workspace_with_a_new_document() {
        let root = external_test_root("launcher-start");
        std::fs::write(root.join("note.md"), "hello").expect("write fixture");
        let canonical_root = std::fs::canonicalize(&root).expect("canonicalize");

        let mut app = app_with("seed");
        app.open_default_workspace_at(root.clone());

        assert!(app.doc.path.is_none());
        assert!(app.doc.text.is_empty());
        assert_eq!(
            app.workspace
                .as_ref()
                .map(|workspace| workspace.root.as_path()),
            Some(canonical_root.as_path())
        );
        assert_eq!(
            std::fs::read_to_string(root.join("note.md")).expect("read fixture"),
            "hello"
        );

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn delete_file_keeps_open_content_as_untitled() {
        let root = external_test_root("delete");
        let path = root.join("note.md");
        std::fs::write(&path, "content").expect("write fixture");

        let mut app = app_with("content");
        app.doc.path = Some(path.clone());
        app.doc.dirty = true;

        app.delete_file(path.clone());

        assert!(!path.exists());
        assert!(app.doc.path.is_none());
        assert_eq!(app.doc.text, "content");
        assert!(!app.doc.dirty);
        assert!(app
            .toast
            .as_ref()
            .is_some_and(|toast| toast.text.contains("未命名")));

        std::fs::remove_dir_all(&root).ok();
    }
}
