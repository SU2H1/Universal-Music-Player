//! The error log (2.6, item 12 of docs/player-spec.md): what goes wrong and what the
//! background work does, written to text files on this computer for finding and fixing
//! problems.  Nothing is sent anywhere.
//!
//! The port of `realhires/applog.py`: both apps write the same files, checked by
//! `rust/tools/gen_applog_vectors.py` → `tests/python_applog.json` (`applog_vectors.rs`).
//!
//! * The folder is `logs` in the data folder (`store::data_dir()`), or `$REALHIRES_LOGS`.
//! * One file per local day, `YYYY-MM-DD.log` (UTF-8, "\n" line ends).  Files older than
//!   `KEEP_DAYS` days are removed, and the oldest ones while all of them together are above
//!   `MAX_TOTAL_BYTES` (never today's; once today's file alone is that large, nothing more
//!   is written to it).  Other files in the folder are never touched.
//! * An entry is `<time> <LEVEL> <source>: <text>`, the time local with milliseconds, the
//!   level `ERROR`, `WARNING` or `INFO` padded to seven characters, the source a short
//!   lower-case word; the text's further lines follow, each indented by four spaces.
//! * Keys, tokens, passwords, cookies and the Authorization header are replaced by
//!   `[hidden]` before anything is written (`redact()`).
//!
//! Nothing is written until a program asks for it: the apps call `start_app()`, the
//! command-line tool `use_file()` for `--log FILE`.  Writing never fails loudly.

use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, Timelike};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const LOGS_ENV: &str = "REALHIRES_LOGS";
pub const FOLDER_NAME: &str = "logs";
pub const SUFFIX: &str = ".log";
pub const KEEP_DAYS: i64 = 14;
pub const MAX_TOTAL_BYTES: u64 = 20 * 1024 * 1024;
pub const ERROR: &str = "ERROR";
pub const WARNING: &str = "WARNING";
pub const INFO: &str = "INFO";
/// APK 1.2: the entries only Debug mode writes (`debug()`).
pub const DEBUG: &str = "DEBUG";
pub const LEVELS: [&str; 4] = [ERROR, WARNING, INFO, DEBUG];
/// The indent of an entry's further lines.
pub const CONT: &str = "    ";
pub const HIDDEN: &str = "[hidden]";
/// Longer texts keep their start (`HEAD_CHARS`) and end.
pub const MAX_ENTRY_CHARS: usize = 65536;
pub const HEAD_CHARS: usize = 16384;
pub const MAX_SOURCE: usize = 32;
/// Entries the Show Log window keeps.
pub const MAX_SHOWN: usize = 2000;
/// Read of each file when the window opens.
pub const TAIL_BYTES: u64 = 2 * 1024 * 1024;
/// The last errors in Copy Diagnostic Information.
pub const DIAGNOSTIC_ERRORS: usize = 10;
/// The level filter of the Show Log window.
pub const FILTERS: [&str; 3] = ["Errors", "Warnings", "Everything"];

/// Names whose value after ":" is hidden to the end of the line (a header line).
pub const HEADER_NAMES: [&str; 8] =
    ["authorization", "proxy-authorization", "x-api-key", "api-key", "apikey", "x-auth-token", "cookie", "set-cookie"];
/// Names whose values are never written ("name=value", a quoted '"name": "value"').
pub const SECRET_NAMES: [&str; 26] = [
    "authorization",
    "proxy-authorization",
    "x-api-key",
    "api-key",
    "apikey",
    "x-auth-token",
    "cookie",
    "set-cookie",
    "key",
    "api_key",
    "token",
    "access_token",
    "refresh_token",
    "id_token",
    "auth",
    "auth_token",
    "password",
    "passwd",
    "pwd",
    "secret",
    "client_secret",
    "signature",
    "sig",
    "session",
    "sessionid",
    "private_key",
];

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn value_stop(c: char) -> bool {
    " \t\n&;,\"'<>()[]{}".contains(c)
}

fn url_stop(c: char) -> bool {
    "/?#@ \t\n\"'<>".contains(c)
}

fn source_char(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'
}

// ------------------------------------------------------------- the texts ---

