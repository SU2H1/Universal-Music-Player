//! Updates (2.8, issue #13 item 15; Rust app only).
//!
//! At each start (Settings → Updates → "Check for updates when the app starts", on by default)
//! and whenever the user presses Check for Updates…, the player asks GitHub for the releases
//! of its repository: one GET in a background thread, nothing about the user or the music
//! sent, a User-Agent that names the app, and GitHub's Retry-After and rate limit honoured.
//! Every newer release is offered with its "What's new" section (2.25: all the versions that
//! were missed, issue #13 item 29, and the user picks the one to update to); nothing is
//! installed by itself.
//!
//! Update now downloads the package for this computer (`package_name()`), checks its size and
//! SHA-256 against what GitHub lists for the file (the `digest` GitHub computes for every release
//! file), and unpacks it next to the copy the app runs from (`staging()`): inside the app's
//! folder on Windows and Linux, beside the `.app` on macOS, so the files can later be moved
//! instead of copied.  The app then starts a helper (its own program with `--apply-update`, a copy
//! of it on Windows, where a running program cannot be replaced), writes the plan for it and
//! quits.  The helper waits until the app has closed (a file lock the app holds until it exits),
//! swaps the new files in (`swap()`: each old file is moved aside first and put back if anything
//! fails), writes what happened (`RESULT_FILE`, read by the new version at its start) and starts
//! the app again.  The user's data (settings, library, likes, playlists, logs) lives in the data
//! folder and is never touched.
//!
//! 2.37: a copy installed on Windows by the installer (`packaging/windows/installer.iss`, which
//! puts `UNINSTALLER` next to the app, in Program Files where the app cannot write) is updated
//! with the newer release's installer instead (`Kind::Installer`, `installer_name()`): it is
//! downloaded into the temporary folder and checked the same way, the app writes the result
//! (`RESULT_FILE`), starts it silently (`INSTALLER_ARGS`; Windows asks for the administrator's
//! permission) and quits, and the installer replaces the files and starts the new version.  If
//! the installer did not finish, the version that starts is not the one in the result, and the
//! app says so (`NOT_INSTALLED`).

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::addonindex::is_https;
use crate::json::{self, Obj, Value};
use crate::lyrics::{Transport, TransportError};

/// Which app's releases are offered: the desktop's (tags `vX.Y.Z`) or the phone app's (APK 1.1,
/// tags `android-vX.Y.Z`, `build.yml`'s `android-release` job); each app sees only its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Desktop,
    Android,
}

impl Line {
    /// The app this is built as.
    pub const THIS: Line = if cfg!(target_os = "android") { Line::Android } else { Line::Desktop };
}

/// The tag of a phone app release, before its version.
pub const ANDROID_TAG: &str = "android-v";

/// The releases of this repository, newest first (GitHub's REST API; 2.25: the list instead
/// of only the latest, so every missed version can be offered; the 50 newest reach back
/// further than 2.8.0, the first version that could update itself).
pub const RELEASES_URL: &str = "https://api.github.com/repos/SU2H1/Universal-Music-Player/releases?per_page=50";
/// Another address to ask instead (the tests' fake server).
pub const URL_ENV: &str = "REALHIRES_UPDATE_URL";
/// The copy to update instead of the running one (a folder, or a macOS `.app`): for the tests.
pub const TARGET_ENV: &str = "REALHIRES_UPDATE_TARGET";
/// The helper's argument, followed by the plan's path.
pub const APPLY_ARG: &str = "--apply-update";
pub const TIMEOUT_S: f64 = 30.0;
/// GitHub's list of 50 releases, with their notes and files, is about 1.5 MB.
pub const MAX_RELEASE_BYTES: u64 = 8 << 20;
pub const MAX_PACKAGE_BYTES: u64 = 1 << 30;
/// The skipped version, next to player.json.
pub const STATE_FILE: &str = "updates.json";
/// What the helper did, next to player.json; read and deleted by the next start.
pub const RESULT_FILE: &str = "update-result.json";
/// Inside the app's folder (Windows, Linux): where the new version is unpacked.
pub const STAGING: &str = ".update-new";
/// Inside the app's folder: where the old files wait until the new version has started.
pub const OLD: &str = ".update-old";
/// Beside a macOS app: where the new version is unpacked and the old app waits.
pub const STAGING_BUNDLE: &str = ".UniversalMusicPlayer-update";
/// The top folder of every package.
pub const PACKAGE_DIR: &str = "UniversalMusicPlayer";
/// The app inside the macOS package's top folder.
pub const PACKAGE_APP: &str = "UniversalMusicPlayer.app";
pub const APP_EXE: &str = if cfg!(windows) { "universal-music-player.exe" } else { "universal-music-player" };
/// How long the helper waits for the app to close.
pub const CLOSE_WAIT_S: u64 = 120;

// The reasons (short parts the app puts into its sentences, translated with `tr_text()`).
pub const NOT_A_RELEASE: &str = "GitHub's answer is not a release of this app";
pub const NO_RELEASE: &str = "no release is published yet";
pub const NO_PACKAGE: &str = "the release has no package for this computer";
pub const NO_CHECKSUM: &str = "GitHub lists no checksum for the package, so it cannot be checked";
pub const WRONG_HASH: &str = "the file that arrived is not the one GitHub lists (its SHA-256 differs)";
pub const WRONG_SIZE: &str = "the file that arrived does not have the size GitHub lists";
pub const STOPPED: &str = "the download was stopped";
pub const NOT_A_PACKAGE: &str = "this copy of the app was not unpacked from a release package, so it cannot replace itself";
pub const TRANSLOCATED: &str = "macOS runs this copy from a temporary, read-only place because it was opened where it was downloaded; move the app to the Applications folder and open it from there";
pub const BROKEN_PACKAGE: &str = "the package does not hold the app";
pub const NO_UNPACKER: &str = "no program to unpack it was found";
pub const DID_NOT_CLOSE: &str = "the app did not close";
pub const NOT_INSTALLED: &str = "the installer did not finish (it was cancelled, or Windows did not allow it)";
/// The installer's uninstaller, next to an installed copy (Inno Setup's name): it marks a copy
/// that the installer put into Program Files.
pub const UNINSTALLER: &str = "unins000.exe";
/// Where an installed copy's update downloads the installer, in the temporary folder.
pub const STAGING_INSTALLER: &str = "UniversalMusicPlayer-update";
/// How the app runs the newer installer: a progress window but no questions, closing the app
/// if it still runs, without restarting Windows; the installer starts the new version.
pub const INSTALLER_ARGS: [&str; 4] = ["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"];

/// Every fixed reason (checked for a translation by `i18n_catalog.rs`).
pub const FIXED_MESSAGES: [&str; 14] = [
    NOT_A_RELEASE,
    NO_RELEASE,
    NO_PACKAGE,
    NO_CHECKSUM,
    WRONG_HASH,
    WRONG_SIZE,
    STOPPED,
    NOT_A_PACKAGE,
    TRANSLOCATED,
    BROKEN_PACKAGE,
    NO_UNPACKER,
    DID_NOT_CLOSE,
    NOT_INSTALLED,
    crate::addonindex::NOT_FOR_HERE,
];

pub fn http_status(code: u16) -> String {
    crate::addonindex::http_status(code)
}

