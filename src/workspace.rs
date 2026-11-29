use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const MARKDOWN_EXTENSIONS: &[&str] = &["md", "markdown", "mdown", "mkdn", "mdwn", "mkd"];
const IGNORED_DIRS: &[&str] = &["node_modules", "target", "dist", "build"];
const MAX_DEPTH: usize = 16;
pub const MAX_WORKSPACE_NODES: usize = 5_000;
pub const MAX_SCAN_ENTRIES: usize = 50_000;
pub const DEFAULT_WORKSPACE_NAME: &str = "Stilus";

#[derive(Clone, Debug)]
pub struct Workspace {
    pub root: PathBuf,
    pub name: String,
    pub nodes: Vec<FileNode>,
    pub truncated: bool,
    pub skipped_dirs: usize,
}

#[derive(Clone, Debug)]
pub struct FileNode {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub children: Vec<FileNode>,
}

#[derive(Default)]
struct ScanState {
    scanned: usize,
    kept: usize,
    skipped_dirs: usize,
    truncated: bool,
}

pub fn scan_workspace(root: &Path) -> Result<Workspace, String> {
    scan_workspace_with_limits(root, MAX_SCAN_ENTRIES, MAX_WORKSPACE_NODES)
}

fn scan_workspace_with_limits(
    root: &Path,
    max_entries: usize,
    max_nodes: usize,
) -> Result<Workspace, String> {
    let root = fs::canonicalize(root)
        .map_err(|err| crate::tf!("无法访问文件夹：{}", "Could not access folder: {}", err))?;
    if !root.is_dir() {
        return Err(crate::tr!("请选择一个文件夹", "Please choose a folder").to_owned());
    }
    fs::read_dir(&root).map_err(|err| {
        crate::tf!(
            "无法读取文件夹（{}）：{}",
            "Could not read folder ({}): {}",
            root.display(),
            err
        )
    })?;

    let mut state = ScanState::default();
    let nodes = scan_dir(&root, 0, max_entries, max_nodes, &mut state);
    let name = root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.display().to_string());
    Ok(Workspace {
        root,
        name,
        nodes,
        truncated: state.truncated,
        skipped_dirs: state.skipped_dirs,
    })
}

fn scan_dir(
    dir: &Path,
    depth: usize,
    max_entries: usize,
    max_nodes: usize,
    state: &mut ScanState,
) -> Vec<FileNode> {
    if depth > MAX_DEPTH {
        state.truncated = true;
        return Vec::new();
    }
    if state.truncated {
        return Vec::new();
    }

    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => {
            state.skipped_dirs += 1;
            return Vec::new();
        }
    };
    let mut nodes = Vec::new();

    for entry in entries.flatten() {
        if state.truncated {
            break;
        }
        state.scanned += 1;
        if state.scanned > max_entries {
            state.truncated = true;
            break;
        }

        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.')
            || IGNORED_DIRS
                .iter()
                .any(|ignored| name.eq_ignore_ascii_case(ignored))
        {
            continue;
        }

        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }

        if file_type.is_dir() {
            if state.kept >= max_nodes {
                state.truncated = true;
                break;
            }
            let children = scan_dir(&path, depth + 1, max_entries, max_nodes, state);
            if !children.is_empty() {
                if state.kept >= max_nodes {
                    state.truncated = true;
                    break;
                }
                state.kept += 1;
                nodes.push(FileNode {
                    path,
                    name,
                    is_dir: true,
                    children,
                });
            }
        } else if file_type.is_file() && is_markdown_path(&path) {
            if state.kept >= max_nodes {
                state.truncated = true;
                break;
            }
            state.kept += 1;
            nodes.push(FileNode {
                path,
                name,
                is_dir: false,
                children: Vec::new(),
            });
        }
    }

    nodes.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    nodes
}

pub fn node_count(nodes: &[FileNode]) -> usize {
    nodes
        .iter()
        .map(|node| 1 + node_count(&node.children))
        .sum()
}

pub fn is_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            MARKDOWN_EXTENSIONS
                .iter()
                .any(|candidate| ext.eq_ignore_ascii_case(candidate))
        })
}

