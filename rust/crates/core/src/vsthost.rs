//! VST 2.4 effect plugins in the player (2.5, docs/player-spec.md "11c. VST adapter"), as
//! Python's `realhires/vsthost.py`.
//!
//! A host for VST 2.4 effect plugins (64-bit `.dll` files on Windows, `.so` files on Linux,
//! `.vst` bundles and `.dylib` files on macOS, for the processor the app runs on), written
//! for this project against the plugin ABI as plugins and hosts use it: the layout of the
//! plugin's structure (`AEffect` below, with our own field names), its entry point
//! (`VSTPluginMain`, or `main`/`main_macho` of older plugins), the dispatcher's opcodes,
//! `setParameter`/`getParameter` and `processReplacing`, and a host callback that answers
//! the questions a plugin asks (`host_callback()`).  No part of Steinberg's SDK is used or
//! copied.  VST is a trademark of Steinberg Media Technologies GmbH (`TRADEMARK`).
//!
//! * The check runs in another process: `probe()` starts a program the caller names (the
//!   app's own executable with `PROBE_ARG`), which runs `probe_main()`: it loads the plugin,
//!   checks it (`probe_here()`) and writes the answer as JSON.  A check that crashes, hangs
//!   or fails gives a full sentence, and the plugin is never added.
//! * `Rack`: the plugins that are on process 32-bit float stereo blocks of the decoded
//!   stream in the engine's decode thread, after FFmpeg's chain, in blocks of at most
//!   `BLOCK_FRAMES` frames; every call into a plugin goes through the rack's lock.
//! * The state is `dspchain::VstEntry` (`dsp.vst` of player.json).
//!
//! The answers are Python's (vectors `tests/python_vsthost.json`).

use std::cell::Cell;
use std::ffi::c_void;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::dspchain::{self, clean_text, VstEntry};
use crate::json::{self, Obj, Value};

pub const PROBE_ARG: &str = "--vst-probe";
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(30);
pub const BLOCK_FRAMES: usize = 512;
pub const PROBE_RATE: f64 = 44100.0;
pub const TEST_FRAMES: usize = 2048;
pub const MAX_PARAMS: usize = dspchain::MAX_VST_PARAMS;
pub const MAX_DECLARED_PARAMS: i32 = 100_000;
pub const MAX_CHUNK_BYTES: usize = dspchain::MAX_VST_CHUNK * 3 / 4;
const TEXT_BYTES: usize = 256;
const NAME_CHARS: usize = 64;

pub const MAGIC: i32 = 0x5673_7450; // 'VstP'
pub const HOST_VERSION: isize = 2400;
pub const HOST_VENDOR: &str = "SU2H1";

// the dispatcher's opcodes (what the host asks a plugin)
pub const OP_OPEN: i32 = 0;
pub const OP_CLOSE: i32 = 1;
pub const OP_GET_PARAM_LABEL: i32 = 6;
pub const OP_GET_PARAM_DISPLAY: i32 = 7;
pub const OP_GET_PARAM_NAME: i32 = 8;
pub const OP_SET_SAMPLE_RATE: i32 = 10;
pub const OP_SET_BLOCK_SIZE: i32 = 11;
pub const OP_MAINS_CHANGED: i32 = 12;
pub const OP_GET_CHUNK: i32 = 23;
pub const OP_SET_CHUNK: i32 = 24;
pub const OP_GET_PLUG_CATEGORY: i32 = 35;
pub const OP_GET_EFFECT_NAME: i32 = 45;
pub const OP_GET_VENDOR_STRING: i32 = 47;
pub const OP_GET_PRODUCT_STRING: i32 = 48;
pub const OP_GET_VENDOR_VERSION: i32 = 49;
pub const OP_GET_VST_VERSION: i32 = 58;
pub const OP_START_PROCESS: i32 = 71;
pub const OP_STOP_PROCESS: i32 = 72;

// the host callback's opcodes (what a plugin asks the host)
const HOST_GET_VERSION: i32 = 1;
const HOST_GET_SAMPLE_RATE: i32 = 16;
const HOST_GET_BLOCK_SIZE: i32 = 17;
const HOST_GET_PROCESS_LEVEL: i32 = 23;
const HOST_GET_AUTOMATION_STATE: i32 = 24;
const HOST_GET_VENDOR_STRING: i32 = 32;
const HOST_GET_PRODUCT_STRING: i32 = 33;
const HOST_GET_VENDOR_VERSION: i32 = 34;
const HOST_GET_LANGUAGE: i32 = 38;

const FLAG_HAS_EDITOR: i32 = 1 << 0;
const FLAG_CAN_REPLACING: i32 = 1 << 4;
const FLAG_PROGRAM_CHUNKS: i32 = 1 << 5;
const FLAG_IS_SYNTH: i32 = 1 << 8;
const CATEGORY_SYNTH: isize = 2;
const CATEGORY_SHELL: isize = 10;
const CATEGORY_GENERATOR: isize = 11;
const LEVEL_USER: isize = 1;
const LEVEL_REALTIME: isize = 2;
const AUTOMATION_OFF: isize = 1;
const LANGUAGE_ENGLISH: isize = 1;

// ----------------------------------------------------------------- texts ---
pub const QUESTION: &str = "A VST plugin is a program. Only add plugins you trust.";
pub const TRADEMARK: &str = "VST is a trademark of Steinberg Media Technologies GmbH.";
pub const NOTE: &str = "VST 2.4 effect plugins can be added (64-bit, for this computer's processor); they run after the DSP chain, in their order. VST3 plugins and instruments are not supported, and a plugin's own window is not opened: its settings are shown here.";
pub const VST3: &str = "VST3 plugins are not supported: the player can use VST 2 effect plugins only.";
pub const WRONG_FILE_WINDOWS: &str = "This is not a VST plugin file: on Windows a VST 2 plugin is a .dll file.";
pub const WRONG_FILE_MACOS: &str =
    "This is not a VST plugin file: on macOS a VST 2 plugin is a .vst bundle or a .dylib file.";