/// Where the release is asked for: `$REALHIRES_UPDATE_URL`, else GitHub.
pub fn source() -> String {
    std::env::var(URL_ENV).ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| RELEASES_URL.to_string())
}

// ------------------------------------------------------------------ the release ---

/// One file of a release.
#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// the SHA-256 GitHub computed for it (lower-case hex), when it lists one
    pub sha256: Option<String>,
}

/// A release, as far as the app needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    /// without the tag's "v"
    pub version: String,
    /// the release's page on GitHub
    pub page: String,
    /// the notes' "What's new" section, as plain text
    pub whats_new: String,
    pub assets: Vec<Asset>,
}

impl Release {
    /// Whether it is newer than the running version.
    pub fn is_newer(&self) -> bool {
        crate::addonindex::newer(&self.version, crate::VERSION)
    }

    /// The package for `platform` (`addonindex::platform()`).
    pub fn package(&self, platform: Option<&str>) -> Option<&Asset> {
        let name = package_name(&self.version, platform?)?;
        self.assets.iter().find(|a| a.name == name)
    }

    /// The file that updates `kind`: the installer for an installed copy, else the package.
    pub fn package_for(&self, platform: Option<&str>, kind: Kind) -> Option<&Asset> {
        if kind != Kind::Installer {
            return self.package(platform);
        }
        let name = installer_name(&self.version, platform?)?;
        self.assets.iter().find(|a| a.name == name)
    }
}

/// The installer's file name (2.37, Windows only), as `packaging/build.sh` names it.
pub fn installer_name(version: &str, platform: &str) -> Option<String> {
    platform.starts_with("windows-").then(|| format!("UniversalMusicPlayer-{version}-{platform}-setup.exe"))
}

/// The package's file name for a computer, as `packaging/build.sh` names it: a `.zip` for
/// Windows and macOS (not the `.dmg`), a `.tar.gz` for Linux; for a phone the `.apk`
/// (`packaging/android/build_apk.sh`).
pub fn package_name(version: &str, platform: &str) -> Option<String> {
    let ext = if platform.starts_with("android-") {
        "apk"
    } else if platform.starts_with("linux-") {
        "tar.gz"
    } else if platform.starts_with("windows-") || platform.starts_with("macos-") {
        "zip"
    } else {
        return None;
    };
    Some(format!("UniversalMusicPlayer-{version}-{platform}.{ext}"))
}

fn is_version(v: &str) -> bool {
    !v.is_empty() && v.len() <= 40 && v.starts_with(|c: char| c.is_ascii_digit()) && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}

/// Reads GitHub's answer for one release (Err: `NOT_A_RELEASE`).
pub fn parse_release(text: &str) -> Result<Release, String> {
    let v = json::parse(text).map_err(|_| NOT_A_RELEASE.to_string())?;
    release_from(&v, Line::THIS)
}

/// Reads GitHub's list of releases (or one release, as `/releases/latest` answers), newest
/// version first; drafts, pre-releases, the other app's releases and entries that are not a
/// release are left out (Err: `NOT_A_RELEASE` when the answer is neither).
pub fn parse_releases(text: &str) -> Result<Vec<Release>, String> {
    parse_releases_of(text, Line::THIS)
}

/// `parse_releases()` for the releases of `line`.
pub fn parse_releases_of(text: &str, line: Line) -> Result<Vec<Release>, String> {
    let v = json::parse(text).map_err(|_| NOT_A_RELEASE.to_string())?;
    let mut out: Vec<Release> = match v.as_array() {
        Some(list) => list
            .iter()
            .filter(|r| !matches!(r.get("draft"), Some(Value::Bool(true))) && !matches!(r.get("prerelease"), Some(Value::Bool(true))))
            .filter_map(|r| release_from(r, line).ok())
            .collect(),
        None => vec![release_from(&v, line)?],
    };
    out.sort_by(|a, b| {
        if crate::addonindex::newer(&a.version, &b.version) {
            std::cmp::Ordering::Less
        } else if crate::addonindex::newer(&b.version, &a.version) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    out.dedup_by(|a, b| a.version == b.version);
    Ok(out)
}

/// The releases newer than the running version, newest first (`releases` as
/// `parse_releases()` gives them).
pub fn missed(releases: &[Release]) -> Vec<Release> {
    missed_since(releases, crate::VERSION)
}

/// The releases newer than `current`, newest first: the phone app (APK 1.1) has a version line
/// of its own (`rust/crates/android/Cargo.toml`), which the app passes here.
pub fn missed_since(releases: &[Release], current: &str) -> Vec<Release> {
    releases.iter().filter(|r| crate::addonindex::newer(&r.version, current)).cloned().collect()
}

/// What updating to `version` brings: that release and every missed one before it, newest
/// first (`missed` newest first; empty when `version` is not among them).
pub fn brought_by<'a>(missed: &'a [Release], version: &str) -> &'a [Release] {
    match missed.iter().position(|r| r.version == version) {
        Some(i) => &missed[i..],
        None => &[],
    }
}

fn release_from(v: &Value, line: Line) -> Result<Release, String> {
    let bad = || NOT_A_RELEASE.to_string();
    let tag = v.get("tag_name").and_then(Value::as_str).ok_or_else(bad)?;
    // a desktop tag never starts with "android-", so `is_version()` refuses it for the desktop
    let version = match line {
        Line::Desktop => tag.trim().trim_start_matches(['v', 'V']).to_string(),
        Line::Android => tag.trim().strip_prefix(ANDROID_TAG).ok_or_else(bad)?.to_string(),
    };
    if !is_version(&version) {
        return Err(bad());
    }
    let page = v
        .get("html_url")
        .and_then(Value::as_str)
        .filter(|u| is_https(u))
        .map(str::to_string)
        .unwrap_or_else(|| format!("{}/releases/tag/{tag}", crate::PROJECT_URL));
    let body = v.get("body").and_then(Value::as_str).unwrap_or("");
    let mut assets = vec![];
    for a in v.get("assets").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) {
        let (Some(name), Some(url), Some(size)) = (
            a.get("name").and_then(Value::as_str),
            a.get("browser_download_url").and_then(Value::as_str),
            a.get("size").and_then(Value::as_i64),
        ) else {
            continue;
        };
        if size < 0 || !(is_https(url) || url.starts_with("http://127.0.0.1")) {
            continue;
        }
        let sha256 = a
            .get("digest")
            .and_then(Value::as_str)
            .and_then(|d| d.strip_prefix("sha256:"))
            .map(str::to_ascii_lowercase)
            .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()));
        assets.push(Asset { name: name.to_string(), url: url.to_string(), size: size as u64, sha256 });
    }
    Ok(Release { whats_new: whats_new(body, &version), version, page, assets })
}

/// The "What's new in <version>" section of release notes (else the first "What's new"
/// section), up to the next `## ` heading or the antivirus section, as plain text: the
/// heading left out, `**`, backticks and the `###` of its smaller headings removed.
pub fn whats_new(body: &str, version: &str) -> String {
    let lines: Vec<&str> = body.lines().map(|l| l.trim_end_matches('\r')).collect();
    let heading = |l: &str| l.trim_start().starts_with("## ");
    let is_new = |l: &str| heading(l) && l.to_lowercase().contains("what's new");
    let start = lines
        .iter()
        .position(|l| is_new(l) && l.contains(version))
        .or_else(|| lines.iter().position(|l| is_new(l)));
    let Some(start) = start else { return String::new() };
    let mut out = vec![];
    for l in &lines[start + 1..] {
        if heading(l) || l.contains("<!-- av-scan:start -->") {
            break;
        }
        let l = if l.starts_with('#') { l.trim_start_matches('#').trim_start() } else { l };
        out.push(l.replace("**", "").replace('`', ""));
    }
    out.join("\n").trim().to_string()
}

