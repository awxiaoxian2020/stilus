use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

const RELEASES_API: &str =
    "https://api.github.com/repos/awxiaoxian2020/stilus/releases?per_page=10";
const RELEASE_URL_PREFIX: &str = "https://github.com/awxiaoxian2020/stilus/releases/";
const DOWNLOAD_URL_PREFIX: &str = "https://github.com/awxiaoxian2020/stilus/releases/download/";
const CHECKSUM_FILE: &str = "SHA256SUMS.txt";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub url: String,
}

#[derive(Clone, Debug)]
pub struct AvailableUpdate {
    pub version: String,
    pub url: String,
    pub assets: Vec<ReleaseAsset>,
}

impl AvailableUpdate {
    pub fn package(&self) -> Option<&ReleaseAsset> {
        let candidates: &[&str] = if cfg!(target_os = "macos") {
            &["-macos-universal.zip"]
        } else if cfg!(target_os = "windows") {
            &["-windows-x86_64-setup.exe", "-windows-x86_64.zip"]
        } else {
            &[".AppImage", "-linux-x86_64.tar.gz", ".deb"]
        };
        candidates.iter().find_map(|suffix| {
            self.assets
                .iter()
                .find(|asset| asset.name.ends_with(suffix))
        })
    }

    fn checksums(&self) -> Option<&ReleaseAsset> {
        self.assets.iter().find(|asset| asset.name == CHECKSUM_FILE)
    }
}

#[derive(Clone, Debug)]
pub enum CheckResult {
    UpToDate { version: String },
    Available(AvailableUpdate),
    Unreachable(String),
    Failed(String),
}

#[derive(Clone, Debug)]
pub enum DownloadEvent {
    Progress { received: u64, total: Option<u64> },
    Verifying,
    Ready,
    Unreachable(String),
    Failed(String),
    Cancelled,
}

pub struct DownloadHandle {
    pub receiver: Receiver<DownloadEvent>,
    pub cancel: Arc<AtomicBool>,
    pub package_path: PathBuf,
}

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn spawn(ctx: eframe::egui::Context) -> Receiver<CheckResult> {
    let (tx, rx) = mpsc::channel();
    let language = crate::i18n::current();
    std::thread::spawn(move || {
        crate::i18n::set(language);
        let result = check();
        let _ = tx.send(result);
        ctx.request_repaint();
    });
    rx
}

pub fn spawn_download(
    update: AvailableUpdate,
    ctx: eframe::egui::Context,
) -> Result<DownloadHandle, String> {
    let package = update.package().cloned().ok_or_else(|| {
        crate::tr!(
            "当前平台没有可用的更新包",
            "No update package is available for this platform"
        )
        .to_owned()
    })?;
    if !package.url.starts_with(DOWNLOAD_URL_PREFIX) || !valid_asset_name(&package.name) {
        return Err(crate::tr!("更新包地址无效", "The update package URL is invalid").to_owned());
    }
    let checksums = update.checksums().cloned().ok_or_else(|| {
        crate::tr!(
            "发布信息缺少校验文件，无法安全更新",
            "The release has no checksum file, so the update can't be verified"
        )
        .to_owned()
    })?;
    let directory = if auto_install_supported() {
        std::env::temp_dir().join(format!("stilus-update-{}", std::process::id()))
    } else {
        manual_download_dir()
    };
    fs::create_dir_all(&directory).map_err(|err| {
        crate::tf!(
            "无法创建下载目录：{}",
            "Could not create the download folder: {}",
            err
        )
    })?;
    let package_path = directory.join(&package.name);
    let worker_path = package_path.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let worker_ctx = ctx.clone();
    let language = crate::i18n::current();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        crate::i18n::set(language);
        let outcome = download_package(&checksums, &package, &worker_path, &worker_cancel, &tx);
        match outcome {
            Ok(()) => {
                let _ = tx.send(DownloadEvent::Ready);
            }
            Err(event) => {
                let _ = tx.send(event);
            }
        }
        worker_ctx.request_repaint();
    });
    Ok(DownloadHandle {
        receiver: rx,
        cancel,
        package_path,
    })
}

pub fn auto_install_supported() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos_bundle_path().is_some()
    }
    #[cfg(target_os = "windows")]
    {
        windows_install_dir().is_some()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        false
    }
}