pub const WRONG_FILE_LINUX: &str = "This is not a VST plugin file: on Linux a VST 2 plugin is a .so file.";
pub const NO_BUNDLE_BINARY: &str = "This .vst bundle holds no plugin program.";
pub const NO_ENTRY: &str = "This file is not a VST 2 plugin: it has no VSTPluginMain entry point.";
pub const NO_EFFECT: &str = "The plugin did not start: its entry point gave nothing back.";
pub const BAD_MAGIC: &str = "This file is not a VST 2 plugin: its entry point did not give back a VST plugin.";
pub const INSTRUMENT: &str = "This plugin is an instrument, not an effect; the player can only use effect plugins.";
pub const SHELL: &str = "This plugin is a shell holding several plugins, which the player cannot use.";
pub const NO_REPLACING: &str = "This plugin cannot process audio the way VST 2.4 hosts ask it to (processReplacing).";
pub const BAD_SAMPLES: &str = "The plugin gave invalid samples (not numbers) when it was tried.";
pub const CRASHED: &str = "The plugin crashed while it was being checked, so it was not added.";
pub const NO_ANSWER: &str = "The check of the plugin ended without an answer, so it was not added.";
pub const TOO_MANY: &str = "You can add at most 16 VST plugins.";
pub const GUARD_OFF: &str = "The player closed while it was loading VST plugins last time, so they were switched off. Switch on only the plugins you trust.";
/// The texts with a value (Python's `str.format` templates).
pub fn not_found(file: &str) -> String {
    format!("The plugin file {file} could not be found.")
}
pub fn not_a_library(system: &str) -> String {
    format!("This file is not a program library for {system}, so it cannot be a VST plugin.")
}
pub fn wrong_arch(arch: &str, app: &str) -> String {
    format!("This plugin is made for {arch}, but the player runs on {app}: it needs a plugin made for {app}.")
}
pub fn load_failed(error: &str) -> String {
    format!("The plugin could not be loaded: {error}")
}
pub fn channels(inputs: i32, outputs: i32) -> String {
    format!(
        "The player needs an effect with stereo input and output, but this plugin has {inputs} in and {outputs} out."
    )
}
pub fn broken_params(count: i32) -> String {
    format!("This plugin says it has {count} parameters, which no plugin has.")
}
pub fn hung(seconds: u64) -> String {
    format!("The plugin did not finish its check within {seconds} seconds, so it was not added.")
}
pub fn probe_failed(error: &str) -> String {
    format!("The plugin could not be checked: {error}")
}
pub fn shown_not_found(name: &str) -> String {
    format!("{name} (not found)")
}
pub fn shown_failed(name: &str) -> String {
    format!("{name} (not loaded)")
}
/// The Bit-perfect line's sentence about the plugins that are on ('' when none is).
pub fn on_text(names: &[String]) -> String {
    if names.is_empty() {
        String::new()
    } else {
        format!("VST plugins are on ({}), so the samples are changed.", names.join(", "))
    }
}
/// Every fixed text (Python's `FIXED_MESSAGES`, in its order).
pub const FIXED_MESSAGES: [&str; 19] = [
    QUESTION,
    TRADEMARK,
    NOTE,
    VST3,
    NO_BUNDLE_BINARY,
    NO_ENTRY,
    NO_EFFECT,
    BAD_MAGIC,
    INSTRUMENT,
    SHELL,
    NO_REPLACING,
    BAD_SAMPLES,
    CRASHED,
    NO_ANSWER,
    TOO_MANY,
    GUARD_OFF,
    WRONG_FILE_WINDOWS,
    WRONG_FILE_MACOS,
    WRONG_FILE_LINUX,
];

pub fn system_name(system: &str) -> &str {
    match system {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        "android" => "Android",
        other => other,
    }
}

pub fn arch_name(arch: &str) -> &'static str {
    match arch {
        "x86" => "32-bit x86",
        "x86_64" => "64-bit x86 (x64)",
        "arm64" => "64-bit ARM",
        "arm" => "32-bit ARM",
        _ => "another processor",
    }
}

fn wrong_file(system: &str) -> &'static str {
    match system {
        "windows" => WRONG_FILE_WINDOWS,
        "macos" => WRONG_FILE_MACOS,
        _ => WRONG_FILE_LINUX,
    }
}

fn suffixes(system: &str) -> &'static [&'static str] {
    match system {
        "windows" => &[".dll"],
        "macos" => &[".vst", ".dylib"],
        _ => &[".so"],
    }
}

// ------------------------------------------------------- the file and its processor ---
pub fn app_system() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// The processor this program runs on, as `check_binary()` names it.
pub fn app_machine() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "x86" => "x86",
        "aarch64" => "arm64",
        "arm" => "arm",
        _ => "other",
    }
}

fn u16_at(data: &[u8], at: usize, little: bool) -> Option<u16> {
    let b = data.get(at..at + 2)?;
    Some(if little { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })
}

fn u32_at(data: &[u8], at: usize, little: bool) -> Option<u32> {
    let b = data.get(at..at + 4)?;
    let a = [b[0], b[1], b[2], b[3]];
    Some(if little { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) })
}

fn pe_machine(m: u16) -> &'static str {
    match m {
        0x14C => "x86",
        0x8664 => "x86_64",
        0xAA64 => "arm64",
        0x1C0 | 0x1C4 => "arm",
        _ => "other",
    }
}

fn elf_machine(m: u16) -> &'static str {
    match m {
        3 => "x86",
        62 => "x86_64",
        183 => "arm64",
        40 => "arm",
        _ => "other",
    }
}

fn macho_cpu(c: i32) -> &'static str {
    match c {
        7 => "x86",
        0x0100_0007 => "x86_64",
        12 => "arm",
        0x0100_000C => "arm64",
        _ => "other",
    }
}

/// What program library the first bytes of a file are: (system, its processors), or
/// (None, []) when it is none of them (Python `binary_kind()`).
pub fn binary_kind(data: &[u8]) -> (Option<&'static str>, Vec<&'static str>) {
    let none = (None, vec![]);
    if data.starts_with(b"MZ") && data.len() >= 0x40 {
        let Some(pe) = u32_at(data, 0x3C, true) else { return none };
        let pe = pe as usize;
        if data.get(pe..pe + 4) == Some(b"PE\0\0") {
            return match u16_at(data, pe + 4, true) {
                Some(m) => (Some("windows"), vec![pe_machine(m)]),
                None => none,
            };
        }
        return none;
    }
    if data.starts_with(b"\x7fELF") && data.len() >= 20 {
        let little = data[5] == 1;
        return match u16_at(data, 18, little) {
            Some(m) => (Some("linux"), vec![elf_machine(m)]),
            None => none,
        };
    }
    let magic = if data.len() >= 8 { u32_at(data, 0, true).unwrap_or(0) } else { 0 };
    if magic == 0xFEED_FACF || magic == 0xFEED_FACE {
        let cpu = u32_at(data, 4, true).unwrap_or(0) as i32;
        return (Some("macos"), vec![macho_cpu(cpu)]);
    }
    if data.len() >= 4 && (data[..4] == [0xCA, 0xFE, 0xBA, 0xBE] || data[..4] == [0xCA, 0xFE, 0xBA, 0xBF]) {
        let wide = data[3] == 0xBF;
        let Some(count) = u32_at(data, 4, false) else { return none };
        if count > 30 {
            return none; // (a Java class file starts with the same four bytes)
        }
        let size = if wide { 32 } else { 20 };
        let mut cpus = vec![];
        for i in 0..count as usize {
            match u32_at(data, 8 + i * size, false) {
                Some(c) => cpus.push(macho_cpu(c as i32)),
                None => return none,
            }
        }
        return (Some("macos"), cpus);
    }
    none
}