/// `text` with every secret replaced by `HIDDEN` (see `realhires/applog.py` `redact()`).
pub fn redact(text: &str) -> String {
    let t: Vec<char> = text.chars().collect();
    let n = t.len();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < n {
        let c = t[i];
        if c == ':' && i + 2 < n && t[i + 1] == '/' && t[i + 2] == '/' {
            let mut k = i + 3;
            while k < n && !url_stop(t[k]) {
                k += 1;
            }
            if k < n && t[k] == '@' && k > i + 3 {
                out.push_str("://");
                out.push_str(HIDDEN);
                out.push('@');
                i = k + 1;
            } else {
                out.push_str("://");
                i += 3;
            }
            continue;
        }
        if name_char(c) && (i == 0 || !name_char(t[i - 1])) {
            let mut j = i;
            while j < n && name_char(t[j]) {
                j += 1;
            }
            let name: String = t[i..j].iter().collect();
            let key = name.trim_start_matches('-').to_ascii_lowercase();
            out.push_str(&name);
            match secret_end(&t, i, j, &key) {
                Some((start, stop)) => {
                    out.extend(t[j..start].iter());
                    out.push_str(HIDDEN);
                    i = stop;
                }
                None => i = j,
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// For the name t[i..j]: (where its value starts, where it ends), or None.
fn secret_end(t: &[char], i: usize, j: usize, key: &str) -> Option<(usize, usize)> {
    let n = t.len();
    if key == "bearer" {
        let mut k = j;
        while k < n && t[k] == ' ' {
            k += 1;
        }
        let mut e = k;
        while e < n && !" \t\n".contains(t[e]) {
            e += 1;
        }
        return (k > j && e > k).then_some((k, e));
    }
    if !SECRET_NAMES.contains(&key) {
        return None;
    }
    let mut k = j;
    let quote = if i > 0 && (t[i - 1] == '"' || t[i - 1] == '\'') { Some(t[i - 1]) } else { None };
    if let Some(q) = quote {
        if k < n && t[k] == q {
            k += 1;
        }
    }
    while k < n && (t[k] == ' ' || t[k] == '\t') {
        k += 1;
    }
    if k >= n || (t[k] != '=' && t[k] != ':') {
        return None;
    }
    let sep = t[k];
    if sep == ':' && quote.is_none() && !HEADER_NAMES.contains(&key) {
        return None;
    }
    k += 1;
    while k < n && (t[k] == ' ' || t[k] == '\t') {
        k += 1;
    }
    let (start, mut e);
    if k < n && (t[k] == '"' || t[k] == '\'') {
        let q = t[k];
        start = k + 1;
        e = start;
        while e < n && t[e] != q && t[e] != '\n' {
            e += 1;
        }
    } else if sep == ':' && quote.is_none() {
        start = k;
        e = k;
        while e < n && t[e] != '\n' {
            e += 1;
        }
    } else {
        start = k;
        e = k;
        while e < n && !value_stop(t[e]) {
            e += 1;
        }
    }
    (e > start).then_some((start, e))
}

/// The text as an entry holds it (see `realhires/applog.py` `clean_message()`).
pub fn clean_message(text: &str) -> String {
    let s = text.replace("\r\n", "\n").replace('\r', "\n");
    let s = redact(&s);
    let s: String = s
        .chars()
        .map(|c| if c == '\n' || c == '\t' || (c as u32 >= 32 && c as u32 != 127) { c } else { '\u{FFFD}' })
        .collect();
    let s = s.trim_matches(|c| c == ' ' || c == '\t' || c == '\n');
    let chars: Vec<char> = s.chars().collect();
    if chars.len() > MAX_ENTRY_CHARS {
        let left = chars.len() - MAX_ENTRY_CHARS;
        let head: String = chars[..HEAD_CHARS].iter().collect();
        let tail: String = chars[chars.len() - (MAX_ENTRY_CHARS - HEAD_CHARS)..].iter().collect();
        return format!("{head}\n… {left} characters left out …\n{tail}");
    }
    s.to_string()
}

/// A source as it is written: ASCII lower case, other characters but digits and "-"
/// made "-", no "-" at either end, at most `MAX_SOURCE` characters, "app" when empty.
pub fn clean_source(source: &str) -> String {
    let s: String = source
        .chars()
        .map(|c| c.to_ascii_lowercase())
        .map(|c| if source_char(c) { c } else { '-' })
        .collect();
    let s: String = s.trim_matches('-').chars().take(MAX_SOURCE).collect();
    let s = s.trim_matches('-');
    if s.is_empty() {
        "app".into()
    } else {
        s.to_string()
    }
}

/// '2026-12-02 23:46:43.123' (the local time with milliseconds).
pub fn stamp(when: &NaiveDateTime) -> String {
    format!("{}.{:03}", when.format("%Y-%m-%d %H:%M:%S"), (when.nanosecond() / 1_000_000).min(999))
}

/// One entry of the log.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// As written ('' never happens for a parsed entry).
    pub time: String,
    pub level: String,
    pub source: String,
    pub message: String,
}

impl Entry {
    /// The entry as it is written (without the last line end).
    pub fn text(&self) -> String {
        render(&self.time, &self.level, &self.source, &self.message)
    }
}

pub fn render(time: &str, level: &str, source: &str, message: &str) -> String {
    let mut lines = message.split('\n');
    let first = lines.next().unwrap_or("");
    let mut out = format!("{time} {level:<7} {source}:");
    if !first.is_empty() {
        out.push(' ');
        out.push_str(first);
    }
    for l in lines {
        out.push('\n');
        out.push_str(CONT);
        out.push_str(l);
    }
    out
}

/// The text written for one entry, ending with "\n".
pub fn format_entry(time: &str, level: &str, source: &str, message: &str) -> String {
    let level = if LEVELS.contains(&level) { level } else { INFO };
    render(time, level, &clean_source(source), &clean_message(message)) + "\n"
}

fn is_stamp(b: &[u8]) -> bool {
    b.len() == 23
        && b.iter().enumerate().all(|(k, &c)| match k {
            4 | 7 => c == b'-',
            10 => c == b' ',
            13 | 16 => c == b':',
            19 => c == b'.',
            _ => c.is_ascii_digit(),
        })
}

/// (time, level, source, text) of an entry's first line, or None.
pub fn parse_head(line: &str) -> Option<(String, String, String, String)> {
    let b = line.as_bytes();
    if b.len() < 25 || !is_stamp(&b[..23]) || b[23] != b' ' {
        return None;
    }
    let rest = &line[24..];
    let level = LEVELS.into_iter().find(|lv| rest.starts_with(lv) && rest[lv.len()..].starts_with(' '))?;
    let rest = rest[level.len()..].trim_start_matches(' ');
    let colon = rest.find(':').filter(|&c| c > 0)?;
    let source = &rest[..colon];
    if !source.chars().all(source_char) {
        return None;
    }
    let text = &rest[colon + 1..];
    let text = text.strip_prefix(' ').unwrap_or(text);
    Some((line[..23].to_string(), level.to_string(), source.to_string(), text.to_string()))
}

/// The entries of a log file's text (see `realhires/applog.py` `parse()`).
pub fn parse(text: &str) -> Vec<Entry> {
    let mut pieces: Vec<&str> = text.split('\n').collect();
    if pieces.last() == Some(&"") {
        pieces.pop();
    }
    let mut entries: Vec<(Entry, Vec<String>)> = Vec::new();
    for line in pieces {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some((time, level, source, first)) = parse_head(line) {
            entries.push((Entry { time, level, source, message: String::new() }, vec![first]));
        } else if let Some((_, lines)) = entries.last_mut() {
            lines.push(line.strip_prefix(CONT).unwrap_or(line).to_string());
        }
    }
    entries
        .into_iter()
        .map(|(mut e, lines)| {
            e.message = lines.join("\n");
            e
        })
        .collect()
}

/// The levels the Show Log window shows with its filter at `choice` (every level for an
/// unknown choice).
pub fn filter_levels(choice: &str) -> &'static [&'static str] {
    match choice {
        "Errors" => &LEVELS[..1],
        "Warnings" => &LEVELS[..2],
        _ => &LEVELS[..],
    }
}

pub fn shown(entries: &[Entry], choice: &str) -> Vec<Entry> {
    let levels = filter_levels(choice);
    entries.iter().filter(|e| levels.contains(&e.level.as_str())).cloned().collect()
}

/// The index of the last entry written at `time` (as `stamp()` gives it) by `source`,
/// None when there is none (2.6, 1z: a click on a playback error opens its entry).
pub fn find_entry(entries: &[Entry], time: &str, source: &str) -> Option<usize> {
    entries.iter().rposition(|e| e.time == time && e.source == source)
}

/// The entries as the log holds them (Copy in the Show Log window).
pub fn entries_text(entries: &[Entry]) -> String {
    entries.iter().map(|e| e.text() + "\n").collect()
}

// ------------------------------------------------------------- the files ---

/// Where the log files are: $REALHIRES_LOGS, else `logs` in the data folder.
pub fn folder() -> PathBuf {
    std::env::var_os(LOGS_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::store::data_dir().join(FOLDER_NAME))
}

pub fn file_name(day: NaiveDate) -> String {
    format!("{:04}-{:02}-{:02}{SUFFIX}", day.year(), day.month(), day.day())
}

/// The day of a log file's name ('2026-12-02.log'), None for any other name.
pub fn day_of(name: &str) -> Option<NaiveDate> {
    let b = name.as_bytes();
    if b.len() != 10 + SUFFIX.len() || !name.ends_with(SUFFIX) {
        return None;
    }
    if b[4] != b'-' || b[7] != b'-' || !b[..10].iter().enumerate().all(|(k, c)| k == 4 || k == 7 || c.is_ascii_digit()) {
        return None;
    }
    let num = |a: usize, z: usize| name[a..z].parse::<u32>().ok();
    let (y, m, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    if y < 1 {
        return None; // (Python's dates start at year 1)
    }
    NaiveDate::from_ymd_opt(y as i32, m, d)
}

/// Which of the folder's files (name, size) go: the log files of days before the last
/// `KEEP_DAYS` (today included), then the oldest while the rest is above
/// `MAX_TOTAL_BYTES`, never today's or a later one.  Other names are never named.
pub fn to_remove(files: &[(String, u64)], today: NaiveDate) -> Vec<String> {
    let mut dated: Vec<(NaiveDate, &str, u64)> =
        files.iter().filter_map(|(n, s)| day_of(n).map(|d| (d, n.as_str(), *s))).collect();
    dated.sort();
    let first = today - Duration::days(KEEP_DAYS - 1);
    let mut gone: Vec<String> = dated.iter().filter(|x| x.0 < first).map(|x| x.1.to_string()).collect();
    let kept: Vec<&(NaiveDate, &str, u64)> = dated.iter().filter(|x| x.0 >= first).collect();
    let mut total: u64 = kept.iter().map(|x| x.2).sum();
    for (d, name, size) in kept {
        if total <= MAX_TOTAL_BYTES || *d >= today {
            break;
        }
        gone.push(name.to_string());
        total -= size;
    }
    gone
}

/// The log files' names in the folder, oldest first.
pub fn log_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| day_of(n).is_some())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// Remove the files `to_remove()` names; returns their names.
pub fn prune(dir: &Path, today: NaiveDate) -> Vec<String> {
    let files: Vec<(String, u64)> = log_files(dir)
        .into_iter()
        .filter_map(|n| std::fs::metadata(dir.join(&n)).ok().map(|m| (n, m.len())))
        .collect();
    let gone = to_remove(&files, today);
    for name in &gone {
        let _ = std::fs::remove_file(dir.join(name));
    }
    gone
}

// ------------------------------------------------------------- writing ---

#[derive(Clone, Debug, PartialEq)]
enum Mode {
    Off,
    /// The day files of this folder (None: `folder()`, read at every write).
    Folder(Option<PathBuf>),
    /// Every entry to one file (the command-line tool's --log FILE).
    File(PathBuf),
}

struct State {
    mode: Mode,
    pruned: Option<(PathBuf, NaiveDate)>,
}

static STATE: Mutex<State> = Mutex::new(State { mode: Mode::Off, pruned: None });

thread_local! {
    /// Set while this thread writes (a panic there must not log again).
    static WRITING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Write to the day files of `dir` (None: `folder()`, read at every write).
pub fn use_folder(dir: Option<PathBuf>) {
    let mut s = state();
    s.mode = Mode::Folder(dir);
    s.pruned = None;
}

/// Write every entry to this one file (the command-line tool's --log FILE).
pub fn use_file(path: &Path) {
    state().mode = Mode::File(PathBuf::from(crate::paths::abspath(&path.to_string_lossy())));
}

/// Write nothing from now on (tests).
pub fn stop() {
    let mut s = state();
    s.mode = Mode::Off;
    s.pruned = None;
}

pub fn enabled() -> bool {
    state().mode != Mode::Off
}

/// Write one entry; returns the file written to, None when nothing was written.
pub fn log(level: &str, source: &str, message: &str) -> Option<PathBuf> {
    log_at(level, source, message, Local::now().naive_local())
}

/// `log()` at a given local time (tests).
pub fn log_at(level: &str, source: &str, message: &str, when: NaiveDateTime) -> Option<PathBuf> {
    if WRITING.with(|w| w.get()) || !enabled() {
        return None;
    }
    WRITING.with(|w| w.set(true));
    let text = format_entry(&stamp(&when), level, source, message);
    let written = (|| {
        let mut s = state();
        let path = match s.mode.clone() {
            Mode::Off => return None,
            Mode::File(p) => {
                if let Some(parent) = p.parent().filter(|p| !p.as_os_str().is_empty()) {
                    let _ = std::fs::create_dir_all(parent);
                }
                p
            }
            Mode::Folder(dir) => {
                let dir = dir.unwrap_or_else(folder);
                std::fs::create_dir_all(&dir).ok()?;
                let day = when.date();
                if s.pruned.as_ref() != Some(&(dir.clone(), day)) {
                    s.pruned = Some((dir.clone(), day));
                    prune(&dir, day);
                }
                let p = dir.join(file_name(day));
                if std::fs::metadata(&p).map(|m| m.len() >= MAX_TOTAL_BYTES).unwrap_or(false) {
                    return None;
                }
                p
            }
        };
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path).ok()?;
        f.write_all(text.as_bytes()).ok()?;
        Some(path)
    })();
    WRITING.with(|w| w.set(false));
    written
}

/// `log()` now; returns the time of the entry as written (`stamp()`), which
/// `find_entry()` finds again, or "" when nothing was written (2.6, 1z).
pub fn log_entry(level: &str, source: &str, message: &str) -> String {
    let when = Local::now().naive_local();
    match log_at(level, source, message, when) {
        Some(_) => stamp(&when),
        None => String::new(),
    }
}

pub fn error(source: &str, message: &str) -> Option<PathBuf> {
    log(ERROR, source, message)
}

pub fn warning(source: &str, message: &str) -> Option<PathBuf> {
    log(WARNING, source, message)
}

pub fn info(source: &str, message: &str) -> Option<PathBuf> {
    log(INFO, source, message)
}

/// Debug mode (APK 1.2, the user's ask of 2026-12-14: "Add debug mode in option"; the setting
/// `debug_log`): the log also records what the app does step by step (`debug()`).
static DEBUG_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_debug(on: bool) {
    DEBUG_ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn debug_on() -> bool {
    DEBUG_ON.load(std::sync::atomic::Ordering::Relaxed)
}

/// A detail for finding a problem, written only in Debug mode (level DEBUG).
pub fn debug(source: &str, message: &str) -> Option<PathBuf> {
    if !debug_on() {
        return None;
    }
    log(DEBUG, source, message)
}

/// Log a scan result that is an ERROR (the analysis failed) with its whole reason.
pub fn scan_failure(r: &crate::verdict::FileResult) -> Option<PathBuf> {
    if r.verdict != crate::verdict::Verdict::Error {
        return None;
    }
    error("scan", &format!("{} could not be analysed: {}", r.path, r.reasons.join("\n")))
}

/// Log the threads that stop with a panic (the panic hook, kept before the earlier one), once.
pub fn install_panic_hook() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let thread = std::thread::current();
            let name = thread.name().unwrap_or("?");
            let what = info
                .payload()
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic".into());
            let at = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
            error("thread", &format!("The thread {name} stopped: panicked at {at}:\n{what}"));
            before(info);
        }));
    });
}