/// Why a check gave no release.
#[derive(Clone, Debug, PartialEq)]
pub enum CheckError {
    /// GitHub asked to wait this many seconds (Retry-After, or its rate limit's reset).
    Wait(u64),
    /// the reason
    Failed(String),
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.trim())
}

fn transport_reason(e: &TransportError) -> String {
    match e {
        TransportError::Invalid(m) | TransportError::Certificate(m) | TransportError::Network(m) => m.clone(),
    }
}

/// Asks for the releases (one GET): newest first, at least one.
pub fn check(transport: &mut Transport) -> Result<Vec<Release>, CheckError> {
    let ua = crate::lyrics::user_agent();
    let headers = [("User-Agent", ua.as_str()), ("Accept", "application/vnd.github+json"), ("X-GitHub-Api-Version", "2022-11-28")];
    let (status, hdrs, body) =
        transport(&source(), &headers, TIMEOUT_S).map_err(|e| CheckError::Failed(transport_reason(&e)))?;
    match status {
        200 => {
            if body.len() as u64 > MAX_RELEASE_BYTES {
                return Err(CheckError::Failed(NOT_A_RELEASE.into()));
            }
            let text = String::from_utf8(body).map_err(|_| CheckError::Failed(NOT_A_RELEASE.into()))?;
            let releases = parse_releases(&text).map_err(CheckError::Failed)?;
            if releases.is_empty() {
                return Err(CheckError::Failed(NO_RELEASE.into()));
            }
            Ok(releases)
        }
        404 => Err(CheckError::Failed(NO_RELEASE.into())),
        403 | 429 => {
            if let Some(s) = header(&hdrs, "retry-after").and_then(|v| v.parse::<u64>().ok()) {
                return Err(CheckError::Wait(s.max(1)));
            }
            if header(&hdrs, "x-ratelimit-remaining") == Some("0") {
                if let Some(reset) = header(&hdrs, "x-ratelimit-reset").and_then(|v| v.parse::<u64>().ok()) {
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                    return Err(CheckError::Wait(reset.saturating_sub(now).max(1)));
                }
                return Err(CheckError::Wait(3600));
            }
            Err(CheckError::Failed(http_status(status)))
        }
        _ => Err(CheckError::Failed(http_status(status))),
    }
}

// ------------------------------------------------------------- what is skipped ---

fn beside_player(name: &str) -> PathBuf {
    let player = crate::playerstate::default_path();
    player.parent().map(|p| p.join(name)).unwrap_or_else(|| PathBuf::from(name))
}

fn write_file(path: &Path, text: &str) -> std::io::Result<()> {
    crate::keepfile::write(path, text)
}

/// The version the user chose to skip ("" when none).
pub fn skipped() -> String {
    skipped_in(&beside_player(STATE_FILE))
}

fn skipped_in(path: &Path) -> String {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| json::parse(&t).ok())
        .and_then(|v| v.get("skipped").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default()
}

/// Skip this version: no notice at the start until a newer one comes out.
pub fn skip(version: &str) {
    skip_in(&beside_player(STATE_FILE), version);
}

fn skip_in(path: &Path, version: &str) {
    let text = json::dumps(&Obj::new().put("version", 1i64).put("skipped", version).build(), json::Style::PRETTY);
    if let Err(e) = write_file(path, &text) {
        crate::applog::warning("update", &format!("Could not save the skipped version: {e}"));
    }
}

// ------------------------------------------------------------------ the copy ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Windows and Linux: the folder of the programs, replaced file by file
    Folder,
    /// macOS: the `.app`, replaced as a whole
    Bundle,
    /// Windows (2.37): a copy the installer put into Program Files, updated by the newer
    /// installer
    Installer,
}

/// The copy of the app to update.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub path: PathBuf,
    pub kind: Kind,
}