pub fn install_package(package: &Path, relaunch: bool) -> Result<(), String> {
    if !auto_install_supported() {
        return Err(crate::tr!(
            "当前安装方式不支持自动更新，请手动安装下载的更新包",
            "This installation can't update itself; install the downloaded package manually"
        )
        .to_owned());
    }
    #[cfg(target_os = "macos")]
    {
        return install_package_on_macos(package, relaunch);
    }
    #[cfg(target_os = "windows")]
    {
        return install_package_on_windows(package, relaunch);
    }
    #[allow(unreachable_code)]
    Err(crate::tr!(
        "当前平台不支持自动更新",
        "Automatic updates are unavailable on this platform"
    )
    .to_owned())
}

pub fn open_package(package: &Path) -> Result<(), String> {
    open::that(package).map_err(|err| {
        crate::tf!(
            "无法打开更新包：{}",
            "Could not open the update package: {}",
            err
        )
    })
}

pub fn reveal_package(package: &Path) -> Result<(), String> {
    let folder = package.parent().unwrap_or(package);
    open::that(folder).map_err(|err| {
        crate::tf!(
            "无法打开下载目录：{}",
            "Could not open the download folder: {}",
            err
        )
    })
}

fn manual_download_dir() -> PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    if let Some(home) = home {
        let downloads = PathBuf::from(home).join("Downloads");
        if downloads.is_dir() {
            return downloads;
        }
    }
    std::env::temp_dir()
}

fn check() -> CheckResult {
    let response = ureq::get(RELEASES_API)
        .set("User-Agent", &format!("Stilus/{}", version()))
        .set("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(10))
        .call();
    let json = match response {
        Ok(response) => response.into_json::<serde_json::Value>(),
        Err(ureq::Error::Status(code, _)) => {
            return CheckResult::Failed(crate::tf!(
                "GitHub 返回错误（HTTP {}）",
                "GitHub returned an error (HTTP {})",
                code
            ));
        }
        Err(err) => {
            eprintln!("update check failed: {err}");
            return CheckResult::Unreachable(crate::tr!(
                "当前网络无法访问 GitHub，无法检查更新。请检查网络或代理设置后重试。",
                "GitHub is unreachable on this network, so updates can't be checked. Check your connection or proxy and try again."
            ).to_owned());
        }
    };
    let Ok(json) = json else {
        return CheckResult::Failed(
            crate::tr!("更新信息格式无法解析", "Could not parse update information").to_owned(),
        );
    };
    parse_latest(&json, version())
}

fn parse_latest(json: &serde_json::Value, current: &str) -> CheckResult {
    let Some(releases) = json.as_array() else {
        return CheckResult::Failed(
            crate::tr!("更新信息格式无法解析", "Could not parse update information").to_owned(),
        );
    };
    let mut latest: Option<(semver::Version, String, String, Vec<ReleaseAsset>)> = None;
    for release in releases {
        if release
            .get("draft")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let Some(tag) = release.get("tag_name").and_then(|value| value.as_str()) else {
            continue;
        };
        let Some(url) = release.get("html_url").and_then(|value| value.as_str()) else {
            continue;
        };
        if !url.starts_with(RELEASE_URL_PREFIX) {
            continue;
        }
        let Ok(parsed) = semver::Version::parse(&normalize_version(tag)) else {
            continue;
        };
        if latest
            .as_ref()
            .is_some_and(|(best, _, _, _)| parsed <= *best)
        {
            continue;
        }
        let assets = release
            .get("assets")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|asset| {
                let name = asset.get("name")?.as_str()?;
                let url = asset.get("browser_download_url")?.as_str()?;
                if !url.starts_with(DOWNLOAD_URL_PREFIX) || !valid_asset_name(name) {
                    return None;
                }
                Some(ReleaseAsset {
                    name: name.to_owned(),
                    url: url.to_owned(),
                })
            })
            .collect();
        latest = Some((parsed, tag.to_owned(), url.to_owned(), assets));
    }
    let Some((latest_version, tag, url, assets)) = latest else {
        return CheckResult::Failed(
            crate::tr!("还没有可用的发布版本", "No releases are available yet").to_owned(),
        );
    };
    let newer = match semver::Version::parse(&normalize_version(current)) {
        Ok(current_version) => latest_version > current_version,
        Err(_) => normalize_version(&tag) != normalize_version(current),
    };
    if newer {
        let update = AvailableUpdate {
            version: tag,
            url,
            assets,
        };
        if update.package().is_none() {
            return CheckResult::Failed(
                crate::tr!(
                    "当前平台没有可用的更新包",
                    "No update package is available for this platform"
                )
                .to_owned(),
            );
        }
        if update.checksums().is_none() {
            return CheckResult::Failed(
                crate::tr!(
                    "发布信息缺少校验文件，无法安全更新",
                    "The release has no checksum file, so the update can't be verified"
                )
                .to_owned(),
            );
        }
        CheckResult::Available(update)
    } else {
        CheckResult::UpToDate { version: tag }
    }
}