/// Why the file whose first bytes are `data` cannot be a plugin of `system`/`machine`
/// ('' when it can).
pub fn check_binary(data: &[u8], system: &str, machine: &str) -> String {
    let (kind, cpus) = binary_kind(data);
    if kind != Some(system) {
        return not_a_library(system_name(system));
    }
    if cpus.contains(&machine) {
        return String::new();
    }
    wrong_arch(arch_name(cpus.first().copied().unwrap_or("other")), arch_name(machine))
}

/// A path without the separators at its end (Python's `normpath()` for what the names need;
/// `paths::normpath()` exists only off Windows).
fn tidy(path: &str) -> String {
    #[cfg(not(windows))]
    {
        crate::paths::normpath(path)
    }
    #[cfg(windows)]
    {
        let t = path.trim_end_matches(['/', '\\']);
        if t.is_empty() { path.to_string() } else { t.to_string() }
    }
}

/// The last part of a path (a bundle's folder name too).
pub fn file_name(path: &str) -> String {
    let p = tidy(path);
    match Path::new(&p).file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => path.to_string(),
    }
}

/// Why `path` is not the name of a plugin file of `system` ('' when it is).
pub fn check_name(path: &str, system: &str) -> String {
    let low = tidy(path).to_lowercase();
    if low.ends_with(".vst3") {
        return VST3.into();
    }
    if !suffixes(system).iter().any(|s| low.ends_with(s)) {
        return wrong_file(system).into();
    }
    String::new()
}

fn plist_executable(text: &str) -> Option<String> {
    let at = text.find("<key>CFBundleExecutable</key>")?;
    let rest = &text[at + "<key>CFBundleExecutable</key>".len()..];
    let start = rest.find("<string>")? + "<string>".len();
    let end = rest[start..].find("</string>")?;
    Some(rest[start..start + end].trim().to_string())
}

/// The program of a macOS .vst bundle (Contents/MacOS/<CFBundleExecutable>, else the first
/// file there), or `path` itself when it is a file.
pub fn bundle_binary(path: &str) -> Result<String, String> {
    let p = Path::new(path);
    if !p.is_dir() {
        return Ok(path.to_string());
    }
    let macos = p.join("Contents").join("MacOS");
    let name = std::fs::read(p.join("Contents").join("Info.plist"))
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .and_then(|t| plist_executable(&t))
        .unwrap_or_default();
    if !name.is_empty() && macos.join(&name).is_file() {
        return Ok(macos.join(&name).to_string_lossy().into_owned());
    }
    let mut files: Vec<String> = std::fs::read_dir(&macos)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().is_file())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    match files.first() {
        Some(f) => Ok(macos.join(f).to_string_lossy().into_owned()),
        None => Err(NO_BUNDLE_BINARY.into()),
    }
}

/// The size and modification time (ns) of a plugin's program ([] when it cannot be read).
pub fn stamp(path: &str) -> Vec<i64> {
    let Ok(binary) = bundle_binary(path) else { return vec![] };
    let Ok(meta) = std::fs::metadata(binary) else { return vec![] };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0);
    vec![meta.len() as i64, mtime]
}

/// Why `path` cannot be a plugin of this app, from its name and first bytes ('' when it
/// may be one; loading it tells the rest).
pub fn check_file(path: &str) -> String {
    if !Path::new(path).exists() {
        return not_found(&file_name(path));
    }
    let why = check_name(path, app_system());
    if !why.is_empty() {
        return why;
    }
    let binary = match bundle_binary(path) {
        Ok(b) => b,
        Err(e) => return e,
    };
    let head = match std::fs::File::open(&binary) {
        Ok(f) => {
            use std::io::Read;
            let mut buf = vec![];
            let _ = f.take(65536).read_to_end(&mut buf);
            buf
        }
        Err(e) => return load_failed(&e.to_string()),
    };
    check_binary(&head, app_system(), app_machine())
}

// ------------------------------------------------------------------- the ABI ---
type HostFn = extern "C" fn(*mut AEffect, i32, i32, isize, *mut c_void, f32) -> isize;
type DispatchFn = unsafe extern "C" fn(*mut AEffect, i32, i32, isize, *mut c_void, f32) -> isize;
type ProcessFn = unsafe extern "C" fn(*mut AEffect, *mut *mut f32, *mut *mut f32, i32);
type SetParamFn = unsafe extern "C" fn(*mut AEffect, i32, f32);
type GetParamFn = unsafe extern "C" fn(*mut AEffect, i32) -> f32;
type EntryFn = unsafe extern "C" fn(HostFn) -> *mut AEffect;

/// The plugin's structure, as the 64-bit ABI lays it out (natural alignment; the field
/// names are ours).
#[repr(C)]
pub struct AEffect {
    magic: i32,
    dispatcher: Option<DispatchFn>,
    process: *mut c_void, // the old accumulating process (never called)
    set_parameter: Option<SetParamFn>,
    get_parameter: Option<GetParamFn>,
    num_programs: i32,
    num_params: i32,
    num_inputs: i32,
    num_outputs: i32,
    flags: i32,
    host_1: isize, // reserved for the host: our `HostData`
    host_2: isize,
    initial_delay: i32,
    old_1: i32,
    old_2: i32,
    old_ratio: f32,
    object: *mut c_void,
    user: *mut c_void,
    unique_id: i32,
    version: i32,
    process_replacing: Option<ProcessFn>,
    process_double_replacing: *mut c_void,
    future: [u8; 56],
}

/// What the host callback needs to know about a plugin (kept for as long as the program runs).
struct HostData {
    rate_bits: std::sync::atomic::AtomicU64,
}

thread_local! {
    /// The thread is in processReplacing (the decode thread).
    static PROCESSING: Cell<bool> = const { Cell::new(false) };
}

/// The app's version as a number ("2.5.0" → 2500).
pub fn vendor_version() -> isize {
    let parts: Vec<&str> = crate::VERSION.split('.').collect();
    let num = |i: usize| parts.get(i).and_then(|p| p.parse::<isize>().ok());
    match (num(0), num(1), num(2).or(Some(0))) {
        (Some(a), Some(b), Some(c)) => a * 1000 + b * 100 + c,
        _ => 0,
    }
}

unsafe fn copy_text(ptr: *mut c_void, text: &str, room: usize) {
    if ptr.is_null() {
        return;
    }
    let mut bytes: Vec<u8> = text.as_bytes().iter().take(room - 1).copied().collect();
    bytes.push(0);
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
}

