//! Add-ons (2.7, issue #13 item 6): programs made for the player that run inside it, as
//! foobar2000's components do (the user's choice of 2026-12-07: native libraries with the
//! player's rights, not a sandbox).  The interface is the `ump-addon` crate
//! (`rust/crates/addon-api`, and its C header `include/ump_addon.h`); `docs/components.md`
//! ("Add-ons") describes it for authors.
//!
//! * An add-on is a `.dll` (Windows), `.dylib` (macOS) or `.so` (Linux) file for the
//!   processor the player runs on, exporting `ump_addon_main` (`ENTRY`).  Its `info` is a
//!   JSON description (`Manifest`): an id, a name, the commands it adds to the songs'
//!   menus and the settings the player draws for it.
//! * Installing: the player asks first (`QUESTION`), then checks the file in a process of
//!   its own (`probe()`: the app's executable with `PROBE_ARG` runs `probe_main()`), so an
//!   add-on that crashes, hangs or is not one is refused with a full sentence; only then it
//!   is copied into the add-ons folder (`folder()`, `<id>-<8 hex digits of its SHA-1>.<ext>`,
//!   so a new version never has the name of a library still loaded) and switched on.
//! * `Addons` is the app's list (`addons.json` in that folder): each add-on that is on
//!   runs in a thread of its own (`Worker`), which loads it, gives it the `start` message
//!   and then the player's messages one at a time; its answers and requests come back
//!   through `Addons::poll()`.  A start that crashed while add-ons were starting
//!   (`GUARD_FILE` still there) switches every add-on off (`GUARD_OFF`).  A loaded library
//!   is never unloaded (threads an add-on started may still run its code).
//! * The player's side of the requests is `Bridge`: what is playing (kept up to date by
//!   the app), and the requests that need the app (play/pause, next, a notice), which
//!   `poll()` hands over.
//! * Second batch (audio): an add-on whose description says `"dsp": true` and that gives a
//!   `process` function gets an `AudioSlot` when it starts; `Addons::audio()` is the chain of
//!   the slots of the add-ons that run (`AudioChain`, in the order of the list), which the
//!   player's decoder calls after the VST plugins.  The slot's lock keeps `close` from
//!   running while `process` does, and a change of the chain or of a sound add-on's settings
//!   gives a new chain (`AudioChain::version`), so the song restarts at its position and the
//!   change is heard at once.
//! * Scenes (2026-12-22): an add-on whose description says `"scene": true` is told when the
//!   user clicks an album (`Addons::album()`, the first such add-on that runs) and answers with
//!   what the player shows then (`addonscene.rs`; `Happening::Scene`).
//! * 2.56: the calls that need an answer of the app (the library, Up Next, playlists and the
//!   rest of the player) wait for it at `Bridge::desk` (`addonreach.rs`), and an add-on that
//!   follows something of it (`Manifest::follows`) is told when it changes (`Addons::tell()`).
//! * 2.60: an add-on with a remote (`Manifest::remote`) is asked for its picture by the server's
//!   threads themselves (`Bridge::remotes`, `addonremote.rs`), not by the app.

use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha1::{Digest, Sha1};
pub use ump_addon::{EntryFn, UmpAddon, UmpHost, API_VERSION, ENTRY, LOG_ERROR, LOG_INFO, LOG_WARNING};

use crate::addonreach::{self as reach, Desk, Listen, Pictures};
use crate::addonremote::Remotes;
use crate::json::{self, Obj, Value};
use crate::vsthost::{app_machine, app_system, arch_name, binary_kind, system_name};

pub const PROBE_ARG: &str = "--addon-probe";
/// The add-ons folder (tests); by default `addons` next to player.json.
pub const ADDONS_ENV: &str = "REALHIRES_ADDONS";
pub const STATE_FILE: &str = "addons.json";
/// There while add-ons are starting: still there at the next start means that one crashed.
pub const GUARD_FILE: &str = "addons-starting";
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(30);
pub const MAX_ADDONS: usize = 32;
pub const MAX_COMMANDS: usize = 16;
pub const MAX_SETTINGS: usize = 32;
pub const MAX_TEXT: usize = 200;
pub const MAX_DESCRIPTION: usize = 1000;
pub const MAX_INFO_BYTES: usize = 256 * 1024;
/// The kinds of settings the player draws for an add-on.
pub const SETTING_KINDS: [&str; 10] = ["text", "number", "toggle", "choice", "file", "folder", "colour", "secret", "note", "button"];
/// The player's requests an add-on can make (`UmpHost::call`), besides those the app answers
/// (`addonreach::ASKS`).
pub const CALLS: [&str; 27] = [
    "version",
    "now_playing",
    "settings",
    "play_pause",
    "play",
    "pause",
    "next",
    "previous",
    "notify",
    // 2.42: going over to another song at a chosen second (`Player::addon_transition()`)
    "transition",
    "cancel_transition",
    // for a stage and the sound that goes with it (`addonstage.rs`)
    "play_song",
    "restart_sound",
    // 2.47: a stage that is the whole screen moves in the song and fills the screen itself
    "seek",
    "full_screen",
    // 2.50: the output devices, and the one the sound comes out of
    "sound_outputs",
    "sound_output",
    "song_data",
    "sound_position",
    "sound_active",
    "save_settings",
    // 2.52: to be told when nobody uses the player while a song plays (`gui/src/addonidle.rs`)
    "idle_after",
    // 2.56: its own folder, covers, pictures it hands over and the sound heard now
    "folders",
    "cover",
    "pixels",
    "sound_now",
    // Android 1.17: whether the app may hear the phone's microphone, and Android's question for it
    "microphone",
];

/// The folder in the add-ons folder that holds each add-on's own files (`folders`).
const DATA_FOLDER: &str = "data";

// ----------------------------------------------------------------------- the texts ---
pub const QUESTION: &str = "An add-on is a program that runs inside the player with the player's rights: it can read and change your files. Install only add-ons you trust.";
pub const NOTE: &str = "Add-ons are programs made for this player (a .dll file on Windows, a .dylib file on macOS, a .so file on Linux). They add pages and commands in the menus, follow what is played or change the sound; each one can be switched off or removed here.";
/// APK 1.1: the note on a phone, where an add-on's song commands are not offered (the user's
/// rule of 2026-12-14: no add-ons in any phone menu), and only the screen of one made for a phone
/// (1.17).
pub const NOTE_ANDROID: &str = "Add-ons are programs made for this player; on Android an add-on is a .so file made for Android on a 64-bit ARM processor. They follow what is played or change the sound, and each one can be switched off or removed here. An add-on made for a phone too, such as Karaoke, has its own screen on the Library page. What an add-on adds to the songs' menus is offered by the desktop version only.";
pub const NONE_YET: &str = "No add-on is installed.";
pub const WRONG_FILE_WINDOWS: &str = "This is not an add-on file: on Windows an add-on is a .dll file.";
pub const WRONG_FILE_MACOS: &str = "This is not an add-on file: on macOS an add-on is a .dylib file.";
pub const WRONG_FILE_LINUX: &str = "This is not an add-on file: on Linux an add-on is a .so file.";
pub const WRONG_FILE_ANDROID: &str = "This is not an add-on file: on Android an add-on is a .so file.";
pub const NO_ENTRY: &str = "This file is not an add-on for this player: it has no ump_addon_main entry point.";
pub const NO_ADDON: &str = "The add-on did not start: its entry point gave nothing back.";
pub const CRASHED: &str = "The add-on crashed while it was being checked, so it was not installed.";
pub const NO_ANSWER: &str = "The check of the add-on ended without an answer, so it was not installed.";
pub const TOO_MANY: &str = "You can install at most 32 add-ons.";
pub const GUARD_OFF: &str = "The player closed while it was starting add-ons last time, so they were switched off. Switch on only the add-ons you trust.";
pub const CHANGED: &str = "The add-on's file was changed after it was installed: install it again.";
pub const NOT_JSON: &str = "it is not JSON text.";
pub const BAD_ID: &str = "its id must be 1 to 64 lower-case letters, digits, dots, hyphens or underscores.";
pub const NO_NAME: &str = "it has no name.";
pub const BAD_COMMANDS: &str = "its commands must be a list of at most 16, each with its own id and a title.";
pub const BAD_SETTINGS: &str = "its settings must be a list of at most 32, each with its own key, a label and a kind (text, number, toggle, choice, file, folder, colour, secret, note or button).";

/// 2.42: why a transition an add-on asks for cannot be set (`transition_json()`).
pub const NOTHING_PLAYING: &str = "No song is playing, so there is nothing to go over from.";
pub const ANOTHER_SONG: &str = "Another song is playing now, so the transition was not set.";
pub const NOT_IN_LIBRARY: &str = "The next song is not in the library.";
pub const SECOND_PASSED: &str = "The song has already played past that second. Choose a later one.";
pub const NOT_ON_NETWORK_PLAYER: &str = "Transitions work only while the songs play on this computer, not on a network player.";

pub fn not_found(file: &str) -> String {
    format!("The add-on file {file} could not be found.")
}
pub fn not_a_library(system: &str) -> String {
    format!("This file is not a program library for {system}, so it cannot be an add-on.")
}
pub fn wrong_arch(arch: &str, app: &str) -> String {
    format!("This add-on is made for {arch}, but the player runs on {app}: it needs an add-on made for {app}.")
}
pub fn load_failed(error: &str) -> String {
    format!("The add-on could not be loaded: {error}")
}
pub fn wrong_api(version: u32) -> String {
    format!("This add-on was made for version {version} of the add-on interface, but this player uses version {API_VERSION}.")
}
pub fn bad_info(why: &str) -> String {
    format!("The add-on's description is not valid: {why}")
}
pub fn hung(seconds: u64) -> String {
    format!("The add-on did not finish its check within {seconds} seconds, so it was not installed.")
}
pub fn probe_failed(error: &str) -> String {
    format!("The add-on could not be checked: {error}")
}
/// 2.7.0: the question for an add-on file the user put into the add-ons folder.
pub fn found_question(file: &str) -> String {
    format!("The add-on file {file} was put into the add-ons folder. Install it? {QUESTION}")
}
pub const FOUND_NOTE: &str = "Add-on files put into the add-ons folder are asked about once when the player starts; until they are installed they are listed here.";
pub fn installed(name: &str) -> String {
    format!("{name} was installed and switched on.")
}
pub fn updated(name: &str, version: &str) -> String {
    format!("{name} was updated to version {version}.")
}
pub fn start_failed(name: &str, why: &str) -> String {
    format!("{name} did not start: {why}")
}
/// Playback info's bit-perfect row while add-ons process the sound (2.7, second batch).
pub fn on_text(names: &[String]) -> String {
    if names.is_empty() {
        String::new()
    } else {
        format!("Add-ons process the sound ({}), so the samples are changed.", names.join(", "))
    }
}
pub fn install_question(file: &str) -> String {
    format!("Install the add-on {file}? {QUESTION}")
}
pub fn remove_question(name: &str) -> String {
    format!("Remove the add-on {name}? Its file is deleted from the add-ons folder.")
}