fn download_package(
    checksums: &ReleaseAsset,
    package: &ReleaseAsset,
    path: &Path,
    cancel: &AtomicBool,
    events: &mpsc::Sender<DownloadEvent>,
) -> Result<(), DownloadEvent> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .build();
    let checksum_text = fetch_text(&agent, checksums)?;
    let expected = sha256_for(&checksum_text, &package.name).ok_or_else(|| {
        DownloadEvent::Failed(
            crate::tr!(
                "校验文件中没有该更新包的记录",
                "The checksum file has no entry for this update package"
            )
            .to_owned(),
        )
    })?;

    if cancel.load(Ordering::Relaxed) {
        return Err(DownloadEvent::Cancelled);
    }

    let response = agent
        .get(&package.url)
        .set("User-Agent", &format!("Stilus/{}", version()))
        .call()
        .map_err(|err| match err {
            ureq::Error::Status(code, _) => DownloadEvent::Failed(crate::tf!(
                "下载更新包失败（HTTP {}）",
                "Could not download the update package (HTTP {})",
                code
            )),
            _ => DownloadEvent::Unreachable(crate::tr!(
                "当前网络无法连接 GitHub 下载服务器，请检查网络或代理设置后重试。",
                "Can't reach the GitHub download server on this network. Check your connection or proxy and try again."
            ).to_owned()),
        })?;
    let total = response
        .header("Content-Length")
        .and_then(|value| value.parse::<u64>().ok());
    let mut reader = response.into_reader();
    let file = File::create(path).map_err(|err| {
        DownloadEvent::Failed(crate::tf!(
            "无法创建更新包文件：{}",
            "Could not create the update file: {}",
            err
        ))
    })?;
    let mut writer = BufWriter::new(file);
    let mut hasher = Sha256::new();
    let mut received = 0u64;
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    let mut buffer = [0u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(writer);
            let _ = fs::remove_file(path);
            return Err(DownloadEvent::Cancelled);
        }
        let read = match reader.read(&mut buffer) {
            Ok(read) => read,
            Err(err) => {
                drop(writer);
                let _ = fs::remove_file(path);
                return Err(DownloadEvent::Unreachable(crate::tf!(
                    "更新包下载中断：{}。请检查网络或代理设置后重试。",
                    "The update download was interrupted: {}. Check your connection or proxy and try again.",
                    err
                )));
            }
        };
        if read == 0 {
            break;
        }
        if let Err(err) = writer.write_all(&buffer[..read]) {
            drop(writer);
            let _ = fs::remove_file(path);
            return Err(DownloadEvent::Failed(crate::tf!(
                "写入更新包失败：{}",
                "Could not write the update package: {}",
                err
            )));
        }
        hasher.update(&buffer[..read]);
        received += read as u64;
        if last_emit.elapsed() >= Duration::from_millis(150) {
            let _ = events.send(DownloadEvent::Progress { received, total });
            last_emit = Instant::now();
        }
    }
    if let Err(err) = writer.flush() {
        drop(writer);
        let _ = fs::remove_file(path);
        return Err(DownloadEvent::Failed(crate::tf!(
            "写入更新包失败：{}",
            "Could not write the update package: {}",
            err
        )));
    }
    drop(writer);
    let _ = events.send(DownloadEvent::Progress { received, total });
    let _ = events.send(DownloadEvent::Verifying);

    if cancel.load(Ordering::Relaxed) {
        let _ = fs::remove_file(path);
        return Err(DownloadEvent::Cancelled);
    }
    let actual = hex_digest(&hasher.finalize());
    if !actual.eq_ignore_ascii_case(&expected) {
        let _ = fs::remove_file(path);
        return Err(DownloadEvent::Failed(
            crate::tr!(
                "更新包校验失败，下载内容已丢弃",
                "The update package failed verification and was discarded"
            )
            .to_owned(),
        ));
    }
    #[cfg(unix)]
    if package.name.ends_with(".AppImage") {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = fs::metadata(path) {
            let mut permissions = metadata.permissions();
            permissions.set_mode(permissions.mode() | 0o111);
            let _ = fs::set_permissions(path, permissions);
        }
    }
    Ok(())
}

