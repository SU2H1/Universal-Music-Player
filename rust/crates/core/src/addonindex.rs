//! The add-on browser's list (2.7, issue #13 item 6, third batch; Rust app only).
//!
//! The add-ons anyone can install are listed in `index.json` of the add-ons' own repository
//! (SU2H1/Universal-Music-Player-Addons; until 2.40 `addons/index.json` of this one).  The
//! player reads it from GitHub only when the user opens Settings → Add-ons → Browse add-ons…
//! or presses Refresh there (`$REALHIRES_ADDON_INDEX` names another list instead: an https
//! address, or a file on this computer, for the tests and for authors trying their entry),
//! and downloads one add-on's file for this computer at a time, when the user installs or
//! updates it.  The file must have the size and SHA-256 the list gives; then it goes through
//! the usual check in a process of its own and the install (`addons::probe()`,
//! `Addons::install()`), and it must call itself by the id the list gives.
//!
//! The list:
//!
//! ```json
//! {"format": "universal-music-player-addons", "version": 1, "addons": [
//!   {"id": "example.song-info", "name": "Song info (example)", "version": "1.0",
//!    "author": "…", "description": "…", "homepage": "https://…", "api": 1, "player": "2.41.0",
//!    "files": {"windows-x64": {"url": "https://…", "sha256": "<64 hex digits>", "size": 123456}}}]}
//! ```
//!
//! An entry that breaks the rules is left out (and counted), so one bad entry never hides the
//! others.  A list read from a file may give its files as paths (relative to the list's
//! folder); one read from the network only as https addresses.
//!
//! The phone's app counts its versions by itself, so `player` cannot say which one an add-on
//! needs there.  A file for it that needs a version has it in its name, `"android-arm64 1.17.0"`:
//! apps before 1.17 do not know such a name and so do not offer the file.

use std::path::{Path, PathBuf};

use crate::addons::{self, Manifest, API_VERSION};
use crate::json::{self, Value};
use crate::lyrics::{Transport, TransportError};

pub const FORMAT: &str = "universal-music-player-addons";
/// The version of the list's format this player reads.
pub const FORMAT_VERSION: i64 = 1;
/// The list in the add-ons' repository.
pub const INDEX_URL: &str = "https://raw.githubusercontent.com/SU2H1/Universal-Music-Player-Addons/main/index.json";
/// Another list (an https address or a file), for the tests and for authors.
pub const INDEX_ENV: &str = "REALHIRES_ADDON_INDEX";
pub const MAX_INDEX_BYTES: u64 = 1 << 20;
/// The largest add-on file the browser downloads (64 MB before 2.50: an add-on may carry a
/// network that listens to speech).
pub const MAX_FILE_BYTES: u64 = 192 << 20;
pub const MAX_LISTED: usize = 500;
pub const TIMEOUT_S: f64 = 30.0;
/// The computers a list can have files for (the names of the player's own packages).
pub const PLATFORMS: [&str; 7] =
    ["windows-x64", "windows-arm64", "macos-arm64", "macos-x86_64", "linux-x64", "linux-arm64", "android-arm64"];

pub const NOT_A_LIST: &str = "The list of add-ons could not be read: it is not a list of add-ons for this player.";
pub const NEWER_LIST: &str = "The list of add-ons is made for a newer version of the player. Update the player to see it.";
pub const EMPTY: &str = "No add-ons are listed yet.";
pub const NOT_FOR_HERE: &str = "Not available for this computer.";
pub const WRONG_HASH: &str = "the file that arrived is not the one the list names (its SHA-256 differs)";
pub const WRONG_SIZE: &str = "the file that arrived does not have the size the list gives";
pub const LOADING: &str = "Loading the list of add-ons…";
pub const ABOUT: &str = "The add-ons listed here come from the list in the add-ons' repository on GitHub. Each one is downloaded only when you install it, checked against the list, and then checked like any other add-on before it is installed.";