/// Every fixed text (the translation checks).
pub const FIXED_MESSAGES: [&str; 26] = [
    NOTHING_PLAYING,
    ANOTHER_SONG,
    NOT_IN_LIBRARY,
    SECOND_PASSED,
    NOT_ON_NETWORK_PLAYER,
    QUESTION,
    FOUND_NOTE,
    NOTE,
    NOTE_ANDROID,
    NONE_YET,
    WRONG_FILE_WINDOWS,
    WRONG_FILE_MACOS,
    WRONG_FILE_LINUX,
    WRONG_FILE_ANDROID,
    NO_ENTRY,
    NO_ADDON,
    CRASHED,
    NO_ANSWER,
    TOO_MANY,
    GUARD_OFF,
    CHANGED,
    NOT_JSON,
    BAD_ID,
    NO_NAME,
    BAD_COMMANDS,
    BAD_SETTINGS,
];

// ------------------------------------------------------------------------ the folder ---
/// The add-ons folder: `$REALHIRES_ADDONS`, else `addons` next to player.json.
pub fn folder() -> PathBuf {
    if let Some(dir) = std::env::var_os(ADDONS_ENV).filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    let player = crate::playerstate::default_path();
    player.parent().map(|p| p.join("addons")).unwrap_or_else(|| PathBuf::from("addons"))
}

/// The file name ending of an add-on on `system`.
pub fn suffix(system: &str) -> &'static str {
    match system {
        "windows" => ".dll",
        "macos" => ".dylib",
        _ => ".so",
    }
}

fn wrong_file(system: &str) -> &'static str {
    match system {
        "windows" => WRONG_FILE_WINDOWS,
        "macos" => WRONG_FILE_MACOS,
        "android" => WRONG_FILE_ANDROID,
        _ => WRONG_FILE_LINUX,
    }
}

/// The system the user is told about (APK 1.1): Android on a phone, whose libraries are ELF
/// files as Linux's are (so `app_system()`, which decides the file's kind, says "linux" there).
pub fn shown_system() -> &'static str {
    if cfg!(target_os = "android") {
        "android"
    } else {
        app_system()
    }
}

/// The note of Settings → Add-ons on this system.
pub fn note() -> &'static str {
    if cfg!(target_os = "android") {
        NOTE_ANDROID
    } else {
        NOTE
    }
}

/// Writes the add-on's copy made read-only before anything is written (APK 1.1): Android 14
/// refuses code an app loads itself from a file the app could still change.  Only the phone
/// uses it; the desktop's copies stay as they were.
#[cfg(unix)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn write_read_only(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::remove_file(path); // a read-only one left by a failed copy cannot be opened again
    let mut f = std::fs::File::create(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o444))?;
    f.write_all(data)?;
    f.sync_all()
}

fn write_copy(path: &Path, data: &[u8]) -> std::io::Result<()> {
    #[cfg(target_os = "android")]
    return write_read_only(path, data);
    #[cfg(not(target_os = "android"))]
    std::fs::write(path, data)
}

pub fn file_name(path: &str) -> String {
    Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string())
}

/// Why `path` cannot be an add-on of this player, from its name and first bytes ('' when it
/// may be one; loading it tells the rest).
pub fn check_file(path: &str) -> String {
    let p = Path::new(path);
    if !p.is_file() {
        return not_found(&file_name(path));
    }
    let system = app_system();
    if !path.to_lowercase().ends_with(suffix(system)) {
        return wrong_file(shown_system()).into();
    }
    let head = match std::fs::File::open(p) {
        Ok(f) => {
            use std::io::Read;
            let mut buf = vec![];
            let _ = f.take(65536).read_to_end(&mut buf);
            buf
        }
        Err(e) => return load_failed(&e.to_string()),
    };
    let (kind, cpus) = binary_kind(&head);
    if kind != Some(system) {
        return not_a_library(system_name(shown_system()));
    }
    if cpus.contains(&app_machine()) {
        return String::new();
    }
    wrong_arch(arch_name(cpus.first().copied().unwrap_or("other")), arch_name(app_machine()))
}

// ---------------------------------------------------------------------- the manifest ---
/// A command an add-on adds to the songs' menus, or to others (2.56).
#[derive(Clone, Debug, PartialEq)]
pub struct CommandDef {
    pub id: String,
    pub title: String,
    /// 2.56: where it is offered (`addonreach::PLACES`)
    pub places: Vec<String>,
    /// 2.56: the letter, digit or F key that runs it with Ctrl+Alt (Cmd+Option on a Mac), or ""
    pub key: String,
}

impl CommandDef {
    fn from_json(v: &Value) -> Option<CommandDef> {
        let id = v.get("id").and_then(Value::as_str).filter(|i| valid_id(i))?.to_string();
        let title = Some(text_of(v, "title", 80)).filter(|t| !t.is_empty())?;
        let places = match v.get("for") {
            None => vec!["songs".to_string()],
            Some(w) => named(&reach::PLACES, w),
        };
        let key = text_of(v, "key", 3).to_uppercase();
        let f_key = key.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=12).contains(&n));
        let one = key.len() == 1 && key.chars().all(|c| c.is_ascii_alphanumeric());
        Some(CommandDef { id, title, places, key: if one || f_key { key } else { String::new() } })
    }

    fn to_json(&self) -> Value {
        Obj::new()
            .put("id", self.id.as_str())
            .put("title", self.title.as_str())
            .put_if("for", self.places != ["songs"], || Value::Array(self.places.iter().map(|p| p.as_str().into()).collect()))
            .put_if("key", !self.key.is_empty(), || self.key.as_str().into())
            .build()
    }
}

/// A setting the player draws for an add-on.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingDef {
    pub key: String,
    pub label: String,
    /// one of `SETTING_KINDS`
    pub kind: String,
    pub default: Value,
    /// "choice": the choices
    pub choices: Vec<String>,
    /// "number": the limits
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub help: String,
}

impl SettingDef {
    /// `v` when it suits this setting, else the default.
    pub fn clean(&self, v: Option<&Value>) -> Value {
        let ok = match (self.kind.as_str(), v) {
            // (a text keeps its spaces: a separator or a prefix may be one)
            ("text" | "file" | "folder" | "secret", Some(Value::Str(s))) => {
                Some(Value::Str(s.chars().filter(|c| !c.is_control() || *c == '\n').take(MAX_DESCRIPTION).collect()))
            }
            ("toggle", Some(Value::Bool(b))) => Some(Value::Bool(*b)),
            ("colour", Some(Value::Str(s))) if is_colour(s) => Some(Value::Str(s.to_lowercase())),
            ("choice", Some(Value::Str(s))) if self.choices.contains(s) => Some(Value::Str(s.clone())),
            ("number", Some(n)) => n.as_f64().filter(|f| f.is_finite()).map(|f| {
                let f = self.min.map_or(f, |m| f.max(m));
                let f = self.max.map_or(f, |m| f.min(m));
                Value::Float(f)
            }),
            _ => None,
        };
        ok.unwrap_or_else(|| self.default.clone())
    }

    /// 2.56: a note or a button holds no value.
    pub fn holds_a_value(&self) -> bool {
        !matches!(self.kind.as_str(), "note" | "button")
    }

    fn to_json(&self) -> Value {
        Obj::new()
            .put("key", self.key.as_str())
            .put("label", self.label.as_str())
            .put("kind", self.kind.as_str())
            .put("default", self.default.clone())
            .put_if("choices", !self.choices.is_empty(), || Value::Array(self.choices.iter().map(|c| c.as_str().into()).collect()))
            .put_if("min", self.min.is_some(), || self.min.into())
            .put_if("max", self.max.is_some(), || self.max.into())
            .put_if("help", !self.help.is_empty(), || self.help.as_str().into())
            .build()
    }
}

/// `#rrggbb`.
pub fn is_colour(s: &str) -> bool {
    s.strip_prefix('#').is_some_and(|h| h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()))
}

/// What an add-on says of itself (its `info`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub homepage: String,
    pub commands: Vec<CommandDef>,
    pub settings: Vec<SettingDef>,
    /// it processes audio (`UmpAddon::process`)
    pub dsp: bool,
    /// it shows a scene when an album is clicked (`addonscene.rs`)
    pub scene: bool,
    /// 2.42: it has a window of its own (`addonwindow`), which Settings → Add-ons opens
    pub window: bool,
    /// 2.44: it has a stage over the whole window (`addonstage.rs`)
    pub stage: bool,
    /// 2.52: the name of the icon its entry in the sidebar wears (`icons::named()` in the app)
    pub icon: String,
    /// 2.56: it has a page of its own, or a panel beside the pages (`gui/src/addonpage.rs`)
    pub page: bool,
    pub side: bool,
    /// 2.56: what it is told changes of (`addonreach::TOPICS`)
    pub follows: Vec<String>,
    /// 2.60: paired phones and other computers can work it (`addonremote.rs`)
    pub remote: bool,
    /// Android 1.17: made for a phone too, where its stage is offered then
    pub phone: bool,
}

/// A text without control characters, at most `limit` characters.
fn clip(s: &str, limit: usize) -> String {
    let t: String = s.chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).collect();
    t.trim().chars().take(limit).collect()
}

fn text_of(v: &Value, key: &str, limit: usize) -> String {
    v.get(key).and_then(Value::as_str).map(|s| clip(s, limit)).unwrap_or_default()
}

/// Those of `known` that `v`, a text or a list of them, names.
fn named(known: &[&str], v: &Value) -> Vec<String> {
    let has = |k: &str| v.as_str() == Some(k) || v.as_array().is_some_and(|a| a.iter().any(|x| x.as_str() == Some(k)));
    known.iter().filter(|k| has(k)).map(|k| k.to_string()).collect()
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
        && id.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
}

impl Manifest {
    /// The description an add-on gives (`info`), checked (Err: why it is not valid, a
    /// sentence for `bad_info()`).
    pub fn parse(text: &str) -> Result<Manifest, String> {
        if text.len() > MAX_INFO_BYTES {
            return Err(NOT_JSON.into());
        }
        let v = json::parse(text).map_err(|_| NOT_JSON.to_string())?;
        Manifest::from_json(&v)
    }