extern "C" fn host_callback(
    effect: *mut AEffect,
    opcode: i32,
    _index: i32,
    _value: isize,
    ptr: *mut c_void,
    _opt: f32,
) -> isize {
    let rate = unsafe {
        if effect.is_null() || (*effect).host_1 == 0 {
            PROBE_RATE
        } else {
            let data = &*((*effect).host_1 as *const HostData);
            f64::from_bits(data.rate_bits.load(std::sync::atomic::Ordering::Relaxed))
        }
    };
    match opcode {
        HOST_GET_VERSION => HOST_VERSION,
        HOST_GET_SAMPLE_RATE => rate as isize,
        HOST_GET_BLOCK_SIZE => BLOCK_FRAMES as isize,
        HOST_GET_PROCESS_LEVEL => {
            if PROCESSING.with(|p| p.get()) {
                LEVEL_REALTIME
            } else {
                LEVEL_USER
            }
        }
        HOST_GET_AUTOMATION_STATE => AUTOMATION_OFF,
        HOST_GET_VENDOR_STRING => {
            unsafe { copy_text(ptr, HOST_VENDOR, 64) };
            1
        }
        HOST_GET_PRODUCT_STRING => {
            unsafe { copy_text(ptr, crate::APP_NAME, 64) };
            1
        }
        HOST_GET_VENDOR_VERSION => vendor_version(),
        HOST_GET_LANGUAGE => LANGUAGE_ENGLISH,
        _ => 0,
    }
}

/// A text a plugin wrote into a buffer: up to its first NUL, UTF-8 or else Latin-1, its
/// words with single spaces, at most `limit` characters.
pub fn plugin_text(raw: &[u8], limit: usize) -> String {
    let raw = match raw.iter().position(|b| *b == 0) {
        Some(i) => &raw[..i],
        None => raw,
    };
    let text = match std::str::from_utf8(raw) {
        Ok(t) => t.to_string(),
        Err(_) => raw.iter().map(|b| *b as char).collect(),
    };
    clean_text(&text, limit)
}

/// Loaded libraries stay loaded (unloading crashes some plugins).
static LIBS: Mutex<Vec<libloading::Library>> = Mutex::new(Vec::new());

fn load_library(binary: &str) -> Result<libloading::Library, String> {
    #[cfg(windows)]
    let lib = unsafe {
        use libloading::os::windows as w;
        // the plugin's folder is searched for the libraries it needs
        w::Library::load_with_flags(binary, w::LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | w::LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)
            .map(libloading::Library::from)
    };
    #[cfg(not(windows))]
    let lib = unsafe { libloading::Library::new(binary) };
    lib.map_err(|e| {
        let text = e.to_string().split_whitespace().collect::<Vec<_>>().join(" ");
        load_failed(if text.is_empty() { "unknown error" } else { &text })
    })
}

/// The parameter of a plugin as it shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    pub name: String,
    pub label: String,
    pub display: String,
    pub value: f64,
}

impl ParamInfo {
    pub fn to_json(&self) -> Value {
        Obj::new()
            .put("name", self.name.as_str())
            .put("label", self.label.as_str())
            .put("display", self.display.as_str())
            .put("value", self.value)
            .build()
    }

    /// The value as the plugin writes it ("-6.0 dB"), else as a percentage.
    pub fn value_text(&self) -> String {
        let text = [self.display.as_str(), self.label.as_str()]
            .iter()
            .filter(|x| !x.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        if text.is_empty() {
            format!("{} %", (self.value * 100.0).round() as i64)
        } else {
            text
        }
    }
}

/// What the check reports about a plugin (Python `Plugin.info()`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Info {
    pub name: String,
    pub vendor: String,
    pub product: String,
    pub version: i64,
    pub vst_version: i64,
    pub unique_id: i64,
    pub inputs: i64,
    pub outputs: i64,
    pub category: i64,
    pub chunk: bool,
    pub editor: bool,
    pub params: Vec<ParamInfo>,
}

impl Info {
    pub fn to_json(&self) -> Value {
        Obj::new()
            .put("ok", true)
            .put("name", self.name.as_str())
            .put("vendor", self.vendor.as_str())
            .put("product", self.product.as_str())
            .put("version", self.version)
            .put("vst_version", self.vst_version)
            .put("unique_id", self.unique_id)
            .put("inputs", self.inputs)
            .put("outputs", self.outputs)
            .put("category", self.category)
            .put("chunk", self.chunk)
            .put("editor", self.editor)
            .put("params", Value::Array(self.params.iter().map(ParamInfo::to_json).collect()))
            .build()
    }

    pub fn from_json(v: &Value) -> Option<Info> {
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        let i = |k: &str| v.get(k).and_then(|x| x.as_i64()).unwrap_or(0);
        let b = |k: &str| v.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
        let params = match v.get("params") {
            Some(Value::Array(ps)) => ps
                .iter()
                .map(|p| ParamInfo {
                    name: p.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    label: p.get("label").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    display: p.get("display").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    value: p.get("value").and_then(|x| x.as_f64()).unwrap_or(0.0),
                })
                .collect(),
            _ => vec![],
        };
        if v.get("ok").and_then(|x| x.as_bool()) != Some(true) {
            return None;
        }
        Some(Info {
            name: s("name"),
            vendor: s("vendor"),
            product: s("product"),
            version: i("version"),
            vst_version: i("vst_version"),
            unique_id: i("unique_id"),
            inputs: i("inputs"),
            outputs: i("outputs"),
            category: i("category"),
            chunk: b("chunk"),
            editor: b("editor"),
            params,
        })
    }
}

/// One loaded plugin (in this process).  Not thread-safe by itself: `Rack` calls it under
/// its lock.
pub struct Plugin {
    pub path: String,
    pub rate: f64,
    pub running: bool,
    pub inputs: usize,
    pub outputs: usize,
    effect: *mut AEffect,
    host: &'static HostData,
    ins: Vec<Vec<f32>>,
    outs: Vec<Vec<f32>>,
    closed: bool,
}

// (a plugin is only ever called under the rack's lock, from one thread at a time)
unsafe impl Send for Plugin {}