/// Windows `fs::canonicalize` returns verbatim paths (`\\?\C:\...`) that
/// `explorer.exe` and some shell dialogs reject; strip the prefix for those.
#[cfg(target_os = "windows")]
pub fn native_path(path: &Path) -> PathBuf {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    const VERBATIM: &[u16] = &[b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
    const VERBATIM_UNC: &[u16] = &[b'U' as u16, b'N' as u16, b'C' as u16, b'\\' as u16];

    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let Some(rest) = wide.strip_prefix(VERBATIM) else {
        return path.to_path_buf();
    };
    if let Some(unc) = rest.strip_prefix(VERBATIM_UNC) {
        let mut out: Vec<u16> = vec![b'\\' as u16, b'\\' as u16];
        out.extend_from_slice(unc);
        return PathBuf::from(std::ffi::OsString::from_wide(&out));
    }
    PathBuf::from(std::ffi::OsString::from_wide(rest))
}

#[cfg(not(target_os = "windows"))]
pub fn native_path(path: &Path) -> PathBuf {
    path.to_path_buf()
}

/// Path string for display / clipboard, without the Windows verbatim prefix.
pub fn display_path(path: &Path) -> String {
    native_path(path).display().to_string()
}

pub fn open_in_file_manager(path: &Path, reveal: bool) -> Result<(), String> {
    if !path.exists() {
        return Err(crate::tr!("路径不存在", "The path does not exist").to_owned());
    }
    let path = &native_path(path);

    #[cfg(target_os = "macos")]
    {
        let mut command = std::process::Command::new("open");
        if reveal {
            command.arg("-R");
        }
        command.arg(path);
        return spawn_detached(command);
    }

    #[cfg(target_os = "windows")]
    {
        let mut command = std::process::Command::new("explorer.exe");
        if reveal {
            let mut argument = std::ffi::OsString::from("/select,");
            argument.push(path.as_os_str());
            command.arg(argument);
        } else {
            command.arg(path);
        }
        return spawn_detached(command);
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let target = if reveal {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        let mut command = std::process::Command::new("xdg-open");
        command.arg(target);
        return match spawn_detached(command) {
            Ok(()) => Ok(()),
            Err(primary) => {
                let mut fallback = std::process::Command::new("gio");
                fallback.arg("open").arg(target);
                spawn_detached(fallback).map_err(|_| primary)
            }
        };
    }

    #[allow(unreachable_code)]
    Err(crate::tr!(
        "当前系统不支持此操作",
        "This action is not supported on this system"
    )
    .to_owned())
}

fn spawn_detached(mut command: std::process::Command) -> Result<(), String> {
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = command.spawn().map_err(|err| err.to_string())?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
pub const LARGE_FILE_BYTES: u64 = 512 * 1024;
const MAX_LINE_BYTES: usize = 200_000;

pub fn read_text(path: &Path) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|err| {
        crate::tf!(
            "无法读取 {}：{}",
            "Could not read {}: {}",
            path.display(),
            err
        )
    })?;
    if !meta.is_file() {
        return Err(crate::tf!(
            "无法读取 {}：不是普通文件",
            "Could not read {}: not a regular file",
            path.display()
        ));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(too_large_message(path, meta.len()));
    }

    let bytes = fs::read(path).map_err(|err| {
        crate::tf!(
            "无法读取 {}：{}",
            "Could not read {}: {}",
            path.display(),
            err
        )
    })?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(too_large_message(path, bytes.len() as u64));
    }

    let text = String::from_utf8(bytes).map_err(|err| {
        let valid_up_to = err.utf8_error().valid_up_to();
        crate::tf!(
            "无法打开 {}：文件不是有效的 UTF-8 文本（第 {} 字节附近），请转换编码后再试",
            "Could not open {}: the file is not valid UTF-8 text (near byte {}); convert the encoding and try again",
            path.display(),
            valid_up_to
        )
    })?;

    if text.split('\n').any(|line| line.len() > MAX_LINE_BYTES) {
        return Err(crate::tf!(
            "无法打开 {}：文件包含超过 {} 字节的超长行，已拒绝载入",
            "Could not open {}: the file contains a line longer than {} bytes and was rejected",
            path.display(),
            MAX_LINE_BYTES
        ));
    }

    Ok(text)
}