// ------------------------------------------------------------- reading ---

/// The file's last `limit` bytes from a line start, and its size.
fn read_tail(path: &Path, limit: u64) -> std::io::Result<(Vec<u8>, u64)> {
    let mut f = std::fs::File::open(path)?;
    let size = f.seek(SeekFrom::End(0))?;
    let start = size.saturating_sub(limit);
    f.seek(SeekFrom::Start(start))?;
    let mut data = Vec::new();
    f.take(size - start).read_to_end(&mut data)?;
    if start > 0 {
        data = match data.iter().position(|&b| b == b'\n') {
            Some(cut) => data[cut + 1..].to_vec(),
            None => Vec::new(),
        };
    }
    Ok((data, size))
}

/// The last `limit` entries of the log (those `keep` accepts), oldest first.
pub fn read_entries(dir: &Path, limit: usize, keep: impl Fn(&Entry) -> bool) -> Vec<Entry> {
    let mut got: Vec<Entry> = Vec::new();
    for name in log_files(dir).iter().rev() {
        let Ok((data, _)) = read_tail(&dir.join(name), TAIL_BYTES) else { continue };
        let mut entries: Vec<Entry> = parse(&String::from_utf8_lossy(&data)).into_iter().filter(|e| keep(e)).collect();
        entries.append(&mut got);
        got = entries;
        if got.len() >= limit {
            break;
        }
    }
    let skip = got.len().saturating_sub(limit);
    got.split_off(skip)
}