    pub fn from_json(v: &Value) -> Result<Manifest, String> {
        if v.as_object().is_none() {
            return Err(NOT_JSON.into());
        }
        let id = v.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        if !valid_id(&id) {
            return Err(BAD_ID.into());
        }
        let name = text_of(v, "name", 80);
        if name.is_empty() {
            return Err(NO_NAME.into());
        }
        let mut commands = vec![];
        match v.get("commands") {
            None | Some(Value::Null) => {}
            Some(Value::Array(items)) if items.len() <= MAX_COMMANDS => {
                for c in items {
                    match CommandDef::from_json(c) {
                        Some(c) if !commands.iter().any(|x: &CommandDef| x.id == c.id) => commands.push(c),
                        _ => return Err(BAD_COMMANDS.into()),
                    }
                }
            }
            _ => return Err(BAD_COMMANDS.into()),
        }
        let mut settings = vec![];
        match v.get("settings") {
            None | Some(Value::Null) => {}
            Some(Value::Array(items)) if items.len() <= MAX_SETTINGS => {
                for s in items {
                    let key = s.get("key").and_then(Value::as_str).unwrap_or("");
                    let kind = s.get("kind").and_then(Value::as_str).unwrap_or("");
                    let label = text_of(s, "label", if kind == "note" { MAX_DESCRIPTION } else { 80 });
                    if !valid_id(key) || label.is_empty() || kind.is_empty() || settings.iter().any(|x: &SettingDef| x.key == key) {
                        return Err(BAD_SETTINGS.into());
                    }
                    // 2.56: a kind of a newer player is left out, as it is in a window
                    if !SETTING_KINDS.contains(&kind) {
                        continue;
                    }
                    let choices: Vec<String> = s
                        .get("choices")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(Value::as_str).map(|c| clip(c, 80)).filter(|c| !c.is_empty()).collect())
                        .unwrap_or_default();
                    if kind == "choice" && choices.is_empty() {
                        return Err(BAD_SETTINGS.into());
                    }
                    let num = |k: &str| s.get(k).and_then(Value::as_f64).filter(|f| f.is_finite());
                    let mut def = SettingDef {
                        key: key.to_string(),
                        label,
                        kind: kind.to_string(),
                        default: Value::Null,
                        choices,
                        min: num("min"),
                        max: num("max"),
                        help: text_of(s, "help", MAX_TEXT),
                    };
                    let fallback = match kind {
                        "text" | "file" | "folder" | "secret" => Value::Str(String::new()),
                        "colour" => Value::Str("#808080".into()),
                        "note" | "button" => Value::Null,
                        "toggle" => Value::Bool(false),
                        "choice" => Value::Str(def.choices[0].clone()),
                        _ => {
                            let low = def.min.map_or(0.0f64, |m| m.max(0.0));
                            Value::Float(def.max.map_or(low, |m| low.min(m)))
                        }
                    };
                    def.default = fallback.clone();
                    def.default = def.clean(s.get("default"));
                    settings.push(def);
                }
            }
            _ => return Err(BAD_SETTINGS.into()),
        }
        Ok(Manifest {
            id,
            name,
            version: text_of(v, "version", 40),
            author: text_of(v, "author", 80),
            description: text_of(v, "description", MAX_DESCRIPTION),
            homepage: text_of(v, "homepage", MAX_TEXT).chars().filter(|c| !c.is_whitespace()).collect(),
            commands,
            settings,
            dsp: v.get("dsp").and_then(Value::as_bool).unwrap_or(false),
            scene: v.get("scene").and_then(Value::as_bool).unwrap_or(false),
            window: v.get("window").and_then(Value::as_bool).unwrap_or(false),
            stage: v.get("stage").and_then(Value::as_bool).unwrap_or(false),
            icon: text_of(v, "icon", 24),
            page: v.get("page").and_then(Value::as_bool).unwrap_or(false),
            side: v.get("side").and_then(Value::as_bool).unwrap_or(false),
            follows: v.get("follows").map(|f| named(&reach::TOPICS, f)).unwrap_or_default(),
            remote: v.get("remote").and_then(Value::as_bool).unwrap_or(false),
            phone: v.get("phone").and_then(Value::as_bool).unwrap_or(false),
        })
    }

    pub fn to_json(&self) -> Value {
        Obj::new()
            .put("id", self.id.as_str())
            .put("name", self.name.as_str())
            .put("version", self.version.as_str())
            .put("author", self.author.as_str())
            .put("description", self.description.as_str())
            .put("homepage", self.homepage.as_str())
            .put("commands", Value::Array(self.commands.iter().map(CommandDef::to_json).collect()))
            .put("settings", Value::Array(self.settings.iter().map(SettingDef::to_json).collect()))
            .put("dsp", self.dsp)
            .put_if("scene", self.scene, || true.into())
            .put_if("window", self.window, || true.into())
            .put_if("stage", self.stage, || true.into())
            .put_if("icon", !self.icon.is_empty(), || self.icon.as_str().into())
            .put_if("page", self.page, || true.into())
            .put_if("side", self.side, || true.into())
            .put_if("follows", !self.follows.is_empty(), || Value::Array(self.follows.iter().map(|t| t.as_str().into()).collect()))
            .put_if("remote", self.remote, || true.into())
            .put_if("phone", self.phone, || true.into())
            .build()
    }

    /// The settings `saved` holds, each checked, with the defaults of the others.
    pub fn clean_settings(&self, saved: Option<&Value>) -> Value {
        let mut o = Obj::new();
        for s in self.settings.iter().filter(|s| s.holds_a_value()) {
            o = o.put(&s.key, s.clean(saved.and_then(|v| v.get(&s.key))));
        }
        o.build()
    }

    /// "Name 1.0" (without the version when it has none).
    pub fn title(&self) -> String {
        if self.version.is_empty() {
            self.name.clone()
        } else {
            format!("{} {}", self.name, self.version)
        }
    }
}

// --------------------------------------------------------------------- loading one ---
/// Loads an add-on's library, which stays loaded for good (threads an add-on started may
/// still run its code after `close`).
fn load_library(path: &str) -> Result<&'static libloading::Library, String> {
    #[cfg(windows)]
    let lib = unsafe {
        use libloading::os::windows as w;
        // the add-on's folder is searched for the libraries it needs
        w::Library::load_with_flags(path, w::LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | w::LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)
            .map(libloading::Library::from)
    };
    #[cfg(not(windows))]
    let lib = unsafe { libloading::Library::new(path) };
    let lib = lib.map_err(|e| {
        let text = e.to_string().split_whitespace().collect::<Vec<_>>().join(" ");
        load_failed(if text.is_empty() { "unknown error" } else { &text })
    })?;
    Ok(Box::leak(Box::new(lib)))
}

/// What the player gives one add-on: its `UmpHost` and the context behind it.
struct HostCtx {
    id: String,
    bridge: Arc<Bridge>,
}

unsafe extern "C" fn host_call(ctx: *mut c_void, request: *const c_char) -> *mut c_char {
    let Some(h) = (ctx as *const HostCtx).as_ref() else { return std::ptr::null_mut() };
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let text = CStr::from_ptr(request).to_string_lossy().into_owned();
    let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h.bridge.answer(&h.id, &text))).unwrap_or(Value::Null);
    let out = json::dumps(&answer, json::Style { ensure_ascii: false, ..json::Style::COMPACT });
    CString::new(out).map(CString::into_raw).unwrap_or(std::ptr::null_mut())
}

unsafe extern "C" fn host_free(_ctx: *mut c_void, text: *mut c_char) {
    if !text.is_null() {
        drop(CString::from_raw(text));
    }
}

unsafe extern "C" fn host_log(ctx: *mut c_void, level: i32, message: *const c_char) {
    if message.is_null() {
        return;
    }
    let id = (ctx as *const HostCtx).as_ref().map(|h| h.id.clone()).unwrap_or_else(|| "?".into());
    let text = clip(&CStr::from_ptr(message).to_string_lossy(), 2000);
    let line = format!("{id}: {text}");
    match level {
        LOG_ERROR => crate::applog::error("addon", &line),
        LOG_WARNING => crate::applog::warning("addon", &line),
        _ => crate::applog::info("addon", &line),
    };
}

/// An add-on that has started: the structure it gave back.
struct Started {
    raw: *const UmpAddon,
    manifest: Manifest,
    /// the host structure and its context, which must live until `close`
    _host: Box<UmpHost>,
    _ctx: Box<HostCtx>,
}

unsafe impl Send for Started {}

impl Started {
    /// Load `path` and call its entry point (Err: why it did not start).
    fn start(path: &str, id: &str, bridge: Arc<Bridge>) -> Result<Started, String> {
        let lib = load_library(path)?;
        let entry: EntryFn = unsafe {
            match lib.get::<EntryFn>(ENTRY.as_bytes()) {
                Ok(f) => *f,
                Err(_) => return Err(NO_ENTRY.into()),
            }
        };
        let mut ctx = Box::new(HostCtx { id: id.to_string(), bridge });
        let host = Box::new(UmpHost {
            api_version: API_VERSION,
            ctx: (&mut *ctx) as *mut HostCtx as *mut c_void,
            call: Some(host_call),
            free_string: Some(host_free),
            log: Some(host_log),
        });
        let raw = unsafe { entry(&*host) };
        if raw.is_null() {
            return Err(NO_ADDON.into());
        }
        let a = unsafe { &*raw };
        if a.api_version != API_VERSION {
            // (an add-on of another version may lay its structure out otherwise: nothing else is read)
            return Err(wrong_api(a.api_version));
        }
        if a.info.is_null() {
            return Err(bad_info(NOT_JSON));
        }
        let info = unsafe { CStr::from_ptr(a.info) }.to_string_lossy().into_owned();
        let manifest = Manifest::parse(&info).map_err(|why| bad_info(&why));
        let started = Started { raw, manifest: Manifest::default(), _host: host, _ctx: ctx };
        match manifest {
            Ok(m) => Ok(Started { manifest: m, ..started }),
            Err(why) => {
                started.close();
                Err(why)
            }
        }
    }

    /// A message to the add-on and its answer (None: it gave none).
    fn handle(&self, message: &str) -> Option<String> {
        let a = unsafe { &*self.raw };
        let handle = a.handle?;
        let text = CString::new(message.replace('\0', " ")).ok()?;
        let answer = unsafe { handle(a.state, text.as_ptr()) };
        if answer.is_null() {
            return None;
        }
        let out = unsafe { CStr::from_ptr(answer) }.to_string_lossy().into_owned();
        if let Some(free) = a.free_string {
            unsafe { free(a.state, answer) };
        }
        Some(out)
    }

    fn close(self) {
        let a = unsafe { &*self.raw };
        if let Some(close) = a.close {
            unsafe { close(a.state) };
        }
    }
}

// --------------------------------------------------------------- the check process ---
/// Load `path` in this process and check it (Err: the reason).  Run in a process of its
/// own (`probe()`), never in the app.
pub fn probe_here(path: &str) -> Result<Manifest, String> {
    let why = check_file(path);
    if !why.is_empty() {
        return Err(why);
    }
    let started = Started::start(path, "?", Arc::new(Bridge::default()))?;
    let manifest = started.manifest.clone();
    started.close();
    Ok(manifest)
}