fn fetch_text(agent: &ureq::Agent, asset: &ReleaseAsset) -> Result<String, DownloadEvent> {
    if !asset.url.starts_with(DOWNLOAD_URL_PREFIX) {
        return Err(DownloadEvent::Failed(
            crate::tr!("更新下载地址无效", "The update download URL is invalid").to_owned(),
        ));
    }
    let response = agent
        .get(&asset.url)
        .set("User-Agent", &format!("Stilus/{}", version()))
        .call()
        .map_err(|err| match err {
            ureq::Error::Status(code, _) => DownloadEvent::Failed(crate::tf!(
                "下载校验文件失败（HTTP {}）",
                "Could not download the checksum file (HTTP {})",
                code
            )),
            _ => DownloadEvent::Unreachable(crate::tr!(
                "当前网络无法连接 GitHub 下载服务器，请检查网络或代理设置后重试。",
                "Can't reach the GitHub download server on this network. Check your connection or proxy and try again."
            ).to_owned()),
        })?;
    response.into_string().map_err(|err| {
        DownloadEvent::Unreachable(crate::tf!(
            "读取校验文件失败：{}",
            "Could not read the checksum file: {}",
            err
        ))
    })
}

fn sha256_for(checksums: &str, name: &str) -> Option<String> {
    for line in checksums.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(file) = parts.next() else {
            continue;
        };
        if file.trim_start_matches('*') == name {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn valid_asset_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains('/') && !name.contains('\\')
}

fn hex_digest(digest: &[u8]) -> String {
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

#[cfg(target_os = "macos")]
fn macos_bundle_path() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    executable
        .ancestors()
        .find(|path| path.extension().is_some_and(|extension| extension == "app"))
        .map(Path::to_path_buf)
}

#[cfg(target_os = "macos")]
fn install_package_on_macos(package: &Path, relaunch: bool) -> Result<(), String> {
    if package
        .extension()
        .and_then(|extension| extension.to_str())
        .is_none_or(|extension| !extension.eq_ignore_ascii_case("zip"))
    {
        return Err(crate::tr!(
            "下载的更新包不是 macOS 应用压缩包",
            "The downloaded package isn't a macOS app archive"
        )
        .to_owned());
    }
    let target = macos_bundle_path().ok_or_else(|| {
        crate::tr!(
            "当前运行的不是 macOS 应用包，无法自动更新",
            "Stilus isn't running from a macOS app bundle, so it can't update itself"
        )
        .to_owned()
    })?;
    if target.to_string_lossy().contains("/AppTranslocation/") {
        return Err(crate::tr!(
            "Stilus 正从临时位置运行，请先将其移动到“应用程序”文件夹再更新",
            "Stilus is running from a temporary location. Move it to Applications before updating"
        )
        .to_owned());
    }
    let work = package
        .parent()
        .ok_or_else(|| {
            crate::tr!("更新包路径无效", "The update package path is invalid").to_owned()
        })?
        .join("extract");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|err| {
        crate::tf!(
            "无法创建临时目录：{}",
            "Could not create a temporary folder: {}",
            err
        )
    })?;
    let status = std::process::Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(package)
        .arg(&work)
        .status()
        .map_err(|err| {
            crate::tf!(
                "无法解压更新包：{}",
                "Could not extract the update package: {}",
                err
            )
        })?;
    if !status.success() {
        return Err(
            crate::tr!("解压更新包失败", "Could not extract the update package").to_owned(),
        );
    }
    let app = fs::read_dir(&work)
        .map_err(|err| {
            crate::tf!(
                "无法读取更新内容：{}",
                "Could not read the update contents: {}",
                err
            )
        })?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|extension| extension == "app"))
        .ok_or_else(|| {
            crate::tr!("更新包中没有应用", "The update package has no app bundle").to_owned()
        })?;
    let status = std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(&app)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|err| {
            crate::tf!(
                "无法校验应用签名：{}",
                "Could not verify the app signature: {}",
                err
            )
        })?;
    if !status.success() {
        return Err(crate::tr!(
            "更新包签名校验失败，已取消安装",
            "The update package signature is invalid; installation was cancelled"
        )
        .to_owned());
    }
    let cleanup = package.parent().unwrap_or(&work).to_path_buf();
    let script = work.join("install.sh");
    fs::write(&script, MACOS_INSTALL_SCRIPT).map_err(|err| {
        crate::tf!(
            "无法写入更新脚本：{}",
            "Could not write the update helper: {}",
            err
        )
    })?;
    std::process::Command::new("/bin/sh")
        .arg(&script)
        .env("STILUS_PID", std::process::id().to_string())
        .env("STILUS_TARGET", &target)
        .env("STILUS_SOURCE", &app)
        .env("STILUS_WORK", &work)
        .env("STILUS_CLEANUP", &cleanup)
        .env("STILUS_RELAUNCH", if relaunch { "1" } else { "0" })
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|err| {
            crate::tf!(
                "无法启动更新脚本：{}",
                "Could not start the update helper: {}",
                err
            )
        })?;
    Ok(())
}