pub fn last_errors(dir: &Path, count: usize) -> Vec<Entry> {
    read_entries(dir, count, |e| e.level == ERROR)
}

/// Reads the log as it grows, for the Show Log window: `start()` gives the last entries,
/// then each `poll()` the entries written since (by either app), going on in the next
/// day's file when it appears.
#[derive(Debug, Default)]
pub struct Follower {
    pub dir: Option<PathBuf>,
    pub limit: usize,
    name: Option<String>,
    offset: u64,
    rest: Vec<u8>,
}

impl Follower {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Follower { dir, limit: MAX_SHOWN, ..Default::default() }
    }

    pub fn folder(&self) -> PathBuf {
        self.dir.clone().unwrap_or_else(folder)
    }

    pub fn start(&mut self) -> Vec<Entry> {
        let dir = self.folder();
        let names = log_files(&dir);
        self.name = names.last().cloned();
        self.offset = 0;
        self.rest.clear();
        let mut got: Vec<Entry> = Vec::new();
        for name in names.iter().rev() {
            let Ok((mut data, size)) = read_tail(&dir.join(name), TAIL_BYTES) else { continue };
            if Some(name) == self.name.as_ref() {
                self.offset = size;
                let cut = data.iter().rposition(|&b| b == b'\n').map(|p| p + 1).unwrap_or(0);
                self.rest = data.split_off(cut);
            }
            let mut entries = parse(&String::from_utf8_lossy(&data));
            entries.append(&mut got);
            got = entries;
            if got.len() >= self.limit {
                break;
            }
        }
        let skip = got.len().saturating_sub(self.limit);
        got.split_off(skip)
    }

    pub fn poll(&mut self) -> Vec<Entry> {
        let names = log_files(&self.folder());
        let Some(newest) = names.last().cloned() else {
            self.name = None;
            self.offset = 0;
            self.rest.clear();
            return Vec::new();
        };
        let mut out = Vec::new();
        if self.name.as_ref() != Some(&newest) {
            if let Some(old) = self.name.clone().filter(|n| names.contains(n)) {
                out.extend(self.read(&old)); // the day changed: the rest of the day before first
            }
            self.name = Some(newest.clone());
            self.offset = 0;
            self.rest.clear();
        }
        out.extend(self.read(&newest));
        out
    }

    fn read(&mut self, name: &str) -> Vec<Entry> {
        let path = self.folder().join(name);
        let Ok(size) = std::fs::metadata(&path).map(|m| m.len()) else { return Vec::new() };
        if size < self.offset {
            self.offset = 0; // made again: from its start
            self.rest.clear();
        }
        if size == self.offset {
            return Vec::new();
        }
        let mut data = Vec::new();
        let read = std::fs::File::open(&path).and_then(|mut f| {
            f.seek(SeekFrom::Start(self.offset))?;
            f.take(size - self.offset).read_to_end(&mut data)
        });
        if read.is_err() {
            return Vec::new();
        }
        self.offset += data.len() as u64;
        let mut all = std::mem::take(&mut self.rest);
        all.extend(data);
        let cut = all.iter().rposition(|&b| b == b'\n').map(|p| p + 1).unwrap_or(0);
        self.rest = all.split_off(cut);
        parse(&String::from_utf8_lossy(&all))
    }
}