/// The check's answer as JSON (`{"ok": false, "reason": …}` when it failed).
pub fn probe_json(path: &str) -> Value {
    match probe_here(path) {
        Ok(m) => Obj::new().put("ok", true).put("manifest", m.to_json()).build(),
        Err(why) => Obj::new().put("ok", false).put("reason", why.as_str()).build(),
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn SetErrorMode(mode: u32) -> u32;
}

/// The check's process: `<add-on> <answer file>`; writes the answer (JSON).  The exit code
/// is 0 when the add-on passed, 3 when it was refused, 2 for wrong arguments.
pub fn probe_main(args: &[String]) -> i32 {
    if args.len() != 2 {
        eprintln!("usage: {PROBE_ARG} ADDON ANSWER.json");
        return 2;
    }
    #[cfg(windows)]
    unsafe {
        SetErrorMode(0x0001 | 0x0002 | 0x8000); // a crashing add-on ends the check without an error box
    }
    let answer = probe_json(&args[0]);
    let ok = answer.get("ok").and_then(Value::as_bool) == Some(true);
    let text = json::dumps(&answer, json::Style { ensure_ascii: false, ..json::Style::DEFAULT });
    if std::fs::write(&args[1], text).is_err() {
        return 2;
    }
    if ok {
        0
    } else {
        3
    }
}

static ANSWERS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A copy of an add-on in the app's own storage, which goes when this is dropped: Android's loader
/// takes a library only from there, not from Download or another folder of the user's.
struct OwnCopy(PathBuf);

impl OwnCopy {
    /// None: the file lies below `own` already, as one the app downloaded does.
    fn of(path: &str, own: &Path) -> std::io::Result<Option<OwnCopy>> {
        if Path::new(path).starts_with(own) {
            return Ok(None);
        }
        let n = ANSWERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let copy = OwnCopy(own.join(format!("realhires-addon-{}-{n}{}", std::process::id(), suffix(app_system()))));
        std::fs::copy(path, &copy.0)?;
        Ok(Some(copy))
    }
}

impl Drop for OwnCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Check `path` in a process of its own: `command(add-on, answer)` makes the command that
/// runs `probe_main()` (the app's own executable with `PROBE_ARG`).  Its manifest, or the
/// reason when it fails, crashes or does not finish within `timeout`.  Written to the log.
pub fn probe(path: &str, command: impl FnOnce(&str, &str) -> Command, timeout: Duration) -> Result<Manifest, String> {
    let got = probe_unlogged(path, command, timeout);
    match &got {
        Ok(m) => crate::applog::info("addon", &format!("The add-on {path} passed the check: {} ({})", m.title(), m.id)),
        Err(why) => crate::applog::warning("addon", &format!("The add-on {path} did not pass the check: {why}")),
    };
    got
}

fn probe_unlogged(path: &str, command: impl FnOnce(&str, &str) -> Command, timeout: Duration) -> Result<Manifest, String> {
    let why = check_file(path);
    if !why.is_empty() {
        return Err(why);
    }
    let copy = if cfg!(target_os = "android") {
        OwnCopy::of(path, &std::env::temp_dir()).map_err(|e| load_failed(&e.to_string()))?
    } else {
        None
    };
    let path = &copy.as_ref().map_or(path.into(), |c| c.0.to_string_lossy());
    let answer = std::env::temp_dir().join(format!(
        "realhires-addon-{}-{}.json",
        std::process::id(),
        ANSWERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let answer_text = answer.to_string_lossy().into_owned();
    let _ = std::fs::remove_file(&answer);
    let result = (|| {
        let mut cmd = command(&crate::paths::abspath(path), &answer_text);
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let mut child = cmd.spawn().map_err(|e| probe_failed(&e.to_string()))?;
        let end = Instant::now() + timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(hung(timeout.as_secs_f64().round() as u64));
                }
                Err(e) => return Err(probe_failed(&e.to_string())),
            }
        };
        let data = std::fs::read_to_string(&answer).ok().and_then(|t| json::parse(&t).ok());
        let Some(data @ Value::Object(_)) = data else {
            return Err(if status.success() { NO_ANSWER.into() } else { CRASHED.into() });
        };
        if data.get("ok").and_then(Value::as_bool) == Some(true) {
            return data.get("manifest").ok_or_else(|| NO_ANSWER.to_string()).and_then(|m| Manifest::from_json(m).map_err(|w| bad_info(&w)));
        }
        Err(data.get("reason").and_then(Value::as_str).filter(|r| !r.is_empty()).unwrap_or(NO_ANSWER).to_string())
    })();
    let _ = std::fs::remove_file(&answer);
    result
}

// --------------------------------------------------------------------- the bridge ---
/// A request of an add-on that the app carries out (`Addons::poll()`).
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub addon: String,
    /// one of `CALLS` that needs the app: play_pause, play, pause, next, previous, notify,
    /// transition, cancel_transition, play_song, restart_sound, seek, full_screen, sound_output
    pub call: String,
    /// notify: the text
    pub text: String,
    /// the whole request (transition: `path`, `at`, `from`, `fade` and `leaving`; play_song:
    /// `path` and `position`; seek: `position`; full_screen: `on`)
    pub data: Value,
}

/// The player's side of the add-ons' requests, shared with their threads.
pub struct Bridge {
    /// `{"state": "playing"|"paused"|"stopped", "song": {…}|null, "position": seconds}`, and
    /// when the app said so
    now: Mutex<(Value, Option<Instant>)>,
    /// each add-on's settings
    settings: Mutex<HashMap<String, Value>>,
    requests: Mutex<Vec<Request>>,
    /// the song whose sound the add-ons process now, and the second its block begins at
    sound: Mutex<(String, f64)>,
    /// the add-ons that leave the sound alone for now (`sound_active`), and the settings they
    /// saved (`save_settings`), until `Addons::poll()` takes them over
    idle: Mutex<HashSet<String>>,
    idle_changed: AtomicBool,
    /// 2.52: the add-ons that want to be told when nobody uses the player, and after how many
    /// seconds (`idle_after`)
    waiting: Mutex<HashMap<String, f64>>,
    saved: Mutex<Vec<(String, Value)>>,
    /// 2.50: what lists the output devices (`sound_outputs`), and the one chosen ("": the
    /// system's default)
    outputs: Mutex<Option<Outputs>>,
    output: Mutex<String>,
    /// 2.56: the calls the app answers, the pictures handed over, what is heard now, and the
    /// add-ons folder
    pub desk: Desk,
    pub pictures: Pictures,
    listen: Mutex<Option<Listen>>,
    /// Android 1.17: the phone's microphone (None on a computer), and the lyrics of the songs of
    /// another computer's library while that is in use
    microphone: Mutex<Option<Microphone>>,
    far_lyrics: Mutex<Option<FarLyrics>>,
    /// 2.60: the add-ons with a remote, for the threads that answer paired devices
    pub remotes: Remotes,
    dir: PathBuf,
    /// called after a request was queued (the app repaints)
    wake: Mutex<Option<Box<dyn Fn() + Send>>>,
}

/// Lists the names of the output devices, on the thread of the add-on that asks.
pub type Outputs = Arc<dyn Fn() -> Vec<String> + Send + Sync>;

/// Whether the phone lets the app hear its microphone; first the user is asked for it: never
/// (None), unless they were asked before (false), or because they want it (true).
pub type Microphone = Arc<dyn Fn(Option<bool>) -> bool + Send + Sync>;

/// The synced lyrics of a song of another computer's library ("": it has none; Err: why that
/// computer could not be asked), or None for every other song.
pub type FarLyrics = Arc<dyn Fn(&str) -> Option<Result<String, String>> + Send + Sync>;

impl Default for Bridge {
    fn default() -> Self {
        Bridge {
            now: Mutex::default(),
            settings: Mutex::new(HashMap::new()),
            requests: Mutex::new(vec![]),
            sound: Mutex::default(),
            idle: Mutex::default(),
            idle_changed: AtomicBool::new(false),
            waiting: Mutex::default(),
            saved: Mutex::default(),
            outputs: Mutex::default(),
            output: Mutex::default(),
            desk: Desk::default(),
            pictures: Pictures::default(),
            listen: Mutex::default(),
            microphone: Mutex::default(),
            far_lyrics: Mutex::default(),
            remotes: Remotes::default(),
            dir: folder(),
            wake: Mutex::new(None),
        }
    }
}

impl Bridge {
    pub fn set_now(&self, now: Value) {
        if let Ok(mut n) = self.now.lock() {
            *n = (now, Some(Instant::now()));
        }
    }

    /// 2.60: what plays now: the state, the song or Null, and its second, which goes on while
    /// the app has nothing new to say.
    pub(crate) fn playing(&self) -> (String, Value, f64) {
        let (now, at) = self.now.lock().map(|n| n.clone()).unwrap_or_default();
        let state = now.get("state").and_then(Value::as_str).unwrap_or("stopped").to_string();
        let since = at.filter(|_| state == "playing").map_or(0.0, |t| t.elapsed().as_secs_f64());
        let position = now.get("position").and_then(Value::as_f64).unwrap_or(0.0) + since;
        (state, now.get("song").cloned().unwrap_or(Value::Null), position)
    }

    pub fn set_wake(&self, wake: Box<dyn Fn() + Send>) {
        if let Ok(mut w) = self.wake.lock() {
            *w = Some(wake);
        }
    }

    /// 2.50: what lists the output devices for the add-ons that ask (`sound_outputs`).
    pub fn set_outputs(&self, list: Outputs) {
        if let Ok(mut o) = self.outputs.lock() {
            *o = Some(list);
        }
    }

    /// 2.56: what gives the sound that is heard now (`sound_now`).
    pub fn set_listen(&self, listen: Listen) {
        if let Ok(mut l) = self.listen.lock() {
            *l = Some(listen);
        }
    }

    /// Android 1.17: what asks Android for the microphone (`microphone`).
    pub fn set_microphone(&self, phone: Microphone) {
        if let Ok(mut m) = self.microphone.lock() {
            *m = Some(phone);
        }
    }

    /// Android 1.17: what knows the lyrics of another computer's songs (`song_data`).
    pub fn set_far_lyrics(&self, lyrics: Option<FarLyrics>) {
        if let Ok(mut l) = self.far_lyrics.lock() {
            *l = lyrics;
        }
    }

    /// 2.50: the output device chosen now ("": the system's default).
    pub fn set_output(&self, name: &str) {
        if let Ok(mut o) = self.output.lock() {
            if *o != name {
                *o = name.to_string();
            }
        }
    }

    /// The names an output can be chosen by: the system's default ("") and the devices there are.
    fn output_names(&self) -> Vec<String> {
        let list = self.outputs.lock().ok().and_then(|o| o.clone());
        let mut names = vec![String::new()];
        names.extend(list.map(|l| l()).unwrap_or_default());
        names
    }

    fn set_settings(&self, id: &str, settings: Value) {
        if let Ok(mut s) = self.settings.lock() {
            s.insert(id.to_string(), settings);
        }
    }

    fn wake(&self) {
        if let Ok(w) = self.wake.lock() {
            if let Some(w) = w.as_ref() {
                w();
            }
        }
    }

    fn is_idle(&self, id: &str) -> bool {
        self.idle.lock().is_ok_and(|i| i.contains(id))
    }

    /// Whether the add-on takes part in the sound from now on.
    fn set_idle(&self, id: &str, idle: bool) {
        let changed = self.idle.lock().is_ok_and(|mut i| if idle { i.insert(id.to_string()) } else { i.remove(id) });
        if changed {
            self.idle_changed.store(true, Ordering::Relaxed);
            self.wake();
        }
    }

    /// 2.52: the seconds without a hand on the player after which the add-on wants to be told
    /// (None: never).
    pub fn idle_after(&self, id: &str) -> Option<f64> {
        self.waiting.lock().ok().and_then(|w| w.get(id).copied())
    }

    fn set_idle_after(&self, id: &str, seconds: Option<f64>) {
        if let Ok(mut w) = self.waiting.lock() {
            match seconds {
                Some(s) => w.insert(id.to_string(), s),
                None => w.remove(id),
            };
        }
    }

    pub fn take_requests(&self) -> Vec<Request> {
        self.requests.lock().map(|mut r| std::mem::take(&mut *r)).unwrap_or_default()
    }