/// The copy the app runs from (`$REALHIRES_UPDATE_TARGET` for the tests).  Err: why it cannot
/// replace itself (a copy built from the source, or a macOS app run from where it was downloaded).
pub fn target() -> Result<Target, String> {
    if let Some(p) = std::env::var_os(TARGET_ENV).filter(|v| !v.is_empty()) {
        let path = PathBuf::from(p);
        let kind = if path.extension().is_some_and(|e| e == "app") {
            Kind::Bundle
        } else if path.join(UNINSTALLER).is_file() {
            Kind::Installer
        } else {
            Kind::Folder
        };
        return Ok(Target { path, kind });
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    if cfg!(target_os = "macos") {
        if exe.to_string_lossy().contains("/AppTranslocation/") {
            return Err(TRANSLOCATED.into());
        }
        let bundle = exe.ancestors().find(|a| a.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf);
        return match bundle {
            Some(b) if b.join("Contents").join("MacOS").join("ffmpeg").is_file() => Ok(Target { path: b, kind: Kind::Bundle }),
            _ => Err(NOT_A_PACKAGE.into()),
        };
    }
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    if !dir.join("ffmpeg").is_dir() {
        return Err(NOT_A_PACKAGE.into());
    }
    let kind = if cfg!(windows) && dir.join(UNINSTALLER).is_file() { Kind::Installer } else { Kind::Folder };
    Ok(Target { path: dir, kind })
}

/// Where the new version is unpacked: inside the folder, or beside the `.app`.
pub fn staging(t: &Target) -> PathBuf {
    match t.kind {
        Kind::Folder => t.path.join(STAGING),
        Kind::Bundle => t.path.parent().map(|p| p.join(STAGING_BUNDLE)).unwrap_or_else(|| PathBuf::from(STAGING_BUNDLE)),
        Kind::Installer => std::env::temp_dir().join(STAGING_INSTALLER),
    }
}

/// Makes the staging folder (empty), which also shows that the copy's place can be written.
pub fn prepare_staging(t: &Target) -> Result<PathBuf, String> {
    let dir = staging(t);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Deletes what an earlier update left (the old files, the unpacked package): at each start.
pub fn clean_up() {
    let Ok(t) = target() else { return };
    let mut dirs = vec![staging(&t)];
    if t.kind == Kind::Folder {
        dirs.push(t.path.join(OLD));
    }
    for d in dirs {
        if d.exists() {
            let _ = std::fs::remove_dir_all(&d);
        }
    }
}

// ---------------------------------------------------------------- the download ---

/// Downloads `asset` to `dest`, checking its size and SHA-256 against GitHub's; `progress` gets
/// (bytes so far, size).  Err: the reason.  Nothing is left at `dest` on failure.
pub fn download(asset: &Asset, dest: &Path, stop: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
    let Some(want) = asset.sha256.clone() else { return Err(NO_CHECKSUM.into()) };
    if asset.size > MAX_PACKAGE_BYTES {
        return Err(WRONG_SIZE.into());
    }
    let part = dest.with_extension("part");
    let result = (|| {
        let mut file = File::create(&part).map_err(|e| e.to_string())?;
        let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
        let mut done = 0u64;
        let mut too_big = false;
        let ua = crate::lyrics::user_agent();
        let mut sink = |piece: &[u8]| -> std::io::Result<bool> {
            if stop.load(Ordering::Relaxed) {
                return Ok(false);
            }
            done += piece.len() as u64;
            if done > asset.size {
                too_big = true;
                return Ok(false);
            }
            ctx.update(piece);
            file.write_all(piece)?;
            progress(done, asset.size);
            Ok(true)
        };
        let (status, _) = crate::lyrics::http_download(&asset.url, &[("User-Agent", ua.as_str()), ("Accept", "application/octet-stream")], TIMEOUT_S, &mut sink)
            .map_err(|e| transport_reason(&e))?;
        if status != 200 {
            return Err(http_status(status));
        }
        if stop.load(Ordering::Relaxed) {
            return Err(STOPPED.to_string());
        }
        if too_big || done != asset.size {
            return Err(WRONG_SIZE.to_string());
        }
        let got: String = ctx.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect();
        if got != want {
            return Err(WRONG_HASH.to_string());
        }
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        std::fs::rename(&part, dest).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

// ------------------------------------------------------------------ unpacking ---

fn run(cmd: &mut std::process::Command) -> Result<(), String> {
    let out = cmd.stdin(std::process::Stdio::null()).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().lines().last().unwrap_or("").to_string();
        Err(if err.is_empty() { out.status.to_string() } else { err })
    }
}

#[cfg(windows)]
fn system32(program: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join(program)
}

/// Unpacks the package with the system's own tool (tar, ditto, or Windows' tar.exe, with
/// PowerShell's Expand-Archive as the fallback) into `into` (emptied first), and returns the
/// package's top folder.
pub fn unpack(archive: &Path, into: &Path) -> Result<PathBuf, String> {
    let _ = std::fs::remove_dir_all(into);
    std::fs::create_dir_all(into).map_err(|e| e.to_string())?;
    let name = archive.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let tar_gz = name.ends_with(".tar.gz") || name.ends_with(".tgz");
    let res = if tar_gz {
        run(crate::probe::command("tar").arg("-xzf").arg(archive).arg("-C").arg(into))
    } else if cfg!(target_os = "macos") {
        run(crate::probe::command("ditto").arg("-x").arg("-k").arg(archive).arg(into))
    } else {
        unzip(archive, into)
    };
    res?;
    let top = into.join(PACKAGE_DIR);
    if !top.is_dir() {
        return Err(BROKEN_PACKAGE.into());
    }
    Ok(top)
}

#[cfg(windows)]
fn unzip(archive: &Path, into: &Path) -> Result<(), String> {
    let tar = system32("tar.exe");
    let first = run(crate::probe::command(&tar).arg("-xf").arg(archive).arg("-C").arg(into));
    if first.is_ok() {
        return first;
    }
    let ps = system32(r"WindowsPowerShell\v1.0\powershell.exe");
    let quote = |p: &Path| format!("'{}'", p.to_string_lossy().replace('\'', "''"));
    run(crate::probe::command(&ps).args(["-NoProfile", "-NonInteractive", "-Command"]).arg(format!(
        "Expand-Archive -LiteralPath {} -DestinationPath {} -Force",
        quote(archive),
        quote(into)
    )))
    .map_err(|e| first.err().map(|f| format!("{f}; {e}")).unwrap_or(e))
}

#[cfg(not(windows))]
fn unzip(archive: &Path, into: &Path) -> Result<(), String> {
    run(crate::probe::command("unzip").arg("-q").arg("-o").arg(archive).arg("-d").arg(into))
        .map_err(|e| if e.contains("No such file") || e.contains("not found") { NO_UNPACKER.to_string() } else { e })
}

/// What replaces the copy: the package's folder, or the `.app` inside it.  Err: `BROKEN_PACKAGE`.
pub fn new_copy(top: &Path, kind: Kind) -> Result<PathBuf, String> {
    let (copy, exe) = match kind {
        Kind::Folder | Kind::Installer => (top.to_path_buf(), top.join(APP_EXE)),
        Kind::Bundle => {
            let app = top.join(PACKAGE_APP);
            let exe = app.join("Contents").join("MacOS").join(APP_EXE);
            (app, exe)
        }
    };
    if exe.is_file() {
        Ok(copy)
    } else {
        Err(BROKEN_PACKAGE.into())
    }
}

/// Packs `top` (a package's top folder, named `PACKAGE_DIR`) into `archive` with the system's
/// tool, as `packaging/build.sh` does: for the tests, which make packages of their own.
pub fn pack(top: &Path, archive: &Path) -> Result<(), String> {
    let parent = top.parent().unwrap_or(Path::new("."));
    let name = top.file_name().unwrap_or_default();
    let a = archive.to_string_lossy().to_lowercase();
    if a.ends_with(".tar.gz") {
        return run(crate::probe::command("tar").arg("-C").arg(parent).arg("-czf").arg(archive).arg(name));
    }
    if cfg!(target_os = "macos") {
        return run(crate::probe::command("ditto").args(["-c", "-k", "--keepParent"]).arg(top).arg(archive));
    }
    #[cfg(windows)]
    {
        run(crate::probe::command(system32("tar.exe")).arg("-a").arg("-c").arg("-f").arg(archive).arg("-C").arg(parent).arg(name))
    }
    #[cfg(not(windows))]
    {
        run(crate::probe::command("zip").arg("-q").arg("-r").arg(archive).arg(name).current_dir(parent))
    }
}

// -------------------------------------------------------------------- the swap ---

/// What the helper does (written by the app as JSON next to the unpacked package).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub target: PathBuf,
    pub kind: Kind,
    /// the new copy (`new_copy()`)
    pub new: PathBuf,
    pub staging: PathBuf,
    pub version: String,
    /// the file the app holds locked until it has closed
    pub lock: PathBuf,
    /// where to write what happened (`RESULT_FILE`)
    pub result: PathBuf,
    /// start the app afterwards (the tests do not)
    pub start: bool,
}

impl Plan {
    pub fn to_json(&self) -> String {
        let p = |x: &Path| Value::Str(x.to_string_lossy().into_owned());
        let data = Obj::new()
            .put("target", p(&self.target))
            .put(
                "kind",
                match self.kind {
                    Kind::Bundle => "bundle",
                    Kind::Folder => "folder",
                    Kind::Installer => "installer",
                },
            )
            .put("new", p(&self.new))
            .put("staging", p(&self.staging))
            .put("version", self.version.as_str())
            .put("lock", p(&self.lock))
            .put("result", p(&self.result))
            .put("start", self.start)
            .build();
        json::dumps(&data, json::Style::PRETTY)
    }

    pub fn from_json(text: &str) -> Option<Plan> {
        let v = json::parse(text).ok()?;
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let p = |k: &str| s(k).map(PathBuf::from);
        Some(Plan {
            target: p("target")?,
            kind: match s("kind")?.as_str() {
                "bundle" => Kind::Bundle,
                "installer" => Kind::Installer,
                _ => Kind::Folder,
            },
            new: p("new")?,
            staging: p("staging")?,
            version: s("version")?,
            lock: p("lock")?,
            result: p("result")?,
            start: matches!(v.get("start"), Some(Value::Bool(true))),
        })
    }
}

/// A rename that waits a little while Windows says a file is in use (an FFmpeg the app started
/// may still be closing).
pub fn rename_retrying(from: &Path, to: &Path) -> std::io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match std::fs::rename(from, to) {
            Err(e) if crate::embed::in_use(&e) && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(250)),
            r => return r,
        }
    }
}