// ------------------------------------------------------ the facts at start ---

pub fn app_line(version: &str, flavour: &str) -> String {
    format!("{} {version} ({flavour})", crate::APP_NAME)
}

pub fn startup_lines(app: &str, system: &str, ffmpeg: &str, device: Option<&str>) -> Vec<String> {
    let mut lines = vec![app.to_string(), format!("System: {system}"), format!("FFmpeg: {ffmpeg}")];
    if let Some(d) = device {
        lines.push(format!("Sound output: {}", if d.is_empty() { "System default" } else { d }));
    }
    lines
}

/// The first entry of a start: what started, on which system, with which FFmpeg and
/// sound output (None: the command-line tool, which plays nothing).
pub fn startup_text(app: &str, system: &str, ffmpeg: &str, device: Option<&str>) -> String {
    let mut lines = startup_lines(app, system, ffmpeg, device);
    lines[0] = format!("Started {}", lines[0]);
    lines.join("\n")
}

/// Copy Diagnostic Information: version, system, FFmpeg, sound output, the log folder
/// and the last errors (oldest first), for pasting into an issue.
pub fn diagnostics(app: &str, system: &str, ffmpeg: &str, device: Option<&str>, dir: &str, errors: &[Entry]) -> String {
    let mut lines = startup_lines(app, system, ffmpeg, device);
    lines.push(format!("Log folder: {dir}"));
    lines.push(String::new());
    if errors.is_empty() {
        lines.push(format!("Last errors: none in the last {KEEP_DAYS} days."));
    } else {
        lines.push(format!("Last errors ({}, the newest last):", errors.len()));
        lines.extend(errors.iter().map(Entry::text));
    }
    lines.join("\n") + "\n"
}