    /// The answer to an add-on's request (the JSON text it sent).
    pub fn answer(&self, addon: &str, request: &str) -> Value {
        let Ok(req) = json::parse(request) else {
            return Obj::new().put("error", "The request is not JSON text.").build();
        };
        let call = req.get("call").and_then(Value::as_str).unwrap_or("");
        match call {
            "version" => Obj::new()
                .put("api", API_VERSION)
                .put("player", crate::VERSION)
                .put("language", crate::i18n::language())
                .put("system", shown_system())
                // 2.56: every call this player answers, so that an add-on can ask before it needs one
                .put("can", Value::Array(CALLS.iter().chain(&reach::ASKS).map(|c| (*c).into()).collect()))
                .build(),
            "now_playing" => {
                let now = self.now.lock().map(|n| n.0.clone()).unwrap_or(Value::Null);
                if now.is_null() {
                    Obj::new().put("state", "stopped").put("song", Value::Null).put("position", 0.0).build()
                } else {
                    now
                }
            }
            "settings" => self.settings.lock().ok().and_then(|s| s.get(addon).cloned()).unwrap_or_else(|| Obj::new().build()),
            // a song's synced lyrics (its .lrc file, else those inside it) and the player's FFmpeg
            "song_data" => {
                let path = req.get("path").and_then(Value::as_str).unwrap_or("");
                let far = self.far_lyrics.lock().ok().and_then(|l| l.clone());
                let lyrics = far.and_then(|l| l(path)).unwrap_or_else(|| match crate::lyrics::read_lyrics_file(path) {
                    Some((crate::lyrics::Status::Synced, text, _)) => Ok(text),
                    _ => Ok(String::new()),
                });
                let (lyrics, why) = lyrics.map_or_else(|e| (String::new(), e), |text| (text, String::new()));
                let ffmpeg = crate::probe::tool("ffmpeg").to_string_lossy().into_owned();
                Obj::new().put("lyrics", lyrics).put_if("lyrics_error", !why.is_empty(), || why.into()).put("ffmpeg", ffmpeg).build()
            }
            "sound_position" => {
                let (path, at) = self.sound.lock().map(|s| s.clone()).unwrap_or_default();
                Obj::new().put("path", path).put("position", at).build()
            }
            "sound_active" => {
                self.set_idle(addon, req.get("active").and_then(Value::as_bool) == Some(false));
                Obj::new().put("ok", true).build()
            }
            // 2.52: 0 (or less) ends it
            "idle_after" => {
                let Some(seconds) = req.get("seconds").and_then(Value::as_f64).filter(|s| s.is_finite()) else {
                    return Obj::new().put("error", "idle_after needs seconds.").build();
                };
                self.set_idle_after(addon, (seconds > 0.0).then(|| seconds.clamp(1.0, 86_400.0)));
                self.wake();
                Obj::new().put("ok", true).build()
            }
            "sound_outputs" => {
                let names = self.output_names().into_iter().map(Value::Str).collect();
                let chosen = self.output.lock().map(|o| o.clone()).unwrap_or_default();
                Obj::new().put("outputs", Value::Array(names)).put("output", chosen).build()
            }
            // 2.56: the folder the add-on keeps its own files in, made when it is asked for
            "folders" => {
                let data = self.dir.join(DATA_FOLDER).join(addon);
                match std::fs::create_dir_all(&data) {
                    Ok(()) => Obj::new().put("data", data.to_string_lossy().into_owned()).put("addons", self.dir.to_string_lossy().into_owned()).build(),
                    Err(e) => reach::error(format!("The folder {} could not be made: {e}", data.display())),
                }
            }
            "cover" => {
                let path = req.get("path").and_then(Value::as_str).unwrap_or("");
                let size = req.get("size").and_then(Value::as_f64).filter(|s| s.is_finite()).unwrap_or(256.0).clamp(16.0, 1024.0);
                let png = (!path.is_empty()).then(|| crate::covers::cover_png(&[path.to_string()], size as u32)).flatten();
                let file = png.and_then(|png| {
                    let folder = self.dir.join(DATA_FOLDER).join(addon).join("covers");
                    let name: String = Sha1::digest(&png).iter().take(10).map(|b| format!("{b:02x}")).collect();
                    let file = folder.join(format!("{name}.png"));
                    let there = file.is_file() || (std::fs::create_dir_all(&folder).is_ok() && std::fs::write(&file, &png).is_ok());
                    there.then(|| file.to_string_lossy().into_owned())
                });
                Obj::new().put("file", file.unwrap_or_default()).build()
            }
            // (safe as far as the add-on keeps its word: `Pictures::take()`)
            "pixels" => match unsafe { self.pictures.take(addon, &req) } {
                Ok(()) => {
                    self.wake();
                    reach::done()
                }
                Err(why) => reach::error(why),
            },
            "sound_now" => {
                let listen = self.listen.lock().ok().and_then(|l| l.clone());
                reach::heard_json(listen.and_then(|l| l(reach::frames_for(&req))).as_ref(), &req)
            }
            "microphone" => {
                let phone = self.microphone.lock().ok().and_then(|m| m.clone());
                let ask = match req.get("ask") {
                    Some(v) if v.as_str() == Some("once") => Some(false),
                    Some(v) if v.as_bool() == Some(true) => Some(true),
                    _ => None,
                };
                Obj::new().put("allowed", phone.is_none_or(|m| m(ask))).build()
            }
            call if reach::ASKS.contains(&call) => self.desk.ask(addon, call, &req, || self.wake()),
            "save_settings" => {
                let Some(settings) = req.get("settings").filter(|s| s.as_object().is_some()) else {
                    return Obj::new().put("error", "save_settings needs settings.").build();
                };
                if let Ok(mut s) = self.saved.lock() {
                    s.retain(|s| s.0 != addon);
                    s.push((addon.to_string(), settings.clone()));
                }
                self.wake();
                Obj::new().put("ok", true).build()
            }
            "play_pause" | "play" | "pause" | "next" | "previous" | "notify" | "transition" | "cancel_transition" | "play_song" | "restart_sound" | "seek"
            | "full_screen" | "sound_output" => {
                let text = clip(req.get("text").and_then(Value::as_str).unwrap_or(""), MAX_DESCRIPTION);
                if call == "notify" && text.is_empty() {
                    return Obj::new().put("error", "notify needs a text.").build();
                }
                if call == "sound_output" {
                    let name = req.get("output").and_then(Value::as_str);
                    if !name.is_some_and(|n| self.output_names().iter().any(|o| o == n)) {
                        return Obj::new().put("error", "sound_output needs an output of sound_outputs.").build();
                    }
                }
                if let Ok(mut r) = self.requests.lock() {
                    if r.len() < 100 {
                        r.push(Request { addon: addon.to_string(), call: call.to_string(), text, data: req.clone() });
                    }
                }
                self.wake();
                Obj::new().put("ok", true).build()
            }
            _ => Obj::new().put("error", format!("Unknown call {call:?}.")).build(),
        }
    }
}

/// A song as add-ons see it (commands, playback, now_playing).
pub fn song_json(t: &crate::musiclib::Track) -> Value {
    Obj::new()
        .put("path", t.path.as_str())
        .put("title", t.display_title())
        .put("artist", t.artist.as_str())
        .put("album", t.album.as_str())
        .put("album_artist", t.album_artist.as_str())
        .put("genre", &*t.genre_field())
        .put("composer", t.composer.as_str())
        .put("year", t.year.as_str())
        .put("track", t.track)
        .put("disc", t.disc)
        .put("duration", t.duration)
        .build()
}

/// 2.42: the message about a transition the add-on asked for: `state` set, started (the other
/// song is heard now), cancelled, refused or failed, the last two with the reason (`error`, in
/// the player's language).
pub fn transition_json(state: &str, song: Value, error: &str) -> Value {
    Obj::new()
        .put("type", "transition")
        .put("state", state)
        .put("song", song)
        .put_if("error", !error.is_empty(), || error.into())
        .build()
}

/// A song that is not in the library: its path and file name only.
pub fn path_json(path: &str) -> Value {
    Obj::new().put("path", path).put("title", crate::paths::stem(path)).build()
}

// --------------------------------------------------------------------- the workers ---
enum Job {
    /// a message, and what its answer is for
    Message(String, Want),
    /// an album was clicked (its message, and the click's number)
    Album(String, u64),
    /// 2.60: a paired device asks for its remote, and waits for the picture
    Remote(String, Sender<Value>),
    Close,
}

/// What the answer to a message is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Want {
    Nothing,
    /// all it holds: the user did something in the add-on
    Everything,
    /// 2.42: only a window that is open, brought up to date
    Update,
    /// 2.52: whether its stage comes, now that nobody uses the player
    Idle,
    /// 2.60: all it holds: the user did something on a paired device
    Afar,
}

/// What comes back from the add-ons' threads.
enum Event {
    /// it started (with its audio slot when it processes the sound) or did not
    Started(String, Result<(Manifest, Option<Arc<AudioSlot>>), String>),
    Answer(String, String, Want),
    /// the answer to an album's click, with the click's number
    Scene(String, u64, String),
}

// ------------------------------------------------------------------ the audio (batch 2) ---
#[derive(Clone, Copy)]
struct ProcessFn {
    state: *mut c_void,
    f: unsafe extern "C" fn(*mut c_void, *mut f32, u32, u32, u32),
}

// (the add-on promises that `process` may be called from another thread than `handle`)
unsafe impl Send for ProcessFn {}

/// One add-on's audio processing, shared by its thread (which closes the add-on) and the
/// player's decoder (which calls `process`).  Its lock is held during `process`, so `close`
/// never runs in the middle of it; after `shut()` it does nothing.
pub struct AudioSlot {
    pub id: String,
    pub name: String,
    gate: Mutex<Option<ProcessFn>>,
    /// (asked without the lock: 2.56, `process` may wait for a `handle` that waits for the app)
    open: AtomicBool,
}

impl AudioSlot {
    fn new(id: &str, name: &str, f: ProcessFn) -> AudioSlot {
        AudioSlot { id: id.to_string(), name: name.to_string(), gate: Mutex::new(Some(f)), open: AtomicBool::new(true) }
    }

    /// Whether the add-on processed `samples` (false once it is closed).
    fn process(&self, samples: &mut [f32], channels: u32, rate: u32) -> bool {
        let Ok(gate) = self.gate.lock() else { return false };
        let Some(p) = *gate else { return false };
        let frames = (samples.len() / channels as usize) as u32;
        reach::in_sound(|| unsafe { (p.f)(p.state, samples.as_mut_ptr(), frames, channels, rate) });
        true
    }

    /// No more `process` calls (waits for one that runs).
    fn shut(&self) {
        self.open.store(false, Ordering::Release);
        if let Ok(mut gate) = self.gate.lock() {
            *gate = None;
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::Acquire)
    }
}

/// The add-ons that process the sound, in the order of the list (`Addons::audio()`): what
/// the player's decoder runs after the VST plugins.
pub struct AudioChain {
    slots: Vec<Arc<AudioSlot>>,
    bridge: Arc<Bridge>,
    /// a new number for every change of the chain or of its add-ons' settings
    pub version: u64,
}

impl AudioChain {
    /// The add-ons' names, for Playback info.
    pub fn names(&self) -> Vec<String> {
        self.slots.iter().filter(|s| s.is_open()).map(|s| s.name.clone()).collect()
    }

    /// Which song and second the next block `process()` gets begins at (`sound_position`).
    pub fn at(&self, path: &str, second: f64) {
        if let Ok(mut s) = self.bridge.sound.lock() {
            if s.0 != path {
                s.0 = path.to_string();
            }
            s.1 = second;
        }
    }

    /// Runs every add-on on `samples` (interleaved, `channels` per frame, at `rate` Hz), then
    /// makes NaN silent and an infinity full scale.
    pub fn process(&self, samples: &mut [f32], channels: u32, rate: u32) {
        if channels == 0 || samples.len() < channels as usize {
            return;
        }
        let whole = samples.len() - samples.len() % channels as usize;
        let mut any = false;
        for s in &self.slots {
            any |= s.process(&mut samples[..whole], channels, rate);
        }
        if any {
            for v in samples.iter_mut() {
                if v.is_nan() {
                    *v = 0.0;
                } else if v.is_infinite() {
                    *v = v.signum();
                }
            }
        }
    }
}