#[cfg(target_os = "macos")]
const MACOS_INSTALL_SCRIPT: &str = r#"#!/bin/sh
set -u

target=$STILUS_TARGET
source=$STILUS_SOURCE
work=$STILUS_WORK
cleanup=$STILUS_CLEANUP
relaunch=$STILUS_RELAUNCH

while kill -0 "$STILUS_PID" 2>/dev/null; do
  sleep 0.2
done

parent=$(dirname "$target")
staging="$parent/.stilus-update.$$"
backup="$parent/.stilus-backup.$$"

fail() {
  rm -rf "$staging"
  if [ "$relaunch" = "1" ]; then
    /usr/bin/osascript -e 'display dialog "Stilus 更新安装失败，请重新下载更新包。" buttons {"好"} default button 1 with title "Stilus"' >/dev/null 2>&1 || true
    /usr/bin/open "$target" >/dev/null 2>&1 || true
  fi
  exit 1
}

rm -rf "$staging" "$backup"
/usr/bin/ditto "$source" "$staging" || fail
mv "$target" "$backup" || fail
if ! mv "$staging" "$target"; then
  mv "$backup" "$target"
  fail
fi

rm -rf "$backup"
/usr/bin/xattr -dr com.apple.quarantine "$target" >/dev/null 2>&1 || true
if [ "$relaunch" = "1" ]; then
  /usr/bin/open "$target" >/dev/null 2>&1 || true
fi
rm -rf "$cleanup" "$work"
exit 0
"#;

#[cfg(target_os = "windows")]
fn windows_install_dir() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let directory = executable.parent()?.to_path_buf();
    directory
        .join("Uninstall.exe")
        .is_file()
        .then_some(directory)
}

#[cfg(target_os = "windows")]
fn install_package_on_windows(package: &Path, relaunch: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    if package
        .extension()
        .and_then(|extension| extension.to_str())
        .is_none_or(|extension| !extension.eq_ignore_ascii_case("exe"))
    {
        return Err(crate::tr!(
            "下载的更新包不是 Windows 安装程序",
            "The downloaded package isn't a Windows installer"
        )
        .to_owned());
    }
    let directory = windows_install_dir().ok_or_else(|| {
        crate::tr!(
            "当前不是安装版，无法自动安装更新",
            "This copy isn't installed, so it can't install updates automatically"
        )
        .to_owned()
    })?;
    let executable = directory.join("stilus.exe");
    let script = package
        .parent()
        .ok_or_else(|| {
            crate::tr!("更新包路径无效", "The update package path is invalid").to_owned()
        })?
        .join("install.ps1");
    let content = windows_update_script(package, &executable, std::process::id(), relaunch);
    fs::write(&script, content).map_err(|err| {
        crate::tf!(
            "无法写入更新脚本：{}",
            "Could not write the update helper: {}",
            err
        )
    })?;
    std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(&script)
        .creation_flags(0x08000000)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|err| {
            crate::tf!(
                "无法启动更新脚本：{}",
                "Could not start the update helper: {}",
                err
            )
        })?;
    Ok(())
}