/// PRETTY_NAME of /etc/os-release's text ('' when it has none).
pub fn os_release(text: &str) -> String {
    for line in text.split(['\n', '\r']) {
        if let Some(v) = line.strip_prefix("PRETTY_NAME=") {
            let v = v.trim();
            let v = if v.len() >= 2 && (v.starts_with('"') && v.ends_with('"') || v.starts_with('\'') && v.ends_with('\''))
            {
                &v[1..v.len() - 1]
            } else {
                v
            };
            return v.trim().to_string();
        }
    }
    String::new()
}

fn run_first_line(program: &str, args: &[&str]) -> String {
    crate::probe::command(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().lines().next().unwrap_or("").trim().to_string())
        .unwrap_or_default()
}

/// 'Linux 6.8.0 (x86_64), Ubuntu 24.04 LTS', 'macOS 14.5 (aarch64)', 'Windows 10.0.22631 (x86_64)'.
pub fn system_text() -> String {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| {
        let (name, release, extra) = if cfg!(target_os = "linux") {
            let release = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim().to_string();
            ("Linux".to_string(), release, os_release(&std::fs::read_to_string("/etc/os-release").unwrap_or_default()))
        } else if cfg!(target_os = "macos") {
            ("macOS".to_string(), run_first_line("sw_vers", &["-productVersion"]), String::new())
        } else if cfg!(windows) {
            // "Microsoft Windows [Version 10.0.22631.4460]" → "10.0.22631"
            let ver = run_first_line("cmd", &["/c", "ver"]);
            let inner = ver.split('[').nth(1).unwrap_or("").trim_end_matches(']').trim_start_matches("Version").trim();
            ("Windows".to_string(), inner.split('.').take(3).collect::<Vec<_>>().join("."), String::new())
        } else {
            (std::env::consts::OS.to_string(), String::new(), String::new())
        };
        let mut text = format!("{name} {release}").trim().to_string();
        text += &format!(" ({})", std::env::consts::ARCH);
        if !extra.is_empty() {
            text += &format!(", {extra}");
        }
        text
    })
    .clone()
}