impl Plugin {
    pub fn load(path: &str, rate: f64) -> Result<Plugin, String> {
        let binary = bundle_binary(path)?;
        let binary = crate::paths::abspath(&binary); // (a bare name would be looked for elsewhere)
        let lib = load_library(&binary)?;
        let entry: EntryFn = unsafe {
            let mut found: Option<EntryFn> = None;
            for name in [&b"VSTPluginMain\0"[..], b"main\0", b"main_macho\0"] {
                if let Ok(sym) = lib.get::<EntryFn>(name) {
                    found = Some(*sym);
                    break;
                }
            }
            match found {
                Some(f) => f,
                None => {
                    LIBS.lock().unwrap().push(lib);
                    return Err(NO_ENTRY.into());
                }
            }
        };
        LIBS.lock().unwrap().push(lib);
        let effect = unsafe { entry(host_callback) };
        if effect.is_null() {
            return Err(NO_EFFECT.into());
        }
        if unsafe { (*effect).magic } != MAGIC {
            return Err(BAD_MAGIC.into());
        }
        let host: &'static HostData =
            Box::leak(Box::new(HostData { rate_bits: std::sync::atomic::AtomicU64::new(rate.to_bits()) }));
        unsafe { (*effect).host_1 = host as *const HostData as isize };
        let (n_in, n_out) = unsafe { ((*effect).num_inputs.max(0) as usize, (*effect).num_outputs.max(0) as usize) };
        let mut p = Plugin {
            path: path.to_string(),
            rate,
            running: false,
            inputs: n_in,
            outputs: n_out,
            effect,
            host,
            ins: vec![vec![0.0; BLOCK_FRAMES]; n_in.max(2)],
            outs: vec![vec![0.0; BLOCK_FRAMES]; n_out.max(2)],
            closed: false,
        };
        if unsafe { (*effect).dispatcher.is_none() } {
            p.closed = true;
            return Err(BAD_MAGIC.into());
        }
        p.dispatch(OP_OPEN, 0, 0, std::ptr::null_mut(), 0.0);
        p.dispatch(OP_SET_SAMPLE_RATE, 0, 0, std::ptr::null_mut(), rate as f32);
        p.dispatch(OP_SET_BLOCK_SIZE, 0, BLOCK_FRAMES as isize, std::ptr::null_mut(), 0.0);
        Ok(p)
    }

    pub fn dispatch(&self, op: i32, index: i32, value: isize, ptr: *mut c_void, opt: f32) -> isize {
        match unsafe { (*self.effect).dispatcher } {
            Some(f) => unsafe { f(self.effect, op, index, value, ptr, opt) },
            None => 0,
        }
    }

    pub fn text(&self, op: i32, index: i32, limit: usize) -> String {
        let mut buf = vec![0u8; TEXT_BYTES];
        self.dispatch(op, index, 0, buf.as_mut_ptr() as *mut c_void, 0.0);
        plugin_text(&buf, limit)
    }

    pub fn num_params(&self) -> i32 {
        unsafe { (*self.effect).num_params }
    }

    pub fn param_count(&self) -> usize {
        (self.num_params().max(0) as usize).min(MAX_PARAMS)
    }

    pub fn get_param(&self, i: usize) -> f64 {
        match unsafe { (*self.effect).get_parameter } {
            Some(f) => unsafe { f(self.effect, i as i32) as f64 },
            None => 0.0,
        }
    }

    pub fn set_param(&self, i: usize, value: f64) {
        if let Some(f) = unsafe { (*self.effect).set_parameter } {
            unsafe { f(self.effect, i as i32, value.clamp(0.0, 1.0) as f32) };
        }
    }

    pub fn param(&self, i: usize) -> ParamInfo {
        let name = self.text(OP_GET_PARAM_NAME, i as i32, 32);
        ParamInfo {
            name: if name.is_empty() { format!("Parameter {}", i + 1) } else { name },
            label: self.text(OP_GET_PARAM_LABEL, i as i32, 16),
            display: self.text(OP_GET_PARAM_DISPLAY, i as i32, 32),
            value: self.get_param(i),
        }
    }

    pub fn params(&self) -> Vec<f64> {
        (0..self.param_count()).map(|i| self.get_param(i)).collect()
    }

    pub fn has_chunk(&self) -> bool {
        unsafe { (*self.effect).flags & FLAG_PROGRAM_CHUNKS != 0 }
    }

    pub fn get_chunk(&self) -> Option<Vec<u8>> {
        if !self.has_chunk() {
            return None;
        }
        let mut at: *mut c_void = std::ptr::null_mut();
        let size = self.dispatch(OP_GET_CHUNK, 0, 0, &mut at as *mut *mut c_void as *mut c_void, 0.0);
        if size <= 0 || at.is_null() || size as usize > MAX_CHUNK_BYTES {
            return None;
        }
        Some(unsafe { std::slice::from_raw_parts(at as *const u8, size as usize) }.to_vec())
    }

    pub fn set_chunk(&self, data: &[u8]) {
        if !self.has_chunk() || data.is_empty() {
            return;
        }
        let mut copy = data.to_vec();
        self.dispatch(OP_SET_CHUNK, 0, copy.len() as isize, copy.as_mut_ptr() as *mut c_void, 0.0);
    }

    pub fn info(&self) -> Info {
        let e = unsafe { &*self.effect };
        let mut name = self.text(OP_GET_EFFECT_NAME, 0, NAME_CHARS);
        if name.is_empty() {
            name = self.text(OP_GET_PRODUCT_STRING, 0, NAME_CHARS);
        }
        if name.is_empty() {
            let file = file_name(&self.path);
            name = match file.rfind('.') {
                Some(i) if i > 0 => file[..i].to_string(),
                _ => file,
            };
        }
        Info {
            name,
            vendor: self.text(OP_GET_VENDOR_STRING, 0, NAME_CHARS),
            product: self.text(OP_GET_PRODUCT_STRING, 0, NAME_CHARS),
            version: self.dispatch(OP_GET_VENDOR_VERSION, 0, 0, std::ptr::null_mut(), 0.0) as i64,
            vst_version: self.dispatch(OP_GET_VST_VERSION, 0, 0, std::ptr::null_mut(), 0.0) as i64,
            unique_id: e.unique_id as i64,
            inputs: e.num_inputs as i64,
            outputs: e.num_outputs as i64,
            category: self.dispatch(OP_GET_PLUG_CATEGORY, 0, 0, std::ptr::null_mut(), 0.0) as i64,
            chunk: self.has_chunk(),
            editor: e.flags & FLAG_HAS_EDITOR != 0,
            params: (0..self.param_count()).map(|i| self.param(i)).collect(),
        }
    }

    /// Why this plugin cannot be used ('' when it can).
    pub fn refusal(&self) -> String {
        let e = unsafe { &*self.effect };
        let category = self.dispatch(OP_GET_PLUG_CATEGORY, 0, 0, std::ptr::null_mut(), 0.0);
        if e.flags & FLAG_IS_SYNTH != 0 || category == CATEGORY_SYNTH || category == CATEGORY_GENERATOR {
            return INSTRUMENT.into();
        }
        if category == CATEGORY_SHELL {
            return SHELL.into();
        }
        if e.num_inputs < 2 || e.num_outputs < 2 {
            return channels(e.num_inputs, e.num_outputs);
        }
        if e.flags & FLAG_CAN_REPLACING == 0 || e.process_replacing.is_none() {
            return NO_REPLACING.into();
        }
        if !(0..=MAX_DECLARED_PARAMS).contains(&e.num_params) {
            return broken_params(e.num_params);
        }
        String::new()
    }

    pub fn resume(&mut self) {
        if !self.running {
            self.dispatch(OP_MAINS_CHANGED, 0, 1, std::ptr::null_mut(), 0.0);
            self.dispatch(OP_START_PROCESS, 0, 0, std::ptr::null_mut(), 0.0);
            self.running = true;
        }
    }