/// Swaps the new copy in with `mv` (a rename): every old file or folder is moved aside first,
/// and if anything fails, what was moved is put back, so the old version stays as it was.
pub fn swap(plan: &Plan, mv: &mut dyn FnMut(&Path, &Path) -> std::io::Result<()>) -> Result<(), String> {
    match plan.kind {
        // the installer replaces the files itself
        Kind::Installer => Err(BROKEN_PACKAGE.into()),
        Kind::Bundle => {
            let old = plan.staging.join("old.app");
            let _ = std::fs::remove_dir_all(&old);
            mv(&plan.target, &old).map_err(|e| e.to_string())?;
            if let Err(e) = mv(&plan.new, &plan.target) {
                let _ = mv(&old, &plan.target);
                return Err(e.to_string());
            }
            Ok(())
        }
        Kind::Folder => {
            let old = plan.target.join(OLD);
            let _ = std::fs::remove_dir_all(&old);
            std::fs::create_dir_all(&old).map_err(|e| e.to_string())?;
            let mut names: Vec<std::ffi::OsString> =
                std::fs::read_dir(&plan.new).map_err(|e| e.to_string())?.filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
            names.sort();
            if !names.iter().any(|n| n == APP_EXE) {
                return Err(BROKEN_PACKAGE.into());
            }
            let mut done: Vec<(std::ffi::OsString, bool)> = vec![];
            let mut failure = None;
            for name in &names {
                let (dst, keep, src) = (plan.target.join(name), old.join(name), plan.new.join(name));
                let had = std::fs::symlink_metadata(&dst).is_ok();
                if had {
                    if let Err(e) = mv(&dst, &keep) {
                        failure = Some(e.to_string());
                        break;
                    }
                }
                if let Err(e) = mv(&src, &dst) {
                    if had {
                        let _ = mv(&keep, &dst);
                    }
                    failure = Some(e.to_string());
                    break;
                }
                done.push((name.clone(), had));
            }
            let Some(why) = failure else { return Ok(()) };
            for (name, had) in done.into_iter().rev() {
                let _ = mv(&plan.target.join(&name), &plan.new.join(&name));
                if had {
                    let _ = mv(&old.join(&name), &plan.target.join(&name));
                }
            }
            Err(why)
        }
    }
}

/// What happened, for the next start: (the version, Ok or the reason).
pub fn write_result(path: &Path, version: &str, outcome: &Result<(), String>) {
    let data = Obj::new()
        .put("version", version)
        .put("ok", outcome.is_ok())
        .put("why", outcome.as_ref().err().map(String::as_str).unwrap_or(""))
        .build();
    let _ = write_file(path, &json::dumps(&data, json::Style::PRETTY));
}

/// The result an update left for this start, read once (the file is deleted).  2.37: the
/// result an installed copy writes before it runs the installer is pending (`write_pending()`):
/// it is a success when this is the version it was meant to install (`running`), else the
/// installer did not finish (`NOT_INSTALLED`).
pub fn take_result(running: &str) -> Option<(String, Result<(), String>)> {
    take_result_from(&beside_player(RESULT_FILE)).map(|(version, outcome)| checked_result(version, outcome, running))
}

fn checked_result(version: String, outcome: Result<(), String>, running: &str) -> (String, Result<(), String>) {
    match outcome {
        Err(why) if why == PENDING => {
            let outcome = if version == running { Ok(()) } else { Err(NOT_INSTALLED.into()) };
            (version, outcome)
        }
        other => (version, other),
    }
}

/// What `write_pending()` writes as the reason, until the next start decides.
const PENDING: &str = "pending";

/// The result of an installed copy's update before the installer runs (2.37).
pub fn write_pending(path: &Path, version: &str) {
    write_result(path, version, &Err(PENDING.into()));
}

/// The command that runs the installer of an installed copy's update (`INSTALLER_ARGS`).
pub fn installer_command(setup: &Path) -> std::process::Command {
    let mut c = crate::probe::command(setup);
    c.args(INSTALLER_ARGS);
    c
}

fn take_result_from(path: &Path) -> Option<(String, Result<(), String>)> {
    let text = std::fs::read_to_string(path).ok()?;
    let _ = std::fs::remove_file(path);
    let v = json::parse(&text).ok()?;
    let version = v.get("version").and_then(Value::as_str)?.to_string();
    let ok = matches!(v.get("ok"), Some(Value::Bool(true)));
    let why = v.get("why").and_then(Value::as_str).unwrap_or("").to_string();
    Some((version, if ok { Ok(()) } else { Err(why) }))
}

/// Starts the copy at `target` (the new one, or the old one after a failure).
pub fn start_app(target: &Path, kind: Kind) -> std::io::Result<()> {
    let mut cmd = match kind {
        Kind::Bundle => {
            let mut c = std::process::Command::new("/usr/bin/open");
            c.arg(target);
            c
        }
        Kind::Folder | Kind::Installer => std::process::Command::new(target.join(APP_EXE)),
    };
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().map(|_| ())
}

/// The helper: waits until the app has closed, swaps the copies, writes the result and starts
/// the app again.  Returns the program's exit code.
pub fn apply(plan: &Plan) -> i32 {
    let closed = (|| {
        let lock = File::options().read(true).write(true).open(&plan.lock).ok()?;
        let deadline = Instant::now() + Duration::from_secs(CLOSE_WAIT_S);
        loop {
            match lock.try_lock() {
                Ok(()) => return Some(()),
                Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(200)),
                Err(_) => return None,
            }
        }
    })();
    let outcome = match closed {
        None => Err(DID_NOT_CLOSE.to_string()),
        Some(()) => swap(plan, &mut |a, b| rename_retrying(a, b)),
    };
    match &outcome {
        Ok(()) => crate::applog::info("update", &format!("Updated to version {} in {}.", plan.version, plan.target.display())),
        Err(why) => crate::applog::error("update", &format!("The update to version {} failed: {why}", plan.version)),
    };
    write_result(&plan.result, &plan.version, &outcome);
    if outcome.is_ok() && plan.kind == Kind::Folder {
        let _ = std::fs::remove_dir_all(plan.target.join(OLD));
    }
    if plan.start {
        if let Err(e) = start_app(&plan.target, plan.kind) {
            crate::applog::error("update", &format!("Could not start the app again: {e}"));
        }
    }
    if outcome.is_ok() {
        0
    } else {
        1
    }
}

/// `--apply-update <plan>` from the command line: reads the plan and applies it.
pub fn apply_from(plan_file: &Path) -> i32 {
    match std::fs::read_to_string(plan_file).ok().as_deref().and_then(Plan::from_json) {
        Some(plan) => apply(&plan),
        None => {
            crate::applog::error("update", &format!("The update's plan {} could not be read.", plan_file.display()));
            2
        }
    }
}

/// The lock the app holds until it exits (the helper waits for it).
static HELD: Mutex<Option<File>> = Mutex::new(None);