fn too_large_message(path: &Path, bytes: u64) -> String {
    crate::tf!(
        "无法打开 {}：文件大小 {} MB，超过 {} MB 上限，已拒绝载入",
        "Could not open {}: file size {} MB exceeds the {} MB limit and was rejected",
        path.display(),
        format!("{:.1}", bytes as f64 / (1024.0 * 1024.0)),
        MAX_FILE_BYTES / (1024 * 1024)
    )
}

pub fn default_workspace_root() -> Result<PathBuf, String> {
    let mut last_error =
        crate::tr!("无法确定用户目录", "Could not determine the user directory").to_owned();

    if let Some(home) = home_dir() {
        if home.to_str().is_some() {
            let mut documents_dirs = vec![
                home.join("Documents"),
                home.join("OneDrive").join("Documents"),
                home.join("文档"),
            ];
            if let Some(onedrive) = std::env::var_os("OneDrive") {
                documents_dirs.push(PathBuf::from(onedrive).join("Documents"));
            }
            for documents in documents_dirs {
                if !documents.is_dir() {
                    continue;
                }
                let candidate = documents.join(DEFAULT_WORKSPACE_NAME);
                match prepare_writable_dir(&candidate) {
                    Ok(()) => return Ok(candidate),
                    Err(err) => last_error = err,
                }
            }

            for desktop in [
                home.join("Desktop"),
                home.join("OneDrive").join("Desktop"),
                home.join("桌面"),
            ] {
                if !desktop.is_dir() {
                    continue;
                }
                let candidate = desktop.join(DEFAULT_WORKSPACE_NAME);
                match prepare_writable_dir(&candidate) {
                    Ok(()) => return Ok(candidate),
                    Err(err) => last_error = err,
                }
            }

            let candidate = home.join(DEFAULT_WORKSPACE_NAME);
            match prepare_writable_dir(&candidate) {
                Ok(()) => return Ok(candidate),
                Err(err) => last_error = err,
            }
        } else {
            last_error = crate::tr!(
                "用户目录不是有效的 Unicode 路径",
                "User directory is not a valid Unicode path"
            )
            .to_owned();
        }
    }

    let candidate = std::env::temp_dir().join(DEFAULT_WORKSPACE_NAME);
    match prepare_writable_dir(&candidate) {
        Ok(()) => Ok(candidate),
        Err(err) => Err(crate::tf!(
            "无法创建默认工作区：{}；临时目录错误：{}",
            "Could not create default workspace: {}; temporary directory error: {}",
            last_error,
            err
        )),
    }
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return Some(PathBuf::from(profile));
        }
        let drive = std::env::var_os("HOMEDRIVE")?;
        let mut home = PathBuf::from(drive);
        home.push(std::env::var_os("HOMEPATH")?);
        Some(home)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

pub fn create_note(root: &Path) -> Result<PathBuf, String> {
    for index in 1..=1000 {
        let name = if index == 1 {
            format!("{}.md", crate::tr!("未命名", "Untitled"))
        } else {
            crate::tf!("未命名 {}.md", "Untitled {}.md", index)
        };
        let path = root.join(name);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(_) => return Ok(path),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(crate::tf!(
                    "无法创建默认文档：{}",
                    "Could not create default document: {}",
                    err
                ))
            }
        }
    }
    Err(crate::tr!(
        "无法创建默认文档：未命名文件过多",
        "Could not create default document: too many untitled files"
    )
    .to_owned())
}

fn prepare_writable_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|err| {
        crate::tf!(
            "无法创建 {}：{}",
            "Could not create {}: {}",
            path.display(),
            err
        )
    })?;
    fs::read_dir(path).map_err(|err| {
        crate::tf!(
            "无法读取 {}：{}",
            "Could not read {}: {}",
            path.display(),
            err
        )
    })?;

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let probe = path.join(format!(
        ".stilus-write-probe-{}-{stamp}",
        std::process::id()
    ));
    fs::write(&probe, b"ok").map_err(|err| {
        crate::tf!(
            "无法写入 {}：{}",
            "Could not write {}: {}",
            path.display(),
            err
        )
    })?;
    let _ = fs::remove_file(&probe);
    Ok(())
}

pub fn write_text_atomic(path: &Path, contents: &str) -> Result<(), String> {
    write_bytes_atomic(path, contents.as_bytes())
}