    pub fn suspend(&mut self) {
        if self.running {
            self.dispatch(OP_STOP_PROCESS, 0, 0, std::ptr::null_mut(), 0.0);
            self.dispatch(OP_MAINS_CHANGED, 0, 0, std::ptr::null_mut(), 0.0);
            self.running = false;
        }
    }

    /// A new sample rate: suspended, told the rate and the block size, resumed.
    pub fn set_rate(&mut self, rate: f64) {
        if rate == self.rate || rate <= 0.0 {
            return;
        }
        let was = self.running;
        self.suspend();
        self.rate = rate;
        self.host.rate_bits.store(rate.to_bits(), std::sync::atomic::Ordering::Relaxed);
        self.dispatch(OP_SET_SAMPLE_RATE, 0, 0, std::ptr::null_mut(), rate as f32);
        self.dispatch(OP_SET_BLOCK_SIZE, 0, BLOCK_FRAMES as isize, std::ptr::null_mut(), 0.0);
        if was {
            self.resume();
        }
    }

    /// Interleaved float32 stereo frames through the plugin, in place, in blocks of at most
    /// BLOCK_FRAMES.
    pub fn process(&mut self, x: &mut [f32]) {
        self.resume();
        let Some(f) = (unsafe { (*self.effect).process_replacing }) else { return };
        let frames = x.len() / 2;
        PROCESSING.with(|p| p.set(true));
        let mut a = 0;
        while a < frames {
            let m = (frames - a).min(BLOCK_FRAMES);
            for ch in self.ins.iter_mut() {
                ch[..m].fill(0.0);
            }
            for i in 0..m {
                self.ins[0][i] = x[(a + i) * 2];
            }
            if self.inputs > 1 {
                for i in 0..m {
                    self.ins[1][i] = x[(a + i) * 2 + 1];
                }
            }
            for ch in self.outs.iter_mut() {
                ch[..m].fill(0.0);
            }
            let mut ins: Vec<*mut f32> = self.ins.iter_mut().map(|c| c.as_mut_ptr()).collect();
            let mut outs: Vec<*mut f32> = self.outs.iter_mut().map(|c| c.as_mut_ptr()).collect();
            unsafe { f(self.effect, ins.as_mut_ptr(), outs.as_mut_ptr(), m as i32) };
            for i in 0..m {
                x[(a + i) * 2] = self.outs[0][i];
                x[(a + i) * 2 + 1] = self.outs[1][i];
            }
            a += m;
        }
        PROCESSING.with(|p| p.set(false));
    }

    pub fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.suspend();
        self.dispatch(OP_CLOSE, 0, 0, std::ptr::null_mut(), 0.0); // the plugin frees itself
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        self.close();
    }
}

// --------------------------------------------------------------- the check ---
fn noise(frames: usize) -> Vec<f32> {
    let mut state: u64 = 0x2545_F491_4F6C_DD1D;
    (0..frames * 2)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32 - 0.5
        })
        .collect()
}

/// Load `path` in this process and check it (Err: the reason).  Run in a process of its
/// own (`probe()`), never in the app.
pub fn probe_here(path: &str) -> Result<Info, String> {
    let why = check_file(path);
    if !why.is_empty() {
        return Err(why);
    }
    let mut plugin = Plugin::load(path, PROBE_RATE)?;
    let why = plugin.refusal();
    if !why.is_empty() {
        return Err(why);
    }
    let info = plugin.info();
    let mut x = noise(TEST_FRAMES);
    plugin.process(&mut x);
    if !x.iter().all(|v| v.is_finite()) {
        return Err(BAD_SAMPLES.into());
    }
    Ok(info)
}

/// The check's answer as JSON (`{"ok": false, "reason": …}` when it failed).
pub fn probe_json(path: &str) -> Value {
    match probe_here(path) {
        Ok(info) => info.to_json(),
        Err(why) => Obj::new().put("ok", false).put("reason", why.as_str()).build(),
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn SetErrorMode(mode: u32) -> u32;
}

/// The check's process: `<plugin> <answer file>`; writes the answer (JSON).  The exit code
/// is 0 when the plugin passed, 3 when it was refused, 2 for wrong arguments.
pub fn probe_main(args: &[String]) -> i32 {
    if args.len() != 2 {
        eprintln!("usage: {PROBE_ARG} PLUGIN ANSWER.json");
        return 2;
    }
    #[cfg(windows)]
    unsafe {
        SetErrorMode(0x0001 | 0x0002 | 0x8000); // a crashing plugin ends the check without an error box
    }
    let answer = probe_json(&args[0]);
    let ok = answer.get("ok").and_then(|v| v.as_bool()) == Some(true);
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

/// Check `path` in a process of its own: `command(plugin, answer)` makes the command that
/// runs `probe_main()` (the app's own executable with `PROBE_ARG`).  Its information, or the
/// reason when it fails, crashes or does not finish within `timeout`.
pub fn probe(path: &str, command: impl FnOnce(&str, &str) -> Command, timeout: Duration) -> Result<Info, String> {
    // 2.6 (12): every check is written to the log
    let got = probe_unlogged(path, command, timeout);
    match &got {
        Ok(info) => crate::applog::info(
            "vst",
            &format!(
                "The VST plugin {path} passed the check: {} by {}",
                if info.name.is_empty() { "?" } else { &info.name },
                if info.vendor.is_empty() { "?" } else { &info.vendor }
            ),
        ),
        Err(why) => crate::applog::warning("vst", &format!("The VST plugin {path} did not pass the check: {why}")),
    };
    got
}

fn probe_unlogged(path: &str, command: impl FnOnce(&str, &str) -> Command, timeout: Duration) -> Result<Info, String> {
    let why = check_file(path);
    if !why.is_empty() {
        return Err(why);
    }
    let answer = std::env::temp_dir().join(format!(
        "realhires-vst-{}-{}.json",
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
        match Info::from_json(&data) {
            Some(info) => Ok(info),
            None => Err(data
                .get("reason")
                .and_then(|r| r.as_str())
                .filter(|r| !r.is_empty())
                .unwrap_or(NO_ANSWER)
                .to_string()),
        }
    })();
    let _ = std::fs::remove_file(&answer);
    result
}

// ------------------------------------------------------------- the state ---
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode_chunk(data: Option<&[u8]>) -> Option<String> {
    match data {
        Some(d) if !d.is_empty() => Some(crate::tagedit::b64encode(d)),
        _ => None,
    }
}

/// Standard base64 with padding (Python `base64.b64decode(…, validate=True)`), or None.
pub fn decode_chunk(text: Option<&str>) -> Option<Vec<u8>> {
    let text = text?;
    if text.is_empty() || text.len() % 4 != 0 {
        return None;
    }
    let bytes = text.as_bytes();
    let pad = bytes.iter().rev().take_while(|b| **b == b'=').count();
    if pad > 2 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let mut n: u32 = 0;
        let mut used = 0;
        for &c in chunk {
            let v = if c == b'=' {
                0
            } else {
                used += 1;
                B64.iter().position(|x| *x == c)? as u32
            };
            n = (n << 6) | v;
        }
        let take = match used {
            4 => 3,
            3 => 2,
            2 => 1,
            _ => return None,
        };
        out.extend_from_slice(&n.to_be_bytes()[1..1 + take]);
    }
    Some(out)
}

/// The `dsp.vst` entry of a plugin that passed its check.
pub fn new_entry(path: &str, info: &Info) -> VstEntry {
    let raw = Obj::new()
        .put("path", path)
        .put("on", true)
        .put("params", Value::Array(info.params.iter().map(|p| Value::Float(p.value)).collect()))
        .put("chunk", Value::Null)
        .put("name", info.name.as_str())
        .put("vendor", info.vendor.as_str())
        .put("stamp", Value::Array(stamp(path).into_iter().map(Value::Int).collect()))
        .build();
    dspchain::clean_vst(Some(&Value::Array(vec![raw]))).pop().unwrap_or_default()
}

pub fn shown_name(entry: &VstEntry) -> String {
    if !entry.name.is_empty() {
        return entry.name.clone();
    }
    let file = file_name(&entry.path);
    match file.rfind('.') {
        Some(i) if i > 0 => file[..i].to_string(),
        _ => file,
    }
}

/// One plugin of the rack: its entry, the loaded plugin (None: not loaded, `error` says why)
/// and its parameters' values right after loading (Reset).
pub struct Slot {
    pub entry: VstEntry,
    pub plugin: Option<Plugin>,
    pub error: String,
    pub defaults: Vec<f64>,
    /// not loaded yet: it is loaded when it is switched on (`LoadGuard`)
    pub waiting: bool,
}

impl Slot {
    pub fn missing(&self) -> bool {
        !Path::new(&self.entry.path).exists()
    }
}

/// What the window shows of a slot.
#[derive(Clone, Debug)]
pub struct SlotView {
    pub entry: VstEntry,
    pub loaded: bool,
    pub error: String,
    pub waiting: bool,
    pub missing: bool,
    pub defaults: Vec<f64>,
}

/// A file that exists while plugins are being loaded into the app: if it is still there at
/// the next start, that start crashed loading them (they are then switched off).
pub struct LoadGuard {
    pub path: std::path::PathBuf,
}

impl LoadGuard {
    pub fn new(folder: &Path) -> LoadGuard {
        LoadGuard { path: folder.join("vst-loading") }
    }

    pub fn crashed_before(&self) -> bool {
        self.path.exists()
    }

    /// Run `f` with the guard's file in place.
    pub fn during<T>(&self, f: impl FnOnce() -> T) -> T {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&self.path, "loading VST plugins\n");
        let out = f();
        let _ = std::fs::remove_file(&self.path);
        out
    }
}