struct Worker {
    tx: Sender<Job>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn spawn_worker(path: String, id: String, start: Value, bridge: Arc<Bridge>, events: Sender<Event>, wake: Arc<dyn Fn() + Send + Sync>) -> Worker {
    let (tx, rx) = channel::<Job>();
    let name = format!("addon-{id}");
    let thread = std::thread::Builder::new()
        .name(name)
        .spawn(move || {
            let started = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Started::start(&path, &id, bridge)))
                .unwrap_or_else(|_| Err(load_failed("the player's side failed")));
            let started = match started {
                Ok(s) if s.manifest.id != id => {
                    s.close();
                    Err(CHANGED.to_string())
                }
                other => other,
            };
            let mut slot: Option<Arc<AudioSlot>> = None;
            let started = match started {
                Ok(s) => {
                    let msg = json::dumps(&start, json::Style { ensure_ascii: false, ..json::Style::COMPACT });
                    s.handle(&msg);
                    // batch 2: an add-on that processes the sound gets its slot after `start`
                    let a = unsafe { &*s.raw };
                    if let (true, Some(f)) = (s.manifest.dsp, a.process) {
                        slot = Some(Arc::new(AudioSlot::new(&id, &s.manifest.name, ProcessFn { state: a.state, f })));
                    }
                    let _ = events.send(Event::Started(id.clone(), Ok((s.manifest.clone(), slot.clone()))));
                    wake();
                    s
                }
                Err(why) => {
                    let _ = events.send(Event::Started(id.clone(), Err(why)));
                    wake();
                    return;
                }
            };
            while let Ok(job) = rx.recv() {
                match job {
                    Job::Message(text, want) => {
                        let answer = started.handle(&text);
                        if want != Want::Nothing {
                            let _ = events.send(Event::Answer(id.clone(), answer.unwrap_or_default(), want));
                            wake();
                        }
                    }
                    Job::Album(text, click) => {
                        let answer = started.handle(&text).unwrap_or_default();
                        let _ = events.send(Event::Scene(id.clone(), click, answer));
                        wake();
                    }
                    Job::Remote(text, device) => {
                        let answer = started.handle(&text).and_then(|a| json::parse(&a).ok()).unwrap_or(Value::Null);
                        let (picture, rest) = crate::addonremote::parts(answer);
                        let _ = device.send(picture);
                        if let Some(rest) = rest {
                            let rest = json::dumps(&rest, json::Style { ensure_ascii: false, ..json::Style::COMPACT });
                            let _ = events.send(Event::Answer(id.clone(), rest, Want::Afar));
                            wake();
                        }
                    }
                    Job::Close => break,
                }
            }
            if let Some(slot) = &slot {
                slot.shut(); // (waits for a `process` that runs)
            }
            started.close();
        })
        .ok();
    Worker { tx, thread }
}

// ----------------------------------------------------------------------- the list ---
/// An installed add-on (`addons.json`).
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// the file in the add-ons folder
    pub file: String,
    pub on: bool,
    pub settings: Value,
    pub manifest: Manifest,
    /// 2.56: the ids of the playlists it made, which it may also change
    pub playlists: Vec<String>,
}

impl Entry {
    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    fn to_json(&self) -> Value {
        Obj::new()
            .put("file", self.file.as_str())
            .put("on", self.on)
            .put("settings", self.settings.clone())
            .put("manifest", self.manifest.to_json())
            .put_if("playlists", !self.playlists.is_empty(), || Value::Array(self.playlists.iter().map(|p| p.as_str().into()).collect()))
            .build()
    }

    fn from_json(v: &Value) -> Option<Entry> {
        let manifest = Manifest::from_json(v.get("manifest")?).ok()?;
        let file = v.get("file").and_then(Value::as_str)?.to_string();
        if file.contains(['/', '\\']) || !file.to_lowercase().ends_with(suffix(app_system())) {
            return None;
        }
        Some(Entry {
            file,
            on: v.get("on").and_then(Value::as_bool).unwrap_or(false),
            settings: manifest.clean_settings(v.get("settings")),
            manifest,
            playlists: v.get("playlists").and_then(Value::as_array).map(|p| p.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default(),
        })
    }
}

/// How an add-on is doing now.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Off,
    Starting,
    Running,
    /// it did not start: why
    Failed(String),
}

/// What the app is told by `Addons::poll()`.
#[derive(Clone, Debug, PartialEq)]
pub enum Happening {
    /// an add-on's answer (`{"notice", "clipboard", "error", "window"}`), with its id and name;
    /// `update`: to a message of the player's own, so only an open window follows it; `idle`
    /// (2.52): to `addonstage::idle_json()`, so only its stage may come
    Answer { id: String, name: String, answer: Value, update: bool, idle: bool, afar: bool },
    /// a request that needs the app, with the add-on's name
    Request { name: String, request: Request },
    /// an add-on did not start (the sentence, already with its name)
    Failed(String),
    /// what to show for the album click with this number (None: nothing)
    Scene { click: u64, scene: Option<crate::addonscene::Scene> },
}

/// The installed add-ons and those running.
pub struct Addons {
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
    pub bridge: Arc<Bridge>,
    /// a sentence for the Add-ons settings (the start guard's)
    pub note: String,
    status: HashMap<String, Status>,
    workers: HashMap<String, Worker>,
    starting: HashSet<String>,
    events_tx: Sender<Event>,
    events_rx: Receiver<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// what the add-ons were last told about playback (so a change is told once)
    told: String,
    /// batch 2: the audio slots of the add-ons that run and process the sound
    slots: HashMap<String, Arc<AudioSlot>>,
    /// the chain made of them (`audio()`), made again when `audio_version` changes
    chain: Option<Arc<AudioChain>>,
    audio_version: u64,
    /// 2.7.0: the files put into the folder that the user was asked about ("name|size")
    asked: HashSet<String>,
}

/// 2.7.0: an add-on file the user put into the add-ons folder, not installed yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: String,
    pub file: String,
    /// the user was asked about it before (at a start)
    pub asked: bool,
}

/// Whether `name` is a file name the list gives its copies (`<id>-<8 hex digits><ext>`).
fn is_ours(name: &str, ext: &str) -> bool {
    name.strip_suffix(ext)
        .and_then(|stem| stem.rsplit_once('-'))
        .is_some_and(|(id, h)| valid_id(id) && h.len() == 8 && h.chars().all(|c| c.is_ascii_hexdigit()))
}

impl Addons {
    /// The add-ons of `dir` (none is started yet: `start()`).  A start that crashed while
    /// add-ons were starting switches them all off.
    pub fn open(dir: &Path) -> Addons {
        let (events_tx, events_rx) = channel();
        let mut a = Addons {
            dir: dir.to_path_buf(),
            entries: vec![],
            bridge: Arc::new(Bridge { dir: dir.to_path_buf(), ..Default::default() }),
            note: String::new(),
            status: HashMap::new(),
            workers: HashMap::new(),
            starting: HashSet::new(),
            events_tx,
            events_rx,
            wake: Arc::new(|| {}),
            told: String::new(),
            slots: HashMap::new(),
            chain: None,
            audio_version: 0,
            asked: HashSet::new(),
        };
        let read = crate::keepfile::load(&dir.join(STATE_FILE));
        // 2.38.1: without a list that can be read, the folder's files are not leftovers
        let lost = read == crate::keepfile::Loaded::Lost;
        let data = read.value();
        if let Some(keys) = data.as_ref().and_then(|d| d.get("asked")).and_then(Value::as_array) {
            a.asked = keys.iter().filter_map(Value::as_str).map(str::to_string).collect();
        }
        if let Some(items) = data.as_ref().and_then(|d| d.get("addons")).and_then(Value::as_array) {
            for item in items {
                if let Some(e) = Entry::from_json(item) {
                    if !a.entries.iter().any(|x| x.id() == e.id()) && a.entries.len() < MAX_ADDONS {
                        a.entries.push(e);
                    }
                }
            }
        }
        let guard = dir.join(GUARD_FILE);
        if guard.exists() {
            let _ = std::fs::remove_file(&guard);
            if a.entries.iter().any(|e| e.on) {
                for e in a.entries.iter_mut() {
                    e.on = false;
                }
                a.note = GUARD_OFF.into();
                crate::applog::warning("addon", GUARD_OFF);
                a.save();
            }
        }
        for e in &a.entries {
            a.bridge.set_settings(e.id(), e.settings.clone());
        }
        if !lost {
            a.clean_folder();
        }
        a
    }