/// The first line of `ffmpeg -version` and which FFmpeg it is (asked once).
pub fn ffmpeg_text() -> String {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| {
        let path = crate::probe::tool("ffmpeg");
        match crate::probe::command(&path).arg("-version").stdin(std::process::Stdio::null()).output() {
            Ok(o) => {
                let out = String::from_utf8_lossy(&o.stdout);
                let first = out.trim().lines().next().unwrap_or("").trim();
                format!("{} ({})", if first.is_empty() { "no version" } else { first }, path.display())
            }
            Err(e) => format!("not working ({}: {e})", path.display()),
        }
    })
    .clone()
}

pub const RUST_FLAVOUR: &str = "Rust version";

/// An app starts: its log goes to the day files, panicking threads are logged, and the
/// start's facts are written (in a thread: asking FFmpeg its version takes a moment).
pub fn start_app(device: Option<String>) -> std::thread::JoinHandle<()> {
    if !matches!(state().mode, Mode::Folder(_)) {
        use_folder(None);
    }
    install_panic_hook();
    std::thread::Builder::new()
        .name("log-start".into())
        .spawn(move || {
            info("app", &startup_text(&app_line(crate::VERSION, RUST_FLAVOUR), &system_text(), &ffmpeg_text(), device.as_deref()));
        })
        .expect("a thread")
}