pub fn write_bytes_atomic(path: &Path, contents: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| crate::tr!("无效的文件路径", "Invalid file path").to_owned())?;
    if !parent.exists() {
        fs::create_dir_all(parent)
            .map_err(|err| crate::tf!("无法创建目录：{}", "Could not create directory: {}", err))?;
    }

    let file_name = path
        .file_name()
        .ok_or_else(|| crate::tr!("无效的文件名", "Invalid file name").to_owned())?;
    let tmp = parent.join(format!(".{}.stilus-tmp", file_name.to_string_lossy()));

    if let Err(err) = fs::write(&tmp, contents) {
        let _ = fs::remove_file(&tmp);
        return Err(crate::tf!("写入失败：{}", "Write failed: {}", err));
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(crate::tf!("保存失败：{}", "Save failed: {}", err));
    }
    Ok(())
}

pub fn ensure_markdown_extension(mut path: PathBuf) -> PathBuf {
    if !is_markdown_path(&path) {
        path.set_extension("md");
    }
    path
}

pub fn collect_dir_paths(nodes: &[FileNode], out: &mut HashSet<PathBuf>) {
    for node in nodes {
        if node.is_dir {
            out.insert(node.path.clone());
            collect_dir_paths(&node.children, out);
        }
    }
}

pub fn first_markdown_file(nodes: &[FileNode]) -> Option<PathBuf> {
    for node in nodes {
        if node.is_dir {
            if let Some(found) = first_markdown_file(&node.children) {
                return Some(found);
            }
        } else {
            return Some(node.path.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(tag: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("stilus-test-{tag}-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&root).expect("create temp root");
        root
    }

    fn write(root: &Path, relative: &str, contents: &str) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, contents).expect("write fixture");
    }

    #[test]
    fn scan_filters_and_sorts_markdown_tree() {
        let root = temp_root("scan");
        write(&root, "a.md", "# A");
        write(&root, "b.txt", "ignored");
        write(&root, "sub/c.markdown", "# C");
        write(&root, "sub/deeper/d.md", "# D");
        write(&root, ".hidden/secret.md", "hidden");
        write(&root, "node_modules/pkg/readme.md", "ignored");
        fs::create_dir_all(root.join("empty")).expect("create empty dir");

        let workspace = scan_workspace(&root).expect("scan workspace");
        assert_eq!(workspace.nodes.len(), 2);
        assert!(workspace.nodes[0].is_dir);
        assert_eq!(workspace.nodes[0].name, "sub");
        assert_eq!(workspace.nodes[1].name, "a.md");

        let sub = &workspace.nodes[0];
        assert_eq!(sub.children.len(), 2);
        assert!(sub.children[0].is_dir);
        assert_eq!(sub.children[0].name, "deeper");
        assert_eq!(sub.children[1].name, "c.markdown");
        assert_eq!(
            first_markdown_file(&workspace.nodes).expect("first file"),
            sub.children[0].children[0].path
        );

        let mut dirs = HashSet::new();
        collect_dir_paths(&workspace.nodes, &mut dirs);
        assert_eq!(dirs.len(), 2);

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn atomic_write_replaces_content() {
        let root = temp_root("write");
        let path = root.join("note.md");
        write_text_atomic(&path, "第一版").expect("initial write");
        assert_eq!(read_text(&path).expect("read"), "第一版");
        write_text_atomic(&path, "# 第二版\n\n内容").expect("overwrite");
        assert_eq!(read_text(&path).expect("read"), "# 第二版\n\n内容");
        assert!(!root.join(".note.md.stilus-tmp").exists());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn rejects_invalid_utf8_and_non_files() {
        let root = temp_root("encoding");
        let path = root.join("binary.md");
        fs::write(&path, [b'#', b' ', 0xFF, 0xFE, b'\n']).expect("write binary fixture");

        let err = read_text(&path).expect_err("binary should be rejected");
        assert!(err.contains("UTF-8"), "{err}");

        let err = read_text(&root).expect_err("directory should be rejected");
        assert!(err.contains("不是普通文件"), "{err}");

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn accepts_valid_text_with_control_and_exotic_characters() {
        let root = temp_root("control");
        let path = root.join("odd.md");
        let text = "\u{feff}# 标题\r\n\0\u{1}\u{7}双向\u{202e}控制\n组合é́ 与 👨‍👩‍👧‍👦\n";
        write(&root, "odd.md", text);

        assert_eq!(
            read_text(&path).expect("control characters are valid"),
            text
        );

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn rejects_oversized_files_and_overlong_lines() {
        let root = temp_root("limits");

        let huge = root.join("huge.md");
        fs::write(&huge, "a".repeat(MAX_FILE_BYTES as usize + 1)).expect("write huge fixture");
        let err = read_text(&huge).expect_err("oversized file should be rejected");
        assert!(err.contains("上限"), "{err}");

        let long_line = root.join("long-line.md");
        let line = "b".repeat(MAX_LINE_BYTES + 1);
        fs::write(&long_line, format!("{line}\n")).expect("write long line fixture");
        let err = read_text(&long_line).expect_err("long line should be rejected");
        assert!(err.contains("超长行"), "{err}");

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn scan_caps_partial_workspaces() {
        let root = temp_root("scan-limits");
        for index in 0..12 {
            write(&root, &format!("note-{index:02}.md"), "# note");
        }

        let by_nodes = scan_workspace_with_limits(&root, 10_000, 5).expect("scan by nodes");
        assert!(by_nodes.truncated);
        assert_eq!(node_count(&by_nodes.nodes), 5);

        let by_entries = scan_workspace_with_limits(&root, 3, 10_000).expect("scan by entries");
        assert!(by_entries.truncated);
        assert!(node_count(&by_entries.nodes) <= 3);

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn scans_chinese_paths_and_filenames() {
        let root = temp_root("中文-路径");
        write(&root, "笔记/第一章.md", "# 标题");
        write(&root, "笔记/第二章.md", "# 标题");

        let workspace = scan_workspace(&root).expect("scan chinese paths");
        assert!(!workspace.truncated);
        assert_eq!(node_count(&workspace.nodes), 3);
        assert_eq!(workspace.name, root.file_name().unwrap().to_string_lossy());

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn creates_unique_untitled_notes() {
        let root = temp_root("notes");
        let first = create_note(&root).expect("first note");
        let second = create_note(&root).expect("second note");
        assert_eq!(
            first.file_name().unwrap().to_string_lossy(),
            format!("{}.md", crate::tr!("未命名", "Untitled"))
        );
        assert_eq!(
            second.file_name().unwrap().to_string_lossy(),
            crate::tf!("未命名 {}.md", "Untitled {}.md", 2)
        );
        assert_eq!(fs::read_to_string(&first).expect("read"), "");
        assert_eq!(fs::read_to_string(&second).expect("read"), "");
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn writable_directory_check_rejects_files() {
        let root = temp_root("writable");
        write(&root, "not-a-dir", "x");
        assert!(prepare_writable_dir(&root.join("not-a-dir")).is_err());
        assert!(prepare_writable_dir(&root.join("nested/Stilus")).is_ok());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn markdown_extension_is_forced() {
        assert_eq!(
            ensure_markdown_extension(PathBuf::from("notes"))
                .extension()
                .and_then(|ext| ext.to_str()),
            Some("md")
        );
        assert_eq!(
            ensure_markdown_extension(PathBuf::from("notes.markdown"))
                .extension()
                .and_then(|ext| ext.to_str()),
            Some("markdown")
        );
        assert_eq!(
            ensure_markdown_extension(PathBuf::from("notes.txt"))
                .extension()
                .and_then(|ext| ext.to_str()),
            Some("md")
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn native_path_strips_verbatim_prefixes() {
        assert_eq!(
            native_path(Path::new(r"\\?\C:\Users\张三\notes")).to_string_lossy(),
            r"C:\Users\张三\notes"
        );
        assert_eq!(
            native_path(Path::new(r"\\?\UNC\server\share\a.md")).to_string_lossy(),
            r"\\server\share\a.md"
        );
        assert_eq!(
            native_path(Path::new(r"C:\plain")).to_string_lossy(),
            r"C:\plain"
        );
    }

    #[test]
    fn open_in_file_manager_rejects_missing_paths() {
        let path = std::env::temp_dir().join("stilus-missing-open-target.md");
        let _ = fs::remove_file(&path);
        assert!(open_in_file_manager(&path, false).is_err());
        assert!(open_in_file_manager(&path, true).is_err());
    }
}