    /// Called when an add-on's answer or request arrives (the app repaints).
    pub fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        let w = wake.clone();
        self.bridge.set_wake(Box::new(move || w()));
        self.bridge.desk.open();
        self.wake = wake;
    }

    pub fn save(&self) {
        let data = Obj::new()
            .put("version", 1i64)
            .put("addons", Value::Array(self.entries.iter().map(Entry::to_json).collect()))
            .put("asked", {
                let mut keys: Vec<&String> = self.asked.iter().collect();
                keys.sort();
                Value::Array(keys.into_iter().map(|k| Value::Str(k.clone())).collect())
            })
            .build();
        let text = json::dumps(&data, json::Style::PRETTY);
        if let Err(e) = crate::keepfile::save(&self.dir.join(STATE_FILE), &text) {
            crate::applog::warning("addon", &format!("The list of add-ons could not be saved: {e}"));
        }
    }

    /// Deletes the files of add-ons that were removed or replaced (a loaded one could not
    /// be deleted then); only names this list gives (`<id>-<8 hex digits>.<ext>`).
    fn clean_folder(&self) {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return };
        let ext = suffix(app_system());
        let used: HashSet<&str> = self.entries.iter().map(|e| e.file.as_str()).collect();
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if is_ours(&name, ext) && !used.contains(name.as_str()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    fn found_key(name: &str, size: u64) -> String {
        format!("{name}|{size}")
    }

    /// 2.7.0: the add-on files the user put into the add-ons folder (named otherwise than the
    /// copies the list makes), by name.  Installing one (`install()`) takes it out of the folder.
    pub fn found(&self) -> Vec<Found> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return vec![] };
        let ext = suffix(app_system());
        let mut out = vec![];
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let is_file = e.file_type().is_ok_and(|t| t.is_file());
            if !is_file || name.starts_with('.') || !name.to_lowercase().ends_with(ext) || is_ours(&name, ext) {
                continue;
            }
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            let asked = self.asked.contains(&Self::found_key(&name, size));
            out.push(Found { path: e.path().to_string_lossy().into_owned(), file: name, asked });
        }
        out.sort_by(|a, b| a.file.to_lowercase().cmp(&b.file.to_lowercase()));
        out
    }

    /// 2.7.0: the user was asked about this found file (not asked again at the next start).
    pub fn mark_asked(&mut self, found: &Found) {
        let size = std::fs::metadata(&found.path).map(|m| m.len()).unwrap_or(0);
        if self.asked.insert(Self::found_key(&found.file, size)) {
            self.save();
        }
    }

    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id() == id)
    }

    pub fn status(&self, id: &str) -> Status {
        self.status.get(id).cloned().unwrap_or(Status::Off)
    }

    pub fn path_of(&self, e: &Entry) -> String {
        self.dir.join(&e.file).to_string_lossy().into_owned()
    }

    /// Starts every add-on that is on (once, when the app starts).
    pub fn start(&mut self) {
        let ids: Vec<String> = self.entries.iter().filter(|e| e.on).map(|e| e.id().to_string()).collect();
        for id in ids {
            self.start_one(&id);
        }
    }

    fn start_one(&mut self, id: &str) {
        let Some(e) = self.entry(id).cloned() else { return };
        if self.workers.contains_key(id) {
            return;
        }
        if self.starting.is_empty() {
            let _ = std::fs::create_dir_all(&self.dir);
            let _ = std::fs::write(self.dir.join(GUARD_FILE), "starting add-ons\n");
        }
        self.starting.insert(id.to_string());
        self.bridge.desk.reopen(id);
        let start = Obj::new()
            .put("type", "start")
            .put("settings", e.settings.clone())
            .put("player", crate::VERSION)
            .put("language", crate::i18n::language())
            .build();
        let w = spawn_worker(self.path_of(&e), id.to_string(), start, self.bridge.clone(), self.events_tx.clone(), self.wake.clone());
        self.workers.insert(id.to_string(), w);
        self.status.insert(id.to_string(), Status::Starting);
    }

    fn started(&mut self, id: &str) {
        if self.starting.remove(id) && self.starting.is_empty() {
            let _ = std::fs::remove_file(self.dir.join(GUARD_FILE));
        }
    }

    fn stop_one(&mut self, id: &str, wait: Duration) {
        self.bridge.desk.close(id); // (it may be waiting for this very thread)
        self.bridge.pictures.forget(id);
        self.bridge.remotes.remove(id);
        self.started(id);
        self.forget_slot(id);
        self.bridge.set_idle(id, false);
        self.bridge.set_idle_after(id, None);
        if let Some(mut w) = self.workers.remove(id) {
            let _ = w.tx.send(Job::Close);
            if let Some(t) = w.thread.take() {
                let end = Instant::now() + wait;
                while !t.is_finished() && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
        self.status.insert(id.to_string(), Status::Off);
    }

    /// Switches an add-on on (it starts) or off (it is closed).
    pub fn set_on(&mut self, id: &str, on: bool) {
        let Some(e) = self.entries.iter_mut().find(|e| e.id() == id) else { return };
        if e.on == on && (on == self.workers.contains_key(id)) {
            return;
        }
        e.on = on;
        self.save();
        if on {
            self.start_one(id);
        } else {
            self.stop_one(id, Duration::from_secs(1));
        }
        if on {
            self.note.clear();
        }
    }

    /// Installs the add-on file `src`, which passed `probe()` with `manifest`: copied into
    /// the folder, switched on and started.  Ok: the sentence for the user.
    pub fn install(&mut self, src: &str, manifest: Manifest) -> Result<String, String> {
        let old = self.entry(&manifest.id).cloned();
        if old.is_none() && self.entries.len() >= MAX_ADDONS {
            return Err(TOO_MANY.into());
        }
        let data = std::fs::read(src).map_err(|e| load_failed(&e.to_string()))?;
        let hash: String = Sha1::digest(&data).iter().take(4).map(|b| format!("{b:02x}")).collect();
        let file = format!("{}-{hash}{}", manifest.id, suffix(app_system()));
        std::fs::create_dir_all(&self.dir).map_err(|e| load_failed(&e.to_string()))?;
        let target = self.dir.join(&file);
        if !target.exists() {
            let tmp = self.dir.join(format!(".{file}.tmp"));
            write_copy(&tmp, &data).map_err(|e| load_failed(&e.to_string()))?;
            if let Err(e) = std::fs::rename(&tmp, &target) {
                let _ = std::fs::remove_file(&tmp);
                return Err(load_failed(&e.to_string()));
            }
        }
        let id = manifest.id.clone();
        let (title, name, version) = (manifest.title(), manifest.name.clone(), manifest.version.clone());
        if old.is_some() {
            self.stop_one(&id, Duration::from_secs(2));
        }
        let settings = manifest.clean_settings(old.as_ref().map(|o| &o.settings));
        let playlists = old.as_ref().map(|o| o.playlists.clone()).unwrap_or_default();
        let entry = Entry { file: file.clone(), on: true, settings: settings.clone(), manifest, playlists };
        match self.entries.iter_mut().find(|e| e.id() == id) {
            Some(e) => *e = entry,
            None => self.entries.push(entry),
        }
        self.bridge.set_settings(&id, settings);
        self.save();
        // 2.7.0: a file the user put into the add-ons folder is now its copy there
        let src_path = Path::new(src);
        if src_path.parent() == Some(self.dir.as_path()) && src_path != target.as_path() {
            if let Some(name) = src_path.file_name().map(|n| n.to_string_lossy().into_owned()) {
                if !is_ours(&name, suffix(app_system())) {
                    let _ = std::fs::remove_file(src_path);
                }
            }
        }
        if let Some(o) = &old {
            if o.file != file {
                let _ = std::fs::remove_file(self.dir.join(&o.file)); // a loaded one goes at the next start
            }
        }
        self.note.clear();
        self.start_one(&id);
        crate::applog::info("addon", &format!("The add-on {title} ({id}) was installed as {file}."));
        Ok(if old.is_some() { updated(&name, if version.is_empty() { "?" } else { &version }) } else { installed(&name) })
    }

    /// Removes an add-on: it is closed and its file deleted.
    pub fn remove(&mut self, id: &str) {
        let Some(i) = self.entries.iter().position(|e| e.id() == id) else { return };
        self.stop_one(id, Duration::from_secs(1));
        let e = self.entries.remove(i);
        self.status.remove(id);
        self.save();
        let _ = std::fs::remove_file(self.dir.join(&e.file)); // a loaded one goes at the next start
        crate::applog::info("addon", &format!("The add-on {} ({id}) was removed.", e.manifest.title()));
    }

    /// Changes one of an add-on's settings; a running add-on is told.
    pub fn set_setting(&mut self, id: &str, key: &str, value: Value) {
        let Some(e) = self.entries.iter_mut().find(|e| e.id() == id) else { return };
        let Some(def) = e.manifest.settings.iter().find(|s| s.key == key) else { return };
        let value = def.clean(Some(&value));
        if e.settings.get(key) == Some(&value) {
            return;
        }
        if let Value::Object(items) = &mut e.settings {
            match items.iter_mut().find(|(k, _)| k == key) {
                Some(item) => item.1 = value,
                None => items.push((key.to_string(), value)),
            }
        }
        let settings = e.settings.clone();
        self.bridge.set_settings(id, settings.clone());
        self.save();
        let msg = Obj::new().put("type", "settings").put("settings", settings).build();
        self.send(id, &msg, self.follows(id));
        // batch 2: the song restarts at its position, so a sound add-on's change is heard at once
        // (the message is sent first: the add-on has it before the samples decoded again)
        if self.slots.contains_key(id) {
            self.audio_changed();
        }
    }

    /// The settings an add-on changed itself (`save_settings`; the ones left out stay): kept,
    /// and not told to it again.
    fn keep_settings(&mut self, id: &str, changed: &Value) {
        let Some(e) = self.entries.iter_mut().find(|e| e.id() == id) else { return };
        let mut all: Vec<(String, Value)> = e.settings.as_object().cloned().unwrap_or_default().into_iter().collect();
        for (k, v) in changed.as_object().cloned().unwrap_or_default() {
            match all.iter_mut().find(|a| a.0 == k) {
                Some(a) => a.1 = v,
                None => all.push((k, v)),
            }
        }
        let settings = e.manifest.clean_settings(Some(&Value::Object(all)));
        if settings != e.settings {
            e.settings = settings.clone();
            self.bridge.set_settings(id, settings);
            self.save();
        }
    }

    /// The add-ons that process the sound now, in the order of the list (None: none does).
    /// The same chain until one starts, stops or changes a setting.
    pub fn audio(&mut self) -> Option<Arc<AudioChain>> {
        if self.slots.is_empty() {
            return None;
        }
        if self.chain.as_ref().is_none_or(|c| c.version != self.audio_version) {
            let on = |id: &str| self.slots.get(id).filter(|_| !self.bridge.is_idle(id)).cloned();
            let slots: Vec<Arc<AudioSlot>> = self.entries.iter().filter_map(|e| on(e.id())).collect();
            self.chain = Some(Arc::new(AudioChain { slots, bridge: self.bridge.clone(), version: self.audio_version }));
        }
        // (one whose add-ons all leave the sound alone is none: the samples stay as they are)
        self.chain.clone().filter(|c| !c.slots.is_empty())
    }

    /// Whether this add-on processes the sound now.
    pub fn processes_sound(&self, id: &str) -> bool {
        self.slots.contains_key(id)
    }

    fn audio_changed(&mut self) {
        self.audio_version += 1;
        self.chain = None;
    }

    fn forget_slot(&mut self, id: &str) {
        if self.slots.remove(id).is_some() {
            self.audio_changed();
        }
    }

    /// Back to an add-on's default settings.
    pub fn reset_settings(&mut self, id: &str) {
        let Some(e) = self.entries.iter().find(|e| e.id() == id) else { return };
        let defaults = e.manifest.clean_settings(None);
        for (k, v) in defaults.as_object().cloned().unwrap_or_default() {
            self.set_setting(id, &k, v);
        }
    }

    /// A message to an add-on that runs (`want`: what its answer, which comes through `poll()`, is for).
    pub fn send(&self, id: &str, message: &Value, want: Want) -> bool {
        let Some(w) = self.workers.get(id) else { return false };
        if self.status(id) != Status::Running && self.status(id) != Status::Starting {
            return false;
        }
        let text = json::dumps(message, json::Style { ensure_ascii: false, ..json::Style::COMPACT });
        w.tx.send(Job::Message(text, want)).is_ok()
    }

    /// 2.56: the add-on `id` made the playlist, so it may change it too (kept in the list's file).
    pub fn made_playlist(&mut self, id: &str, playlist: &str) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.id() == id) {
            e.playlists.push(playlist.to_string());
            self.save();
        }
    }

    pub fn made(&self, id: &str, playlist: &str) -> bool {
        self.entry(id).is_some_and(|e| e.playlists.iter().any(|p| p == playlist))
    }

    /// 2.56: tells the add-ons that follow `topic` (`Manifest::follows`).
    pub fn tell(&self, topic: &str, message: &Value) {
        for e in self.entries.iter().filter(|e| e.manifest.follows.iter().any(|t| t == topic)) {
            self.send(e.id(), message, Want::Update);
        }
    }

    /// 2.56: what the add-ons that run follow.
    pub fn followed(&self) -> HashSet<&str> {
        let runs = self.entries.iter().filter(|e| self.status(e.id()) == Status::Running);
        runs.flat_map(|e| e.manifest.follows.iter().map(String::as_str)).collect()
    }

    /// The commands of the add-ons that run, for the songs' menus: (add-on id, add-on name,
    /// command id, title).
    pub fn commands(&self) -> Vec<(String, String, String, String)> {
        self.commands_for("songs")
    }

    /// 2.56: ... for the menus of `place` (`addonreach::PLACES`).
    pub fn commands_for(&self, place: &str) -> Vec<(String, String, String, String)> {
        let mut out = vec![];
        for e in &self.entries {
            if self.status(e.id()) == Status::Running {
                for c in e.manifest.commands.iter().filter(|c| c.places.iter().any(|p| p == place)) {
                    out.push((e.id().to_string(), e.manifest.name.clone(), c.id.clone(), c.title.clone()));
                }
            }
        }
        out
    }

    /// Runs a command of an add-on on these songs (`song_json()` each); its answer comes
    /// through `poll()`.
    pub fn command(&self, id: &str, command: &str, songs: Vec<Value>) -> bool {
        self.command_of(id, command, Value::Null, songs)
    }

    /// 2.56: ... chosen for an album, a genre, a playlist and so on (`of`: its `of`, `id` and
    /// `name`, as `addonreach::Query::within` takes them; Null for songs).
    pub fn command_of(&self, id: &str, command: &str, of: Value, songs: Vec<Value>) -> bool {
        let msg = Obj::new().put("type", "command").put("id", command).put("songs", Value::Array(songs)).put_if("of", !of.is_null(), || of.clone()).build();
        self.send(id, &msg, Want::Everything)
    }

    /// An add-on with a window (2.56: a page or a panel) keeps it up to date with its answers to
    /// the player's own messages.
    pub fn follows(&self, id: &str) -> Want {
        if self.entry(id).is_some_and(|e| e.manifest.window || e.manifest.page || e.manifest.side) {
            Want::Update
        } else {
            Want::Nothing
        }
    }

    /// 2.42: tells the add-on how the transition it asked for goes (`transition_json()`).
    pub fn tell_transition(&self, id: &str, state: &str, song: Value, error: &str) -> bool {
        self.send(id, &transition_json(state, song, error), self.follows(id))
    }

    /// The user clicked an album: the first running add-on that shows scenes is told (`songs`:
    /// `song_json()` each); its answer comes through `poll()` with the number `click`.  False
    /// when no add-on shows one.
    pub fn album(&self, click: u64, title: &str, artist: &str, songs: Vec<Value>) -> bool {
        let Some(e) = self.entries.iter().find(|e| e.manifest.scene && self.status(e.id()) == Status::Running) else { return false };
        let msg = Obj::new().put("type", "album").put("title", title).put("artist", artist).put("songs", Value::Array(songs)).build();
        let text = json::dumps(&msg, json::Style { ensure_ascii: false, ..json::Style::COMPACT });
        self.workers.get(e.id()).is_some_and(|w| w.tx.send(Job::Album(text, click)).is_ok())
    }

    /// Tells every add-on that runs what is playing now, when it changed (`state` playing,
    /// paused or stopped; `song` from `song_json()` or Null).  `position` in seconds.
    pub fn playback(&mut self, state: &str, song: Value, position: f64) {
        let now = Obj::new().put("state", state).put("song", song.clone()).put("position", position).build();
        self.bridge.set_now(now);
        let key = format!("{state}\u{1}{}", song.get("path").and_then(Value::as_str).unwrap_or(""));
        if key == self.told {
            return;
        }
        self.told = key;
        let msg = Obj::new().put("type", "playback").put("state", state).put("song", song).put("position", position).build();
        let ids: Vec<String> = self.workers.keys().cloned().collect();
        for id in ids {
            if self.status(&id) == Status::Running {
                self.send(&id, &msg, self.follows(&id));
            }
        }
    }

    /// The answers, requests and failed starts since the last call.
    pub fn poll(&mut self) -> Vec<Happening> {
        let mut out = vec![];
        while let Ok(ev) = self.events_rx.try_recv() {
            match ev {
                Event::Started(id, Ok((m, slot))) => {
                    self.started(&id);
                    if let Some(w) = self.workers.get(&id) {
                        self.status.insert(id.clone(), Status::Running);
                        if m.remote {
                            let tx = w.tx.clone();
                            self.bridge.remotes.add(&id, &m.name, &m.icon, Box::new(move |text, device| tx.send(Job::Remote(text, device)).is_ok()));
                        }
                        if let Some(slot) = slot {
                            self.slots.insert(id.clone(), slot);
                            self.audio_changed();
                        }
                        crate::applog::info("addon", &format!("The add-on {} ({id}) started.", m.title()));
                        // what it says of itself now (the same file: only in case it differs)
                        if let Some(e) = self.entries.iter_mut().find(|e| e.id() == id) {
                            if e.manifest != m {
                                e.settings = m.clean_settings(Some(&e.settings));
                                e.manifest = m;
                                self.save();
                            }
                        }
                    }
                }
                Event::Started(id, Err(why)) => {
                    self.started(&id);
                    self.workers.remove(&id);
                    self.forget_slot(&id);
                    let name = self.entry(&id).map(|e| e.manifest.name.clone()).unwrap_or_else(|| id.clone());
                    let text = start_failed(&name, &why);
                    crate::applog::warning("addon", &text);
                    self.status.insert(id.clone(), Status::Failed(why));
                    out.push(Happening::Failed(text));
                }
                Event::Answer(id, text, want) => {
                    let name = self.entry(&id).map(|e| e.manifest.name.clone()).unwrap_or_else(|| id.clone());
                    let answer = json::parse(&text).ok().filter(|v| v.as_object().is_some());
                    if let Some(answer) = answer {
                        out.push(Happening::Answer { id, name, answer, update: want == Want::Update, idle: want == Want::Idle, afar: want == Want::Afar });
                    }
                }
                Event::Scene(id, click, text) => {
                    let answer = json::parse(&text).ok();
                    let scene = answer.as_ref().and_then(|v| v.get("scene")).filter(|v| v.as_object().is_some());
                    let scene = scene.and_then(|v| match crate::addonscene::Scene::parse(v) {
                        Ok(s) => Some(s),
                        Err(why) => {
                            crate::applog::warning("addon", &format!("{id}: its scene cannot be shown: {why}."));
                            None
                        }
                    });
                    out.push(Happening::Scene { click, scene });
                }
            }
        }
        if self.bridge.idle_changed.swap(false, Ordering::Relaxed) {
            self.audio_changed();
        }
        let saved = self.bridge.saved.lock().map(|mut s| std::mem::take(&mut *s)).unwrap_or_default();
        for (id, settings) in saved {
            self.keep_settings(&id, &settings);
        }
        for r in self.bridge.take_requests() {
            if self.status(&r.addon) == Status::Running {
                let name = self.entry(&r.addon).map(|e| e.manifest.name.clone()).unwrap_or_default();
                out.push(Happening::Request { name, request: r });
            }
        }
        out
    }

    /// Whether add-ons are still starting (the tests wait for it).
    pub fn busy(&self) -> bool {
        !self.starting.is_empty()
    }

    /// Closes every add-on (the app ends), waiting at most `wait` in all.
    pub fn shutdown(&mut self, wait: Duration) {
        let end = Instant::now() + wait;
        self.slots.clear();
        self.audio_changed();
        let ids: Vec<String> = self.workers.keys().cloned().collect();
        for id in &ids {
            self.bridge.desk.close(id);
            self.bridge.remotes.remove(id);
            if let Some(w) = self.workers.get(id) {
                let _ = w.tx.send(Job::Close);
            }
        }
        for id in ids {
            if let Some(mut w) = self.workers.remove(&id) {
                if let Some(t) = w.thread.take() {
                    while !t.is_finished() && Instant::now() < end {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            }
            self.status.insert(id, Status::Off);
        }
        // a start that never finished keeps the guard: the next start switches them off
    }
}

// ------------------------------------------------------------- the test add-ons ---
/// Test add-ons built from the repository's `tests/addons/test_addon.c` (the tests of the
/// core and the app).
pub mod test_addons {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// The kinds the C file builds (its define KIND).
    pub const KINDS: [(&str, u32); 15] = [
        ("good", 0),
        ("crash", 1),
        ("hang", 2),
        ("noentry", 3),
        ("badapi", 4),
        ("badinfo", 5),
        ("refuse", 6),
        ("gain", 7),
        ("scene", 8),
        ("decks", 9),
        ("stage", 10),
        ("idle", 11),
        ("relay", 12),
        ("remote", 13),
        ("pocket", 14),
    ];
    pub const NO_COMPILER: &str = "no C compiler (cc, gcc, clang or cl) on the PATH to build the test add-ons";

    pub fn suffix() -> &'static str {
        super::suffix(super::app_system())
    }

    fn which(name: &str) -> Option<PathBuf> {
        let path = std::env::var_os("PATH")?;
        for dir in std::env::split_paths(&path) {
            for ext in ["", ".exe"] {
                let p = dir.join(format!("{name}{ext}"));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        None
    }

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
    }

    /// Every test add-on built into `dir` (kind → file), or None without a compiler.
    pub fn build(dir: &Path) -> Option<HashMap<String, String>> {
        let source = root().join("tests/addons/test_addon.c");
        let include = root().join("rust/crates/addon-api/include");
        let cc = ["cc", "gcc", "clang"].iter().find_map(|n| which(n)).map(|p| p.to_string_lossy().into_owned());
        let cl = if cc.is_none() && cfg!(windows) { which("cl").map(|_| "cl".to_string()) } else { None };
        if cc.is_none() && cl.is_none() {
            eprintln!("skipped: {NO_COMPILER}");
            return None;
        }
        std::fs::create_dir_all(dir).ok()?;
        let mut out = HashMap::new();
        for (kind, n) in KINDS {
            let file = dir.join(format!("{kind}{}", suffix()));
            if !file.exists() {
                let mut cmd = match (&cc, &cl) {
                    (_, Some(_)) => {
                        let mut c = Command::new("cl");
                        c.args(["/nologo", "/LD", "/O2", &format!("/DKIND={n}")])
                            .arg(format!("/I{}", include.display()))
                            .arg(&source)
                            .arg(format!("/Fe{}", file.display()));
                        c.arg(format!("/Fo{}", dir.join(format!("{kind}.obj")).display()));
                        c
                    }
                    (Some(cc), None) => {
                        let mut c = Command::new(cc);
                        if cfg!(target_os = "macos") {
                            c.arg("-dynamiclib");
                        } else if cfg!(windows) {
                            c.arg("-shared");
                        } else {
                            c.args(["-shared", "-fPIC"]);
                        }
                        c.args(["-O2", &format!("-DKIND={n}")]).arg(format!("-I{}", include.display())).arg("-o").arg(&file).arg(&source);
                        if !cfg!(windows) && !cfg!(target_os = "macos") {
                            c.arg("-lpthread");
                        }
                        c
                    }
                    _ => return None,
                };
                let st = cmd.current_dir(dir).output().ok()?;
                assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stderr));
            }
            out.insert(kind.to_string(), file.to_string_lossy().into_owned());
        }
        Some(out)
    }
}