/// Copy Diagnostic Information of the Rust app.
pub fn diagnostic_text(device: Option<&str>) -> String {
    let dir = match &state().mode {
        Mode::Folder(Some(d)) => d.clone(),
        _ => folder(),
    };
    diagnostics(
        &app_line(crate::VERSION, RUST_FLAVOUR),
        &system_text(),
        &ffmpeg_text(),
        device,
        &dir.to_string_lossy(),
        &last_errors(&dir, DIAGNOSTIC_ERRORS),
    )
}

/// The folder the log is written to now (the Show Log window's Open Log Folder).
pub fn current_folder() -> PathBuf {
    match &state().mode {
        Mode::Folder(Some(d)) => d.clone(),
        _ => folder(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rhr-applog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_follower_reads_what_is_written_and_the_next_day() {
        let d = tmp("follow");
        let day = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        std::fs::write(d.join("2026-12-01.log"), format_entry("2026-12-01 10:00:00.000", ERROR, "scan", "old\nline")).unwrap();
        std::fs::write(d.join("notes.txt"), "not a log").unwrap();
        let mut f = Follower::new(Some(d.clone()));
        let first = f.start();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].message, "old\nline");
        assert!(f.poll().is_empty());
        // a half-written entry waits for its end
        let path = d.join("2026-12-01.log");
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"2026-12-01 10:00:01.000 WARNING lyrics: busy").unwrap();
        assert!(f.poll().is_empty());
        file.write_all(b"\n").unwrap();
        let got = f.poll();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].level, WARNING);
        // the next day's file: the rest of the day before first
        file.write_all(format_entry("2026-12-01 23:59:59.999", INFO, "app", "late").as_bytes()).unwrap();
        std::fs::write(d.join(file_name(day("2026-12-02"))), format_entry("2026-12-02 00:00:00.001", ERROR, "app", "new"))
            .unwrap();
        let got: Vec<String> = f.poll().into_iter().map(|e| e.message).collect();
        assert_eq!(got, ["late", "new"]);
        // a file made again (smaller) is read from its start
        std::fs::write(d.join("2026-12-02.log"), format_entry("2026-12-02 00:00:00.002", ERROR, "x", "z")).unwrap();
        assert_eq!(f.poll().len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn writing_to_a_folder_and_to_a_file_prunes_and_redacts() {
        // (other tests of this crate run beside this one and may log failures of their own
        // meanwhile: only this test's entries are looked at, on today's date)
        let d = tmp("write");
        let today = Local::now().date_naive();
        let old = d.join(file_name(today - Duration::days(40)));
        std::fs::write(&old, "x\n").unwrap();
        std::fs::write(d.join("keep.txt"), "x\n").unwrap();
        use_folder(Some(d.clone()));
        let when = today.and_hms_milli_opt(0, 0, 0, 123).unwrap();
        let p = log_at(ERROR, "playback", "failed: GET /x?api_key=secret\nFFmpeg said so", when).unwrap();
        assert_eq!(p, d.join(file_name(today)));
        assert!(!old.exists() && d.join("keep.txt").exists());
        let text = std::fs::read_to_string(&p).unwrap();
        let want = format!("{} ERROR   playback: failed: GET /x?api_key=[hidden]\n    FFmpeg said so\n", stamp(&when));
        assert!(text.contains(&want), "{text}");
        assert_eq!(last_errors(&d, 100).iter().filter(|e| e.source == "playback").count(), 1);
        let file = d.join("sub").join("cli.log");
        use_file(&file);
        log_at(WARNING, "fix", "w", when);
        assert!(std::fs::read_to_string(&file).unwrap().contains(&format!("{} WARNING fix: w\n", stamp(&when))));
        stop();
        assert!(log_at(ERROR, "x", "nothing", when).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