pub fn list_failed(why: &str) -> String {
    format!("The list of add-ons could not be loaded: {why}.")
}
pub fn download_failed(name: &str, why: &str) -> String {
    format!("{name} could not be downloaded: {why}.")
}
pub fn not_the_listed(name: &str, id: &str) -> String {
    format!("The downloaded file is not {name}: it calls itself {id}, so it was not installed.")
}
pub const SKIPPED_ONE: &str = "One entry of the list could not be read and is left out.";
pub fn skipped(n: usize) -> String {
    if n == 1 {
        SKIPPED_ONE.to_string()
    } else {
        format!("{n} entries of the list could not be read and are left out.")
    }
}
/// An add-on that uses something this player does not have yet.
pub fn needs_player(version: &str) -> String {
    format!("Needs version {version} of the player or a newer one.")
}
pub fn http_status(code: u16) -> String {
    format!("the server answered with HTTP status {code}")
}
pub fn downloading(name: &str) -> String {
    format!("Downloading {name}…")
}

/// Every fixed text (checked for a translation by `i18n_catalog.rs`).
pub const FIXED_MESSAGES: [&str; 9] = [NOT_A_LIST, NEWER_LIST, EMPTY, NOT_FOR_HERE, WRONG_HASH, WRONG_SIZE, LOADING, ABOUT, SKIPPED_ONE];

/// The name of this computer in a list's `files` (None: a computer no package is made for).
pub fn platform() -> Option<&'static str> {
    platform_of(std::env::consts::OS, std::env::consts::ARCH)
}

pub fn platform_of(os: &str, arch: &str) -> Option<&'static str> {
    Some(match (os, arch) {
        ("windows", "x86_64") => "windows-x64",
        ("windows", "aarch64") => "windows-arm64",
        ("macos", "aarch64") => "macos-arm64",
        ("macos", "x86_64") => "macos-x86_64",
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        // the phone app (APK 1.1: its updates, add-ons built for Android)
        ("android", "aarch64") => "android-arm64",
        _ => return None,
    })
}

/// Where the list is read from: `$REALHIRES_ADDON_INDEX`, else the add-ons' repository's.
pub fn source() -> String {
    std::env::var(INDEX_ENV).ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| INDEX_URL.to_string())
}

/// Whether `s` is an https address (2.38.2: asked with `get()`, as `s[..8]` ended the app where
/// the eighth byte is in the middle of a character of a damaged or foreign list).
pub(crate) fn is_https(s: &str) -> bool {
    s.len() > 8 && s.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://"))
}

/// One add-on's file for one computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Download {
    /// an https address, or (in a list read from a file) a path
    pub url: String,
    /// lower-case hex
    pub sha256: String,
    pub size: u64,
    /// Android app 1.17: the oldest version of the phone's app it works in (empty: any)
    pub app: String,
}

/// One entry of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub homepage: String,
    /// the version of the add-on interface it is made for
    pub api: u32,
    /// the oldest version of the player it works in (empty: any)
    pub player: String,
    /// platform → file
    pub files: Vec<(String, Download)>,
}

impl Listed {
    pub fn title(&self) -> String {
        if self.version.is_empty() {
            self.name.clone()
        } else {
            format!("{} {}", self.name, self.version)
        }
    }

    /// Its file for `platform`.
    pub fn file_for(&self, platform: Option<&str>) -> Option<&Download> {
        let p = platform?;
        self.files.iter().find(|(k, _)| k == p).map(|(_, d)| d)
    }
}

/// The list: its entries and how many were left out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Index {
    pub addons: Vec<Listed>,
    pub skipped: usize,
    /// read from a file (its files may be paths, relative to this folder)
    pub folder: Option<PathBuf>,
}

fn text(v: &Value, key: &str, max: usize) -> String {
    let t = v.get(key).and_then(Value::as_str).unwrap_or("").trim();
    t.chars().filter(|c| !c.is_control()).take(max).collect()
}