/// How a rack checks a plugin whose file changed since it was checked.
pub type ProbeFn = Box<dyn Fn(&str) -> Result<Info, String> + Send + Sync>;

struct RackInner {
    slots: Vec<Slot>,
    version: u64,
}

/// The VST plugins the engine runs, in order.  Every call into a plugin goes through its
/// lock, so no plugin is ever called from two threads at once.
pub struct Rack {
    inner: Mutex<RackInner>,
    probe: ProbeFn,
}

impl Rack {
    pub fn new(probe: ProbeFn) -> Rack {
        Rack { inner: Mutex::new(RackInner { slots: vec![], version: 0 }), probe }
    }

    fn load_slot(&self, mut entry: VstEntry, rate: f64) -> Slot {
        let fail =
            |entry: VstEntry, error: String| Slot { entry, plugin: None, error, defaults: vec![], waiting: false };
        if !Path::new(&entry.path).exists() {
            let why = not_found(&file_name(&entry.path));
            return fail(entry, why);
        }
        let now = stamp(&entry.path);
        if now != entry.stamp {
            // the file changed since it was checked: checked again first
            if let Err(why) = (self.probe)(&entry.path) {
                return fail(entry, why);
            }
            entry.stamp = now;
        }
        let mut plugin = match Plugin::load(&entry.path, rate) {
            Ok(p) => p,
            Err(why) => return fail(entry, why),
        };
        let why = plugin.refusal();
        if !why.is_empty() {
            plugin.close();
            return fail(entry, why);
        }
        let defaults = plugin.params();
        if let Some(chunk) = decode_chunk(entry.chunk.as_deref()) {
            plugin.set_chunk(&chunk);
        }
        for (i, v) in entry.params.iter().take(plugin.param_count()).enumerate() {
            plugin.set_param(i, *v);
        }
        plugin.resume();
        Slot { entry, plugin: Some(plugin), error: String::new(), defaults, waiting: false }
    }

    /// Load the plugins of `dsp.vst` (a plugin that is gone or fails is kept as an entry with
    /// its reason).  `load` false: none is loaded now, each one when it is switched on.
    pub fn load(&self, entries: &[VstEntry], load: bool) {
        let slots: Vec<Slot> = entries
            .iter()
            .take(dspchain::MAX_VST)
            .map(|e| {
                if load {
                    self.load_slot(e.clone(), PROBE_RATE)
                } else {
                    Slot { entry: e.clone(), plugin: None, error: String::new(), defaults: vec![], waiting: true }
                }
            })
            .collect();
        let old = {
            let mut inner = self.inner.lock().unwrap();
            inner.version += 1;
            std::mem::replace(&mut inner.slots, slots)
        };
        let _guard = self.inner.lock().unwrap(); // (closing calls into the plugins)
        drop(old);
    }

    /// A plugin that passed its check, at the end, switched on (Err: why not).
    pub fn add(&self, path: &str, info: &Info) -> Result<usize, String> {
        let slot = self.load_slot(new_entry(path, info), PROBE_RATE);
        let mut inner = self.inner.lock().unwrap();
        if inner.slots.len() >= dspchain::MAX_VST {
            drop(slot);
            return Err(TOO_MANY.into());
        }
        if slot.plugin.is_none() {
            return Err(slot.error.clone());
        }
        inner.slots.push(slot);
        inner.version += 1;
        Ok(inner.slots.len() - 1)
    }

    pub fn close(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.slots.clear();
    }