#[cfg(all(test, unix))]
mod tests {
    /// APK 1.1: Android 14 loads an add-on only from a file the app cannot change any more.
    #[test]
    fn a_phone_copy_is_read_only_before_it_is_written() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("rhr-addon-read-only-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("x-0123abcd.so");
        super::write_read_only(&file, b"one").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"one");
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o444);
        // a copy left behind by a failed install is replaced, not refused
        super::write_read_only(&file, b"two").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        std::fs::remove_file(&file).unwrap(); // Remove… still deletes it
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Android 1.17: a phone checks an add-on from Download in the app's own storage.
    #[test]
    fn a_file_from_download_is_checked_as_a_copy_of_the_apps_own() {
        let dir = std::env::temp_dir().join(format!("rhr-addon-own-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (own, download) = (dir.join("own"), dir.join("Download"));
        std::fs::create_dir_all(own.join("downloads")).unwrap();
        std::fs::create_dir_all(&download).unwrap();
        let (theirs, ours) = (download.join("x.so"), own.join("downloads").join("y.so"));
        std::fs::write(&theirs, b"one").unwrap();
        std::fs::write(&ours, b"two").unwrap();
        let of = |p: &std::path::Path| super::OwnCopy::of(&p.to_string_lossy(), &own);
        let copy = of(&theirs).unwrap().unwrap();
        assert!(copy.0.starts_with(&own));
        assert_eq!(std::fs::read(&copy.0).unwrap(), b"one");
        // what was downloaded by the app is there already
        assert!(of(&ours).unwrap().is_none());
        // the copies go, also one that failed, and the user's file stays
        assert!(of(&download.join("missing.so")).is_err());
        drop(copy);
        assert_eq!(std::fs::read_dir(&own).unwrap().count(), 1);
        assert!(theirs.is_file() && ours.is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