fn listed_from(v: &Value, local: bool) -> Option<Listed> {
    v.as_object()?;
    let id = v.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    if !addons::valid_id(&id) {
        return None;
    }
    let name = text(v, "name", 80);
    if name.is_empty() {
        return None;
    }
    let api = v.get("api").and_then(Value::as_i64).filter(|n| (1..=u32::MAX as i64).contains(n))? as u32;
    let mut homepage = text(v, "homepage", 300);
    if !is_https(&homepage) && !homepage.starts_with("http://") {
        homepage.clear();
    }
    let mut files = vec![];
    for (key, f) in v.get("files")?.as_object()? {
        let (platform, app) = key.split_once(' ').unwrap_or((key.as_str(), ""));
        let Some(p) = PLATFORMS.iter().find(|p| **p == platform && (app.is_empty() || p.starts_with("android-"))) else { continue };
        let url = f.get("url").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let sha256 = f.get("sha256").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
        let size = f.get("size").and_then(Value::as_i64).unwrap_or(0);
        let url_ok = is_https(&url) || (local && !url.is_empty() && !url.contains("://"));
        if !url_ok || sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        if size <= 0 || size as u64 > MAX_FILE_BYTES {
            return None;
        }
        files.push((p.to_string(), Download { url, sha256, size: size as u64, app: app.chars().filter(|c| !c.is_control()).take(40).collect() }));
    }
    Some(Listed {
        id,
        name,
        version: text(v, "version", 40),
        author: text(v, "author", 80),
        description: text(v, "description", addons::MAX_DESCRIPTION),
        homepage,
        api,
        player: text(v, "player", 40),
        files,
    })
}

/// The list in `text` (`local`: read from a file, so its files may be paths).
pub fn parse_index(text: &str, local: bool) -> Result<Index, String> {
    let v = json::parse(text).map_err(|_| NOT_A_LIST.to_string())?;
    if v.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(NOT_A_LIST.into());
    }
    match v.get("version").and_then(Value::as_i64) {
        Some(FORMAT_VERSION) => {}
        Some(n) if n > FORMAT_VERSION => return Err(NEWER_LIST.into()),
        _ => return Err(NOT_A_LIST.into()),
    }
    let Some(entries) = v.get("addons").and_then(Value::as_array) else { return Err(NOT_A_LIST.into()) };
    let mut index = Index::default();
    for e in entries.iter().take(MAX_LISTED) {
        match listed_from(e, local) {
            Some(l) if !index.addons.iter().any(|x| x.id == l.id) => index.addons.push(l),
            _ => index.skipped += 1,
        }
    }
    index.skipped += entries.len().saturating_sub(MAX_LISTED);
    Ok(index)
}

fn transport_reason(e: &TransportError) -> String {
    match e {
        TransportError::Invalid(e) => format!("the address is not valid ({e})"),
        TransportError::Certificate(e) => format!("the server's certificate could not be verified ({e})"),
        TransportError::Network(e) => format!("the server could not be reached ({e})"),
    }
}

/// GET `url` with the player's name (Err: why, in words that follow "could not be …: ").
fn get(transport: &mut Transport, url: &str) -> Result<Vec<u8>, String> {
    let ua = crate::lyrics::user_agent();
    let (status, _, body) = transport(url, &[("User-Agent", ua.as_str())], TIMEOUT_S).map_err(|e| transport_reason(&e))?;
    if status != 200 {
        return Err(http_status(status));
    }
    Ok(body)
}

/// Reads the list from `source` (an https address, or a file; Err: the sentence to show).
pub fn load(source: &str, transport: &mut Transport) -> Result<Index, String> {
    if is_https(source) {
        let body = get(transport, source).map_err(|why| list_failed(&why))?;
        if body.len() as u64 > MAX_INDEX_BYTES {
            return Err(NOT_A_LIST.into());
        }
        let text = String::from_utf8(body).map_err(|_| NOT_A_LIST.to_string())?;
        return parse_index(&text, false);
    }
    let path = Path::new(source.strip_prefix("file://").unwrap_or(source));
    let text = std::fs::read_to_string(path).map_err(|e| list_failed(&e.to_string()))?;
    let mut index = parse_index(&text, true)?;
    index.folder = Some(path.parent().map(Path::to_path_buf).unwrap_or_default());
    Ok(index)
}