    pub fn len(&self) -> usize {
        self.inner.lock().unwrap().slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn version(&self) -> u64 {
        self.inner.lock().unwrap().version
    }

    pub fn views(&self) -> Vec<SlotView> {
        let inner = self.inner.lock().unwrap();
        inner
            .slots
            .iter()
            .map(|s| SlotView {
                entry: s.entry.clone(),
                loaded: s.plugin.is_some(),
                error: s.error.clone(),
                waiting: s.waiting,
                missing: s.missing(),
                defaults: s.defaults.clone(),
            })
            .collect()
    }

    /// 2.15 (item 14): the plugins that process the sound now (on and loaded), as `entries()`
    /// gives them, so that fresh copies can be loaded with the same settings (the DSP score's
    /// test sound).
    pub fn active_entries(&self) -> Vec<VstEntry> {
        let inner = self.inner.lock().unwrap();
        let raw: Vec<Value> = inner
            .slots
            .iter()
            .filter(|s| s.entry.on)
            .filter_map(|s| {
                let p = s.plugin.as_ref()?;
                let mut e = s.entry.clone();
                e.params = p.params();
                e.chunk = encode_chunk(p.get_chunk().as_deref());
                Some(e.to_json())
            })
            .collect();
        dspchain::clean_vst(Some(&Value::Array(raw)))
    }

    /// `dsp.vst` as the plugins are now (their parameter values and chunks asked).
    pub fn entries(&self) -> Vec<VstEntry> {
        let inner = self.inner.lock().unwrap();
        let raw: Vec<Value> = inner
            .slots
            .iter()
            .map(|s| {
                let mut e = s.entry.clone();
                if let Some(p) = &s.plugin {
                    e.params = p.params();
                    e.chunk = encode_chunk(p.get_chunk().as_deref());
                }
                e.to_json()
            })
            .collect();
        dspchain::clean_vst(Some(&Value::Array(raw)))
    }

    pub fn remove(&self, i: usize) {
        let mut inner = self.inner.lock().unwrap();
        if i < inner.slots.len() {
            let slot = inner.slots.remove(i);
            inner.version += 1;
            drop(slot); // (closed under the lock)
        }
    }

    pub fn move_slot(&self, i: usize, step: isize) -> bool {
        let mut inner = self.inner.lock().unwrap();
        let j = i as isize + step;
        if i >= inner.slots.len() || j < 0 || j as usize >= inner.slots.len() {
            return false;
        }
        let slot = inner.slots.remove(i);
        inner.slots.insert(j as usize, slot);
        inner.version += 1;
        true
    }

    pub fn set_on(&self, i: usize, on: bool) {
        let mut inner = self.inner.lock().unwrap();
        if i >= inner.slots.len() {
            return;
        }
        if on && inner.slots[i].waiting {
            let entry = inner.slots[i].entry.clone();
            inner.slots[i] = self.load_slot(entry, PROBE_RATE);
        }
        inner.slots[i].entry.on = on;
        inner.version += 1;
    }

    /// The parameters of plugin `i` as the plugin shows them now.
    pub fn params(&self, i: usize) -> Vec<ParamInfo> {
        let inner = self.inner.lock().unwrap();
        match inner.slots.get(i).and_then(|s| s.plugin.as_ref()) {
            Some(p) => (0..p.param_count()).map(|k| p.param(k)).collect(),
            None => vec![],
        }
    }

    /// Set parameter `k` of plugin `i` (0..1); its new value text.
    pub fn set_param(&self, i: usize, k: usize, value: f64) -> Option<ParamInfo> {
        let mut inner = self.inner.lock().unwrap();
        let p = inner.slots.get(i).and_then(|s| s.plugin.as_ref())?;
        if k >= p.param_count() {
            return None;
        }
        p.set_param(k, value);
        let shown = p.param(k);
        inner.version += 1;
        Some(shown)
    }

    pub fn reset(&self, i: usize) {
        let mut inner = self.inner.lock().unwrap();
        let Some(s) = inner.slots.get(i) else { return };
        if let Some(p) = &s.plugin {
            for (k, v) in s.defaults.iter().enumerate() {
                p.set_param(k, *v);
            }
        }
        inner.version += 1;
    }

    pub fn active_names(&self) -> Vec<String> {
        let inner = self.inner.lock().unwrap();
        inner.slots.iter().filter(|s| s.entry.on && s.plugin.is_some()).map(|s| shown_name(&s.entry)).collect()
    }

    pub fn active(&self) -> bool {
        let inner = self.inner.lock().unwrap();
        inner.slots.iter().any(|s| s.entry.on && s.plugin.is_some())
    }

    /// Interleaved float32 stereo frames through every plugin that is on, in order (the
    /// decode thread); a sample that is not a number becomes 0 (±infinity ±1).
    pub fn process(&self, x: &mut [f32], rate: f64) {
        let mut inner = self.inner.lock().unwrap();
        let mut any = false;
        for s in inner.slots.iter_mut() {
            if !s.entry.on {
                continue;
            }
            if let Some(p) = s.plugin.as_mut() {
                p.set_rate(rate);
                p.process(x);
                any = true;
            }
        }
        if any {
            for v in x.iter_mut() {
                if v.is_nan() {
                    *v = 0.0;
                } else if v.is_infinite() {
                    *v = v.signum();
                }
            }
        }
    }
}

impl Drop for Rack {
    fn drop(&mut self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.slots.clear();
        }
    }
}

/// A dispatch for tests (the test plugin writes what the host told it as its program name).
pub fn program_name(plugin: &Plugin) -> String {
    let mut buf = vec![0u8; 512];
    plugin.dispatch(5, 0, 0, buf.as_mut_ptr() as *mut c_void, 0.0);
    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}

/// Run `f` with the plugin `i` of the rack (tests).
pub fn with_plugin<T>(rack: &Rack, i: usize, f: impl FnOnce(&Plugin) -> T) -> Option<T> {
    let inner = rack.inner.lock().unwrap();
    inner.slots.get(i).and_then(|s| s.plugin.as_ref()).map(f)
}

/// The test plugins of `tests/vst/gain.c`, built with the C compiler on the PATH (cc, gcc or
/// clang; cl on Windows), as `tests/vst_plugins.py` builds them: for the tests of both crates.
pub mod test_plugins {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    pub const KINDS: [(&str, u32); 9] = [
        ("gain", 0),
        ("synth", 1),
        ("mono", 2),
        ("crash", 3),
        ("hang", 4),
        ("noreplacing", 5),
        ("noentry", 6),
        ("badmagic", 7),
        ("nan", 8),
    ];
    pub const NO_COMPILER: &str = "no C compiler (cc, gcc, clang or cl) on the PATH to build the test VST plugins";

    pub fn suffix() -> &'static str {
        if cfg!(windows) {
            ".dll"
        } else if cfg!(target_os = "macos") {
            ".dylib"
        } else {
            ".so"
        }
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

    /// The source, found from this crate's folder (the repository's `tests/vst/gain.c`).
    pub fn source() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/vst/gain.c")
    }

    /// Every test plugin built into `dir` (kind → file), or None without a compiler.
    pub fn build(dir: &Path) -> Option<HashMap<String, String>> {
        let source = source();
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
                        c.args(["-O2", &format!("-DKIND={n}"), "-o"]).arg(&file).arg(&source);
                        if !cfg!(windows) && !cfg!(target_os = "macos") {
                            c.arg("-lm");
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