#[cfg(any(target_os = "windows", test))]
fn windows_update_script(package: &Path, executable: &Path, pid: u32, relaunch: bool) -> String {
    let setup = powershell_quote(package);
    let executable = powershell_quote(executable);
    let relaunch = if relaunch { "$true" } else { "$false" };
    format!(
        r#"$ErrorActionPreference = 'SilentlyContinue'
while (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ Start-Sleep -Milliseconds 200 }}
$setup = {setup}
$exe = {executable}
$process = Start-Process -FilePath $setup -ArgumentList '/S' -Wait -PassThru
if ({relaunch}) {{ Start-Process -FilePath $exe | Out-Null }}
if ($process.ExitCode -eq 0) {{ Remove-Item -LiteralPath $setup -Force }}
Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force
"#
    )
}

#[cfg(any(target_os = "windows", test))]
fn powershell_quote(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "''"))
}

fn normalize_version(value: &str) -> String {
    value
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, draft: bool) -> serde_json::Value {
        let asset_url = format!("{DOWNLOAD_URL_PREFIX}{tag}/");
        serde_json::json!({
            "tag_name": tag,
            "html_url": format!("{RELEASE_URL_PREFIX}tag/{tag}"),
            "draft": draft,
            "assets": [
                { "name": format!("stilus-{tag}-macos-universal.zip"), "browser_download_url": format!("{asset_url}stilus-{tag}-macos-universal.zip") },
                { "name": format!("stilus-{tag}-windows-x86_64-setup.exe"), "browser_download_url": format!("{asset_url}stilus-{tag}-windows-x86_64-setup.exe") },
                { "name": format!("stilus-{tag}-windows-x86_64.zip"), "browser_download_url": format!("{asset_url}stilus-{tag}-windows-x86_64.zip") },
                { "name": format!("stilus-{tag}-linux-x86_64.AppImage"), "browser_download_url": format!("{asset_url}stilus-{tag}-linux-x86_64.AppImage") },
                { "name": CHECKSUM_FILE, "browser_download_url": format!("{asset_url}{CHECKSUM_FILE}") },
                { "name": "foreign.txt", "browser_download_url": "https://example.com/foreign.txt" },
            ],
        })
    }

    #[test]
    fn normalizes_version_tags() {
        assert_eq!(normalize_version("v0.0.1-alpha"), "0.0.1-alpha");
        assert_eq!(normalize_version(" V1.2.3 "), "1.2.3");
        assert_eq!(normalize_version("0.0.1-alpha"), "0.0.1-alpha");
    }

    #[test]
    fn picks_the_highest_release_version() {
        let json = serde_json::json!([
            release("v0.0.1-alpha", false),
            release("v0.0.3-alpha", false),
            release("v0.0.2", false),
            release("v9.9.9", true),
        ]);
        let CheckResult::Available(update) = parse_latest(&json, "0.0.1-alpha") else {
            panic!("expected an available update");
        };
        assert_eq!(update.version, "v0.0.3-alpha");
        assert!(update
            .assets
            .iter()
            .any(|asset| asset.name == CHECKSUM_FILE));
        assert!(!update
            .assets
            .iter()
            .any(|asset| asset.name == "foreign.txt"));
        let suffix = if cfg!(target_os = "macos") {
            "-macos-universal.zip"
        } else if cfg!(target_os = "windows") {
            "-windows-x86_64-setup.exe"
        } else {
            ".AppImage"
        };
        assert!(update
            .package()
            .is_some_and(|package| package.name.ends_with(suffix)));
    }

    #[test]
    fn only_notifies_when_a_newer_version_exists() {
        let json = serde_json::json!([release("v0.0.2-alpha", false)]);
        assert!(matches!(
            parse_latest(&json, "0.0.2-alpha"),
            CheckResult::UpToDate { version } if version == "v0.0.2-alpha"
        ));
        assert!(matches!(
            parse_latest(&json, "0.0.3"),
            CheckResult::UpToDate { version } if version == "v0.0.2-alpha"
        ));
        assert!(matches!(
            parse_latest(&json, "0.0.1-alpha"),
            CheckResult::Available(update) if update.version == "v0.0.2-alpha"
        ));
    }

    #[test]
    fn skips_drafts_invalid_tags_and_foreign_urls() {
        let json = serde_json::json!([
            release("v0.0.4", true),
            { "tag_name": "nightly", "html_url": format!("{RELEASE_URL_PREFIX}tag/nightly"), "assets": [] },
            { "tag_name": "v9.9.9", "html_url": "https://example.com/release", "assets": [] },
            release("v0.0.2", false),
        ]);
        assert!(matches!(
            parse_latest(&json, "0.0.1"),
            CheckResult::Available(update) if update.version == "v0.0.2"
        ));
    }

    #[test]
    fn rejects_missing_or_empty_releases() {
        assert!(matches!(
            parse_latest(&serde_json::json!([]), "0.0.1-alpha"),
            CheckResult::Failed(_)
        ));
        assert!(matches!(
            parse_latest(&serde_json::json!({}), "0.0.1-alpha"),
            CheckResult::Failed(_)
        ));
    }

    #[test]
    fn reads_sha256sums_entries() {
        let sums = "abc123  stilus-1.zip\nDEF456 *stilus-2.zip\n";
        assert_eq!(sha256_for(sums, "stilus-1.zip").as_deref(), Some("abc123"));
        assert_eq!(sha256_for(sums, "stilus-2.zip").as_deref(), Some("def456"));
        assert!(sha256_for(sums, "missing.zip").is_none());
    }

    #[test]
    fn hex_encodes_digests() {
        let digest = Sha256::digest(b"abc");
        assert_eq!(
            hex_digest(&digest),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn builds_windows_update_scripts() {
        let script = windows_update_script(
            Path::new("C:\\Temp\\Stilus'Setup.exe"),
            Path::new("C:\\Program Files\\Stilus\\stilus.exe"),
            4242,
            true,
        );
        assert!(script.contains("Get-Process -Id 4242"));
        assert!(script.contains("'C:\\Temp\\Stilus''Setup.exe'"));
        assert!(script.contains("'C:\\Program Files\\Stilus\\stilus.exe'"));
        assert!(script.contains("ArgumentList '/S'"));
        assert!(script.contains("if ($true)"));
        let quiet = windows_update_script(
            Path::new("C:\\Temp\\setup.exe"),
            Path::new("C:\\Stilus\\stilus.exe"),
            7,
            false,
        );
        assert!(quiet.contains("if ($false)"));
    }

    #[test]
    fn rejects_unsafe_asset_names() {
        assert!(valid_asset_name("stilus-1.0.0.zip"));
        assert!(!valid_asset_name(""));
        assert!(!valid_asset_name(".."));
        assert!(!valid_asset_name("a/b.zip"));
        assert!(!valid_asset_name("a\\b.zip"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_helper_swaps_the_app_after_exit() {
        let base = std::env::temp_dir().join(format!("stilus-update-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let target = base.join("Stilus.app");
        let target_binary = target.join("Contents/MacOS/stilus");
        fs::create_dir_all(target_binary.parent().unwrap()).unwrap();
        fs::write(&target_binary, "old").unwrap();

        let source = base.join("new/Stilus.app");
        let source_binary = source.join("Contents/MacOS/stilus");
        fs::create_dir_all(source_binary.parent().unwrap()).unwrap();
        fs::write(&source_binary, "new").unwrap();

        let work = base.join("work");
        let cleanup = base.join("cleanup");
        fs::create_dir_all(&work).unwrap();
        fs::create_dir_all(&cleanup).unwrap();
        let script = work.join("install.sh");
        fs::write(&script, MACOS_INSTALL_SCRIPT).unwrap();

        let mut sleeper = std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap();
        let mut helper = std::process::Command::new("/bin/sh")
            .arg(&script)
            .env("STILUS_PID", sleeper.id().to_string())
            .env("STILUS_TARGET", &target)
            .env("STILUS_SOURCE", &source)
            .env("STILUS_WORK", &work)
            .env("STILUS_CLEANUP", &cleanup)
            .env("STILUS_RELAUNCH", "0")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let _ = sleeper.kill();
        let _ = sleeper.wait();

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut replaced = false;
        while Instant::now() < deadline {
            if fs::read_to_string(&target_binary).is_ok_and(|text| text == "new") {
                replaced = true;
                break;
            }
            if helper.try_wait().unwrap().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if !replaced {
            let _ = helper.kill();
        }
        let _ = helper.wait();
        let _ = fs::remove_dir_all(&base);
        assert!(replaced, "the helper did not replace the app bundle");
    }
}