/// Writes the plan, locks the lock file for the rest of this process, and starts the helper (on
/// Windows a copy of this program in the staging folder).  The app quits after this.
pub fn start_helper(plan: &Plan) -> Result<(), String> {
    if plan.kind == Kind::Installer {
        // the installer: the result first (the new version reads it at its start), then the
        // installer, which waits for Windows to allow it, closes this app if it still runs,
        // replaces the files and starts the new version
        write_pending(&plan.result, &plan.version);
        return installer_command(&plan.new)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| {
                let _ = std::fs::remove_file(&plan.result);
                e.to_string()
            });
    }
    let plan_file = plan.staging.join("update.json");
    write_file(&plan_file, &plan.to_json()).map_err(|e| e.to_string())?;
    let lock = File::options().create(true).truncate(false).read(true).write(true).open(&plan.lock).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = Some(lock);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let helper = if cfg!(windows) {
        let copy = plan.staging.join("update-helper.exe");
        std::fs::copy(&exe, &copy).map_err(|e| e.to_string())?;
        copy
    } else {
        exe
    };
    crate::probe::command(&helper)
        .arg(APPLY_ARG)
        .arg(&plan_file)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r###"{"tag_name": "v2.9.0", "html_url": "https://github.com/SU2H1/Universal-Music-Player/releases/tag/v2.9.0",
      "body": "## What's new in 2.9.0\r\n\r\nBetter **things**, see `docs`.\r\n\r\n## Download\r\nPick one.",
      "assets": [
        {"name": "UniversalMusicPlayer-2.9.0-linux-x64.tar.gz", "size": 10, "digest": "sha256:ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
         "browser_download_url": "https://github.com/x/releases/download/v2.9.0/UniversalMusicPlayer-2.9.0-linux-x64.tar.gz"},
        {"name": "UniversalMusicPlayer-2.9.0-windows-x64.zip", "size": 12,
         "browser_download_url": "https://github.com/x/releases/download/v2.9.0/UniversalMusicPlayer-2.9.0-windows-x64.zip"},
        {"name": "evil.zip", "size": 1, "browser_download_url": "ftp://example.com/evil.zip"}]}"###;

    #[test]
    fn a_release_is_read_with_its_packages_and_whats_new() {
        let r = parse_release(ANSWER).unwrap();
        assert_eq!(r.version, "2.9.0");
        assert_eq!(r.whats_new, "Better things, see docs.");
        assert_eq!(r.assets.len(), 2, "an address that is not https is left out");
        let linux = r.package(Some("linux-x64")).unwrap();
        assert_eq!(linux.sha256.as_deref(), Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"));
        assert_eq!(r.package(Some("windows-x64")).unwrap().sha256, None);
        assert!(r.package(Some("macos-arm64")).is_none());
        assert!(r.package(None).is_none());
        assert!(r.is_newer() == crate::addonindex::newer("2.9.0", crate::VERSION));
        assert_eq!(package_name("2.9.0", "macos-x86_64").unwrap(), "UniversalMusicPlayer-2.9.0-macos-x86_64.zip");
        assert_eq!(package_name("2.9.0", "plan9-x64"), None);
        for bad in ["[]", "{}", r#"{"tag_name": "nightly"}"#, r#"{"tag_name": "v../../x"}"#] {
            assert_eq!(parse_release(bad), Err(NOT_A_RELEASE.to_string()), "{bad}");
        }
        // another version's section is used only when this version has none; the antivirus section ends it
        assert_eq!(whats_new("## What's new in 1.0\nOld.\n<!-- av-scan:start -->\nscan", "2.0"), "Old.");
        assert_eq!(whats_new("Nothing here", "2.0"), "");
        assert_eq!(whats_new("## What's new in 2.0\n\n### A pop-up\n\n- **One** of `#1`.\n  - Two.", "2.0"), "A pop-up\n\n- One of #1.\n  - Two.");
    }

    #[test]
    fn github_is_asked_once_and_its_limits_are_honoured() {
        let seen = std::sync::Arc::new(Mutex::new(vec![]));
        let answer = |status: u16, headers: Vec<(&str, &str)>, body: &str| {
            let seen = seen.clone();
            let headers: Vec<(String, String)> = headers.into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            let body = body.as_bytes().to_vec();
            let t: Transport = Box::new(move |url, hdrs, _| {
                seen.lock().unwrap().push((url.to_string(), hdrs.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>()));
                Ok((status, headers.clone(), body.clone()))
            });
            t
        };
        assert_eq!(check(&mut answer(200, vec![], ANSWER)).unwrap()[0].version, "2.9.0");
        {
            let s = seen.lock().unwrap();
            assert_eq!(s.len(), 1);
            assert_eq!(s[0].0, source());
            assert!(s[0].1.iter().any(|h| h.starts_with("User-Agent: Universal Music Player v")), "{:?}", s[0].1);
        }
        assert_eq!(check(&mut answer(429, vec![("retry-after", "120")], "")), Err(CheckError::Wait(120)));
        let reset = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 600;
        let reset = reset.to_string();
        match check(&mut answer(403, vec![("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", &reset)], "")) {
            Err(CheckError::Wait(s)) => assert!((590..=600).contains(&s), "{s}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(check(&mut answer(404, vec![], "")), Err(CheckError::Failed(NO_RELEASE.into())));
        assert_eq!(check(&mut answer(500, vec![], "")), Err(CheckError::Failed(http_status(500))));
        assert_eq!(check(&mut answer(200, vec![], "<html>")), Err(CheckError::Failed(NOT_A_RELEASE.into())));
        assert_eq!(check(&mut answer(200, vec![], "[]")), Err(CheckError::Failed(NO_RELEASE.into())));
        let mut failing: Transport = Box::new(|_, _, _| Err(TransportError::Network("no answer in time".into())));
        assert_eq!(check(&mut failing), Err(CheckError::Failed("no answer in time".into())));
    }

    /// APK 1.1: the phone app's releases (tags android-vX.Y.Z) and the desktop's are in the same
    /// list; each app offers only its own, against its own version line, with its own package.
    #[test]
    fn the_phone_app_and_the_desktop_each_see_only_their_own_releases() {
        let list = r###"[
          {"tag_name": "android-v1.1.0", "html_url": "https://github.com/SU2H1/Universal-Music-Player/releases/tag/android-v1.1.0",
           "body": "## What's new in 1.1.0\r\n\r\nBit-perfect **USB** playback.\r\n\r\n## Download\r\nThe apk.",
           "assets": [{"name": "UniversalMusicPlayer-1.1.0-android-arm64.apk", "size": 30, "digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                       "browser_download_url": "https://github.com/x/releases/download/android-v1.1.0/UniversalMusicPlayer-1.1.0-android-arm64.apk"}]},
          {"tag_name": "v2.35.0", "body": "## What's new in 2.35.0\nDesktop.", "assets": []},
          {"tag_name": "android-v1.0.0", "body": "", "assets": []},
          {"tag_name": "android-vnext", "body": "", "assets": []}
        ]"###;
        let phone = parse_releases_of(list, Line::Android).unwrap();
        assert_eq!(phone.iter().map(|r| r.version.as_str()).collect::<Vec<_>>(), ["1.1.0", "1.0.0"]);
        assert_eq!(phone[0].whats_new, "Bit-perfect USB playback.");
        let apk = phone[0].package(crate::addonindex::platform_of("android", "aarch64")).unwrap();
        assert_eq!(apk.name, "UniversalMusicPlayer-1.1.0-android-arm64.apk");
        assert_eq!(package_name("1.1.0", "android-arm64").unwrap(), "UniversalMusicPlayer-1.1.0-android-arm64.apk");
        assert_eq!(missed_since(&phone, "1.0.0").iter().map(|r| r.version.as_str()).collect::<Vec<_>>(), ["1.1.0"]);
        assert!(missed_since(&phone, "1.1.0").is_empty());
        let desktop = parse_releases_of(list, Line::Desktop).unwrap();
        assert_eq!(desktop.iter().map(|r| r.version.as_str()).collect::<Vec<_>>(), ["2.35.0"]);
        assert_eq!(Line::THIS, Line::Desktop);
        assert_eq!(parse_releases(list).unwrap(), desktop);
    }

    /// GitHub's list (2.25, item 29): every missed version, newest first, and what updating
    /// to one of them brings.
    #[test]
    fn the_list_gives_every_missed_version_newest_first() {
        let one = |tag: &str, extra: &str| {
            format!(r###"{{"tag_name": "{tag}", "body": "## What's new in {}\n\nSomething.", "assets": []{extra}}}"###, tag.trim_start_matches('v'))
        };
        let list = format!(
            "[{}, {}, {}, {}, {}, {}, {}]",
            one("v998.1.0", ""),
            one("v999.0.0", ""),
            one("v999.1.0-beta", r#", "prerelease": true"#),
            one("v1000.0.0", r#", "draft": true"#),
            one("v998.0.10", ""),
            one("v0.1.0", ""),
            r#"{"tag_name": "nightly"}"#,
        );
        let all = parse_releases(&list).unwrap();
        let versions: Vec<&str> = all.iter().map(|r| r.version.as_str()).collect();
        assert_eq!(versions, ["999.0.0", "998.1.0", "998.0.10", "0.1.0"], "by version, drafts and pre-releases left out");
        assert_eq!(all[1].whats_new, "Something.");
        let missed = missed(&all);
        assert_eq!(missed.iter().map(|r| r.version.as_str()).collect::<Vec<_>>(), ["999.0.0", "998.1.0", "998.0.10"]);
        let to = |v: &str| brought_by(&missed, v).iter().map(|r| r.version.clone()).collect::<Vec<_>>();
        assert_eq!(to("999.0.0"), ["999.0.0", "998.1.0", "998.0.10"]);
        assert_eq!(to("998.1.0"), ["998.1.0", "998.0.10"]);
        assert!(to("0.1.0").is_empty(), "not a missed version");
        // /releases/latest's answer (one release) still reads
        assert_eq!(parse_releases(ANSWER).unwrap().len(), 1);
        assert_eq!(parse_releases("[]").unwrap(), vec![]);
        assert_eq!(parse_releases("<html>"), Err(NOT_A_RELEASE.to_string()));
    }

    fn fake_package(root: &Path, version: &str, kind: Kind) -> PathBuf {
        let top = root.join(PACKAGE_DIR);
        let files: Vec<PathBuf> = match kind {
            Kind::Folder | Kind::Installer => vec![top.join(APP_EXE), top.join("ffmpeg").join("ffmpeg"), top.join("README.txt")],
            Kind::Bundle => vec![
                top.join(PACKAGE_APP).join("Contents").join("MacOS").join(APP_EXE),
                top.join(PACKAGE_APP).join("Contents").join("MacOS").join("ffmpeg"),
                top.join("README.txt"),
            ],
        };
        for f in files {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(&f, format!("{version} {}", f.file_name().unwrap().to_string_lossy())).unwrap();
        }
        top
    }

    fn install_old(target: &Path, kind: Kind) {
        let files: Vec<PathBuf> = match kind {
            Kind::Folder | Kind::Installer => vec![target.join(APP_EXE), target.join("ffmpeg").join("ffmpeg"), target.join("README.txt"), target.join("mine.txt")],
            Kind::Bundle => vec![target.join("Contents").join("MacOS").join(APP_EXE), target.join("Contents").join("MacOS").join("ffmpeg")],
        };
        for f in files {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(&f, format!("old {}", f.file_name().unwrap().to_string_lossy())).unwrap();
        }
    }

    fn exe_of(target: &Path, kind: Kind) -> PathBuf {
        match kind {
            Kind::Folder | Kind::Installer => target.join(APP_EXE),
            Kind::Bundle => target.join("Contents").join("MacOS").join(APP_EXE),
        }
    }

    #[test]
    fn a_package_is_unpacked_and_swapped_in_and_a_failure_puts_everything_back() {
        let tmp = std::env::temp_dir().join(format!("ump-update-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let kind = if cfg!(target_os = "macos") { Kind::Bundle } else { Kind::Folder };
        let platform = crate::addonindex::platform().unwrap_or("linux-x64");
        let src = fake_package(&tmp.join("src"), "9.9.9", kind);
        let archive = tmp.join(package_name("9.9.9", platform).unwrap());
        pack(&src, &archive).unwrap();
        let target = Target {
            path: if kind == Kind::Bundle { tmp.join("Applications").join("My Player.app") } else { tmp.join("app") },
            kind,
        };
        install_old(&target.path, kind);
        let stage = prepare_staging(&target).unwrap();
        let top = unpack(&archive, &stage.join("unpacked")).unwrap();
        let new = new_copy(&top, kind).unwrap();
        let plan = Plan {
            target: target.path.clone(),
            kind,
            new: new.clone(),
            staging: stage.clone(),
            version: "9.9.9".into(),
            lock: stage.join("app.lock"),
            result: tmp.join(RESULT_FILE),
            start: false,
        };
        assert_eq!(Plan::from_json(&plan.to_json()), Some(plan.clone()));

        // the third rename fails: everything is put back
        let mut n = 0;
        let mut failing = |a: &Path, b: &Path| {
            n += 1;
            if n == 3 {
                Err(std::io::Error::other("refused"))
            } else {
                std::fs::rename(a, b)
            }
        };
        let kept = swap(&plan, &mut failing);
        if kind == Kind::Folder {
            assert_eq!(kept, Err("refused".into()));
            assert_eq!(std::fs::read_to_string(exe_of(&target.path, kind)).unwrap(), format!("old {APP_EXE}"));
            assert_eq!(std::fs::read_to_string(target.path.join("ffmpeg").join("ffmpeg")).unwrap(), "old ffmpeg");
            assert!(new.join(APP_EXE).is_file(), "the new files are back where they were unpacked");
        } else {
            // a bundle takes two renames, so it went through: move it back to try the failure there
            assert_eq!(kept, Ok(()));
            std::fs::rename(&target.path, &new).unwrap();
            std::fs::rename(stage.join("old.app"), &target.path).unwrap();
            let mut refuse_second = {
                let mut n = 0;
                move |a: &Path, b: &Path| {
                    n += 1;
                    if n == 2 {
                        Err(std::io::Error::other("refused"))
                    } else {
                        std::fs::rename(a, b)
                    }
                }
            };
            assert_eq!(swap(&plan, &mut refuse_second), Err("refused".into()));
            assert_eq!(std::fs::read_to_string(exe_of(&target.path, kind)).unwrap(), format!("old {APP_EXE}"));
        }

        // the helper's way: the lock is free, so it swaps at once and writes the result
        std::fs::write(&plan.lock, "").unwrap();
        assert_eq!(apply(&plan), 0);
        assert_eq!(std::fs::read_to_string(exe_of(&target.path, kind)).unwrap(), format!("9.9.9 {APP_EXE}"));
        if kind == Kind::Folder {
            assert_eq!(std::fs::read_to_string(target.path.join("ffmpeg").join("ffmpeg")).unwrap(), "9.9.9 ffmpeg");
            assert_eq!(std::fs::read_to_string(target.path.join("mine.txt")).unwrap(), "old mine.txt", "other files stay");
            assert!(!target.path.join(OLD).exists(), "the old files are deleted");
        }
        let result: Value = json::parse(&std::fs::read_to_string(&plan.result).unwrap()).unwrap();
        assert_eq!(result.get("version").and_then(Value::as_str), Some("9.9.9"));
        assert!(matches!(result.get("ok"), Some(Value::Bool(true))));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_package_without_the_app_is_refused() {
        let tmp = std::env::temp_dir().join(format!("ump-update-broken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let top = tmp.join(PACKAGE_DIR);
        std::fs::create_dir_all(&top).unwrap();
        std::fs::write(top.join("README.txt"), "nothing").unwrap();
        assert_eq!(new_copy(&top, Kind::Folder), Err(BROKEN_PACKAGE.into()));
        assert_eq!(new_copy(&top, Kind::Bundle), Err(BROKEN_PACKAGE.into()));
        let archive = tmp.join("x.tar.gz");
        std::fs::write(&archive, "not an archive").unwrap();
        assert!(unpack(&archive, &tmp.join("out")).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_download_is_checked_and_can_be_stopped() {
        use std::io::{Read, Write as _};
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = data.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                let mut buf = vec![];
                let mut chunk = [0u8; 1024];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let path = String::from_utf8_lossy(&buf).split_whitespace().nth(1).unwrap_or("").to_string();
                if path == "/missing" {
                    let _ = write!(s, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                }
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", served.len());
                let _ = s.write_all(&served);
            }
        });
        let tmp = std::env::temp_dir().join(format!("ump-update-dl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let sha = crate::addonindex::sha256_hex(&data);
        let asset = |path: &str, size: u64, sha: Option<&str>| Asset {
            name: "p.tar.gz".into(),
            url: format!("http://127.0.0.1:{port}{path}"),
            size,
            sha256: sha.map(str::to_string),
        };
        let dest = tmp.join("p.tar.gz");
        let go = AtomicBool::new(false);
        let mut last = (0, 0);
        download(&asset("/p", data.len() as u64, Some(&sha)), &dest, &go, &mut |d, t| last = (d, t)).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert_eq!(last, (data.len() as u64, data.len() as u64));
        let _ = std::fs::remove_file(&dest);
        let mut ignore = |_: u64, _: u64| {};
        let zeros = "0".repeat(64);
        for (a, why) in [
            (asset("/p", data.len() as u64, Some(&zeros)), WRONG_HASH.to_string()),
            (asset("/p", data.len() as u64 - 1, Some(&sha)), WRONG_SIZE.to_string()),
            (asset("/p", data.len() as u64 + 1, Some(&sha)), WRONG_SIZE.to_string()),
            (asset("/p", data.len() as u64, None), NO_CHECKSUM.to_string()),
            (asset("/missing", 1, Some(&sha)), http_status(404)),
        ] {
            assert_eq!(download(&a, &dest, &go, &mut ignore), Err(why));
            assert!(!dest.exists() && !dest.with_extension("part").exists(), "nothing is left");
        }
        let stop = AtomicBool::new(true);
        assert_eq!(download(&asset("/p", data.len() as u64, Some(&sha)), &dest, &stop, &mut ignore), Err(STOPPED.into()));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn the_skipped_version_and_the_result_are_kept_beside_player_json() {
        let tmp = std::env::temp_dir().join(format!("ump-update-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let (state, result) = (tmp.join(STATE_FILE), tmp.join(RESULT_FILE));
        assert_eq!(skipped_in(&state), "");
        skip_in(&state, "2.9.0");
        assert_eq!(skipped_in(&state), "2.9.0");
        assert_eq!(take_result_from(&result), None);
        write_result(&result, "2.9.0", &Err("refused".into()));
        assert_eq!(take_result_from(&result), Some(("2.9.0".into(), Err("refused".into()))));
        assert_eq!(take_result_from(&result), None, "read once");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 2.37: a copy the Windows installer installed is updated by the newer installer.
    #[test]
    fn an_installed_copy_is_updated_by_the_installer_237() {
        let text = r###"{"tag_name": "v2.37.0", "body": "", "assets": [
            {"name": "UniversalMusicPlayer-2.37.0-windows-x64.zip", "size": 12,
             "browser_download_url": "https://github.com/x/releases/download/v2.37.0/UniversalMusicPlayer-2.37.0-windows-x64.zip"},
            {"name": "UniversalMusicPlayer-2.37.0-windows-x64-setup.exe", "size": 34,
             "browser_download_url": "https://github.com/x/releases/download/v2.37.0/UniversalMusicPlayer-2.37.0-windows-x64-setup.exe"}]}"###;
        let r = parse_release(text).unwrap();
        let w = Some("windows-x64");
        assert_eq!(r.package_for(w, Kind::Folder).unwrap().name, "UniversalMusicPlayer-2.37.0-windows-x64.zip");
        assert_eq!(r.package_for(w, Kind::Installer).unwrap().name, "UniversalMusicPlayer-2.37.0-windows-x64-setup.exe");
        assert_eq!(installer_name("2.37.0", "linux-x64"), None, "only Windows has an installer");

        // the copy: the uninstaller next to it marks it (here through the tests' target)
        let tmp = std::env::temp_dir().join(format!("ump-update-installed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join(UNINSTALLER), b"").unwrap();
        let old = std::env::var_os(TARGET_ENV);
        std::env::set_var(TARGET_ENV, &tmp);
        let t = target();
        match old {
            Some(v) => std::env::set_var(TARGET_ENV, v),
            None => std::env::remove_var(TARGET_ENV),
        }
        let t = t.unwrap();
        assert_eq!(t.kind, Kind::Installer);
        assert!(staging(&t).starts_with(std::env::temp_dir()), "the installer is downloaded into the temporary folder");

        // the plan keeps its kind
        let plan = Plan {
            target: tmp.clone(),
            kind: Kind::Installer,
            new: tmp.join("setup.exe"),
            staging: staging(&t),
            version: "2.37.0".into(),
            lock: tmp.join("app.lock"),
            result: tmp.join(RESULT_FILE),
            start: true,
        };
        assert_eq!(Plan::from_json(&plan.to_json()), Some(plan.clone()));
        assert_eq!(INSTALLER_ARGS, ["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"]);

        // the next start: the version it was meant to install, or the installer did not finish
        write_pending(&plan.result, "2.37.0");
        let (version, outcome) = take_result_from(&plan.result).unwrap();
        assert_eq!(checked_result(version.clone(), outcome.clone(), "2.37.0"), ("2.37.0".into(), Ok(())));
        assert_eq!(checked_result(version, outcome, "2.36.0"), ("2.37.0".into(), Err(NOT_INSTALLED.into())));
        // a portable copy's result is as the helper wrote it
        assert_eq!(checked_result("99.0.0".into(), Ok(()), "2.37.0"), ("99.0.0".into(), Ok(())));
        assert_eq!(checked_result("2.37.0".into(), Err("refused".into()), "2.36.0"), ("2.37.0".into(), Err("refused".into())));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