/// The SHA-256 of `data` in lower-case hex.
pub fn sha256_hex(data: &[u8]) -> String {
    let d = ring::digest::digest(&ring::digest::SHA256, data);
    d.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Downloads `listed`'s file for this computer into `dir` (as `<id>.<ext>`), checked against
/// the list's size and SHA-256 (Err: the sentence to show).
pub fn download(listed: &Listed, index: &Index, transport: &mut Transport, dir: &Path) -> Result<PathBuf, String> {
    let failed = |why: &str| download_failed(&listed.name, why);
    let Some(d) = listed.file_for(platform()) else { return Err(NOT_FOR_HERE.into()) };
    let data = if is_https(&d.url) {
        get(transport, &d.url)
    } else {
        // only a list read from a file gives paths, next to it
        let path = index.folder.clone().unwrap_or_default().join(&d.url);
        match std::fs::metadata(&path) {
            Ok(m) if m.len() != d.size => Err(WRONG_SIZE.to_string()),
            Ok(_) => std::fs::read(&path).map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        }
    }
    .map_err(|why| failed(&why))?;
    if data.len() as u64 != d.size {
        return Err(failed(WRONG_SIZE));
    }
    if sha256_hex(&data) != d.sha256 {
        return Err(failed(WRONG_HASH));
    }
    std::fs::create_dir_all(dir).map_err(|e| failed(&e.to_string()))?;
    let out = dir.join(format!("{}{}", listed.id, addons::suffix(crate::vsthost::app_system())));
    std::fs::write(&out, &data).map_err(|e| failed(&e.to_string()))?;
    Ok(out)
}

/// What the browser offers for an entry.
#[derive(Clone, Debug, PartialEq)]
pub enum Offer {
    Install,
    /// installed in an older version (that version)
    Update(String),
    Installed,
    /// no file for this computer
    NotHere,
    /// made for another version of the add-on interface
    OtherInterface(u32),
    /// needs this version of the player or a newer one
    NeedsPlayer(String),
}

/// Whether version `a` is newer than `b` (numbers compared as numbers, the rest as text).
pub fn newer(a: &str, b: &str) -> bool {
    let parts = |s: &str| -> Vec<(u64, String)> {
        s.trim()
            .trim_start_matches(['v', 'V'])
            .split(['.', '-', '+'])
            .map(|p| {
                let digits: String = p.chars().take_while(char::is_ascii_digit).collect();
                (digits.parse().unwrap_or(0), p[digits.len()..].to_string())
            })
            .collect()
    };
    let (x, y) = (parts(a), parts(b));
    for i in 0..x.len().max(y.len()) {
        let p = x.get(i).cloned().unwrap_or((0, String::new()));
        let q = y.get(i).cloned().unwrap_or((0, String::new()));
        if p.0 != q.0 {
            return p.0 > q.0;
        }
        if p.1 != q.1 {
            // "1.0" is newer than "1.0-beta"
            return p.1.is_empty() || (!q.1.is_empty() && p.1 > q.1);
        }
    }
    false
}

/// What to offer for `listed`, given the installed add-on with its id (if any); `app`: the version
/// of the app that asks.
pub fn offer(listed: &Listed, installed: Option<&Manifest>, platform: Option<&str>, app: &str) -> Offer {
    let installable = || {
        if listed.api != API_VERSION {
            return Some(Offer::OtherInterface(listed.api));
        }
        let Some(file) = listed.file_for(platform) else { return Some(Offer::NotHere) };
        if newer(&listed.player, crate::VERSION) {
            return Some(Offer::NeedsPlayer(listed.player.clone()));
        }
        newer(&file.app, app).then(|| Offer::NeedsPlayer(file.app.clone()))
    };
    match installed {
        Some(m) if !newer(&listed.version, &m.version) => Offer::Installed,
        Some(m) => installable().unwrap_or(Offer::Update(m.version.clone())),
        None => installable().unwrap_or(Offer::Install),
    }
}

/// Whether `listed` matches `query` (its name, author or description, any case).
pub fn matches(listed: &Listed, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.is_empty() || [&listed.name, &listed.author, &listed.description].iter().any(|t| t.to_lowercase().contains(&q))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn entry(id: &str, files: &str) -> String {
        format!(r#"{{"id": "{id}", "name": "N {id}", "version": "1.2", "api": 1, "files": {files}}}"#)
    }

    #[test]
    fn the_list_is_checked_and_bad_entries_are_left_out() {
        let good = entry("a.one", &format!(r#"{{"linux-x64": {{"url": "https://x.invalid/a.so", "sha256": "{}", "size": 10}}, "beos-x86": {{}}}}"#, HASH.to_uppercase()));
        let http = entry("a.two", &format!(r#"{{"linux-x64": {{"url": "http://x.invalid/a.so", "sha256": "{HASH}", "size": 10}}}}"#));
        let path = entry("a.three", &format!(r#"{{"linux-x64": {{"url": "a.so", "sha256": "{HASH}", "size": 10}}}}"#));
        let short = entry("a.four", r#"{"linux-x64": {"url": "https://x.invalid/a.so", "sha256": "12", "size": 10}}"#);
        let big = entry("a.five", &format!(r#"{{"linux-x64": {{"url": "https://x.invalid/a.so", "sha256": "{HASH}", "size": 999999999}}}}"#));
        let text = format!(
            r#"{{"format": "{FORMAT}", "version": 1, "addons": [{good}, {http}, {path}, {short}, {big}, {good}, {{"id": "Bad Id", "name": "x", "api": 1, "files": {{}}}}, 3]}}"#
        );
        let index = parse_index(&text, false).unwrap();
        assert_eq!(index.addons.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["a.one"]);
        assert_eq!(index.skipped, 7, "http, a path from the network, a short hash, too big, a repeat, a bad id, not an object");
        let a = &index.addons[0];
        assert_eq!(a.title(), "N a.one 1.2");
        assert_eq!(a.files.len(), 1, "an unknown computer is ignored");
        assert_eq!(a.file_for(Some("linux-x64")).unwrap().sha256, HASH, "kept in lower case");
        assert!(a.file_for(Some("macos-arm64")).is_none() && a.file_for(None).is_none());
        // a list read from a file may give paths
        let local = parse_index(&text, true).unwrap();
        assert_eq!(local.addons.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["a.one", "a.three"]);
        // not a list, a newer list
        assert_eq!(parse_index("[]", false).unwrap_err(), NOT_A_LIST);
        assert_eq!(parse_index(&format!(r#"{{"format": "{FORMAT}", "version": 2, "addons": []}}"#), false).unwrap_err(), NEWER_LIST);
        assert_eq!(parse_index(r#"{"format": "x", "version": 1, "addons": []}"#, false).unwrap_err(), NOT_A_LIST);
        assert_eq!(parse_index(&format!(r#"{{"format": "{FORMAT}", "version": 1, "addons": []}}"#), false).unwrap(), Index::default());
    }

    #[test]
    fn the_list_in_this_repository_can_be_read() {
        // what players up to 2.40 read from GitHub: it must stay a list they can read
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../addons/index.json");
        let index = parse_index(&std::fs::read_to_string(&path).unwrap(), false).unwrap();
        assert_eq!(index.skipped, 0, "every entry of addons/index.json can be read");
        assert!(INDEX_URL.ends_with("/Universal-Music-Player-Addons/main/index.json"));
    }

    #[test]
    fn platforms_versions_and_offers() {
        assert_eq!(platform_of("windows", "x86_64"), Some("windows-x64"));
        assert_eq!(platform_of("macos", "x86_64"), Some("macos-x86_64"));
        assert_eq!(platform_of("linux", "aarch64"), Some("linux-arm64"));
        assert_eq!(platform_of("freebsd", "x86_64"), None);
        assert!(PLATFORMS.contains(&platform().unwrap_or("linux-x64")));
        // 2.38.2: every computer `platform_of()` names can have files in a list (the phone was left out)
        for (os, arch) in [("windows", "x86_64"), ("windows", "aarch64"), ("macos", "aarch64"), ("macos", "x86_64"), ("linux", "x86_64"), ("linux", "aarch64"), ("android", "aarch64")] {
            let here = platform_of(os, arch).unwrap();
            let files = format!(r#"{{"{here}": {{"url": "https://x.invalid/a.so", "sha256": "{HASH}", "size": 10}}}}"#);
            let list = format!(r#"{{"format": "{FORMAT}", "version": 1, "addons": [{}]}}"#, entry("a.one", &files));
            assert_eq!(offer(&parse_index(&list, false).unwrap().addons[0], None, Some(here), crate::VERSION), Offer::Install, "{here}");
        }
        assert!(is_https("HTTPS://x.invalid") && !is_https("https://") && !is_https("http://x.invalid"));
        assert!(!is_https("httpsの配信先") && !is_https("音楽音楽"), "an address that is no address is refused, not a crash");
        assert!(newer("1.10", "1.9") && newer("2", "1.9.9") && newer("1.0", "1.0-beta") && newer("v1.2.1", "1.2"));
        assert!(!newer("1.0", "1.0") && !newer("1.0", "1.0.0") && !newer("1.0-beta", "1.0") && !newer("0.9", "1.0"));
        let text = format!(
            r#"{{"format": "{FORMAT}", "version": 1, "addons": [{}]}}"#,
            entry("a.one", &format!(r#"{{"linux-x64": {{"url": "https://x.invalid/a.so", "sha256": "{HASH}", "size": 10}}}}"#))
        );
        let mut l = parse_index(&text, false).unwrap().addons.remove(0);
        let mut m = Manifest::parse(r#"{"id": "a.one", "name": "N", "version": "1.0"}"#).unwrap();
        let here = Some("linux-x64");
        assert_eq!(offer(&l, None, here, crate::VERSION), Offer::Install);
        assert_eq!(offer(&l, Some(&m), here, crate::VERSION), Offer::Update("1.0".into()));
        m.version = "1.2".into();
        assert_eq!(offer(&l, Some(&m), here, crate::VERSION), Offer::Installed);
        m.version = "2.0".into();
        assert_eq!(offer(&l, Some(&m), here, crate::VERSION), Offer::Installed, "a newer one installed is never replaced by an older one");
        m.version = "1.0".into();
        assert_eq!(offer(&l, None, Some("macos-arm64"), crate::VERSION), Offer::NotHere);
        assert_eq!(offer(&l, Some(&m), Some("macos-arm64"), crate::VERSION), Offer::NotHere);
        l.api = 2;
        assert_eq!(offer(&l, None, here, crate::VERSION), Offer::OtherInterface(2));
        // an add-on for a newer player is shown, but installed and updated only from that version on
        l.api = 1;
        l.player = "999.0.0".into();
        assert_eq!(offer(&l, None, here, crate::VERSION), Offer::NeedsPlayer("999.0.0".into()));
        assert_eq!(offer(&l, Some(&m), here, crate::VERSION), Offer::NeedsPlayer("999.0.0".into()));
        assert_eq!(offer(&l, None, Some("macos-arm64"), crate::VERSION), Offer::NotHere);
        for fine in [crate::VERSION, "2.7.0", ""] {
            l.player = fine.into();
            assert_eq!(offer(&l, None, here, crate::VERSION), Offer::Install, "{fine}");
        }
        assert!(matches(&l, "") && matches(&l, "n A.ONE") && !matches(&l, "zzz"));
    }

    /// Android app 1.17: the phone's app has versions of its own, so its file says which one it
    /// needs.  Apps before 1.17 do not know a name with a version and leave such a file out.
    #[test]
    fn a_file_for_the_phone_says_which_app_it_needs_117() {
        let file = |name: &str| format!(r#""{name}": {{"url": "https://x.invalid/{}.so", "sha256": "{HASH}", "size": 10}}"#, name.replace(' ', "-"));
        let read = |names: &[&str]| {
            let files = format!("{{{}}}", names.iter().map(|n| file(n)).collect::<Vec<_>>().join(", "));
            parse_index(&format!(r#"{{"format": "{FORMAT}", "version": 1, "addons": [{}]}}"#, entry("a.one", &files)), false).unwrap()
        };
        let index = read(&["linux-x64", "android-arm64 1.17.0"]);
        let l = &index.addons[0];
        let phone = Some("android-arm64");
        assert_eq!(l.file_for(phone).map(|f| (f.app.as_str(), f.url.as_str())), Some(("1.17.0", "https://x.invalid/android-arm64-1.17.0.so")));
        for new_enough in ["1.17.0", "1.18.2", "2.0.0"] {
            assert_eq!(offer(l, None, phone, new_enough), Offer::Install, "{new_enough}");
        }
        assert_eq!(offer(l, None, phone, "1.16.0"), Offer::NeedsPlayer("1.17.0".into()), "the app says which version it takes");
        let mut old = Manifest::parse(r#"{"id": "a.one", "name": "N", "version": "1.0"}"#).unwrap();
        assert_eq!(offer(l, Some(&old), phone, "1.17.0"), Offer::Update("1.0".into()));
        assert_eq!(offer(l, Some(&old), phone, "1.16.0"), Offer::NeedsPlayer("1.17.0".into()));
        old.version = "1.2".into();
        assert_eq!(offer(l, Some(&old), phone, "1.16.0"), Offer::Installed, "what is there already stays there");
        // a computer's file has no version: its apps go by `player`
        assert_eq!(offer(l, None, Some("linux-x64"), "2.60.0"), Offer::Install);
        let index = read(&["linux-x64", "windows-x64 3.0.0"]);
        assert_eq!((index.skipped, index.addons[0].files.len()), (0, 1), "not a name of a computer's file");
        // a file for every app is there as well as before
        assert_eq!(offer(&read(&["android-arm64"]).addons[0], None, phone, "1.6.0"), Offer::Install);
    }

    #[test]
    fn the_list_and_the_files_come_through_the_transport_and_are_checked() {
        let dir = std::env::temp_dir().join(format!("rhr-addonindex-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let data = b"not really a library".to_vec();
        let hash = sha256_hex(&data);
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let p = platform().unwrap_or("linux-x64");
        let list = format!(
            r#"{{"format": "{FORMAT}", "version": 1, "addons": [{}, {}]}}"#,
            entry("a.one", &format!(r#"{{"{p}": {{"url": "https://files.invalid/one", "sha256": "{hash}", "size": {}}}}}"#, data.len())),
            entry("a.two", &format!(r#"{{"{p}": {{"url": "https://files.invalid/two", "sha256": "{hash}", "size": {}}}}}"#, data.len()))
        );
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, String)>::new()));
        let seen = asked.clone();
        let (list2, data2) = (list.clone(), data.clone());
        let mut t: Transport = Box::new(move |url: &str, headers: &[(&str, &str)], _: f64| -> Result<crate::lyrics::Answer, TransportError> {
            let ua = headers.iter().find(|h| h.0 == "User-Agent").map(|h| h.1.to_string()).unwrap_or_default();
            seen.lock().unwrap().push((url.to_string(), ua));
            match url {
                "https://list.invalid/index.json" => Ok((200, vec![], list2.clone().into_bytes())),
                "https://files.invalid/one" => Ok((200, vec![], data2.clone())),
                "https://files.invalid/two" => Ok((200, vec![], b"something else entirely".to_vec())),
                "https://down.invalid/index.json" => Err(TransportError::Network("refused".into())),
                _ => Ok((404, vec![], vec![])),
            }
        });
        let index = load("https://list.invalid/index.json", &mut t).unwrap();
        assert_eq!(index.addons.len(), 2);
        assert!(index.folder.is_none());
        let file = download(&index.addons[0], &index, &mut t, &dir).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), data);
        assert_eq!(file.file_name().unwrap().to_string_lossy(), format!("a.one{}", addons::suffix(crate::vsthost::app_system())));
        assert_eq!(download(&index.addons[1], &index, &mut t, &dir).unwrap_err(), download_failed("N a.two", WRONG_SIZE));
        let asked = asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 3, "one request for the list and one per file: {asked:?}");
        assert!(asked.iter().all(|(_, ua)| ua.starts_with(crate::APP_NAME)), "the player names itself: {asked:?}");
        // a missing list and a server that cannot be reached say so
        assert_eq!(load("https://list.invalid/none.json", &mut t).unwrap_err(), list_failed("the server answered with HTTP status 404"));
        assert_eq!(load("https://down.invalid/index.json", &mut t).unwrap_err(), list_failed("the server could not be reached (refused)"));

        // a list in a file, whose files are paths next to it; a changed file is refused
        std::fs::create_dir_all(dir.join("list")).unwrap();
        std::fs::write(dir.join("list/one.bin"), &data).unwrap();
        let mut changed = data.clone();
        changed[0] ^= 1;
        std::fs::write(dir.join("list/two.bin"), &changed).unwrap();
        let local = list.replace("https://files.invalid/one", "one.bin").replace("https://files.invalid/two", "two.bin");
        std::fs::write(dir.join("list/index.json"), &local).unwrap();
        let mut none: Transport =
            Box::new(|_: &str, _: &[(&str, &str)], _: f64| -> Result<crate::lyrics::Answer, TransportError> { panic!("a list in a file needs no network") });
        let index = load(&dir.join("list/index.json").to_string_lossy(), &mut none).unwrap();
        assert_eq!(index.folder.as_deref(), Some(dir.join("list").as_path()));
        let file = download(&index.addons[0], &index, &mut none, &dir.join("got")).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), data);
        assert_eq!(download(&index.addons[1], &index, &mut none, &dir.join("got")).unwrap_err(), download_failed("N a.two", WRONG_HASH));
        assert!(load(&dir.join("list/none.json").to_string_lossy(), &mut none).unwrap_err().starts_with("The list of add-ons could not be loaded: "));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
