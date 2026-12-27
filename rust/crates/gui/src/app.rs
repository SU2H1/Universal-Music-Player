//! The main window: sources, file list or album/artist cards, filters, find
//! bar, dashboard and status bar (the counterpart of `realhires/gui.py`).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Key, KeyboardShortcut, Layout, Margin, Modifiers,
    Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2,
};
use egui_extras::{Column, TableBuilder};
use realhires::analysis::imap_get;
use realhires::eta::ScanEta;
use realhires::fix::{fix_advice, fix_outlook, FIXABLE_VERDICTS};
use realhires::i18n::{self, tr_name, tr_text};
use realhires::library::{group_results, sort_groups, Group, GroupMode};
use realhires::paths::{abspath, file_name, parent};
use realhires::pyfmt::{f, fs, g};
use realhires::settings::{self, Settings};
use realhires::store::{open_store, settings_key, ResultStore};
use realhires::verdict::{saved_note, FileResult, Verdict, PROBLEM_VERDICTS, VERDICT_ORDER};
use realhires::{n_, tr};

use crate::dialogs::{Confirm, ConfirmAction, FixDoneWindow, FixWindow, SettingsWindow, SummaryWindow};
use crate::icons::{self, Icon};
use crate::look::{self, mix, Palette};
use crate::lyrics::{lyrics_job, LyricsWindow};
use crate::plots::{self, SpectroTexture, State};
use crate::style::*;
use crate::work::{self, GraphWorker, LookupRequest, Msg, PlotCache, Post, ScanJob, Stamp};
use crate::phone::PhonePage;

#[path = "qcphone.rs"]
mod qcphone;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Files,
    Album,
    Artist,
}

impl View {
    pub fn from_setting(s: &str) -> View {
        match s {
            "By album" => View::Album,
            "By artist" => View::Artist,
            _ => View::Files,
        }
    }
    /// The setting value (also a key); show it with `i18n::tr()`.
    pub fn label(self) -> &'static str {
        match self {
            View::Files => n_!("Files"),
            View::Album => n_!("By album"),
            View::Artist => n_!("By artist"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Col {
    Verdict,
    Why,
    Claimed,
    Estimated,
    Bandwidth,
    Fix,
    Name,
    Folder,
    Track,
}

/// 2.6 (1y): how long the sidebar shows the scan's lyrics summary after it ends.
pub const LYRICS_SUMMARY: std::time::Duration = std::time::Duration::from_secs(4);

/// 2.6 (1ao): the lines of the Details text the dashboard always has room for; the rest
/// scrolls under the buttons.
pub const DETAILS_MIN_LINES: f32 = 3.0;

/// The inner margin of the Quality Check dashboard's rounded panel.
const DASHBOARD_PAD: i8 = 14;

/// The gap between the columns of the dashboard's facts.
const FACT_GAP: f32 = 10.0;

/// How many facts (label and value) one row of the dashboard's grid holds: three where every
/// column's widest fits the room, else two (2.6, 1ao).
fn facts_per_row(ui: &Ui, facts: &[(&'static str, String)]) -> usize {
    let font = look::text(12.5);
    let width = |s: &str| ui.ctx().fonts_mut(|f| f.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x);
    let widths: Vec<f32> = facts.iter().map(|(k, v)| width(&i18n::tr(k)) + FACT_GAP + width(v)).collect();
    let need = |n: usize| -> f32 {
        let cols: f32 = (0..n).map(|c| widths.iter().skip(c).step_by(n).fold(0.0f32, |a, b| a.max(*b))).sum();
        cols + FACT_GAP * (n - 1) as f32
    };
    if need(3) + 8.0 <= ui.available_width() {
        3
    } else {
        2
    }
}

/// The scan's lyrics download as the player's sidebar shows it (2.6, 1y): the text, the
/// share done for the thin bar (None: no bar) and whether × can stop it.
#[derive(Clone, Debug, PartialEq)]
pub struct LyricsProgress {
    pub text: String,
    pub fraction: Option<f32>,
    pub stop: bool,
}

/// The dashboard's tabs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlotTab {
    Spectrogram,
    Spectrum,
    Lyrics,
}

const COLUMNS: [(Col, &str); 8] = [
    (Col::Verdict, n_!("Verdict")),
    (Col::Why, n_!("Why")),
    (Col::Claimed, n_!("Claimed")),
    (Col::Estimated, n_!("Real (est.)")),
    (Col::Bandwidth, n_!("Bandwidth")),
    (Col::Fix, n_!("After fix")),
    (Col::Name, n_!("File")),
    (Col::Folder, n_!("Folder")),
];

/// The More button's menu (2.1, `docs/player-spec.md` "No menu bars"): its
/// groups, which separators part, of (label, action for `App::more_action`).
/// The labels are English (tests find entries by them); they are shown with
/// `i18n::tr()`.
pub const MORE_MENU: [&[(&str, &str)]; 7] = [
    &[(n_!("Export listed files as CSV…"), "csv"), (n_!("Export listed files as JSON…"), "json")],
    &[(n_!("Fix selected files to real resolution…"), "fix"), (n_!("Fix all fake files to real resolution…"), "fix-all")],
    &[
        (n_!("Download synced lyrics for selected songs…"), "lyrics"),
        (n_!("Download synced lyrics for all songs…"), "lyrics-all"),
    ],
    &[(n_!("Re-scan selected files"), "rescan"), (n_!("Re-scan files checked by older rules"), "rescan-old")],
    &[
        (n_!("Select all listed files"), "select-all"),
        (n_!("Copy path"), "copy"),
        (n_!("Open file location"), "reveal"),
        (n_!("Open file"), "open"),
        (n_!("Find…"), "find"),
    ],
    &[(n_!("Scan summary…"), "summary"), (n_!("Show problem files only"), "problems"), (n_!("Show all files"), "all")],
    &[(n_!("Delete all saved results…"), "forget")],
];

/// APK 1.2: the More menu's entries a phone leaves out (Android has no file manager to show a
/// file's folder or to open a file in).
pub const PHONE_LEAVES_OUT: [&str; 2] = ["reveal", "open"];

pub struct GroupFilter {
    pub mode: GroupMode,
    /// the album or artist, its artist (albums) and its counts, for the chip
    pub title: String,
    pub subtitle: String,
    pub problems: usize,
    pub total: usize,
    pub paths: HashSet<String>,
    pub order: Vec<String>,
    pub back: View,
    pub filters: [bool; 7],
}

impl GroupFilter {
    /// "Album: Title — Artist  (2 of 12 fake/suspicious)", in the language in use.
    pub fn label(&self) -> String {
        let head = if self.mode == GroupMode::Album {
            tr!("Album: {title} — {artist}", title = tr_name(&self.title), artist = tr_name(&self.subtitle))
        } else {
            tr!("Artist: {name}", name = tr_name(&self.title))
        };
        format!(
            "{head}  {}",
            tr!("({n} of {total} fake/suspicious)", n = self.problems, total = self.total)
        )
    }
}

pub struct SourceRow {
    pub path: String,
    pub is_dir: bool,
}

/// What a Refresh found (2.6, 1p): the files that are new (not counting renamed ones), gone
/// (likewise), renamed or moved (their saved results followed them), changed, and how many
/// of them were left to scan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RefreshCounts {
    pub new: usize,
    pub removed: usize,
    pub renamed: usize,
    pub changed: usize,
    pub scanned: usize,
}

impl RefreshCounts {
    /// The status line's words: "3 new files, 1 removed, 2 changed", or "Nothing changed".
    pub fn text(&self) -> String {
        let parts = self.parts();
        if parts.is_empty() {
            tr!("Nothing changed").to_string()
        } else {
            parts.into_iter().map(|(t, _)| t).collect::<Vec<_>>().join(tr!(", "))
        }
    }

    /// Each part of `text()` with what it counts (2.30, 1bo: each is a link to its files).
    pub fn parts(&self) -> Vec<(String, Found)> {
        let mut parts = vec![];
        if self.new > 0 {
            parts.push((count(self.new, n_!("1 new file"), n_!("{n} new files")), Found::New));
        }
        if self.removed > 0 {
            parts.push((tr!("{n} removed", n = self.removed), Found::Removed));
        }
        if self.renamed > 0 {
            parts.push((tr!("{n} renamed", n = self.renamed), Found::Renamed));
        }
        if self.changed > 0 {
            parts.push((tr!("{n} changed", n = self.changed), Found::Changed));
        }
        parts
    }
}

/// 2.30 (issue #13 1bo): what happened to the files a Refresh found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    New,
    Removed,
    Renamed,
    Changed,
}

/// 2.30 (1bo): the files the last Refresh found, by what happened to them (a renamed file by its
/// new path, after its old one).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RefreshFiles {
    pub new: Vec<String>,
    pub removed: Vec<String>,
    pub renamed: Vec<(String, String)>,
    pub changed: Vec<String>,
}

impl RefreshFiles {
    /// The files of one kind: (the path shown, the path in the list, if it is there).
    pub fn of(&self, kind: Found) -> Vec<(String, Option<String>)> {
        match kind {
            Found::New => self.new.iter().map(|p| (p.clone(), Some(p.clone()))).collect(),
            Found::Removed => self.removed.iter().map(|p| (p.clone(), None)).collect(),
            Found::Renamed => self.renamed.iter().map(|(o, n)| (format!("{o} → {n}"), Some(n.clone()))).collect(),
            Found::Changed => self.changed.iter().map(|p| (p.clone(), Some(p.clone()))).collect(),
        }
    }
}

pub struct App {
    pub cfg: Settings,
    pub post: Post,
    ctx: egui::Context,
    rx: Receiver<Msg>,
    pub sources: Vec<SourceRow>,
    pub source_files: HashMap<String, Vec<String>>,
    listing: HashMap<String, Arc<AtomicBool>>,
    /// 2.6 (1p): each listed file's stamp when it was listed (or fixed); a Refresh calls a
    /// file whose stamp differs changed
    stamps: HashMap<String, Option<Stamp>>,
    /// the Refresh being made: its id and its stop flag
    refresh_job: Option<(u64, Arc<AtomicBool>)>,
    refresh_seq: u64,
    /// what the last Refresh found, said before the status of the scan it started
    refresh_note: Option<String>,
    /// what the last Refresh found (tests)
    pub last_refresh: Option<RefreshCounts>,
    /// the Refresh button as last drawn: where, and whether it could be pressed (tests)
    pub refresh_button: Option<(Rect, bool)>,
    source_sel: BTreeSet<String>,
    pub results: HashMap<String, FileResult>,
    cache: PlotCache,
    pub store: Option<ResultStore>,
    lookup: Sender<LookupRequest>,
    lookup_gen: u64,
    lookup_busy: usize,
    graphs: GraphWorker,
    graph_failed: HashSet<String>,
    covers: Sender<(String, Vec<String>)>,
    cover_tex: HashMap<String, Option<egui::TextureHandle>>,
    // scanning
    scan: Option<ScanJob>,
    scan_seq: u64,
    pub scanning: bool,
    total: usize,
    done: usize,
    scan_order: Vec<String>,
    scan_ptr: usize,
    scan_workers: usize,
    scan_when_listed: bool,
    eta: Option<ScanEta>,
    scan_started: Instant,
    pub last_elapsed: Option<f64>,
    pub(crate) last_scan_files: Vec<String>,
    quick: bool,
    summary_due: Option<Instant>,
    pub(crate) fix_due: Option<Instant>,
    /// 2.50.4: fixing after the automatic check, and what a fix replaced (`autofix.rs`)
    pub autofix: crate::autofix::AutoFix,
    // the list
    pub show: [bool; 7],
    search: String,
    sort_col: Col,
    sort_rev: bool,
    rows: Vec<String>,
    rows_dirty: bool,
    selection: BTreeSet<String>,
    anchor: Option<usize>,
    current: Option<String>,
    scroll_to: Option<usize>,
    /// the row under the pointer in the last frame (rows are highlighted by hand)
    hover_row: Option<usize>,
    pub view: View,
    groups: Vec<Group>,
    groups_dirty: bool,
    group_filter: Option<GroupFilter>,
    card_current: Option<String>,
    // find
    find_open: bool,
    find_text: String,
    find_matches: Vec<String>,
    find_index: Option<usize>,
    find_focus: bool,
    // dashboard
    pub tab: PlotTab,
    /// Where the Details text was shown, its scrolled room (for the tests; 2.6, 1ao).
    pub details_rect: Option<egui::Rect>,
    /// The dashboard's height without its panel's margins: the badge, facts and buttons plus
    /// `DETAILS_MIN_LINES` lines of Details, as last drawn (2.6, 1ao).
    dashboard_need: Option<f32>,
    /// the Lyrics tab's text for a path, read again when lyrics are saved
    lyrics_shown: Option<(Option<String>, egui::text::LayoutJob)>,
    /// the text colour the Lyrics tab was laid out in (the theme can change)
    lyrics_look: Option<Color32>,
    spectro: SpectroTexture,
    shown_plot: Option<(String, Option<realhires::analysis::Plot>)>,
    // windows
    pub status: String,
    pub summary: Option<SummaryWindow>,
    pub settings_win: Option<SettingsWindow>,
    pub fix_win: Option<FixWindow>,
    pub fix_done: Option<FixDoneWindow>,
    /// one at a time: LRCLIB wants sequential requests
    pub lyrics_win: Option<LyricsWindow>,
    /// 2.6 (12): Show in Log clicked beside a failure in the lyrics or Fix windows: (when it
    /// was received, as `applog::stamp()` writes it, the log's source); the player opens its
    /// log window there (`Player::show_log_before()`)
    pub log_request: Option<(String, &'static str)>,
    pub confirm: Option<Confirm>,
    pub info: Option<(String, String)>,
    about: bool,
    pub quit: bool,
    /// 2.6 (1y): the app's one LRCLIB worker: the lyrics window's songs (Get lyrics) first,
    /// then the scan's batch ("Download lyrics while scanning", 2.0)
    pub lyrics_queue: realhires::lyricsqueue::LyricsQueue,
    /// the scan's batch in `lyrics_queue` (its counts: `scan_lyrics_counts()`)
    scan_lyrics: Option<u64>,
    /// when the batch ran out or was stopped: its summary shows a moment in the sidebar
    scan_lyrics_ended: Option<Instant>,
    /// 2.5.9: the songs whose lyrics were looked up for their files as they are
    /// (`ResultStore::lyrics_looked_up()`), read once per scan
    lyrics_known: Option<HashSet<String>>,
    /// 2.6 (1s): the songs LRCLIB had no lyrics for in this session (the window's lookups and
    /// the scan's), for the lyrics half's "LRCLIB has no lyrics for this song."; follows renames and deletes, and a
    /// song leaves it when lyrics are saved for it
    pub lyrics_missing: HashSet<String>,
    last_stopped: bool,
    /// menus of the Settings window that depend on the computer (fonts, devices)
    pub choices: HashMap<&'static str, Vec<String>>,
    /// counts lyrics saved by any worker, so the player reads them again
    pub lyrics_gen: u64,
    /// 2.28: the songs whose lyrics were saved or taken off since the player last looked
    /// (`Player::autolists_tick()`, the Instrumental playlist)
    pub lyrics_touched: Vec<String>,
    /// the next scan ends without the summary and without fixing (2.0)
    pub quiet_scan: bool,
    /// 2.30 (issue #13 1bi): the Refresh running checks the library after it was updated, so
    /// the scan it starts is quiet too
    quiet_refresh: bool,
    /// 2.30 (issue #13 1bo): the files the last Refresh found, for the links of the status line
    pub found_files: RefreshFiles,
    /// APK 1.2: a phone shows the selected file's details as a page of their own (`qcphone`)
    pub phone_file: bool,
}

fn index_of(v: Verdict) -> usize {
    VERDICT_ORDER.iter().position(|x| *x == v).unwrap()
}

impl App {
    pub fn new(ctx: &egui::Context, cfg: Settings, initial: Vec<String>) -> App {
        let (post, rx) = Post::new(ctx.clone());
        let lookup = work::start_lookup(post.clone());
        let covers = work::start_covers(post.clone());
        let graphs = GraphWorker::start(cfg.clone(), post.clone());
        let show = VERDICT_ORDER.map(|v| cfg.shown_verdicts.iter().any(|s| s == v.as_str()));
        let mut app = App {
            ctx: ctx.clone(),
            store: open_store(&cfg),
            view: View::from_setting(&cfg.view_mode),
            cfg,
            post,
            rx,
            sources: vec![],
            source_files: HashMap::new(),
            listing: HashMap::new(),
            stamps: HashMap::new(),
            refresh_job: None,
            refresh_seq: 0,
            refresh_note: None,
            last_refresh: None,
            refresh_button: None,
            source_sel: BTreeSet::new(),
            results: HashMap::new(),
            cache: PlotCache::new(),
            lookup,
            lookup_gen: 0,
            lookup_busy: 0,
            graphs,
            graph_failed: HashSet::new(),
            covers,
            cover_tex: HashMap::new(),
            scan: None,
            scan_seq: 0,
            scanning: false,
            total: 0,
            done: 0,
            scan_order: vec![],
            scan_ptr: 0,
            scan_workers: 1,
            scan_when_listed: false,
            eta: None,
            scan_started: Instant::now(),
            last_elapsed: None,
            last_scan_files: vec![],
            quick: false,
            summary_due: None,
            fix_due: None,
            autofix: Default::default(),
            show,
            search: String::new(),
            sort_col: Col::Verdict,
            sort_rev: false,
            rows: vec![],
            rows_dirty: true,
            selection: BTreeSet::new(),
            anchor: None,
            current: None,
            scroll_to: None,
            hover_row: None,
            groups: vec![],
            groups_dirty: true,
            group_filter: None,
            card_current: None,
            find_open: false,
            find_text: String::new(),
            find_matches: vec![],
            find_index: None,
            find_focus: false,
            tab: PlotTab::Spectrogram,
            details_rect: None,
            dashboard_need: None,
            lyrics_shown: None,
            lyrics_look: None,
            spectro: SpectroTexture::default(),
            shown_plot: None,
            status: tr!("Add a folder or files, then press Scan.").into(),
            summary: None,
            settings_win: None,
            fix_win: None,
            fix_done: None,
            lyrics_win: None,
            log_request: None,
            confirm: None,
            info: None,
            about: false,
            quit: false,
            lyrics_queue: realhires::lyricsqueue::LyricsQueue::new(),
            scan_lyrics: None,
            scan_lyrics_ended: None,
            lyrics_missing: HashSet::new(),
            lyrics_known: None,
            last_stopped: false,
            choices: HashMap::new(),
            lyrics_gen: 0,
            lyrics_touched: vec![],
            quiet_scan: false,
            quiet_refresh: false,
            found_files: RefreshFiles::default(),
            phone_file: false,
        };
        crate::checked::clear();
        app.load_fakes(); // 2.50.4: the songs found to be fake before, for the quality badges
        let start = !initial.is_empty();
        for p in initial {
            app.add_source(&p);
        }
        if start {
            app.scan_when_listed = true;
        }
        app
    }

    // ------------------------------------------------------------ sources ---
    pub fn all_files(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = vec![];
        for s in &self.sources {
            for f in self.source_files.get(&s.path).into_iter().flatten() {
                if seen.insert(f.as_str()) {
                    out.push(f.clone());
                }
            }
        }
        out
    }

    pub fn add_source(&mut self, path: &str) {
        if path.is_empty() {
            return;
        }
        let path = abspath(path);
        if self.sources.iter().any(|s| s.path == path) {
            self.status = tr!("Already added: {path}", path = path);
            self.source_sel = [path].into();
            return;
        }
        let is_dir = std::path::Path::new(&path).is_dir();
        self.refresh_note = None;
        self.sources.push(SourceRow { path: path.clone(), is_dir });
        let cancel = Arc::new(AtomicBool::new(false));
        self.listing.insert(path.clone(), cancel.clone());
        self.source_files.insert(path.clone(), vec![]);
        self.status = tr!("Looking for audio files in {path} …", path = path);
        work::list_source(path, &self.cfg, self.post.clone(), cancel);
    }

    fn on_listing(&mut self, source: String, batch: Vec<(String, Option<Stamp>)>) {
        if !self.listing.contains_key(&source) {
            return;
        }
        let known: HashSet<String> = self.all_files().into_iter().collect();
        let mut paths = Vec::with_capacity(batch.len());
        for (p, stamp) in batch {
            // a file listed by another source already keeps the stamp its result was made at
            self.stamps.entry(p.clone()).or_insert(stamp);
            paths.push(p);
        }
        let new: Vec<String> = paths.iter().filter(|p| !known.contains(*p)).cloned().collect();
        self.source_files.entry(source).or_default().extend(paths);
        self.request_lookup(new);
        self.rows_dirty = true;
        self.status = tr!("Looking for audio files… {n} found so far", n = self.all_files().len());
    }

    fn on_listed(&mut self, source: String) {
        self.listing.remove(&source);
        if !self.sources.iter().any(|s| s.path == source) {
            return;
        }
        self.rows_dirty = true;
        if self.listing.is_empty() {
            if !self.scanning {
                self.status = self.ready_message();
            }
            if self.scan_when_listed {
                self.scan_when_listed = false;
                self.start_scan(None, false);
            }
        }
    }

    pub fn ready_message(&self) -> String {
        let files = self.all_files();
        let total = files.len();
        let empty = self.sources.iter().filter(|s| self.source_files.get(&s.path).is_none_or(|v| v.is_empty())).count();
        let saved = files.iter().filter(|f| self.results.contains_key(*f)).count();
        let mut msg = if self.lookup_busy > 0 {
            if total == 1 {
                tr!("1 audio file found; looking up saved results ({saved} so far)…", saved = saved)
            } else {
                tr!("{n} audio files found; looking up saved results ({saved} so far)…", n = total, saved = saved)
            }
        } else if saved > 0 {
            let rest = total - saved;
            let next = if rest > 0 {
                tr!("Press Scan to analyse the other {n}.", n = rest)
            } else {
                tr!("Nothing new to scan.").to_string()
            };
            let sentence = tr!(
                "{saved} of {total} files were checked before and have not changed: their saved results are shown.",
                saved = saved,
                total = total
            );
            tr!("{sentence} {next}", sentence = sentence, next = next)
        } else {
            let files = count(total, n_!("1 audio file"), n_!("{n} audio files"));
            if self.sources.len() == 1 {
                tr!("{files} ready in 1 source. Press Scan.", files = files)
            } else {
                tr!("{files} ready in {n} sources. Press Scan.", files = files, n = self.sources.len())
            }
        };
        if empty > 0 {
            msg += "  ";
            msg += &tr!("({n} source(s) contain no audio files.)", n = empty);
        }
        msg
    }

    fn wanted(&self) -> Option<f64> {
        if self.quick {
            Some(self.cfg.quick_scan_seconds)
        } else {
            Some(self.cfg.max_seconds).filter(|s| *s > 0.0)
        }
    }

    fn request_lookup(&mut self, paths: Vec<String>) {
        if !paths.is_empty() && self.cfg.save_results {
            self.lookup_busy += 1;
            let _ = self.lookup.send(LookupRequest {
                gen: self.lookup_gen,
                cfg: self.cfg.clone(),
                wanted: self.wanted(),
                paths,
            });
        }
    }

    pub fn remove_sources(&mut self) {
        if self.scanning {
            self.status = tr!("Stop the scan before removing sources.").into();
            return;
        }
        if self.source_sel.is_empty() {
            self.status = tr!("Select a source in the “Sources to scan” list to remove it.").into();
            return;
        }
        let sel = std::mem::take(&mut self.source_sel);
        for s in &sel {
            self.sources.retain(|x| &x.path != s);
            self.source_files.remove(s);
            if let Some(c) = self.listing.remove(s) {
                c.store(true, Ordering::Relaxed);
            }
        }
        let keep: HashSet<String> = self.all_files().into_iter().collect();
        self.results.retain(|p, _| keep.contains(p));
        self.stamps.retain(|p, _| keep.contains(p));
        self.selection.retain(|p| keep.contains(p));
        self.drop_scan_lyrics(&keep); // 2.6: their lyrics are no longer waited for
        self.rows_dirty = true;
        self.status = if keep.len() == 1 {
            tr!("Removed {n} source(s). 1 audio file left to scan.", n = sel.len())
        } else {
            tr!("Removed {n} source(s). {files} audio files left to scan.", n = sel.len(), files = keep.len())
        };
    }

    pub fn clear(&mut self) {
        if self.scanning {
            return;
        }
        self.sources.clear();
        self.source_files.clear();
        for c in self.listing.values() {
            c.store(true, Ordering::Relaxed);
        }
        self.listing.clear();
        if let Some((_, stop)) = self.refresh_job.take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.stamps.clear();
        self.refresh_note = None;
        self.results.clear();
        self.cache.clear();
        self.drop_scan_lyrics(&HashSet::new()); // 2.6: their lyrics are no longer waited for
        self.selection.clear();
        self.current = None;
        self.lookup_gen += 1;
        self.close_group(false);
        self.rows_dirty = true;
        self.status = tr!("Add a folder or files, then press Scan.").into();
    }

    /// Whether Refresh can be pressed (2.6, 1p): there are sources, and no scan, listing (with
    /// its look-up of saved results), fix or other Refresh runs.
    pub fn can_refresh(&self) -> bool {
        !self.sources.is_empty() && !self.refresh_blocked()
    }

    fn refresh_blocked(&self) -> bool {
        self.scanning
            || !self.listing.is_empty()
            || self.lookup_busy > 0
            || self.refresh_job.is_some()
            || self.fix_win.as_ref().is_some_and(|w| w.is_running())
    }

    /// Refresh (2.6, 1p; the button next to Scan, F5, Ctrl/Cmd+R): list every source again in
    /// the background; `on_refreshed()` then drops the files that are gone, shows the new ones
    /// (with their saved results where there are some) and scans only the new and changed files.
    pub fn refresh_files(&mut self) {
        if !self.can_refresh() {
            return;
        }
        self.refresh_seq += 1;
        let stop = Arc::new(AtomicBool::new(false));
        self.refresh_job = Some((self.refresh_seq, stop.clone()));
        let known: HashMap<String, Option<Stamp>> = self
            .all_files()
            .into_iter()
            .map(|p| {
                let stamp = self.stamps.get(&p).copied().flatten();
                (p, stamp)
            })
            .collect();
        let sources = self.sources.iter().map(|s| s.path.clone()).collect();
        self.refresh_note = None;
        self.status = tr!("Looking for new, changed and removed files…").into();
        work::start_refresh(self.refresh_seq, sources, known, self.cfg.clone(), self.wanted(), self.post.clone(), stop);
    }

    /// 2.30 (issue #13 1bi): the library was updated and has new or changed songs: check them
    /// in the background, quietly (no summary; since 2.50.4 "After a scan" is followed, `autofix.rs`).  The library folders already in the
    /// list are listed again (Refresh), which scans only their new and changed files; those not
    /// in it yet are added and the list is scanned, saved results answering the files checked
    /// before.  Other folders and files in the list stay.  False when it has to wait (a scan, a
    /// listing or a Refresh runs).
    pub fn check_library_again(&mut self, folders: &[String]) -> bool {
        if self.refresh_blocked() {
            return false;
        }
        let missing: Vec<String> =
            folders.iter().map(|f| abspath(f)).filter(|f| !self.sources.iter().any(|s| s.path == *f)).collect();
        if missing.is_empty() {
            self.quiet_refresh = true;
            self.refresh_files();
        } else {
            for f in &missing {
                self.add_source(f);
            }
            self.quiet_scan = true;
            self.start_scan(None, false);
        }
        true
    }

    /// What a Refresh found arrives: the list follows the sources as they are now, keeping the
    /// results shown, the filters, the sort, the selection (a renamed file's moves with it) and
    /// the scroll position; then the new and changed files without a saved result are scanned.
    fn on_refreshed(&mut self, id: u64, found: work::RefreshFound) {
        if self.refresh_job.as_ref().map(|j| j.0) != Some(id) {
            return;
        }
        self.refresh_job = None;
        let before: HashSet<String> = self.all_files().into_iter().collect();
        let mut now: HashMap<String, Option<Stamp>> = HashMap::new();
        for (source, files) in found.files {
            // a source removed meanwhile, or being listed again, keeps what it has
            if !self.source_files.contains_key(&source) || self.listing.contains_key(&source) {
                continue;
            }
            let mut list = Vec::with_capacity(files.len());
            for (p, stamp) in files {
                list.push(p.clone());
                now.insert(p, stamp);
            }
            self.source_files.insert(source, list);
        }
        let after = self.all_files();
        let keep: HashSet<String> = after.iter().cloned().collect();
        let removed: HashSet<String> = before.iter().filter(|p| !keep.contains(*p)).cloned().collect();
        let new: Vec<String> = after.iter().filter(|p| !before.contains(*p)).cloned().collect();
        let changed: Vec<String> = after
            .iter()
            .filter(|p| before.contains(*p) && now.get(*p).is_some_and(|s| self.stamps.get(*p).copied().flatten() != *s))
            .cloned()
            .collect();
        let mut saved = found.saved;
        // a new file whose saved result was found under a path that is gone was renamed or moved
        let mut renamed: HashMap<String, String> = HashMap::new(); // old path → new path
        for p in &new {
            let old = saved.get(p).and_then(|r| r.saved.as_ref()).and_then(|s| s.moved_from.clone());
            if let Some(old) = old.filter(|o| removed.contains(o) && !renamed.contains_key(o)) {
                renamed.insert(old, p.clone());
            }
        }
        for p in &removed {
            self.stamps.remove(p);
            self.results.remove(p);
            self.cache.forget(p);
            self.graph_failed.remove(p);
        }
        for (p, stamp) in now {
            self.stamps.insert(p, stamp);
        }
        let mut todo = vec![];
        for p in changed.iter().chain(new.iter()) {
            self.cache.forget(p);
            self.graph_failed.remove(p);
            if self.shown_plot.as_ref().is_some_and(|(s, _)| s == p) {
                self.shown_plot = None;
            }
            match saved.remove(p) {
                Some(r) => {
                    self.results.insert(p.clone(), r);
                }
                None => {
                    self.results.remove(p);
                    todo.push(p.clone());
                }
            }
        }
        // the selection stays where the file is still there, and follows a renamed one
        let follow = |p: &String| renamed.get(p).cloned().unwrap_or_else(|| p.clone());
        self.selection = self.selection.iter().map(follow).filter(|p| !removed.contains(p)).collect();
        if let Some(c) = self.current.take() {
            let c = follow(&c);
            self.current = (!removed.contains(&c)).then_some(c);
        }
        if self.card_current.as_ref().is_some_and(|c| removed.contains(c)) {
            self.card_current = None;
        }
        if let Some(g) = self.group_filter.as_mut() {
            for (old, new) in &renamed {
                if g.paths.remove(old) {
                    g.paths.insert(new.clone());
                }
                for o in g.order.iter_mut().filter(|o| *o == old) {
                    *o = new.clone();
                }
            }
        }
        self.drop_scan_lyrics(&keep); // songs that are gone are no longer waited for
        let counts = RefreshCounts {
            new: new.len() - renamed.len(),
            removed: removed.len() - renamed.len(),
            renamed: renamed.len(),
            changed: changed.len(),
            scanned: todo.len(),
        };
        self.last_refresh = Some(counts);
        // 2.30 (1bo): which files they are, for the status line's links
        let moved_to: HashSet<&String> = renamed.values().collect();
        let mut gone: Vec<String> = removed.iter().filter(|p| !renamed.contains_key(*p)).cloned().collect();
        gone.sort();
        let mut moves: Vec<(String, String)> = renamed.iter().map(|(o, n)| (o.clone(), n.clone())).collect();
        moves.sort();
        self.found_files = RefreshFiles {
            new: new.iter().filter(|p| !moved_to.contains(p)).cloned().collect(),
            removed: gone,
            renamed: moves,
            changed: changed.clone(),
        };
        // the rows follow the filters and the sort before a scan keeps them in place
        self.rows_dirty = true;
        self.groups_dirty = true;
        self.refresh();
        self.anchor = self.current.as_ref().and_then(|c| self.rows.iter().position(|p| p == c));
        let quiet = std::mem::take(&mut self.quiet_refresh);
        if std::mem::take(&mut self.scan_when_listed) {
            self.start_scan(None, false); // Scan was pressed while the Refresh looked
        } else {
            if !todo.is_empty() {
                self.start_scan(Some(todo), false);
            }
            // 2.30 (1bi): the check after a library update does not pop up.  2.50.4: the fakes
            // among all its new and changed songs are fixed as "After a scan" says, also those a
            // saved result answers (another computer checked them)
            if quiet {
                self.quiet_scan = self.scanning;
                self.last_scan_files = changed.iter().chain(new.iter()).cloned().collect();
                if !self.scanning && !self.last_scan_files.is_empty() {
                    self.autofix.quiet = true;
                    self.fix_due = Some(Instant::now());
                }
            }
        }
        let note = counts.text();
        if self.scanning {
            self.refresh_note = Some(note);
            self.update_status(false, false);
        } else if !self.scan_when_listed {
            self.status = note;
        }
    }

    pub fn add_files_dialog(&mut self) {
        let exts: Vec<String> =
            self.cfg.extension_set().iter().map(|e| e.trim_start_matches('.').to_string()).collect();
        if let Some(files) = crate::filepick::FileDialog::new()
            .set_title(tr!("Choose audio files"))
            .add_filter(tr!("Audio files"), &exts)
            .add_filter(tr!("All files"), &["*"])
            .pick_files()
        {
            for f in files {
                self.add_source(&f.to_string_lossy());
            }
        }
    }

    // ----------------------------------------------------------- scanning ---
    pub fn start_scan(&mut self, files: Option<Vec<String>>, force: bool) {
        if self.scanning {
            return;
        }
        if self.sources.is_empty() {
            self.info = Some(("Real-Hi-Res".into(), tr!("Add a folder or some files first.").into()));
            return;
        }
        if !self.listing.is_empty() || self.refresh_job.is_some() {
            self.scan_when_listed = true;
            self.status = tr!("Still looking for audio files… the scan starts as soon as the list is complete.").into();
            return;
        }
        let subset = files.is_some();
        let files = files.unwrap_or_else(|| self.all_files());
        self.last_scan_files = files.clone();
        if files.is_empty() {
            self.info = Some((
                "Real-Hi-Res".into(),
                tr!("The added folders/files contain no audio files.\n\nCheck the file extensions under Settings → Scanning.")
                    .into(),
            ));
            return;
        }
        if let Err(e) = realhires::probe::require_tools() {
            self.info = Some((tr!("FFmpeg not found").into(), tr_text(&e)));
            return;
        }
        if subset {
            for f in &files {
                self.results.remove(f);
            }
        } else {
            self.results.clear();
            self.cache.clear();
        }
        self.lookup_gen += 1;
        // lyrics while scanning: a new scan starts a new batch
        if let Some(b) = self.scan_lyrics.take() {
            self.lyrics_queue.stop_batch(b);
        }
        self.scan_lyrics_ended = None;
        self.lyrics_known = None;
        self.total = files.len();
        self.done = 0;
        self.scan_order.clear();
        self.scan_ptr = 0;
        self.eta = None;
        let jobs = realhires::effective_jobs(self.cfg.jobs);
        self.scan_workers = jobs.min(files.len());
        self.refresh_note = None; // a Refresh that starts this scan says what it found afterwards
        self.scanning = true;
        self.summary_due = None;
        self.fix_due = None;
        self.autofix.unfixed.clear();
        self.rows_dirty = true;
        self.refresh();
        self.scan_started = Instant::now();
        self.status = tr!("Scanning {n} files…", n = files.len());
        self.scan_seq += 1;
        let max_seconds = self.wanted();
        self.scan =
            Some(work::start_scan(self.scan_seq, files, self.cfg.clone(), max_seconds, force, jobs, self.post.clone()));
    }

    pub fn stop_scan(&mut self) {
        if let Some(s) = &self.scan {
            s.stop.store(true, Ordering::Relaxed);
            self.status = tr!("Stopping after the files already in progress…").into();
        }
        self.stop_scan_lyrics();
    }

    /// 2.6 (1y): stop downloading the lyrics of the scan (the sidebar's ×); the scan goes on,
    /// and lyrics already saved are kept.  The song being looked up is broken off.
    pub fn stop_scan_lyrics(&mut self) {
        let Some(b) = self.scan_lyrics else { return };
        let Some(c) = self.lyrics_queue.counts(b) else { return };
        if c.stopped {
            return;
        }
        self.lyrics_queue.stop_batch(b);
        if c.left > 0 {
            self.scan_lyrics_ended = Some(Instant::now());
        }
        let stopped = self.last_stopped;
        self.update_status(!self.scanning, stopped);
    }

    /// Lyrics while scanning: hand a scanned song to the app's one lyrics worker, which
    /// takes it after any songs the user asked for (2.6).
    fn feed_scan_lyrics(&mut self, r: &FileResult) {
        // (Android 1.3.0: only when the internet may be used, `netpolicy.rs`)
        if !self.cfg.lyrics_while_scanning || r.verdict == Verdict::Error || !crate::netpolicy::allowed(&self.cfg) {
            return;
        }
        // 2.5.9: a song answered from its saved result goes only when its lyrics were never
        // looked up for its file as it is (a failure, a stopped download or a song checked
        // before this was on), so the check at every start does not ask LRCLIB for the whole
        // library again; a song analysed now (new, changed or re-scanned) always goes
        if r.saved.is_some() {
            let store = &self.store;
            let known = self.lyrics_known.get_or_insert_with(|| {
                store.as_ref().map(|st| st.lyrics_looked_up()).unwrap_or_default()
            });
            if known.contains(&r.path) {
                return;
            }
        }
        let batch = match self.scan_lyrics {
            Some(b) => b,
            None => {
                let b = self.lyrics_queue.new_batch(self.cfg.clone(), work::batch_poster(self.post.clone()));
                self.scan_lyrics = Some(b);
                b
            }
        };
        let mut light = r.clone();
        light.plot = None;
        light.spectrum = None;
        self.lyrics_queue.add(batch, &r.path, Some(light));
    }

    /// 2.5.9: remember that this song's lyrics were looked up (any answer but a failure).
    /// 2.6 (1s): and, for this session, that LRCLIB had none for it.
    fn remember_lyrics_lookup(&mut self, o: &realhires::lyrics::LyricsOutcome) {
        if o.status == realhires::lyrics::Status::NotFound {
            self.lyrics_missing.insert(o.path.clone());
        }
        if o.status != realhires::lyrics::Status::Failed {
            if let Some(st) = &self.store {
                st.mark_lyrics_looked_up(&o.path);
            }
        }
    }

    /// Where the scan's lyrics download stands (None before it got any song).
    pub fn scan_lyrics_counts(&self) -> Option<realhires::lyricsqueue::BatchCounts> {
        self.lyrics_queue.counts(self.scan_lyrics?)
    }

    /// Songs removed from the list leave the lyrics queue too (2.6).
    fn drop_scan_lyrics(&mut self, keep: &HashSet<String>) {
        let Some(b) = self.scan_lyrics else { return };
        if self.lyrics_queue.remove(b, |p| !keep.contains(p)) > 0
            && self.lyrics_queue.counts(b).is_some_and(|c| c.left == 0)
        {
            self.scan_lyrics_ended = Some(Instant::now());
        }
    }

    fn lyrics_status(&self) -> String {
        let Some(c) = self.scan_lyrics_counts() else { return String::new() };
        if c.total == 0 {
            return String::new();
        }
        let mut s = String::from("  ·  ");
        s += &tr!("Lyrics: {saved} saved, {not_found} not found", saved = c.saved, not_found = c.not_found);
        if c.left > 0 && !c.stopped {
            s += &tr!(", {left} to go", left = c.left);
        }
        s
    }

    /// Whether one of the Quality check's windows is shown (2.6, 1ac: Esc then belongs to it,
    /// not to a player page's search box).
    pub fn has_window(&self) -> bool {
        self.settings_win.is_some()
            || self.fix_win.as_ref().is_some_and(|w| !w.hidden)
            || self.fix_done.is_some()
            || self.summary.is_some()
            || self.lyrics_shown()
            || self.confirm.is_some()
            || self.info.is_some()
            || self.about
    }

    /// Whether the Download synced lyrics window is on the screen (2.6, 1s: a hidden one goes
    /// on downloading behind the sidebar's row).
    pub fn lyrics_shown(&self) -> bool {
        self.lyrics_win.as_ref().is_some_and(|w| !w.hidden)
    }

    /// 2.6 (1s): the lyrics window's download for the sidebar (`LyricsWindow::progress()`).
    pub fn window_lyrics_progress(&self) -> Option<LyricsProgress> {
        self.lyrics_win.as_ref()?.progress()
    }

    /// The sidebar's × on the window's download: stop after the song being looked up.
    pub fn stop_window_lyrics(&mut self) {
        if let Some(w) = self.lyrics_win.as_mut() {
            w.stop();
        }
    }

    /// A click on the window's row: the window, on top of everything again.
    pub fn show_lyrics_window(&mut self, ctx: &egui::Context) {
        if let Some(w) = self.lyrics_win.as_mut() {
            w.hidden = false;
            ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("lyrics-window")));
        }
    }

    /// Whether this song's lyrics are being looked up or wait for it, by the window or the
    /// scan's download (2.6, 1s: Now Playing says "Looking for lyrics…").
    pub fn lyrics_waiting(&self, path: &str) -> bool {
        self.lyrics_win.as_ref().is_some_and(|w| w.waiting(path))
            || self.scan_lyrics.is_some_and(|b| self.lyrics_queue.waiting(b, path))
    }

    /// 2.6 (1y, from 1s): the scan's lyrics download for the player's sidebar, on every page:
    /// while it runs "Downloading lyrics: 12 of 340" with its share done and × to stop it,
    /// for a few seconds after it ran out or was stopped "Lyrics: 300 saved, 40 not found".
    pub fn lyrics_progress(&self) -> Option<LyricsProgress> {
        let c = self.scan_lyrics_counts()?;
        if c.total == 0 {
            return None;
        }
        if c.left > 0 && !c.stopped {
            let (done, total) =
                (realhires::stats::thousands(c.done as i64), realhires::stats::thousands(c.total as i64));
            let text = if c.paused {
                tr!("Downloading lyrics: {done} of {total} (paused for your songs)", done = done, total = total)
            } else {
                tr!("Downloading lyrics: {done} of {total}", done = done, total = total)
            };
            return Some(LyricsProgress { text, fraction: Some(c.done as f32 / c.total.max(1) as f32), stop: true });
        }
        let ended = self.scan_lyrics_ended?;
        (ended.elapsed() < LYRICS_SUMMARY).then(|| LyricsProgress {
            text: tr!("Lyrics: {saved} saved, {not_found} not found", saved = c.saved, not_found = c.not_found),
            fraction: None,
            stop: false,
        })
    }

    fn finish(&mut self, stopped: bool) {
        self.last_stopped = stopped;
        self.scanning = false;
        self.scan = None;
        self.last_elapsed = Some(self.scan_started.elapsed().as_secs_f64());
        self.rows_dirty = true;
        self.refresh();
        self.update_status(true, stopped);
        if self.selection.is_empty() {
            if let Some(first) = self.rows.first().cloned() {
                self.select_only(&first);
            }
        }
        // the player's background check (2.0) does not pop up
        let quiet = std::mem::take(&mut self.quiet_scan);
        if !self.results.is_empty() && self.cfg.show_summary_popup && !quiet {
            self.summary_due = Some(Instant::now());
        }
        if !stopped {
            self.autofix.quiet = quiet;
            self.fix_due = Some(Instant::now());
        }
    }

    pub fn open_fix(&mut self, results: Vec<FileResult>, autostart: bool) {
        if results.is_empty() {
            self.status = tr!("Select one or more fake files to fix.").into();
            return;
        }
        if self.show_running_fix() {
            return; // 2.50.4: one run at a time; the window of the one in the background comes up
        }
        self.fix_win = Some(FixWindow::new(&self.cfg, results, autostart));
    }

    fn mark_running(&mut self) -> HashSet<String> {
        while self.scan_ptr < self.scan_order.len() && self.results.contains_key(&self.scan_order[self.scan_ptr]) {
            self.scan_ptr += 1;
        }
        let mut out = HashSet::new();
        for p in &self.scan_order[self.scan_ptr..] {
            if out.len() >= self.scan_workers {
                break;
            }
            if !self.results.contains_key(p) {
                out.insert(p.clone());
            }
        }
        out
    }

    fn counts(&self) -> [usize; 7] {
        let mut c = [0; 7];
        for r in self.results.values() {
            c[index_of(r.verdict)] += 1;
        }
        c
    }

    pub fn update_status(&mut self, fin: bool, stopped: bool) {
        // 2.6 (1p): what a Refresh found stays in front while the scan it started runs, and after
        let note = self.refresh_note.as_ref().map(|n| format!("{n}  ·  ")).unwrap_or_default();
        let c = self.counts();
        let fakes = c[0] + c[1];
        let n = self.results.len().max(1);
        let tail = tr!(
            "{fakes} fake ({pct}%), {sus} suspicious, {real} real hi-res",
            fakes = fakes,
            pct = f(100.0 * fakes as f64 / n as f64, 0),
            sus = c[2],
            real = c[3]
        );
        let reused = self.results.values().filter(|r| r.saved.is_some()).count();
        if fin {
            let n = self.results.len();
            let head = if stopped {
                tr!("Stopped")
            } else if self.last_elapsed.is_some() {
                tr!("Finished")
            } else {
                tr!("Saved results")
            };
            let head = if reused > 0 && self.last_elapsed.is_some() {
                tr!("{head}: {n} files ({reused} unchanged, from saved results)", head = head, n = n, reused = reused)
            } else {
                tr!("{head}: {n} files", head = head, n = n)
            };
            let unfixed = if self.autofix.unfixed.is_empty() {
                String::new()
            } else {
                format!("  ·  {}", tr_text(&self.autofix.unfixed)) // 2.50.4: why nothing was fixed
            };
            self.status = format!("{note}{head}  ·  {tail}{}{unfixed}", self.lyrics_status());
        } else {
            let mut busy = if !self.scan_order.is_empty() {
                tr!("analysing {n} ({workers} at a time)", n = self.scan_order.len(), workers = self.scan_workers)
            } else {
                tr!("looking up saved results").into()
            };
            if let Some(e) = &self.eta {
                busy = tr!("{busy}, {time_left}", busy = busy, time_left = tr_text(&e.text()));
            }
            self.status = format!(
                "{note}{}  ·  {tail}{}",
                tr!(
                    "Scanning: {done}/{total} files, {reused} from saved results, {busy}",
                    done = self.done,
                    total = self.total,
                    reused = reused,
                    busy = busy
                ),
                self.lyrics_status()
            );
        }
    }

    // ------------------------------------------------------------ messages ---
    fn poll(&mut self) {
        let mut dirty = false;
        // the scan's lyrics changed the status line: said once per frame (a library whose songs
        // all have lyrics skips thousands of them in a second)
        let mut lyrics_news = false;
        for _ in 0..2000 {
            let Ok(m) = self.rx.try_recv() else { break };
            match m {
                Msg::Listing { source, batch } => self.on_listing(source, batch),
                Msg::Listed { source } => self.on_listed(source),
                Msg::Refreshed { id, found } => self.on_refreshed(id, *found),
                Msg::Saved { gen, results } => {
                    if gen == self.lookup_gen && !self.scanning {
                        let listed: HashSet<String> = self.all_files().into_iter().collect();
                        for r in results {
                            self.note_fake(&r);
                            if listed.contains(&r.path) && !self.results.contains_key(&r.path) {
                                self.results.insert(r.path.clone(), r);
                                dirty = true;
                            }
                        }
                    }
                }
                Msg::SavedDone { gen } => {
                    self.lookup_busy = self.lookup_busy.saturating_sub(1);
                    if gen == self.lookup_gen && self.lookup_busy == 0 && self.listing.is_empty() && !self.scanning {
                        self.rows_dirty = true;
                        self.refresh();
                        self.status = self.ready_message();
                        if !self.results.is_empty() && self.selection.is_empty() {
                            if let Some(first) = self.rows.first().cloned() {
                                self.select_only(&first);
                            }
                        }
                    }
                }
                Msg::ScanTotal { scan, total } if scan == self.scan_seq => {
                    self.total = total;
                }
                Msg::Analysing { scan, todo, sizes } if scan == self.scan_seq => {
                    self.scan_workers = realhires::effective_jobs(self.cfg.jobs).min(todo.len());
                    self.scan_order = todo;
                    self.scan_ptr = 0;
                    self.eta = Some(ScanEta::new(sizes));
                }
                Msg::Result { scan, result } if scan == self.scan_seq => {
                    let mut r = *result;
                    self.done += 1;
                    // (it ignores the songs whose saved results came before the analysis began)
                    if let Some(e) = self.eta.as_mut() {
                        e.add(&r.path);
                    }
                    if let Some(p) = r.plot.take() {
                        self.cache.put(&r.path, &p);
                    }
                    if self.shown_plot.as_ref().is_some_and(|(p, _)| *p == r.path) {
                        self.shown_plot = None;
                    }
                    self.feed_scan_lyrics(&r);
                    self.note_fake(&r);
                    self.results.insert(r.path.clone(), r);
                    dirty = true;
                }
                Msg::ScanDone { scan, stopped } if scan == self.scan_seq => self.finish(stopped),
                Msg::Cover { key, png } => {
                    let tex = png.and_then(|data| image::load_from_memory(&data).ok()).map(|img| {
                        let rgba = img.to_rgba8();
                        let ci = egui::ColorImage::from_rgba_unmultiplied(
                            [rgba.width() as usize, rgba.height() as usize],
                            rgba.as_raw(),
                        );
                        self.post_ctx().load_texture(format!("cover {key}"), ci, egui::TextureOptions::LINEAR)
                    });
                    self.cover_tex.insert(key, tex);
                }
                Msg::Graphs { path, plot } => {
                    self.graphs.busy = None;
                    match plot {
                        Some(p) => {
                            self.cache.put(&path, &p);
                            if let Some(st) = &self.store {
                                st.put_plot(&path, &settings_key(&self.cfg), &p);
                            }
                        }
                        None => {
                            self.graph_failed.insert(path.clone());
                        }
                    }
                    self.shown_plot = None;
                }
                Msg::FixStatus(s) => {
                    if let Some(w) = self.fix_win.as_mut() {
                        w.status = tr_text(&s); // also prepare_gapless()'s progress
                    }
                }
                Msg::FixStart(p) => {
                    if let Some(w) = self.fix_win.as_mut() {
                        w.set_status(&p, tr!("Fixing…").into(), None);
                    }
                }
                Msg::Fakes(id, fakes) => self.fakes_loaded(id, fakes),
                Msg::FixDone(o) => {
                    if o.ok {
                        self.add_fixed_result(&o);
                        self.fixed(&o);
                    } else {
                        self.not_fixed(&o);
                    }
                    if let Some(w) = self.fix_win.as_mut() {
                        w.done(*o);
                    }
                }
                Msg::FixFinished => {
                    let mut ended = None;
                    if let Some(w) = self.fix_win.as_mut() {
                        w.finished();
                        self.status = tr!("Fix: {status}", status = &w.status);
                        // a pop-up says it is done; it stays when the Fix window is closed
                        let mut done = FixDoneWindow::new(&w.outcomes, w.skipped);
                        // 2.6 (12): Show in Log at the first failure
                        done.log_at = w.outcomes.iter().find(|o| !o.ok).and_then(|o| w.failed_at.get(&o.plan.source).cloned());
                        let ok = w.outcomes.iter().filter(|o| o.ok).count();
                        ended = Some((done, w.quiet, w.hidden, ok, w.outcomes.len() - ok));
                    }
                    if let Some((done, quiet, hidden, ok, failed)) = ended {
                        if hidden {
                            self.fix_win = None;
                        }
                        if quiet {
                            self.fixed_quietly(done, ok, failed); // 2.50.4: a note in the sidebar
                        } else {
                            self.fix_done = Some(done);
                        }
                    }
                    self.autofix.ended = true;
                    self.rows_dirty = true;
                }
                Msg::LyricsStart { run, path } => {
                    if let Some(w) = self.lyrics_win.as_mut().filter(|w| w.run == run) {
                        w.started(&path);
                    }
                }
                Msg::LyricsDone { run, outcome } => {
                    if outcome.saved() {
                        self.lyrics_saved(&outcome.path);
                    }
                    self.remember_lyrics_lookup(&outcome);
                    if let Some(w) = self.lyrics_win.as_mut().filter(|w| w.run == run) {
                        w.done(*outcome);
                    }
                }
                Msg::LyricsFinished { run, stopped } => {
                    if let Some(w) = self.lyrics_win.as_mut().filter(|w| w.run == run) {
                        w.finished(stopped);
                    }
                }
                Msg::ScanLyrics { batch, outcome } => {
                    if let Some(o) = outcome.as_ref().filter(|o| o.saved()) {
                        self.lyrics_saved(&o.path);
                    }
                    if let Some(o) = &outcome {
                        self.remember_lyrics_lookup(o);
                    }
                    if self.scan_lyrics == Some(batch) {
                        if self.lyrics_queue.counts(batch).is_some_and(|c| c.left == 0 && !c.stopped) {
                            self.scan_lyrics_ended = Some(Instant::now());
                        }
                        lyrics_news = true;
                    }
                }
                _ => {}
            }
        }
        if lyrics_news && !(dirty && self.scanning) {
            let stopped = self.last_stopped;
            self.update_status(!self.scanning, stopped);
        }
        if dirty {
            self.groups_dirty = true;
            if self.scanning {
                self.update_status(false, false);
            } else {
                self.rows_dirty = true;
            }
        }
    }

    fn post_ctx(&self) -> egui::Context {
        self.ctx.clone()
    }

    /// A fixed file replaces the fake one in the list (or joins it as a copy).
    pub fn add_fixed_result(&mut self, o: &realhires::fix::FixOutcome) {
        let Some(new) = o.new_result.clone() else { return };
        let Some(out) = o.output.clone() else { return };
        if let Some(st) = self.store.as_mut() {
            st.put(&new, &settings_key(&self.cfg), None, None);
        }
        let src = o.plan.source.clone();
        if o.plan.replace_original {
            for files in self.source_files.values_mut() {
                for f in files.iter_mut() {
                    if *f == src {
                        *f = out.clone();
                    }
                }
            }
            self.results.remove(&src);
        } else {
            let folder = self.sources.iter().find(|s| s.is_dir && out.starts_with(&s.path)).map(|s| s.path.clone());
            match folder {
                Some(sf) => self.source_files.entry(sf).or_default().push(out.clone()),
                None => {
                    self.sources.push(SourceRow { path: out.clone(), is_dir: false });
                    self.source_files.insert(out.clone(), vec![out.clone()]);
                }
            }
        }
        // 2.6 (1p): the fixed file as it is now, so a Refresh does not call it changed
        if o.plan.replace_original && src != out {
            self.stamps.remove(&src);
        }
        self.stamps.insert(out.clone(), work::stamp_of(&out));
        self.results.insert(out, new);
        self.rows_dirty = true;
        self.groups_dirty = true;
    }

    // ---------------------------------------------------------- the list ---
    fn in_group(&self, path: &str) -> bool {
        self.group_filter.as_ref().is_none_or(|g| g.paths.contains(path))
    }

    fn matches(&self, r: &FileResult, q: &str) -> bool {
        self.in_group(&r.path)
            && self.show[index_of(r.verdict)]
            && (q.is_empty()
                || r.path.to_lowercase().contains(q)
                || r.summary.to_lowercase().contains(q)
                || (i18n::language() != "en" && tr_text(&r.summary).to_lowercase().contains(q)))
    }

    fn sort_key(&self, r: &FileResult) -> (i64, i64, String, String) {
        let p = r.path.to_lowercase();
        match self.sort_col {
            Col::Verdict => (index_of(r.verdict) as i64, 0, p, String::new()),
            Col::Bandwidth => ((r.bandwidth_hz.unwrap_or(0.0) * 1000.0) as i64, 0, p, String::new()),
            Col::Fix => (0, 0, tr_text(&fix_outlook(r, &self.cfg)).to_lowercase(), p),
            Col::Claimed => (r.sample_rate as i64, r.claimed_bits.unwrap_or(0) as i64, p, String::new()),
            Col::Estimated => (r.true_rate.unwrap_or(0) as i64, r.effective_bits.unwrap_or(0) as i64, p, String::new()),
            Col::Name => (0, 0, file_name(&r.path).to_lowercase(), String::new()),
            Col::Why => (0, 0, tr_text(&r.summary).to_lowercase(), p),
            Col::Folder => (0, 0, parent(&r.path).to_lowercase(), p),
            Col::Track => {
                let order = self.group_filter.as_ref().map(|g| &g.order);
                let i = order.and_then(|o| o.iter().position(|x| *x == r.path)).unwrap_or(usize::MAX / 2);
                (i as i64, 0, p, String::new())
            }
        }
    }

    /// Rebuild the visible rows: matching results (sorted), then every listed
    /// file that has no result yet, so the user sees what was added.  While a
    /// scan runs, rows stay in place and update; filters apply at the end.
    /// The library read its songs again (2.6.1): scan results take the names the files have
    /// now (`musiclib::sync_tags()`), so a song whose tags were edited in the player is
    /// looked up for lyrics (and shown) by its new title, artist and album.
    pub fn library_tags(&mut self, tracks: &[realhires::musiclib::Track]) {
        let mut changed = vec![];
        for t in tracks {
            if let Some(r) = self.results.get_mut(&t.path) {
                if realhires::musiclib::sync_tags(&mut r.tags, t) {
                    changed.push(t.path.clone());
                }
            }
        }
        if changed.is_empty() {
            return;
        }
        if let Some(w) = self.lyrics_win.as_mut() {
            w.tags_changed(&changed);
        }
        self.rows_dirty = true;
        self.groups_dirty = true;
        self.refresh();
    }

    pub fn refresh(&mut self) {
        if !self.rows_dirty {
            return;
        }
        self.rows_dirty = false;
        let q = self.search.trim().to_lowercase();
        if self.scanning && !self.rows.is_empty() {
            let have: HashSet<String> = self.rows.iter().cloned().collect();
            for p in self.all_files() {
                if !have.contains(&p) && self.in_group(&p) && (q.is_empty() || p.to_lowercase().contains(&q)) {
                    self.rows.push(p);
                }
            }
            return;
        }
        let mut res: Vec<&FileResult> = self.results.values().filter(|r| self.matches(r, &q)).collect();
        res.sort_by_cached_key(|r| self.sort_key(r));
        if self.sort_rev {
            res.reverse();
        }
        let mut rows: Vec<String> = res.iter().map(|r| r.path.clone()).collect();
        let shown: HashSet<String> = rows.iter().cloned().collect();
        for p in self.all_files() {
            if !self.results.contains_key(&p)
                && !shown.contains(&p)
                && (q.is_empty() || p.to_lowercase().contains(&q))
                && self.in_group(&p)
            {
                rows.push(p);
            }
        }
        self.rows = rows;
        let visible: HashSet<&String> = self.rows.iter().collect();
        self.selection.retain(|p| visible.contains(p));
        self.groups_dirty = true;
        if self.find_open {
            self.update_find(false);
        }
    }

    pub fn set_filters(&mut self, verdicts: &[Verdict]) {
        self.show = VERDICT_ORDER.map(|v| verdicts.contains(&v));
        self.rows_dirty = true;
    }

    fn select_only(&mut self, path: &str) {
        self.selection = [path.to_string()].into();
        self.current = Some(path.to_string());
        self.anchor = self.rows.iter().position(|p| p == path);
    }

    pub fn select_all(&mut self) {
        self.selection = self.rows.iter().cloned().collect();
        self.status = tr!("Selected all {n} listed files.", n = self.rows.len());
    }

    fn selected_results(&self) -> Vec<FileResult> {
        self.rows.iter().filter(|p| self.selection.contains(*p)).filter_map(|p| self.results.get(p).cloned()).collect()
    }

    /// The lyrics next to `path` were saved: show them if that song is selected.
    pub fn lyrics_saved(&mut self, path: &str) {
        self.lyrics_gen += 1;
        if self.lyrics_touched.len() < 100_000 {
            self.lyrics_touched.push(path.to_string()); // 2.28
        }
        self.lyrics_missing.remove(path);
        // 2.6 (1p): lyrics written into the song change the file but not its audio (its saved
        // results follow it, `ResultStore::retag()`), so a Refresh does not call it changed
        if self.cfg.lyrics_save_as != settings::LYRICS_SAVE_CHOICES[0] {
            if let Some(stamp) = self.stamps.get_mut(path) {
                *stamp = work::stamp_of(path);
            }
        }
        if self.lyrics_shown.as_ref().is_some_and(|(p, _)| p.as_deref() == Some(path)) {
            self.lyrics_shown = None;
        }
    }

    pub fn download_lyrics(&mut self, paths: Vec<String>) {
        if let Some(w) = self.lyrics_win.as_mut().filter(|w| w.running) {
            w.hidden = false; // 2.6 (1s): the download under way, shown again
            self.status = tr!("Lyrics are being downloaded already; wait for them or press Stop first.").into();
            return;
        }
        // 2.6 (1y): the scan's lyrics wait for these songs (one LRCLIB worker), so nothing blocks
        self.lyrics_win = Some(LyricsWindow::new(self, paths));
    }

    /// The player's Get lyrics: the lyrics window for these songs, downloading at once.  2.6
    /// (1y): the songs of the scan's lyrics download wait for these, after the song they are
    /// looking up (one LRCLIB worker), so Get lyrics is never refused for them any more.
    pub fn download_lyrics_now(&mut self, paths: Vec<String>) {
        if let Some(w) = self.lyrics_win.as_mut().filter(|w| w.running) {
            w.hidden = false; // its window, shown again on every page, has the download in progress
            return;
        }
        let mut w = LyricsWindow::new(self, paths);
        if !w.todo.is_empty() {
            w.start(self);
        }
        self.lyrics_win = Some(w);
    }

    /// Choose Lyrics… (2.12): the lyrics window for this song, listing every lyrics LRCLIB has
    /// for it to pick from.  A download under way is shown instead, as Get lyrics does.
    pub fn choose_lyrics(&mut self, path: &str) {
        if let Some(w) = self.lyrics_win.as_mut().filter(|w| w.running) {
            w.hidden = false;
            self.status = tr!("Lyrics are being downloaded already; wait for them or press Stop first.").into();
            return;
        }
        let mut w = LyricsWindow::new(self, vec![path.to_string()]);
        w.choose(self, path);
        self.lyrics_win = Some(w);
    }

    /// Ctrl/Cmd+L, the Get lyrics… button and the menus: the selected songs.
    pub fn lyrics_selected(&mut self) {
        let paths: Vec<String> = if self.view == View::Files {
            self.rows.iter().filter(|p| self.selection.contains(*p)).cloned().collect()
        } else {
            vec![]
        };
        if paths.is_empty() {
            self.status = tr!(
                "Select one or more songs in the Files view (Ctrl/Cmd+A selects all listed), or use More → \
                 Download synced lyrics for all songs."
            )
            .into();
            return;
        }
        self.download_lyrics(paths);
    }

    pub fn lyrics_all(&mut self) {
        let files = self.all_files();
        if files.is_empty() {
            self.info = Some((tr!("Download synced lyrics").into(), tr!("Add a folder or files first.").into()));
            return;
        }
        self.download_lyrics(files);
    }

    pub fn fix_selected(&mut self) {
        if self.scanning {
            return;
        }
        let sel: Vec<FileResult> =
            self.selected_results().into_iter().filter(|r| FIXABLE_VERDICTS.contains(&r.verdict)).collect();
        if sel.is_empty() {
            self.info = Some((
                tr!("Fix to real resolution").into(),
                tr!("Select one or more fake hi-res or fake lossless files first.").into(),
            ));
            return;
        }
        self.open_fix(sel, false);
    }

    pub fn fix_all(&mut self) {
        if self.scanning {
            return;
        }
        let all: Vec<FileResult> =
            self.results.values().filter(|r| FIXABLE_VERDICTS.contains(&r.verdict)).cloned().collect();
        if all.is_empty() {
            self.info = Some((
                tr!("Fix to real resolution").into(),
                tr!("No fake hi-res or fake lossless files were found.").into(),
            ));
            return;
        }
        self.open_fix(all, false);
    }

    pub fn rescan_selected(&mut self) {
        let listed: HashSet<String> = self.all_files().into_iter().collect();
        let paths: Vec<String> =
            self.rows.iter().filter(|p| self.selection.contains(*p) && listed.contains(*p)).cloned().collect();
        if paths.is_empty() {
            self.status = tr!("Select the files to analyse again.").into();
            return;
        }
        self.start_scan(Some(paths), true);
    }

    pub fn rescan_outdated(&mut self) {
        let paths: Vec<String> = self
            .results
            .iter()
            .filter(|(_, r)| r.saved.as_ref().is_some_and(|s| s.outdated))
            .map(|(p, _)| p.clone())
            .collect();
        if paths.is_empty() {
            self.status = tr!("No saved results from older detection rules are listed.").into();
            return;
        }
        self.start_scan(Some(paths), true);
    }

    pub fn forget_saved_ask(&mut self) {
        let Some(st) = &self.store else {
            self.info = Some((
                tr!("Saved results").into(),
                tr!("Saving results is turned off (Settings → Saved results).").into(),
            ));
            return;
        };
        let s = st.stats();
        self.confirm = Some(Confirm {
            title: tr!("Delete all saved results").into(),
            text: tr!(
                "Delete the saved results of {n} file(s) ({mb} MB in {path})?\n\nThe files themselves are not touched; they are simply analysed again the next time they are scanned.",
                n = s.files,
                mb = f(s.disk_bytes as f64 / 1e6, 0),
                path = s.path.display()
            ),
            action: ConfirmAction::ForgetSaved,
        });
    }

    pub fn forget_saved(&mut self) {
        let Some(st) = &self.store else { return };
        match st.forget(None) {
            Ok(n) => {
                for r in self.results.values_mut() {
                    r.saved = None;
                }
                crate::checked::clear(); // 2.50.4: the badges name the songs' formats again
                self.status =
                    tr!("Deleted {n} saved result(s). The results on screen stay until you scan again.", n = n);
            }
            Err(e) => {
                self.info = Some((
                    tr!("Saved results").into(),
                    tr!("Could not delete the saved results: {error}", error = tr_text(&e.to_string())),
                ))
            }
        }
    }

    pub fn save_settings(&mut self) {
        if let Err(e) = settings::save(&self.cfg, None) {
            self.info = Some((
                tr!("Settings").into(),
                tr!("Could not save settings: {error}", error = tr_text(&e.to_string())),
            ));
        }
    }

    pub fn apply_settings(&mut self, new: Settings) {
        let old_shown = self.cfg.shown_verdicts.clone();
        let relist = new.extension_set() != self.cfg.extension_set() || new.recursive != self.cfg.recursive;
        let detection = settings_key(&new) != settings_key(&self.cfg);
        let store_changed =
            (new.save_results, new.saved_graphs_mb) != (self.cfg.save_results, self.cfg.saved_graphs_mb);
        if new.language != self.cfg.language {
            // egui draws every frame, so the whole app speaks the new language at once
            i18n::set_language(&new.language);
            self.lyrics_shown = None;
        }
        self.cfg = new;
        if detection || store_changed {
            // 2.6 (1p): a Refresh under way looked up saved results for the settings before
            if let Some((_, stop)) = self.refresh_job.take() {
                stop.store(true, Ordering::Relaxed);
            }
        }
        self.graphs = GraphWorker::start(self.cfg.clone(), self.post.clone());
        if store_changed {
            self.store = open_store(&self.cfg);
        }
        if detection || store_changed {
            crate::checked::clear(); // 2.50.4: the badges, by the results for these settings
            self.load_fakes();
        }
        if relist && !self.scanning {
            let sources: Vec<String> = self.sources.iter().map(|s| s.path.clone()).collect();
            self.clear();
            for s in sources {
                self.add_source(&s);
            }
        } else if detection && !self.scanning && !self.results.is_empty() {
            self.results.clear();
            self.cache.clear();
            self.lookup_gen += 1;
            self.rows_dirty = true;
            let files = self.all_files();
            self.request_lookup(files);
        }
        self.save_settings();
        if self.cfg.shown_verdicts != old_shown {
            let vs: Vec<Verdict> = self.cfg.shown_verdicts.iter().filter_map(|s| Verdict::parse(s)).collect();
            self.set_filters(&vs);
        }
        self.spectro = SpectroTexture::default();
        self.status = if detection {
            tr!("Settings saved. Files without a result for the new detection settings are analysed when you press Scan.")
                .into()
        } else {
            tr!("Settings saved.").into()
        };
    }

    // --------------------------------------------------------- album views ---
    pub fn switch_view(&mut self, v: View) {
        if v != View::Files && self.group_filter.is_some() {
            self.close_group(false);
        }
        self.view = v;
        self.groups_dirty = true;
    }

    fn regroup(&mut self) {
        if !self.groups_dirty || self.view == View::Files {
            return;
        }
        self.groups_dirty = false;
        let mode = if self.view == View::Album { GroupMode::Album } else { GroupMode::Artist };
        let q = self.search.trim().to_lowercase();
        let res: Vec<&FileResult> = self.results.values().collect();
        let mut groups = group_results(res, mode);
        groups
            .retain(|g| q.is_empty() || g.title.to_lowercase().contains(&q) || g.subtitle.to_lowercase().contains(&q));
        sort_groups(&mut groups, self.cfg.group_sort == "Name");
        for g in &groups {
            let key = format!("{}:{}", self.view.label(), g.key);
            if !self.cover_tex.contains_key(&key) {
                self.cover_tex.insert(key.clone(), None);
                let _ = self.covers.send((key, g.paths.iter().take(4).cloned().collect()));
            }
        }
        self.groups = groups;
        if self.find_open {
            self.update_find(false);
        }
    }

    fn open_group(&mut self, g: &Group) {
        let mode = if self.view == View::Album { GroupMode::Album } else { GroupMode::Artist };
        self.group_filter = Some(GroupFilter {
            mode,
            title: g.title.clone(),
            subtitle: g.subtitle.clone(),
            problems: g.problems(),
            total: g.total,
            paths: g.paths.iter().cloned().collect(),
            order: g.paths.clone(),
            back: self.view,
            filters: self.show,
        });
        self.show = [true; 7];
        self.view = View::Files;
        self.sort_col = Col::Track;
        self.sort_rev = false;
        self.rows_dirty = true;
        self.refresh();
        let first = self
            .rows
            .iter()
            .find(|p| self.results.get(*p).is_some_and(|r| r.is_problem()))
            .or(self.rows.first())
            .cloned();
        if let Some(p) = first {
            self.select_only(&p);
            self.scroll_to = self.anchor;
        }
    }

    fn close_group(&mut self, switch: bool) {
        let Some(gf) = self.group_filter.take() else { return };
        self.show = gf.filters;
        if self.sort_col == Col::Track {
            self.sort_col = Col::Verdict;
            self.sort_rev = false;
        }
        if switch {
            self.view = gf.back;
        }
        self.rows_dirty = true;
        self.groups_dirty = true;
    }

    // ---------------------------------------------------------------- find ---
    fn find_candidates(&self) -> Vec<(String, String)> {
        if self.view == View::Files {
            self.rows
                .iter()
                .map(|p| {
                    let text = match self.results.get(p) {
                        Some(r) => {
                            let tags: Vec<&str> = r.tags.iter().map(|(_, v)| v.as_str()).collect();
                            let mut text = format!(
                                "{} {} {} {} {} {}",
                                verdict_style(r.verdict).0,
                                r.summary,
                                r.claimed(),
                                r.estimated(),
                                p,
                                tags.join(" ")
                            );
                            if i18n::language() != "en" {
                                // what the list shows, so the find bar also finds the translated texts
                                text += &format!(" {} {}", verdict_label(r.verdict), tr_text(&r.summary));
                            }
                            text
                        }
                        None if i18n::language() != "en" => format!("{PENDING_LABEL} {} {p}", i18n::tr(PENDING_LABEL)),
                        None => format!("{PENDING_LABEL} {p}"),
                    };
                    (p.clone(), text)
                })
                .collect()
        } else {
            self.groups
                .iter()
                .map(|g| {
                    (g.key.clone(), format!("{} {} {} {}", g.title, g.subtitle, tr_name(&g.title), tr_name(&g.subtitle)))
                })
                .collect()
        }
    }

    fn update_find(&mut self, reset: bool) {
        let q = self.find_text.trim().to_lowercase();
        let prev = self.find_index.and_then(|i| self.find_matches.get(i).cloned());
        self.find_matches = if q.is_empty() {
            vec![]
        } else {
            self.find_candidates().into_iter().filter(|(_, t)| t.to_lowercase().contains(&q)).map(|(k, _)| k).collect()
        };
        self.find_index = if self.find_matches.is_empty() {
            None
        } else if reset || prev.as_ref().is_none_or(|p| !self.find_matches.contains(p)) {
            Some(0)
        } else {
            self.find_matches.iter().position(|m| Some(m) == prev.as_ref())
        };
        if reset {
            self.find_jump();
        }
    }

    fn find_step(&mut self, delta: i64) {
        if !self.find_open {
            self.open_find();
            return;
        }
        if !self.find_matches.is_empty() {
            let n = self.find_matches.len() as i64;
            self.find_index = Some(((self.find_index.unwrap_or(0) as i64 + delta).rem_euclid(n)) as usize);
            self.find_jump();
        }
    }

    fn find_jump(&mut self) {
        let Some(cur) = self.find_index.and_then(|i| self.find_matches.get(i).cloned()) else { return };
        if self.view == View::Files {
            self.select_only(&cur);
            self.scroll_to = self.anchor;
        } else {
            self.card_current = Some(cur);
        }
    }

    fn open_find(&mut self) {
        self.find_open = true;
        self.find_focus = true;
        self.update_find(true);
    }

    // ------------------------------------------------------------ shortcuts ---
    fn shortcuts(&mut self, ctx: &egui::Context) {
        let cmd = Modifiers::COMMAND;
        let sc = |m: Modifiers, k: Key| KeyboardShortcut::new(m, k);
        let pressed = |s: KeyboardShortcut| ctx.input_mut(|i| i.consume_shortcut(&s));
        if pressed(sc(cmd, Key::O)) {
            if let Some(d) = crate::folderbrowse::folder(ctx, true, "quality-folder", tr!("Choose a music folder")) {
                self.add_source(&d.to_string_lossy());
            }
        }
        // Ctrl/Cmd+Q (quit) works on every page: see `background()`
        if pressed(sc(cmd, Key::Comma)) {
            self.settings_win = Some(SettingsWindow::new(&self.cfg));
        }
        if pressed(sc(cmd | Modifiers::SHIFT, Key::F)) {
            self.fix_selected();
        }
        if pressed(sc(cmd, Key::F)) {
            self.open_find();
        }
        if pressed(sc(Modifiers::SHIFT, Key::F3)) {
            self.find_step(-1);
        }
        if pressed(sc(Modifiers::NONE, Key::F3)) {
            self.find_step(1);
        }
        // Esc closes the topmost window (messages and confirmations handle it themselves)
        if self.info.is_none()
            && self.confirm.is_none()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            if self.fix_done.is_some() {
                self.fix_done = None;
            } else if self.lyrics_win.as_ref().is_some_and(|w| !w.running && !w.hidden) {
                self.lyrics_win = None;
            } else if self.fix_win.as_ref().is_some_and(|w| !w.is_running() && !w.hidden) {
                self.fix_win = None;
            } else if self.settings_win.is_some() {
                self.settings_win = None;
            } else if self.summary.is_some() {
                self.summary = None;
            } else if self.about {
                self.about = false;
            } else if self.find_open {
                self.find_open = false;
                self.find_matches.clear();
                self.find_index = None;
            }
        }
        let typing = ctx.egui_wants_keyboard_input();
        let dialogs = self.settings_win.is_some()
            || self.fix_win.as_ref().is_some_and(|w| !w.hidden)
            || self.summary.is_some()
            || self.confirm.is_some()
            || self.lyrics_shown()
            || self.fix_done.is_some();
        if typing || dialogs {
            return;
        }
        if pressed(sc(cmd, Key::L)) {
            self.lyrics_selected();
        }
        // 2.6 (1p): Refresh, also F5 and Ctrl/Cmd+R (greyed out, they do nothing)
        if pressed(sc(Modifiers::NONE, Key::F5)) || pressed(sc(cmd, Key::R)) {
            self.refresh_files();
        }
        if pressed(sc(cmd, Key::A)) {
            self.select_all();
        }
        if pressed(sc(cmd, Key::C)) {
            self.copy_paths(ctx);
        }
        if pressed(sc(cmd, Key::Enter)) {
            self.secondary_action();
        }
        if pressed(sc(Modifiers::NONE, Key::Enter)) {
            self.primary_action();
        }
        if (pressed(sc(Modifiers::NONE, Key::Delete)) || pressed(sc(Modifiers::NONE, Key::Backspace)))
            && !self.source_sel.is_empty()
        {
            self.remove_sources();
        }
        let down = pressed(sc(Modifiers::NONE, Key::ArrowDown));
        let up = pressed(sc(Modifiers::NONE, Key::ArrowUp));
        if (down || up) && self.view == View::Files && !self.rows.is_empty() {
            let i = self.current.as_ref().and_then(|c| self.rows.iter().position(|p| p == c));
            let n = match (i, down) {
                (None, _) => 0,
                (Some(i), true) => (i + 1).min(self.rows.len() - 1),
                (Some(i), false) => i.saturating_sub(1),
            };
            let p = self.rows[n].clone();
            self.select_only(&p);
            self.scroll_to = Some(n);
        }
    }

    fn copy_paths(&mut self, ctx: &egui::Context) {
        let paths: Vec<String> = self.rows.iter().filter(|p| self.selection.contains(*p)).cloned().collect();
        if !paths.is_empty() {
            ctx.copy_text(paths.join("\n"));
            self.status = tr!("Copied {n} path(s).", n = paths.len());
        }
    }

    fn primary_action(&mut self) {
        if self.cfg.double_click == "Open file" {
            self.open_current_file();
        } else {
            self.reveal_current();
        }
    }

    fn secondary_action(&mut self) {
        if self.cfg.double_click == "Open file" {
            self.reveal_current();
        } else {
            self.open_current_file();
        }
    }

    fn reveal_current(&mut self) {
        if let Some(p) = &self.current {
            reveal_in_file_manager(p);
        }
    }

    fn open_current_file(&mut self) {
        if let Some(p) = &self.current {
            open_with_default_app(p);
        }
    }

    // ------------------------------------------------------------- drawing ---
    /// The whole 1.x window: the work in the background plus the page.
    pub fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.background(&ctx);
        self.page(ui);
    }

    /// What has to happen every frame, also while another page of the player
    /// is shown (2.0): messages from the workers, the pop-ups and dialogs.
    pub fn background(&mut self, ctx: &egui::Context) {
        let ctx = ctx.clone();
        self.poll();
        if self.summary_due.is_some_and(|t| t.elapsed().as_millis() >= 150) {
            self.summary_due = None;
            if !self.scanning && !self.results.is_empty() {
                self.summary = Some(SummaryWindow::new(self));
            }
        }
        if self.fix_due.is_some_and(|t| t.elapsed().as_millis() >= 400) {
            self.fix_due = None;
            self.fix_after_scan();
        }
        if self.scanning {
            if self.eta.is_some() {
                self.update_status(false, false);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        if self.summary_due.is_some() || self.fix_due.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        crate::dialogs::show_all(self, &ctx);
        if self.about {
            let pal = look::current(&ctx);
            let mut open = true;
            let mut close = false;
            egui::Window::new(tr!("About {app}", app = realhires::APP_NAME))
                .id(egui::Id::unique("about-window"))
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .phone_page(&ctx, &mut open, tr!("About {app}", app = realhires::APP_NAME))
                .show(&ctx, |ui| {
                    crate::phone::max_width(ui, 460.0);
                    ui.label(
                        RichText::new(format!("{} {}", realhires::APP_NAME, crate::APP_VERSION))
                            .font(look::title(20.0))
                            .color(pal.text),
                    );
                    ui.add_space(6.0);
                    // the credits are the core's English texts, translated when shown
                    for (text, color) in [
                        (tr!("A music player that finds fake hi-res audio (upsampled or 16-bit padded) and fake lossless files made from MP3/AAC, by analysing the decoded audio itself.").to_string(), pal.text),
                        (tr!("This is the Rust version; it shares its settings, saved results, library and player state with the Python version.").to_string(), pal.text),
                        (tr_text(realhires::lyrics::ABOUT_CREDIT), pal.secondary),
                        (tr_text(realhires::musicbrainz::ABOUT_CREDIT), pal.secondary),
                        (tr_text(realhires::coverart::ABOUT_CREDIT), pal.secondary),
                        (tr_text(realhires::cdrip::ABOUT_CREDIT), pal.secondary), // 2.26 (item 3)
                        (tr_text(realhires::genremap::CREDIT), pal.secondary), // 2.9 (item 11)
                        (tr!("The mood analysis listens with YAMNet by Google (Apache License 2.0) and learned from the captions of the Song Describer Dataset (CC BY-SA 4.0).").to_string(), pal.secondary),
                        (tr!("Windows and Linux use the Inter typeface by The Inter Project Authors (SIL Open Font License 1.1).").to_string(), pal.secondary),
                        (tr_text(realhires::vsthost::TRADEMARK), pal.secondary), // 2.5 (11c)
                        (tr!("ASIO is a trademark of Steinberg Media Technologies GmbH. On Windows the ASIO outputs use Steinberg's ASIO SDK under the GNU General Public License version 3.").to_string(), pal.secondary), // 2.38
                    ] {
                        ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
                        ui.add_space(4.0);
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.hyperlink_to("LRCLIB", "https://lrclib.net");
                        ui.hyperlink_to("LRCGET", "https://github.com/tranxuanthang/lrcget");
                        ui.hyperlink_to("MusicBrainz", "https://musicbrainz.org");
                        ui.hyperlink_to("Inter", "https://rsms.me/inter/");
                        ui.hyperlink(realhires::PROJECT_URL);
                    });
                    ui.add_space(8.0);
                    buttons_right(ui, |ui| {
                        close = primary_button(ui, tr!("OK"), true).clicked();
                    });
                });
            self.about = open && !close;
        }
        // Ctrl/Cmd+Q quits from every page of the player (it was in the File menu)
        if ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Q))) {
            self.quit = true;
        }
        if self.quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    pub fn show_about(&mut self) {
        self.about = true;
    }

    /// The Quality check page, drawn like the player's other pages (2.1): the
    /// title with the status line under it, the toolbar, the sources, the view
    /// switch, the verdict chips and the search, the find bar, the list or the
    /// cards, and the dashboard.  It has no menu bar: its menu items are in the
    /// More button at the end of the toolbar.
    pub fn page(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.refresh();
        self.regroup();
        self.shortcuts(&ctx);
        let dropped: Vec<String> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter(|f| !is_theme_file(f.path()))
                .map(|f| f.path().to_string_lossy().into_owned())
                .filter(|p| !p.is_empty())
                .collect()
        });
        for p in dropped {
            self.add_source(&p);
        }
        let pal = look::current(&ctx);
        if crate::phone::is_phone(&ctx) {
            self.page_phone(ui, &pal);
            return;
        }
        egui::Panel::top("qc-head")
            .frame(Frame::new().fill(pal.bg).inner_margin(Margin { left: 28, right: 28, top: 18, bottom: 6 }))
            .show_separator_line(false)
            .show(ui, |ui| {
                self.header(ui, &pal);
                ui.add_space(6.0);
                self.toolbar(ui, &pal);
                ui.add_space(10.0);
                self.sources_panel(ui, &pal);
                ui.add_space(12.0);
                self.filter_bar(ui, &pal);
                if self.find_open {
                    ui.add_space(8.0);
                    self.find_bar(ui, &pal);
                }
            });
        // 2.6 (1ao): never lower than the badge, facts and buttons plus a few lines of Details
        let margin = Margin { left: 28, right: 28, top: 8, bottom: 18 };
        let need = self.dashboard_need.map_or(0.0, |h| h + margin.sum().y);
        egui::Panel::bottom("qc-dashboard")
            .resizable(true)
            .default_size(285.0f32.max(need))
            .min_size(190.0f32.max(need))
            .frame(Frame::new().fill(pal.bg).inner_margin(margin))
            .show_separator_line(false)
            .show(ui, |ui| self.dashboard(ui, &pal));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(pal.bg).inner_margin(Margin { left: 28, right: 28, top: 2, bottom: 0 }))
            .show(ui, |ui| {
                if self.view == View::Files {
                    self.table(ui, &pal);
                } else {
                    self.cards(ui, &pal);
                }
            });
    }

    /// The page title, with the status line under it (what the status bar of
    /// 1.x said), the scan's progress, and the note about outdated results.
    fn header(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.label(RichText::new(tr!("Quality Check")).font(look::title(28.0)).color(pal.text));
        ui.add_space(2.0);
        let outdated = self.results.values().filter(|r| r.saved.as_ref().is_some_and(|s| s.outdated)).count();
        let mut rescan = false;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if outdated > 0 && !self.scanning {
                    rescan = small_button(ui, tr!("Re-scan them"), true, false).clicked();
                    let text = if outdated == 1 {
                        tr!("1 saved result was made by older detection rules.").to_string()
                    } else {
                        tr!("{n} saved results were made by older detection rules.", n = outdated)
                    };
                    ui.label(RichText::new(text).color(warn_color(pal)));
                    ui.add_space(8.0);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| self.status_line(ui, pal));
            });
        });
        // the scan's progress, in a space kept free so nothing moves when a scan starts or ends
        ui.add_space(4.0);
        let width = ui.available_width().min(420.0);
        if self.scanning && self.total > 0 {
            progress(ui, self.done as f32 / self.total as f32, width);
        } else {
            ui.allocate_exact_size(vec2(width, 5.0), Sense::hover());
        }
        if rescan {
            self.rescan_outdated();
        }
    }

    /// The status line.  2.30 (issue #13 1bo): what a Refresh found ("1 new file, 3 changed")
    /// is a link per kind, which lists those files; a click on one selects it in the list.
    fn status_line(&mut self, ui: &mut Ui, pal: &Palette) {
        let font = look::text(13.0);
        let note = self.refresh_note.clone().unwrap_or_default();
        let parts = self.last_refresh.map(|c| c.parts()).unwrap_or_default();
        let rest = if note.is_empty() || parts.is_empty() {
            None
        } else if self.status == note {
            Some(String::new())
        } else {
            self.status.strip_prefix(&format!("{note}  ·  ")).map(|r| format!("  ·  {r}"))
        };
        let Some(rest) = rest else {
            ui.add(egui::Label::new(RichText::new(&self.status).font(font).color(pal.secondary)).wrap());
            return;
        };
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (i, (text, kind)) in parts.iter().enumerate() {
                if i > 0 {
                    ui.label(RichText::new(tr!(", ")).font(font.clone()).color(pal.secondary));
                }
                let r = ui.add(egui::Link::new(RichText::new(text).font(font.clone()))).on_hover_text(tr!("Show these files"));
                egui::Popup::menu(&r).show(|ui| {
                    let files = self.found_files.of(*kind);
                    let listed: HashSet<String> = self.all_files().into_iter().collect();
                    crate::phone::max_width(ui, 560.0);
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for (shown, path) in files {
                            match path.filter(|p| listed.contains(p)) {
                                Some(p) => {
                                    if ui.button(&shown).on_hover_text(tr!("Select it in the list")).clicked() {
                                        pick = Some(p);
                                        ui.close();
                                    }
                                }
                                None => {
                                    ui.label(RichText::new(&shown).color(pal.secondary));
                                }
                            }
                        }
                    });
                });
            }
            if !rest.is_empty() {
                ui.label(RichText::new(&rest).font(font.clone()).color(pal.secondary));
            }
        });
        if let Some(p) = pick {
            // the file is shown, whatever the filters hide
            if !self.rows.contains(&p) {
                self.show = [true; 7];
                self.search.clear();
                self.rows_dirty = true;
                self.refresh();
            }
            self.select_only(&p);
            self.scroll_to = self.anchor;
        }
    }

    /// Add Folder…, Add Files…, Clear and the Quick scan switch; on the right
    /// Refresh (2.6), Scan (Stop while a scan runs), Settings… and More.
    fn toolbar(&mut self, ui: &mut Ui, _pal: &Palette) {
        // 2.6 (1p): with Refresh the right-hand buttons no longer fit beside the others on the
        // page next to the player's sidebar on a 1024-pixel screen: there Settings… becomes its
        // gear alone, and on a page narrower still the right-hand buttons move onto a row of
        // their own, still on the right.  Their widths are the last full frame's, per language.
        let lang = i18n::language();
        let (full_id, gear_id) =
            (egui::Id::unique(("qc-toolbar-right", lang)), egui::Id::unique(("qc-toolbar-settings", lang)));
        let (full_w, gear_w): (f32, f32) =
            ui.ctx().data(|d| (d.get_temp(full_id).unwrap_or(0.0), d.get_temp(gear_id).unwrap_or(0.0)));
        let compact_w = full_w - gear_w + 34.0;
        let mut own_row = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let folder = icon_text_button(ui, Icon::Folder, tr!("Add Folder…"), true).clicked();
            let files = icon_text_button(ui, Icon::Note, tr!("Add Files…"), true).clicked();
            self.add_clicked(ui.ctx(), folder, files);
            if flat_button(ui, tr!("Clear"), !self.scanning)
                .on_hover_text(tr!("Remove every source and result from the list"))
                .clicked()
            {
                self.clear();
            }
            ui.add_space(10.0);
            let quick = tr!("Quick scan (first {seconds} s)", seconds = g(self.cfg.quick_scan_seconds));
            switch(ui, &mut self.quick, &quick);
            let room = ui.available_width() - 16.0;
            if full_w <= room {
                self.toolbar_right(ui, false, full_id, gear_id);
            } else if compact_w <= room {
                self.toolbar_right(ui, true, full_id, gear_id);
            } else {
                own_row = true;
            }
        });
        if own_row {
            ui.add_space(6.0);
            ui.horizontal(|ui| self.toolbar_right(ui, false, full_id, gear_id));
        }
    }

    /// What Add Folder… and Add Files… do (`folder`, `files`: clicked in this frame). On a phone
    /// they open the app's own folder and file windows, which this keeps showing.
    fn add_clicked(&mut self, ctx: &egui::Context, folder: bool, files: bool) {
        if let Some(d) = crate::folderbrowse::folder(ctx, folder, "quality-folder", tr!("Choose a music folder")) {
            self.add_source(&d.to_string_lossy());
        }
        if files && !crate::folderbrowse::in_app() {
            self.add_files_dialog();
        } else {
            // a phone: one file at a time in the app's own window (the kinds are only needed
            // when the window opens)
            let exts: Vec<String> = if files {
                self.cfg.extension_set().iter().map(|e| e.trim_start_matches('.').to_string()).collect()
            } else {
                Vec::new()
            };
            let exts: Vec<&str> = exts.iter().map(String::as_str).collect();
            if let Some(f) = crate::folderbrowse::file(ctx, files, "quality-files", tr!("Choose audio files"), &exts, || None) {
                self.add_source(&f.to_string_lossy());
            }
        }
    }

    /// The toolbar's right-hand buttons, from the right: More, Settings… (`compact`: its gear
    /// alone), Scan (Stop while a scan runs) and Refresh (2.6, 1p).  Drawn in full, the group's
    /// width and the Settings… button's are kept for the next frame's layout.
    fn toolbar_right(&mut self, ui: &mut Ui, compact: bool, full_id: egui::Id, gear_id: egui::Id) {
        let mut settings_w = 0.0;
        let group = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let more = flat_icon_button(ui, Icon::More, tr!("More"));
            egui::Popup::menu(&more).show(|ui| self.more_menu(ui));
            let settings = if compact {
                flat_icon_button(ui, Icon::Gear, tr!("Settings…"))
            } else {
                icon_text_button(ui, Icon::Gear, tr!("Settings…"), true)
            };
            settings_w = settings.rect.width();
            if settings.clicked() {
                self.settings_win = Some(SettingsWindow::new(&self.cfg));
            }
            if self.scanning {
                if primary_button(ui, tr!("Stop"), true).on_hover_text(tr!("Stop after the files in progress")).clicked() {
                    self.stop_scan();
                }
            } else if primary_button(ui, tr!("Scan"), true).clicked() {
                self.start_scan(None, false);
            }
            // 2.6 (1p): Refresh, next to Scan
            let enabled = self.can_refresh();
            let mut tip = tr!("Refresh: look for new, changed and removed files").to_string();
            if !enabled && self.refresh_blocked() {
                tip = format!("{tip}\n{}", tr!("Not while a scan, a listing or a fix runs."));
            }
            let refresh = flat_icon_button_on(ui, Icon::Refresh, &tip, enabled);
            self.refresh_button = Some((refresh.rect, enabled));
            if refresh.clicked() {
                self.refresh_files();
            }
        });
        if !compact {
            let width = group.response.rect.width();
            ui.ctx().data_mut(|d| {
                d.insert_temp(full_id, width);
                d.insert_temp(gear_id, settings_w);
            });
        }
    }

    /// The More button's menu: what the File, Edit and View menus of 1.x held
    /// (Add Folder…, Add Files…, the view switch and Settings… are buttons).
    fn more_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(300.0);
        // (a phone's More is `qcphone::phone_more_menu()`)
        let mut act: Option<&'static str> = None;
        for (i, group) in MORE_MENU.iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            for (label, what) in group.iter() {
                let mut b = egui::Button::new(i18n::tr(label));
                if let Some(k) = self.more_shortcut(what) {
                    b = b.shortcut_text(ui.ctx().format_shortcut(&k));
                }
                if ui.add(b).clicked() {
                    act = Some(what);
                }
            }
        }
        if let Some(act) = act {
            ui.close();
            let ctx = ui.ctx().clone();
            self.more_action(act, &ctx);
        }
    }

    /// The keys that do the same as an entry of the More menu.
    fn more_shortcut(&self, action: &str) -> Option<KeyboardShortcut> {
        let cmd = Modifiers::COMMAND;
        let (enter, cmd_enter) =
            (KeyboardShortcut::new(Modifiers::NONE, Key::Enter), KeyboardShortcut::new(cmd, Key::Enter));
        let open_file_first = self.cfg.double_click == "Open file";
        Some(match action {
            "fix" => KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::F),
            "lyrics" => KeyboardShortcut::new(cmd, Key::L),
            "select-all" => KeyboardShortcut::new(cmd, Key::A),
            "copy" => KeyboardShortcut::new(cmd, Key::C),
            "reveal" => {
                if open_file_first {
                    cmd_enter
                } else {
                    enter
                }
            }
            "open" => {
                if open_file_first {
                    enter
                } else {
                    cmd_enter
                }
            }
            "find" => KeyboardShortcut::new(cmd, Key::F),
            _ => return None,
        })
    }

    /// Does what an entry of the More menu says; false for an unknown action.
    pub fn more_action(&mut self, action: &str, ctx: &egui::Context) -> bool {
        match action {
            "csv" => self.export(false, false),
            "json" => self.export(true, false),
            "fix" => self.fix_selected(),
            "fix-all" => self.fix_all(),
            "lyrics" => self.lyrics_selected(),
            "lyrics-all" => self.lyrics_all(),
            "rescan" => self.rescan_selected(),
            "rescan-old" => self.rescan_outdated(),
            "select-all" => self.select_all(),
            "copy" => self.copy_paths(ctx),
            "reveal" => self.reveal_current(),
            "open" => self.open_current_file(),
            "find" => self.open_find(),
            "summary" => self.show_summary(),
            "problems" => self.set_filters(&PROBLEM_VERDICTS),
            "all" => self.set_filters(&VERDICT_ORDER),
            "forget" => self.forget_saved_ask(),
            _ => return false,
        }
        true
    }

    /// Scan summary…: the pop-up of the last scan, or a note that there is none.
    pub fn show_summary(&mut self) {
        if self.results.is_empty() {
            self.info = Some((tr!("Scan summary").into(), tr!("Nothing scanned yet.").into()));
        } else {
            self.summary = Some(SummaryWindow::new(self));
        }
    }

    /// Sources to scan: a rounded panel in the surface colour, its title on the
    /// row of the column headings, its rows like a song table, and Remove as a
    /// small button.
    fn sources_panel(&mut self, ui: &mut Ui, pal: &Palette) {
        let mut remove = false;
        let mut clicked = None;
        Frame::new()
            .fill(pal.lcd)
            .corner_radius(10)
            .inner_margin(Margin { left: 8, right: 8, top: 6, bottom: 6 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let w = ui.available_width();
                let xs = [0.0, w * 0.52, w * 0.62, w * 0.75];
                let (head, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
                let p = ui.painter();
                p.text(
                    pos2(head.left() + 6.0, head.center().y),
                    Align2::LEFT_CENTER,
                    tr!("Sources to scan"),
                    look::title(13.0),
                    pal.text,
                );
                if self.sources.is_empty() {
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(secondary(
                                tr!(
                                    "Nothing added yet. Click “Add Folder…” or “Add Files…” (or drop folders here): the \
                                     files found are listed below straight away, then press Scan."
                                ),
                                pal,
                            ))
                            .wrap(),
                        );
                    });
                    ui.add_space(2.0);
                    return;
                }
                for (x, h) in xs.iter().zip(["", tr!("Type"), tr!("Audio files"), tr!("Fake / suspicious")]).skip(1) {
                    p.text(
                        pos2(head.left() + x + 6.0, head.center().y),
                        Align2::LEFT_CENTER,
                        h,
                        look::title(11.5),
                        pal.secondary,
                    );
                }
                let button = Rect::from_min_max(
                    pos2(head.right() - 90.0, head.top() + 2.0),
                    head.right_bottom() - vec2(0.0, 2.0),
                );
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(button).layout(Layout::right_to_left(Align::Center)),
                    |ui| {
                        remove = small_button(ui, tr!("Remove"), !self.source_sel.is_empty(), true)
                            .on_hover_text(tr!("Remove the selected sources (Delete key)"))
                            .clicked();
                    },
                );
                let row_h = 26.0;
                egui::ScrollArea::vertical()
                    .id_salt("qc-sources")
                    .max_height(row_h * 3.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for s in &self.sources {
                            let files = self.source_files.get(&s.path).map(Vec::as_slice).unwrap_or(&[]);
                            let listing = self.listing.contains_key(&s.path);
                            let empty = files.is_empty() && !listing;
                            let (count, color) = if listing {
                                (tr!("{n} so far…", n = files.len()), pal.secondary)
                            } else if empty {
                                let why = if s.is_dir {
                                    tr!("no audio files found")
                                } else {
                                    tr!("not an audio file (check Settings → Scanning → File extensions)")
                                };
                                (why.to_string(), error_color(pal))
                            } else {
                                (count(files.len(), n_!("1 file"), n_!("{n} files")), pal.text)
                            };
                            let done: Vec<&FileResult> = files.iter().filter_map(|f| self.results.get(f)).collect();
                            let probs = done.iter().filter(|r| r.is_problem()).count();
                            let problems = if done.is_empty() || listing {
                                String::new()
                            } else {
                                tr!("{n} of {total}", n = probs, total = done.len())
                            };
                            let (rect, resp) =
                                ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                            if !ui.is_rect_visible(rect) {
                                continue;
                            }
                            let sel = self.source_sel.contains(&s.path);
                            if sel {
                                ui.painter().rect_filled(rect, CornerRadius::same(6), mix(pal.lcd, pal.text, 0.1));
                            } else if resp.hovered() {
                                ui.painter().rect_filled(rect, CornerRadius::same(6), mix(pal.lcd, pal.text, 0.05));
                            }
                            let p = ui.painter_at(rect);
                            let cell = |k: usize, text: &str, font: FontId, color: Color32| {
                                let end = xs.get(k + 1).copied().unwrap_or(w);
                                let g = crate::pages::elided(ui, text, font, color, end - xs[k] - 14.0);
                                p.galley(pos2(rect.left() + xs[k] + 6.0, rect.center().y - g.size().y / 2.0), g, color);
                            };
                            cell(0, &s.path, look::text(13.0), if empty { error_color(pal) } else { pal.text });
                            cell(1, if s.is_dir { tr!("Folder") } else { tr!("File") }, look::text(12.5), pal.secondary);
                            cell(2, &count, look::text(12.5), color);
                            cell(3, &problems, look::text(12.5), pal.secondary);
                            if resp.on_hover_text(&s.path).clicked() {
                                clicked = Some(s.path.clone());
                            }
                        }
                    });
            });
        if let Some(c) = clicked {
            if ui.input(|i| i.modifiers.command || i.modifiers.shift) {
                if !self.source_sel.remove(&c) {
                    self.source_sel.insert(c);
                }
            } else if self.source_sel.len() == 1 && self.source_sel.contains(&c) {
                self.source_sel.clear();
            } else {
                self.source_sel = [c].into();
            }
        }
        if remove {
            self.remove_sources();
        }
    }

    /// The view switch (with the card options and the album or artist shown),
    /// the search field, and the verdict chips.
    fn filter_bar(&mut self, ui: &mut Ui, pal: &Palette) {
        let mut back = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let views = [View::Files, View::Album, View::Artist];
            let now = views.iter().position(|v| *v == self.view).unwrap_or(0);
            if let Some(i) = segmented(ui, "qc-view", &views.map(|v| i18n::tr(v.label())), now, false) {
                self.switch_view(views[i]);
            }
            if self.view != View::Files {
                ui.add_space(8.0);
                ui.label(secondary(tr!("Rings show"), pal));
                let before = (self.cfg.card_label.clone(), self.cfg.group_sort.clone());
                // the setting values stay English; the menus show them translated
                egui::ComboBox::from_id_salt("ring").selected_text(i18n::tr(&self.cfg.card_label)).show_ui(ui, |ui| {
                    for c in [n_!("Percentage"), n_!("Songs (x of n)")] {
                        ui.selectable_value(&mut self.cfg.card_label, c.to_string(), i18n::tr(c));
                    }
                });
                ui.label(secondary(tr!("Sort"), pal));
                egui::ComboBox::from_id_salt("gsort").selected_text(i18n::tr(&self.cfg.group_sort)).show_ui(ui, |ui| {
                    for c in [n_!("Most fake first"), n_!("Name")] {
                        ui.selectable_value(&mut self.cfg.group_sort, c.to_string(), i18n::tr(c));
                    }
                });
                if before != (self.cfg.card_label.clone(), self.cfg.group_sort.clone()) {
                    self.groups_dirty = true;
                    self.save_settings();
                }
            }
            if let Some(gf) = &self.group_filter {
                ui.add_space(8.0);
                let label = if gf.mode == GroupMode::Album { tr!("Back to albums") } else { tr!("Back to artists") };
                back = back_link(ui, label).clicked();
                ui.label(RichText::new(gf.label()).font(look::title(13.0)).color(pal.text));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let search = egui::TextEdit::singleline(&mut self.search)
                    .id(egui::Id::unique("qc-search"))
                    .hint_text(tr!("Search"))
                    .desired_width(220.0)
                    .margin(Margin::symmetric(8, 5));
                if ui.add(search).on_hover_text(tr!("Searches the file and folder names and the reasons")).changed() {
                    self.rows_dirty = true;
                    self.groups_dirty = true;
                }
            });
        });
        if back {
            self.close_group(true);
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            let c = self.counts();
            for (i, v) in VERDICT_ORDER.iter().enumerate() {
                let (_, _, desc) = verdict_style(*v);
                let color = pal.verdict(*v); // 2.3: the theme's verdict colour
                let count = if self.results.is_empty() { None } else { Some(c[i]) };
                if chip(ui, verdict_label(*v), count, color, self.show[i]).on_hover_text(i18n::tr(desc)).clicked() {
                    self.show[i] = !self.show[i];
                    self.rows_dirty = true;
                }
            }
        });
    }

    /// The find bar (Ctrl/Cmd+F): a rounded panel with the search field,
    /// previous and next, the count and close.
    fn find_bar(&mut self, ui: &mut Ui, pal: &Palette) {
        let mut close = false;
        Frame::new().fill(pal.lcd).corner_radius(10).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                icons::paint(ui.painter(), r, Icon::Search, pal.secondary);
                ui.label(RichText::new(tr!("Find")).font(look::title(13.0)).color(pal.text));
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.find_text)
                        .id(egui::Id::unique("qc-find"))
                        .hint_text(tr!("Verdict, reason, file name or tag"))
                        .desired_width(260.0)
                        .margin(Margin::symmetric(8, 5)),
                );
                if self.find_focus {
                    resp.request_focus();
                    self.find_focus = false;
                }
                if resp.changed() {
                    self.update_find(true);
                }
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    let back = ui.input(|i| i.modifiers.shift);
                    self.find_step(if back { -1 } else { 1 });
                    resp.request_focus();
                }
                if icons::button(ui, Icon::ChevronUp, 26.0, false, true, tr!("Previous (Shift+Enter)")).clicked() {
                    self.find_step(-1);
                }
                if icons::button(ui, Icon::ChevronDown, 26.0, false, true, tr!("Next (Enter)")).clicked() {
                    self.find_step(1);
                }
                let n = self.find_matches.len();
                if n > 0 {
                    ui.label(
                        RichText::new(tr!("{n} of {total}", n = self.find_index.unwrap_or(0) + 1, total = n)).color(pal.text),
                    );
                } else if !self.find_text.trim().is_empty() {
                    ui.label(RichText::new(tr!("No matches")).color(error_color(pal)));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icons::button(ui, Icon::Close, 26.0, false, true, tr!("Close (Esc)")).clicked() {
                        close = true;
                    }
                    ui.label(
                        RichText::new(tr!("Enter = next, Shift+Enter = previous, Esc = close"))
                            .font(look::text(11.5))
                            .color(pal.secondary),
                    );
                });
            });
        });
        if close {
            self.find_open = false;
            self.find_matches.clear();
            self.find_index = None;
        }
    }

    fn row_texts(&self, path: &str, running: &HashSet<String>) -> ([String; 8], Color32) {
        let name = file_name(path);
        let folder = parent(path);
        match self.results.get(path) {
            Some(r) => {
                let color = verdict_style(r.verdict).1;
                let bw = match r.bandwidth_hz {
                    Some(b) if b != 0.0 => format!("{} kHz", f(b / 1000.0, 1)),
                    _ => "-".into(),
                };
                // the core's texts in the language in use
                let fix = tr_text(&fix_outlook(r, &self.cfg));
                let why = tr_text(&r.summary);
                let est = tr_text(&r.estimated());
                ([verdict_label(r.verdict).into(), why, r.claimed(), est, bw, fix, name, folder], color)
            }
            None if running.contains(path) => (
                [
                    i18n::tr(RUNNING_LABEL).into(),
                    tr!("Analysing…").into(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    name,
                    folder,
                ],
                hex(RUNNING_COLOR),
            ),
            None => {
                let why = if self.scanning { tr!("Waiting in the scan queue…") } else { tr!("Not scanned yet: press Scan") };
                (
                    [
                        i18n::tr(PENDING_LABEL).into(),
                        why.into(),
                        String::new(),
                        String::new(),
                        String::new(),
                        String::new(),
                        name,
                        folder,
                    ],
                    hex(PENDING_COLOR),
                )
            }
        }
    }

    /// The file list, drawn like the player's song tables: no grid lines,
    /// headings in bold secondary text, rows with rounded hover and selection
    /// in the theme's colours; the verdict and "Why" keep the verdict colours.
    fn table(&mut self, ui: &mut Ui, pal: &Palette) {
        let running = if self.scanning { self.mark_running() } else { HashSet::new() };
        let found: HashSet<&String> = self.find_matches.iter().collect();
        let cur_found = self.find_index.and_then(|i| self.find_matches.get(i)).cloned();
        let mut clicked: Option<(usize, Modifiers, bool)> = None;
        let mut sort: Option<Col> = None;
        let mut menu_action: Option<&'static str> = None;
        let mut hovered: Option<usize> = None;
        let last_hover = self.hover_row;
        let row_h = 30.0;
        let gap = 10.0;
        let last = COLUMNS.len() - 1;
        let stripe = if pal.dark { Color32::from_white_alpha(6) } else { Color32::from_black_alpha(6) };
        let found_fill = pal.accent.gamma_multiply(0.16);
        let found_cur = pal.accent.gamma_multiply(0.3);
        let scroll_to = self.scroll_to.take();
        let rows = &self.rows;
        ui.scope(|ui| {
            let v = ui.visuals_mut();
            // the column edges show only under the pointer, and rows get rounded highlights below
            v.widgets.noninteractive.bg_stroke = Stroke::NONE;
            v.widgets.hovered.bg_fill = Color32::TRANSPARENT;
            ui.spacing_mut().item_spacing = vec2(gap, 0.0);
            // the columns start as shares of the width, so all of them are seen (and can be resized)
            let w = ui.available_width() - gap * (COLUMNS.len() - 1) as f32 - 8.0;
            let mut tb = TableBuilder::new(ui)
                .id_salt("files")
                .striped(false)
                .resizable(true)
                .sense(Sense::click())
                .cell_layout(Layout::left_to_right(Align::Center));
            for share in [0.105, 0.28, 0.065, 0.075, 0.075, 0.16, 0.16] {
                tb = tb.column(Column::initial((w * share).max(48.0)).at_least(36.0).clip(true));
            }
            tb = tb.column(Column::remainder().at_least(60.0).clip(true)).min_scrolled_height(0.0);
            if let Some(i) = scroll_to {
                tb = tb.scroll_to_row(i, Some(Align::Center));
            }
            tb.header(28.0, |mut h| {
                for (c, title) in COLUMNS {
                    h.col(|ui| {
                        let (r, p) = row_painter(ui, gap);
                        p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, pal.separator));
                        let arrow = match (self.sort_col == c, self.sort_rev) {
                            (true, true) => "  ▼",
                            (true, false) => "  ▲",
                            _ => "",
                        };
                        let resp = ui.add(
                            egui::Label::new(heading_text(&format!("{}{arrow}", i18n::tr(title)), pal))
                                .sense(Sense::click())
                                .selectable(false),
                        );
                        if resp.on_hover_text(tr!("Sort by this column (again: the other way round)")).clicked() {
                            sort = Some(c);
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(row_h, rows.len(), |mut row| {
                    let i = row.index();
                    let path = &rows[i];
                    let (texts, color) = self.row_texts(path, &running);
                    // 2.3: a verdict in the theme's colour for it
                    let color = self.results.get(path).map(|r| pal.verdict(r.verdict)).unwrap_or(color);
                    let color = on_page(color, pal);
                    let bg = if self.selection.contains(path) {
                        Some(pal.selection)
                    } else if last_hover == Some(i) {
                        Some(pal.row_hover)
                    } else if i % 2 == 1 {
                        Some(stripe)
                    } else {
                        None
                    };
                    let mark = if cur_found.as_ref() == Some(path) {
                        Some(found_cur)
                    } else if found.contains(path) {
                        Some(found_fill)
                    } else {
                        None
                    };
                    for (k, t) in texts.iter().enumerate() {
                        row.col(|ui| {
                            let (r, p) = row_painter(ui, gap);
                            let (left, right) = (if k == 0 { 6 } else { 0 }, if k == last { 6 } else { 0 });
                            let radius = CornerRadius { nw: left, sw: left, ne: right, se: right };
                            for fill in [bg, mark].into_iter().flatten() {
                                p.rect_filled(r, radius, fill);
                            }
                            let text = match k {
                                0 => RichText::new(t).font(look::title(12.5)).color(color),
                                1 => RichText::new(t).font(look::text(13.0)).color(color),
                                6 => RichText::new(t).font(look::text(13.0)).color(pal.text),
                                _ => RichText::new(t).font(look::text(12.5)).color(pal.secondary),
                            };
                            ui.add(egui::Label::new(text).truncate().selectable(false));
                        });
                    }
                    let resp = row.response();
                    if resp.hovered() {
                        hovered = Some(i);
                    }
                    if resp.clicked() {
                        clicked = Some((i, resp.ctx.input(|x| x.modifiers), false));
                    }
                    if resp.double_clicked() {
                        clicked = Some((i, Modifiers::NONE, true));
                    }
                    if resp.secondary_clicked() && !self.selection.contains(path) {
                        clicked = Some((i, Modifiers::NONE, false));
                    }
                    resp.context_menu(|ui| {
                        for (label, act) in [
                            (n_!("Open file location"), "reveal"),
                            (n_!("Open file"), "open"),
                            (n_!("Copy path"), "copy"),
                            (n_!("Fix to real resolution…"), "fix"),
                            (n_!("Download synced lyrics…"), "lyrics"),
                            (n_!("Re-scan"), "rescan"),
                        ] {
                            if act == "fix" {
                                ui.separator();
                            }
                            if ui.button(i18n::tr(label)).clicked() {
                                menu_action = Some(act);
                                ui.close();
                            }
                        }
                    });
                });
            });
        });
        if hovered != self.hover_row {
            self.hover_row = hovered;
            ui.ctx().request_repaint();
        }
        if let Some(c) = sort {
            self.sort_rev = if c == self.sort_col { !self.sort_rev } else { false };
            self.sort_col = c;
            self.rows_dirty = true;
        }
        if let Some((i, m, double)) = clicked {
            let path = self.rows[i].clone();
            if let (true, Some(a)) = (m.shift, self.anchor) {
                let (lo, hi) = (a.min(i), a.max(i));
                self.selection = self.rows[lo..=hi].iter().cloned().collect();
                self.current = Some(path);
            } else if m.command {
                if !self.selection.remove(&path) {
                    self.selection.insert(path.clone());
                }
                self.current = Some(path);
                self.anchor = Some(i);
            } else {
                self.select_only(&path);
            }
            if double {
                self.primary_action();
            }
        }
        match menu_action {
            Some("reveal") => self.reveal_current(),
            Some("open") => self.open_current_file(),
            Some("copy") => {
                let ctx = ui.ctx().clone();
                self.copy_paths(&ctx);
            }
            Some("fix") => self.fix_selected(),
            Some("lyrics") => self.lyrics_selected(),
            Some("rescan") => self.rescan_selected(),
            _ => {}
        }
        if self.rows.is_empty() && !self.results.is_empty() {
            ui.add_space(10.0);
            ui.label(secondary(
                tr!("No files match the current filters. Turn on more verdicts above, or clear the search."),
                pal,
            ));
        }
    }

    /// By album / By artist: cards like the player's album cards, with the
    /// fake/suspicious ring on the cover's corner.
    fn cards(&mut self, ui: &mut Ui, pal: &Palette) {
        if self.no_cards(ui, pal) {
            return;
        }
        let width = ui.available_width() - 12.0;
        egui::ScrollArea::vertical().id_salt("cards").auto_shrink([false, false]).show(ui, |ui| self.card_grid(ui, pal, width));
    }

    /// The note shown instead of the cards when there are none; true then.
    fn no_cards(&self, ui: &mut Ui, pal: &Palette) -> bool {
        if self.groups.is_empty() {
            ui.add_space(10.0);
            ui.label(secondary(
                if self.results.is_empty() {
                    tr!("Scan some files to see their albums and artists.")
                } else {
                    tr!("No albums match the search.")
                },
                pal,
            ));
            return true;
        }
        false
    }

    /// The cards, `width` across, in rows (`cards()` scrolls them; a phone's page scrolls with
    /// everything above them).
    fn card_grid(&mut self, ui: &mut Ui, pal: &Palette, width: f32) {
        let gap = 22.0;
        let cols = (((width + gap) / (168.0 + gap)).floor() as usize).max(1);
        let size = ((width + gap) / cols as f32 - gap).clamp(110.0, 220.0);
        let card_h = size + 64.0;
        let found: HashSet<&String> = self.find_matches.iter().collect();
        let songs = self.cfg.card_label.starts_with("Songs");
        let mut open: Option<usize> = None;
        let scroll_to = self.card_current.clone();
        {
            ui.add_space(6.0);
            for (row_i, chunk) in self.groups.chunks(cols).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (j, gr) in chunk.iter().enumerate() {
                        let (rect, resp) = ui.allocate_exact_size(vec2(size, card_h), Sense::click());
                        if scroll_to.as_ref() == Some(&gr.key) {
                            ui.scroll_to_rect(rect, Some(Align::Center));
                        }
                        if resp.clicked() {
                            open = Some(row_i * cols + j);
                        }
                        if !ui.is_rect_visible(rect) {
                            continue;
                        }
                        let p = ui.painter();
                        let crect = Rect::from_min_size(rect.min, Vec2::splat(size));
                        let key = format!("{}:{}", self.view.label(), gr.key);
                        crate::player::cover(p, crect, self.cover_tex.get(&key).and_then(|t| t.as_ref()), &gr.title, 8);
                        if resp.hovered() {
                            p.rect_filled(crect, CornerRadius::same(8), Color32::from_black_alpha(40));
                        }
                        let current = self.card_current.as_ref() == Some(&gr.key);
                        if current || found.contains(&gr.key) {
                            let w = if current { 3.0 } else { 2.0 };
                            p.rect_stroke(
                                crect,
                                CornerRadius::same(8),
                                Stroke::new(w, pal.accent),
                                egui::StrokeKind::Outside,
                            );
                        }
                        ring(p, crect.right_bottom() - Vec2::splat(30.0), gr, songs, pal);
                        let (line, line_color) = card_line(gr, pal);
                        let mut y = crect.bottom() + 6.0;
                        let subtitle = if self.view == View::Artist {
                            count(gr.albums, n_!("1 album"), n_!("{n} albums"))
                        } else {
                            tr_name(&gr.subtitle).to_string()
                        };
                        for (text, font, color) in [
                            (tr_name(&gr.title), look::title(13.0), pal.text),
                            (subtitle.as_str(), look::text(12.0), pal.secondary),
                            (line.as_str(), look::text(11.5), line_color),
                        ] {
                            let g = crate::pages::elided(ui, text, font, color, size);
                            let h = g.size().y;
                            p.galley(pos2(rect.left(), y), g, color);
                            y += h + 2.0;
                        }
                    }
                });
                ui.add_space(gap - ui.spacing().item_spacing.y);
            }
        }
        if let Some(i) = open {
            let gr = self.groups[i].clone();
            self.open_group(&gr);
        }
    }

    /// The dashboard: a rounded panel with the selected file's verdict badge,
    /// name, reason, facts, actions and details, and its graphs and lyrics.
    fn dashboard(&mut self, ui: &mut Ui, pal: &Palette) {
        let cur = self.current.clone();
        let r = cur.as_ref().and_then(|p| self.results.get(p)).cloned();
        Frame::new().fill(pal.lcd).corner_radius(12).inner_margin(Margin::same(DASHBOARD_PAD)).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            egui::Panel::left("qc-info")
                .resizable(true)
                .default_size(545.0)
                .min_size(280.0)
                .frame(Frame::new().inner_margin(Margin { left: 0, right: 14, top: 0, bottom: 0 }))
                .show_separator_line(false)
                .show(ui, |ui| self.dashboard_info(ui, pal, r.as_ref(), cur.as_deref()));
            egui::CentralPanel::default()
                .frame(Frame::NONE)
                .show(ui, |ui| self.dashboard_plots(ui, pal, r.as_ref(), cur.as_deref()));
        });
    }

    fn dashboard_info(&mut self, ui: &mut Ui, pal: &Palette, r: Option<&FileResult>, cur: Option<&str>) {
        let top = ui.max_rect().top();
        ui.horizontal(|ui| {
            let (text, color) = match (r, cur) {
                (Some(r), _) => (verdict_label(r.verdict).to_string(), pal.verdict(r.verdict)),
                (None, Some(_)) => (i18n::tr(PENDING_LABEL).to_string(), hex(PENDING_COLOR)),
                _ => (String::new(), pal.secondary),
            };
            if !text.is_empty() {
                badge(ui, &text, color);
            }
            let name = cur.map(file_name).unwrap_or_else(|| tr!("Select a file in the list").into());
            let font = if cur.is_some() { look::title(14.0) } else { look::text(14.0) };
            let color = if cur.is_some() { pal.text } else { pal.secondary };
            ui.add(egui::Label::new(RichText::new(name).font(font).color(color)).truncate());
        });
        ui.add_space(8.0);
        // the core's summary (or first reason) in the language in use
        let why = match (r, cur) {
            (Some(r), _) => {
                if r.summary.is_empty() {
                    tr_text(&r.reasons.first().cloned().unwrap_or_default())
                } else {
                    tr_text(&r.summary)
                }
            }
            (None, Some(_)) => {
                if self.scanning {
                    tr!("Waiting in the scan queue…").into()
                } else {
                    tr!("This file will be analysed when you press Scan.").into()
                }
            }
            _ => String::new(),
        };
        if !why.is_empty() {
            ui.add(egui::Label::new(RichText::new(why).font(look::text(14.0)).color(pal.text)).wrap());
            ui.add_space(8.0);
        }
        // 2.6 (1ao): three facts a row where they fit, so the Details keep more of the room
        let facts = self.facts(r);
        let per_row = facts_per_row(ui, &facts);
        egui::Grid::new(("facts", per_row)).num_columns(per_row * 2).spacing([FACT_GAP, 3.0]).show(ui, |ui| {
            for (i, (k, v)) in facts.iter().enumerate() {
                ui.label(RichText::new(i18n::tr(k)).font(look::text(12.5)).color(pal.secondary));
                ui.label(RichText::new(v).font(look::text(12.5)).color(pal.text));
                if i % per_row == per_row - 1 {
                    ui.end_row();
                }
            }
        });
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            let has = cur.is_some();
            if panel_button(ui, tr!("Open Folder"), has).clicked() {
                self.reveal_current();
            }
            if panel_button(ui, tr!("Open File"), has).clicked() {
                self.open_current_file();
            }
            if panel_button(ui, tr!("Copy Path"), has).clicked() {
                let ctx = ui.ctx().clone();
                self.copy_paths(&ctx);
            }
            let fixable = self
                .selection
                .iter()
                .any(|p| self.results.get(p).is_some_and(|r| FIXABLE_VERDICTS.contains(&r.verdict)));
            if panel_button(ui, tr!("Fix to real resolution…"), fixable && !self.scanning).clicked() {
                self.fix_selected();
            }
            if panel_button(ui, tr!("Get lyrics…"), has).clicked() {
                self.lyrics_selected();
            }
        });
        ui.add_space(10.0);
        ui.label(heading_text(tr!("Details"), pal));
        ui.add_space(2.0);
        // 2.6 (1ao): the details scroll on their own under the buttons, which stay put. They
        // always have room for a few lines (the dashboard grows to give it; it was 8 px high at
        // 1024 x 768), and a solid scroll bar shows whenever the text is longer than its room
        // (egui's floating one stayed invisible until the pointer was over the text).
        let font = look::text(13.0);
        let room = ui.ctx().fonts_mut(|f| f.row_height(&font)) * DETAILS_MIN_LINES;
        let need = (ui.cursor().top() - top + room + 2.0 * DASHBOARD_PAD as f32).ceil();
        if self.dashboard_need != Some(need) {
            self.dashboard_need = Some(need);
            ui.ctx().request_repaint(); // (the panel takes it in the next frame)
        }
        ui.scope(|ui| {
            ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
            let area = egui::ScrollArea::vertical().id_salt("details").auto_shrink([false, false]).min_scrolled_height(room);
            let out = area.show(ui, |ui| {
                let text = self.details(r, cur);
                ui.add(egui::Label::new(RichText::new(text).font(font.clone()).color(pal.text)).wrap());
            });
            self.details_rect = Some(out.inner_rect);
        });
    }

    fn dashboard_plots(&mut self, ui: &mut Ui, pal: &Palette, r: Option<&FileResult>, cur: Option<&str>) {
        let tabs = [PlotTab::Spectrogram, PlotTab::Spectrum, PlotTab::Lyrics];
        let now = tabs.iter().position(|t| *t == self.tab).unwrap_or(0);
        if let Some(i) = segmented(ui, "qc-plots", &[tr!("Spectrogram"), tr!("Average spectrum"), tr!("Lyrics")], now, true) {
            self.tab = tabs[i];
        }
        ui.add_space(10.0);
        if self.tab == PlotTab::Lyrics {
            // shown for every selected song, scanned or not
            let cur = cur.map(str::to_string);
            let stale = self.lyrics_shown.as_ref().is_none_or(|(p, _)| *p != cur) || self.lyrics_look != Some(pal.text);
            // 2.6 (1ai): another song's lyrics start at the top
            let new_song = self.lyrics_shown.as_ref().is_none_or(|(p, _)| *p != cur);
            if stale {
                self.lyrics_shown = Some((cur.clone(), lyrics_job(cur.as_deref(), pal)));
                self.lyrics_look = Some(pal.text);
            }
            let job = self.lyrics_shown.as_ref().map(|(_, j)| j.clone()).unwrap_or_default();
            Frame::new().fill(pal.bg).corner_radius(8).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                let mut area = egui::ScrollArea::vertical().id_salt("lyrics").auto_shrink([false, false]);
                if new_song {
                    area = area.vertical_scroll_offset(0.0);
                }
                area.show(ui, |ui| {
                    ui.add(egui::Label::new(job).wrap());
                });
            });
            return;
        }
        let plot = self.plot_for(r);
        let state = match (r, &plot) {
            (None, _) if cur.is_some() => State::Pending,
            (None, _) => State::Nothing,
            (Some(_), Some(p)) => State::Shown(p),
            (Some(r), None) if r.verdict != Verdict::Error && self.graphs.busy.as_deref() == Some(&r.path) => {
                State::Waiting
            }
            _ => State::Missing,
        };
        if self.tab == PlotTab::Spectrum {
            plots::spectrum(ui, r, state, pal);
        } else {
            plots::spectrogram(ui, r, state, &mut self.spectro, self.cfg.spectrogram_range_db, &self.cfg.colormap);
        }
    }

    /// The selected file's graphs: from the cache, the saved results, or drawn now.
    fn plot_for(&mut self, r: Option<&FileResult>) -> Option<realhires::analysis::Plot> {
        let r = r?;
        if let Some((p, plot)) = &self.shown_plot {
            if *p == r.path && (plot.is_some() || self.graphs.busy.as_deref() != Some(&r.path)) {
                return plot.clone();
            }
        }
        let mut plot = self.cache.get(&r.path);
        if plot.is_none() && r.saved.is_some() {
            if let Some(st) = &self.store {
                plot = st.get_plot(&r.path, &settings_key(&self.cfg));
                if let Some(p) = &plot {
                    self.cache.put(&r.path, p);
                }
            }
        }
        if plot.is_none()
            && r.verdict != Verdict::Error
            && !self.graph_failed.contains(&r.path)
            && std::path::Path::new(&r.path).exists()
            && self.graphs.busy.as_deref() != Some(&r.path)
            && !self.scanning
        {
            let partial = r.duration.is_some_and(|d| r.analysed_seconds < d - 1.0);
            self.graphs.request(&r.path, if partial { Some(r.analysed_seconds) } else { None });
        }
        self.shown_plot = Some((r.path.clone(), plot.clone()));
        plot
    }

    /// The facts grid: (English name, shown with `i18n::tr()`; value).
    fn facts(&self, r: Option<&FileResult>) -> Vec<(&'static str, String)> {
        let dash = "–".to_string();
        let Some(r) = r else {
            return [
                n_!("Claimed"),
                n_!("Real (estimated)"),
                n_!("Bandwidth"),
                n_!("Bits used"),
                n_!("Format"),
                n_!("Duration"),
                n_!("After fix"),
            ]
            .iter()
            .map(|k| (*k, dash.clone()))
            .collect();
        };
        let mut bits = r.effective_bits;
        if r.is_float && bits.is_some_and(|b| b > 24) {
            bits = Some(24);
        }
        vec![
            ("Claimed", r.claimed()),
            ("Real (estimated)", tr_text(&r.estimated())),
            (
                "Bandwidth",
                r.bandwidth_hz
                    .filter(|b| *b != 0.0)
                    .map(|b| format!("{} kHz", f(b / 1000.0, 1)))
                    .unwrap_or(dash.clone()),
            ),
            (
                "Bits used",
                match (bits.filter(|b| *b != 0), r.claimed_bits.filter(|b| *b != 0)) {
                    (Some(b), Some(c)) => tr!("{bits} of {claimed}", bits = b, claimed = c),
                    (Some(b), None) => b.to_string(),
                    _ => dash.clone(),
                },
            ),
            (
                "Format",
                if r.codec.is_empty() {
                    dash.clone()
                } else {
                    tr!("{codec}, {channels} ch", codec = &r.codec, channels = r.channels)
                },
            ),
            ("Duration", if r.duration.is_some_and(|d| d != 0.0) { fmt_duration(r.duration) } else { "?".into() }),
            ("After fix", Some(tr_text(&fix_outlook(r, &self.cfg))).filter(|s| !s.is_empty()).unwrap_or(dash.clone())),
        ]
    }

    fn details(&self, r: Option<&FileResult>, path: Option<&str>) -> String {
        let Some(r) = r else {
            return path.map(|p| format!("{p}\n")).unwrap_or_default();
        };
        // the core's reasons and notes in the language in use
        let mut parts: Vec<String> =
            r.reasons.iter().chain(&r.notes).map(|x| format!("• {}\n", tr_text(x))).collect();
        // what Fix does with it, and whether it stays fake afterwards
        if let Some(advice) = fix_advice(r, &self.cfg) {
            parts.push(format!("• {}\n", tr_text(&advice)));
        }
        if r.saved.is_some() {
            parts.insert(0, format!("• {}\n", tr_text(&saved_note(r))));
        }
        if !r.cliffs_db.is_empty() {
            let items: Vec<String> = r
                .cliffs_db
                .iter()
                .filter(|(_, v)| !v.is_nan())
                .map(|(k, v)| {
                    format!(
                        "{} kHz {}/{} dB",
                        g(*k as f64 / 2000.0),
                        f(*v, 0),
                        f(imap_get(&r.deep_cliffs_db, *k).unwrap_or(f64::NAN), 0)
                    )
                })
                .collect();
            parts.push(format!(
                "• {}\n",
                tr!("Drop at source Nyquists (narrow/deep): {values}", values = items.join(", "))
            ));
        }
        if let Some(c) = r.converter_floor_db.filter(|c| !c.is_nan()) {
            parts.push(format!(
                "• {}\n",
                tr!("26-40 kHz band: {db} dB relative to the rounding noise", db = fs(c, 0))
            ));
        }
        if let Some(s) = r.grid_step.filter(|s| *s != 0.0) {
            parts.push(format!(
                "• {}\n",
                tr!(
                    "Value grid: step {step} (24-bit LSBs), {bits}-bit master, gain {gain} dB",
                    step = f(s, 1),
                    bits = r.grid_bits.map(|b| b.to_string()).unwrap_or_default(),
                    gain = fs(r.grid_gain_db.unwrap_or(0.0), 1)
                )
            ));
        }
        parts.push(format!("\n{}\n", r.path));
        parts.concat()
    }

    pub fn export(&mut self, json: bool, all: bool) {
        let rows: Vec<FileResult> = if all {
            let mut v: Vec<FileResult> = self.results.values().cloned().collect();
            v.sort_by(|a, b| a.path.cmp(&b.path));
            v
        } else {
            self.rows.iter().filter_map(|p| self.results.get(p).cloned()).collect()
        };
        if rows.is_empty() {
            self.info = Some((tr!("Export").into(), tr!("No scanned files are listed.").into()));
            return;
        }
        let (name, ext) = if json { ("realhires-report.json", "json") } else { ("realhires-report.csv", "csv") };
        let Some(path) = crate::filepick::FileDialog::new().set_file_name(name).add_filter(ext.to_uppercase(), &[ext]).save_file()
        else {
            return;
        };
        let p = path.to_string_lossy().into_owned();
        let res = if json { realhires::report::write_json(&rows, &p) } else { realhires::report::write_csv(&rows, &p) };
        match res {
            Ok(()) => self.status = tr!("Exported {n} files to {path}", n = rows.len(), path = &p),
            Err(e) => {
                self.info = Some((
                    tr!("Export").into(),
                    tr!("Could not write {path}: {error}", path = &p, error = tr_text(&e.to_string())),
                ))
            }
        }
    }
}

/// A table cell's rectangle widened over half the gap to its neighbours, and a
/// painter that may draw there (a cell clips to itself), so row highlights run
/// across the whole row.
fn row_painter(ui: &Ui, gap: f32) -> (Rect, egui::Painter) {
    let r = ui.max_rect().expand2(vec2(gap / 2.0, 0.0));
    let clip = Rect::from_x_y_ranges(r.x_range(), ui.clip_rect().y_range());
    (r, egui::Painter::new(ui.ctx().clone(), ui.layer_id(), clip))
}

/// The third line of a card: how many of its songs are fake or suspicious.
fn card_line(gr: &Group, pal: &Palette) -> (String, Color32) {
    if gr.problems() > 0 {
        let mut parts = vec![];
        if gr.fake > 0 {
            parts.push(tr!("{n} fake", n = gr.fake));
        }
        if gr.suspicious > 0 {
            parts.push(tr!("{n} suspicious", n = gr.suspicious));
        }
        let parts = parts.join(" + ");
        let line = if gr.total == 1 {
            tr!("{parts} of 1 song", parts = parts)
        } else {
            tr!("{parts} of {total} songs", parts = parts, total = gr.total)
        };
        (line, on_page(hex(if gr.fake > 0 { RING_FAKE } else { RING_SUS }), pal))
    } else {
        let line = if gr.total == 1 {
            tr!("All 1 song fine").to_string()
        } else {
            tr!("All {n} songs fine", n = gr.total)
        };
        (line, on_page(hex(RING_OK), pal))
    }
}

/// The ring badge on a card's cover: fake red, suspicious orange, fine green.
fn ring(p: &egui::Painter, center: Pos2, gr: &Group, songs: bool, pal: &Palette) {
    let (outer, inner) = (24.0f32, 16.5f32);
    p.circle_filled(center, outer + 3.0, pal.bg);
    let total = gr.total.max(1) as f32;
    let mut start = 0.0f32;
    for (count, color) in [(gr.fake, RING_FAKE), (gr.suspicious, RING_SUS), (gr.total - gr.problems(), RING_OK)] {
        if count == 0 {
            continue;
        }
        let ext = count as f32 / total * std::f32::consts::TAU;
        arc(p, center, (outer + inner) / 2.0, start, start + ext, outer - inner, hex(color));
        start += ext;
    }
    let label = if songs { format!("{}/{}", gr.problems(), gr.total) } else { format!("{}%", f(gr.problem_pct(), 0)) };
    let color = if gr.fake > 0 {
        RING_FAKE
    } else if gr.suspicious > 0 {
        RING_SUS
    } else {
        RING_OK
    };
    p.text(center, Align2::CENTER_CENTER, label, look::title(10.5), on_page(hex(color), pal));
}

/// A thick arc, clockwise from 12 o'clock (angles in radians).
pub fn arc(p: &egui::Painter, c: Pos2, radius: f32, a0: f32, a1: f32, width: f32, color: Color32) {
    let n = (((a1 - a0) / std::f32::consts::TAU * 96.0).ceil() as usize).max(2);
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / n as f32;
            Pos2::new(c.x + radius * a.sin(), c.y - radius * a.cos())
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(width, color)));
}

#[cfg(test)]
mod tests {
    //! Drives the whole app headlessly (egui needs no window to run a frame):
    //! listing, scanning, the summary pop-up, saved results on the next start,
    //! the album view and a real fix.
    use super::*;
    use std::process::Command;
    use std::time::{Duration, Instant};

    fn ffmpeg(args: &[&str]) {
        let st = Command::new(realhires::probe::tool("ffmpeg"))
            .args(["-v", "error", "-y"])
            .args(args)
            .status()
            .expect("ffmpeg");
        assert!(st.success(), "{args:?}");
    }

    fn frame(ctx: &egui::Context, app: &mut App) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 880.0))),
            ..Default::default()
        };
        ctx.run_ui(input, |ui| app.ui(ui)).drop_without_applying_deltas();
    }

    fn run_until(ctx: &egui::Context, app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
        let t0 = Instant::now();
        while !done(app) {
            assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}: {}", app.status);
            frame(ctx, app);
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn verdict(app: &App, name: &str) -> Verdict {
        app.results.values().find(|r| r.path.ends_with(name)).unwrap_or_else(|| panic!("no result for {name}")).verdict
    }

    #[test]
    fn scan_summary_saved_results_albums_and_fix() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-gui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Artist").join("Album");
        std::fs::create_dir_all(&music).unwrap();
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let p = |n: &str| music.join(n).to_string_lossy().into_owned();
        let noise = |rate: u32| format!("anoisesrc=r={rate}:a=0.2:c=pink:d=4:seed=7");
        ffmpeg(&["-f", "lavfi", "-i", &noise(96000), "-c:a", "pcm_s24le", "-ac", "2", &p("01 real.wav")]);
        ffmpeg(&["-f", "lavfi", "-i", &noise(44100), "-c:a", "pcm_s16le", "-ac", "2", &p("02 cd.wav")]);
        ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            &noise(44100),
            "-ar",
            "96000",
            "-c:a",
            "pcm_s24le",
            "-ac",
            "2",
            &p("03 fake.wav"),
        ]);

        let ctx = egui::Context::default();
        let dir = music.to_string_lossy().into_owned();
        let mut app = App::new(&ctx, Settings::default(), vec![dir.clone()]);
        run_until(&ctx, &mut app, "the scan", |a| a.results.len() == 3 && !a.scanning);
        assert_eq!(verdict(&app, "01 real.wav"), Verdict::Real);
        assert_eq!(verdict(&app, "02 cd.wav"), Verdict::NotHires);
        assert_eq!(verdict(&app, "03 fake.wav"), Verdict::Fake);
        assert!(app.status.starts_with("Finished: 3 files"), "{}", app.status);
        // the problem filter is the default, so only the fake file is listed
        assert_eq!(app.rows.len(), 1);
        run_until(&ctx, &mut app, "the summary pop-up", |a| a.summary.is_some());
        // the selected file's graphs come from the scan
        app.select_only(&app.rows[0].clone());
        frame(&ctx, &mut app);
        assert!(app.shown_plot.as_ref().is_some_and(|(_, p)| p.as_ref().is_some_and(|p| p.spectrogram.is_some())));

        // Album view: one album, one card.
        app.summary = None;
        app.switch_view(View::Album);
        frame(&ctx, &mut app);
        assert_eq!(app.groups.len(), 1);
        assert_eq!(app.groups[0].title, "Album");
        assert_eq!((app.groups[0].fake, app.groups[0].total), (1, 3));
        let g = app.groups[0].clone();
        app.open_group(&g);
        assert_eq!(app.view, View::Files);
        assert_eq!(app.rows.len(), 3); // every verdict of the album, in track order
        assert!(app.rows[0].ends_with("01 real.wav"));
        app.close_group(true);
        assert_eq!(app.view, View::Album);
        app.switch_view(View::Files);

        // A second start lists the folder and shows the saved results without a scan.
        let ctx2 = egui::Context::default();
        let mut again = App::new(&ctx2, Settings::default(), vec![]);
        again.add_source(&dir);
        run_until(&ctx2, &mut again, "the saved results", |a| {
            a.results.len() == 3 && a.lookup_busy == 0 && a.listing.is_empty()
        });
        assert!(again.results.values().all(|r| r.saved.is_some()));
        assert!(again.status.contains("3 of 3 files were checked before"), "{}", again.status);
        assert!(!again.scanning);

        // The list, the facts and the details say what Fix does with the fake file.
        let fake_path = app.results.values().find(|r| r.verdict == Verdict::Fake).unwrap().path.clone();
        let (texts, _) = app.row_texts(&fake_path, &HashSet::new());
        assert_eq!(texts[5], "Fixable to 16/44.1");
        let facts = app.facts(app.results.get(&fake_path));
        assert!(facts.contains(&("After fix", "Fixable to 16/44.1".to_string())), "{facts:?}");
        let details = app.details(app.results.get(&fake_path), Some(&fake_path));
        assert!(
            details.contains("• Fix to real resolution converts it to 16/44.1, the resolution it really has"),
            "{details}"
        );

        // Fix the fake file in place, with the Fix window closed (hidden) while it works:
        // the list is still updated and the pop-up still appears.
        let fake: Vec<FileResult> = app.results.values().filter(|r| r.verdict == Verdict::Fake).cloned().collect();
        app.open_fix(fake, false);
        let mut w = app.fix_win.take().unwrap();
        w.start(&mut app);
        w.hidden = true;
        app.fix_win = Some(w);
        run_until(&ctx, &mut app, "the fix", |a| a.status.starts_with("Fix: "));
        // (the pop-up names the first failure: once on the Windows runner the fix failed)
        assert_eq!(app.status, "Fix: 1 fixed.", "{:?}", app.fix_done.as_ref().map(|d| (&d.headline, &d.lines)));
        assert!(music.join("Real-Hi-Res backups").join("03 fake.wav").exists());
        let fixed = app.results.values().find(|r| r.path.ends_with("03 fake.wav")).unwrap();
        assert_eq!((fixed.verdict, fixed.claimed()), (Verdict::NotHires, "16/44.1".to_string()));
        assert!(app.fix_win.is_none());
        let done = app.fix_done.as_ref().expect("the pop-up after fixing");
        assert_eq!(done.headline, "Fixed 1 file to their real resolution");
        assert!(done.lines.iter().any(|l| l.starts_with("They now take ")), "{:?}", done.lines);
        assert!(done.lines.iter().any(|l| l == "Re-check of the fixed files: 1 CD quality."), "{:?}", done.lines);
        frame(&ctx, &mut app);
        assert!(app.fix_done.is_some());

        // Synced lyrics from a fake LRCLIB on this computer, then the Lyrics tab shows them.
        let server = fake_lrclib();
        std::env::set_var(realhires::lyrics::INTERVAL_ENV, "0");
        let song_dir = tmp.join("Lyrics");
        std::fs::create_dir_all(&song_dir).unwrap();
        let song = song_dir.join("Song.flac").to_string_lossy().into_owned();
        ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=4",
            "-metadata",
            "title=Song",
            "-metadata",
            "artist=Band",
            "-c:a",
            "flac",
            &song,
        ]);
        app.cfg.lyrics_server = server;
        app.fix_done = None;
        app.download_lyrics(vec![song.clone()]);
        let w = app.lyrics_win.as_ref().unwrap();
        assert_eq!(w.head, "Download synced lyrics for 1 song");
        assert!(w.note.starts_with("LRCLIB asks programs to send one request at a time, so this takes"), "{}", w.note);
        let mut w = app.lyrics_win.take().unwrap();
        w.start(&mut app);
        app.lyrics_win = Some(w);
        run_until(&ctx, &mut app, "the lyrics", |a| a.lyrics_win.as_ref().is_some_and(|w| !w.running));
        let w = app.lyrics_win.as_ref().unwrap();
        assert_eq!(w.status, "1 with synced lyrics.");
        assert_eq!(w.head, "Lyrics saved for 1 of 1 song");
        let lrc = song_dir.join("Song.lrc");
        assert_eq!(std::fs::read_to_string(&lrc).unwrap(), "[00:01.00] la la\n[00:02.50] second line\n");
        // a second window skips the song, which now has an .lrc
        app.lyrics_win = None;
        app.download_lyrics(vec![song.clone()]);
        assert_eq!(app.lyrics_win.as_ref().unwrap().head, "Nothing to look up");
        app.lyrics_win = None;
        app.current = Some(song.clone());
        app.tab = PlotTab::Lyrics;
        frame(&ctx, &mut app);
        let text = app.lyrics_shown.as_ref().map(|(_, j)| j.text.clone()).unwrap_or_default();
        assert!(text.starts_with("Synced lyrics · Song.lrc") && text.contains("[00:01.00]  la la"), "{text}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 2.1: no menu bar. The More menu holds the old menus' items in the
    /// spec's order, each of them does something, and Ctrl/Cmd+Q still quits.
    #[test]
    fn more_menu_holds_the_old_menus_and_ctrl_q_quits() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("rhr-gui-more-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        let labels: Vec<Vec<&str>> = MORE_MENU.iter().map(|g| g.iter().map(|(l, _)| *l).collect()).collect();
        assert_eq!(
            labels,
            vec![
                vec!["Export listed files as CSV…", "Export listed files as JSON…"],
                vec!["Fix selected files to real resolution…", "Fix all fake files to real resolution…"],
                vec!["Download synced lyrics for selected songs…", "Download synced lyrics for all songs…"],
                vec!["Re-scan selected files", "Re-scan files checked by older rules"],
                vec!["Select all listed files", "Copy path", "Open file location", "Open file", "Find…"],
                vec!["Scan summary…", "Show problem files only", "Show all files"],
                vec!["Delete all saved results…"],
            ]
        );
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, Settings::default(), vec![]);
        frame(&ctx, &mut app);
        // with nothing listed, no entry opens a file dialog: each one answers on the page
        for (_, action) in MORE_MENU.iter().flat_map(|g| g.iter()) {
            assert!(app.more_action(action, &ctx), "{action} is not handled");
            match *action {
                "csv" | "json" => assert_eq!(app.info.take().unwrap().1, "No scanned files are listed."),
                "summary" => assert_eq!(app.info.take().unwrap().1, "Nothing scanned yet."),
                "problems" => assert_eq!(app.show, VERDICT_ORDER.map(|v| PROBLEM_VERDICTS.contains(&v))),
                "all" => assert_eq!(app.show, [true; 7]),
                "find" => assert!(app.find_open),
                "forget" => assert!(app.confirm.take().is_some_and(|c| c.title == "Delete all saved results")),
                _ => {
                    app.info = None;
                }
            }
            frame(&ctx, &mut app);
        }
        assert!(!app.more_action("quit", &ctx));
        // Ctrl/Cmd+Q, which was the File menu's Quit, works without the menu
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 880.0))),
            events: vec![egui::Event::Key {
                key: Key::Q,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            }],
            ..Default::default()
        };
        ctx.run_ui(input, |ui| app.ui(ui)).drop_without_applying_deltas();
        assert!(app.quit);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// The texts of a frame, joined by newlines (what the window shows).  Two
    /// frames are run first, since egui lays a new window or grid out unseen.
    fn frame_texts(ctx: &egui::Context, app: &mut App) -> String {
        frame(ctx, app);
        frame(ctx, app);
        fn collect(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                _ => {}
            }
        }
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 880.0))),
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| app.ui(ui));
        let mut texts = vec![];
        for c in &out.shapes {
            collect(&c.shape, &mut texts);
        }
        out.drop_without_applying_deltas();
        texts.join("\n")
    }

    /// The Japanese of an English text, which must have one.
    fn ja(text: &str) -> String {
        let t = realhires::i18n::japanese().strings.get(text).cloned().unwrap_or_else(|| panic!("no Japanese for {text:?}"));
        assert_ne!(t, text);
        t
    }

    /// The Quality check page and its windows in Japanese (2.1): the list, the
    /// dashboard, the status line, the summary, every Settings tab, the Fix
    /// window and the pop-up after it, a confirmation, the lyrics window and
    /// the Lyrics tab.
    #[test]
    fn quality_check_page_in_japanese() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("日本語");
        let tmp = std::env::temp_dir().join(format!("rhr-gui-ja-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Artist").join("Album");
        std::fs::create_dir_all(&music).unwrap();
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        let p = |n: &str| music.join(n).to_string_lossy().into_owned();
        let noise = |rate: u32| format!("anoisesrc=r={rate}:a=0.2:c=pink:d=4:seed=7");
        ffmpeg(&["-f", "lavfi", "-i", &noise(44100), "-c:a", "pcm_s16le", "-ac", "2", &p("01 cd.wav")]);
        ffmpeg(&["-f", "lavfi", "-i", &noise(44100), "-ar", "96000", "-c:a", "pcm_s24le", "-ac", "2", &p("02 fake.wav")]);

        let ctx = egui::Context::default();
        let dir = music.to_string_lossy().into_owned();
        let mut app = App::new(&ctx, Settings::default(), vec![dir.clone()]);
        assert_eq!(app.status, ja("Looking for audio files in {path} …").replace("{path}", &dir));
        run_until(&ctx, &mut app, "the scan", |a| a.results.len() == 2 && !a.scanning);
        // the status line, the list and the dashboard
        assert!(app.status.starts_with(&ja("Finished")), "{}", app.status);
        assert!(!app.status.contains("fake"), "{}", app.status);
        let fake = app.results.values().find(|r| r.verdict == Verdict::Fake).unwrap().clone();
        let (texts, _) = app.row_texts(&fake.path, &HashSet::new());
        assert_eq!(texts[0], ja("Fake hi-res"));
        app.select_only(&fake.path);
        let page = frame_texts(&ctx, &mut app);
        // the page has no menu bar (2.2): the toolbar, the view switch, the chips, the list and the dashboard
        for t in ["Quality Check", "Add Folder…", "Add Files…", "Clear", "Scan", "Settings…", "Sources to scan",
            "Files", "By album", "By artist", "Search", "Verdict", "Why", "After fix", "Details", "Spectrogram",
            "Average spectrum", "Lyrics", "Open Folder", "Get lyrics…", "Fake hi-res", "CD quality"]
        {
            assert!(page.contains(&ja(t)), "{t:?} is not shown in Japanese:\n{page}");
        }
        let facts = app.facts(Some(&fake));
        assert!(page.contains(i18n::tr(facts[0].0)), "{page}");
        // the More menu's entries have Japanese names too
        for (label, _) in MORE_MENU.iter().flat_map(|g| g.iter()) {
            ja(label);
        }

        // the summary pop-up
        run_until(&ctx, &mut app, "the summary pop-up", |a| a.summary.is_some());
        let summary = frame_texts(&ctx, &mut app);
        for t in ["Scan summary", "fake or suspicious", "Show this summary after every scan", "Show problem files"] {
            assert!(summary.contains(&ja(t)), "{t:?} is not shown in Japanese:\n{summary}");
        }
        let head = ja("Scanned {n} files in {seconds} s").replace("{n}", "2");
        assert!(summary.contains(head.split("{seconds}").next().unwrap()), "{summary}");
        app.summary = None;

        // every tab of the Settings window: the group names, the first setting and the buttons
        for (i, group) in settings::GROUPS.iter().enumerate() {
            let mut w = SettingsWindow::new(&app.cfg);
            w.tab = i;
            app.settings_win = Some(w);
            let shown = frame_texts(&ctx, &mut app);
            for g in settings::GROUPS {
                assert!(shown.contains(i18n::tr(g)), "the tab {g:?} is not shown:\n{shown}");
            }
            let first = Settings::field_info().into_iter().find(|f| f.group == *group).unwrap();
            assert!(shown.contains(i18n::tr(first.label)), "{:?} is not shown on {group}:\n{shown}", first.label);
            for t in ["Settings", "Restore defaults", "Cancel", "Save"] {
                assert!(shown.contains(&ja(t)), "{t:?} is not shown in Japanese on {group}:\n{shown}");
            }
        }
        app.settings_win = None;

        // the album view
        app.switch_view(View::Album);
        let cards = frame_texts(&ctx, &mut app);
        assert!(cards.contains(&ja("Rings show")) && cards.contains(&ja("By album")), "{cards}");
        assert!(cards.contains(&tr!("{parts} of {total} songs", parts = tr!("{n} fake", n = 1), total = 2)), "{cards}");
        app.switch_view(View::Files);

        // the Fix window, then the pop-up after fixing
        app.open_fix(vec![fake.clone()], false);
        let fix = frame_texts(&ctx, &mut app);
        for t in ["Fix to real resolution", "Fix 1 file: real resolution", "Claimed → real", "Fix files", "Close"] {
            assert!(fix.contains(&ja(t)), "{t:?} is not shown in Japanese:\n{fix}");
        }
        app.fix_win = None;
        app.fix_done = Some(FixDoneWindow::new(&[], 0));
        let done = frame_texts(&ctx, &mut app);
        assert!(done.contains(&ja("Fixing finished")) && done.contains(&ja("Show in folder")), "{done}");
        app.fix_done = None;

        // a confirmation
        app.forget_saved_ask();
        let ask = frame_texts(&ctx, &mut app);
        for t in ["Delete all saved results", "Yes", "No"] {
            assert!(ask.contains(&ja(t)), "{t:?} is not shown in Japanese:\n{ask}");
        }
        app.confirm = None;

        // the lyrics window and the Lyrics tab of a song without lyrics
        app.download_lyrics(vec![fake.path.clone()]);
        assert_eq!(app.lyrics_win.as_ref().unwrap().head, ja("Download synced lyrics for 1 song"));
        let lyrics = frame_texts(&ctx, &mut app);
        for t in ["Download synced lyrics", "Artist – title", "Download lyrics", "Options", "Songs that already have lyrics:"] {
            assert!(lyrics.contains(&ja(t)), "{t:?} is not shown in Japanese:\n{lyrics}");
        }
        app.lyrics_win = None;
        app.tab = PlotTab::Lyrics;
        let tab = frame_texts(&ctx, &mut app);
        assert!(tab.contains(&ja("No lyrics next to this song yet.")), "{tab}");
        app.tab = PlotTab::Spectrogram;
        let graphs = frame_texts(&ctx, &mut app);
        assert!(
            graphs.contains(&ja("Spectrogram (time →, frequency ↑)")) || graphs.contains(&ja("Drawing the spectrogram…")),
            "{graphs}"
        );

        // English again on this thread
        realhires::i18n::set_thread_language("");
        assert_eq!(tr!("Scan summary"), "Scan summary");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// The Quality Check page as wide as it is beside the player's sidebar on a 1024 x 768
    /// screen (2.6, 1p): the Refresh button must fit next to Scan there.
    const NARROW: Vec2 = Vec2::new(804.0, 768.0);

    /// One frame of the narrow page with these events: every text drawn and where.
    fn run_narrow(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
        fn walk(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::epaint::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, NARROW)), events, ..Default::default() };
        let out = ctx.run_ui(input, |ui| app.ui(ui));
        let mut texts = vec![];
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        out.drop_without_applying_deltas();
        texts
    }

    fn narrow_until(ctx: &egui::Context, app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
        let t0 = Instant::now();
        while !done(app) {
            assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}: {}", app.status);
            run_narrow(ctx, app, vec![]);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A click on the narrow page: the press and the release in separate frames.
    fn click_narrow(ctx: &egui::Context, app: &mut App, at: Pos2) {
        run_narrow(ctx, app, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let e = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            run_narrow(ctx, app, vec![e]);
        }
        run_narrow(ctx, app, vec![egui::Event::PointerMoved(pos2(NARROW.x - 5.0, NARROW.y - 5.0))]);
    }

    fn key_narrow(ctx: &egui::Context, app: &mut App, key: Key, modifiers: Modifiers) {
        let e = egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        run_narrow(ctx, app, vec![e]);
    }

    /// The texts with the pointer resting on `at` for about three quarters of a second of
    /// frames (egui shows a tooltip after half a second).
    fn hover_narrow(ctx: &egui::Context, app: &mut App, at: Pos2) -> Vec<(String, Rect)> {
        for _ in 0..12 {
            run_narrow(ctx, app, vec![]);
        }
        run_narrow(ctx, app, vec![egui::Event::PointerMoved(at)]);
        for _ in 0..45 {
            run_narrow(ctx, app, vec![]);
        }
        let t = run_narrow(ctx, app, vec![]);
        run_narrow(ctx, app, vec![egui::Event::PointerMoved(pos2(NARROW.x - 5.0, NARROW.y - 5.0))]);
        t
    }

    /// The Refresh button is drawn next to Scan, inside the page and clear of the Quick
    /// scan switch on the left; where it is and whether it can be pressed.
    fn refresh_button_fits(app: &App, texts: &[(String, Rect)]) -> (Rect, bool) {
        let (rect, enabled) = app.refresh_button.expect("the Refresh button");
        assert!(Rect::from_min_size(Pos2::ZERO, NARROW).contains_rect(rect), "{rect:?}");
        let quick = tr!("Quick scan (first {seconds} s)", seconds = g(app.cfg.quick_scan_seconds));
        let quick = texts.iter().find(|(t, _)| *t == quick).unwrap_or_else(|| panic!("no {quick:?}")).1;
        // beside the switch, or on a row of its own below it when the page is narrow
        assert!(
            rect.left() > quick.right() + 4.0 || rect.top() > quick.bottom(),
            "Refresh {rect:?} runs into the Quick scan switch {quick:?}"
        );
        let scan = [tr!("Scan"), tr!("Stop")].into_iter().find_map(|s| texts.iter().find(|(t, _)| *t == s)).expect("Scan").1;
        assert!(rect.right() <= scan.left() && scan.left() - rect.right() < 40.0, "next to Scan: {rect:?} {scan:?}");
        (rect, enabled)
    }

    /// 2.6 (1p): Refresh lists every source again: a file that is gone leaves, a new one
    /// comes, a renamed one keeps its result through the saved results' fingerprint, a
    /// changed one is analysed again, and only the new and changed files are scanned; the
    /// filters, the sort and the selection stay.  Greyed out while a scan runs; F5 and
    /// Ctrl/Cmd+R do the same (not while typing); the status line says what was found, also
    /// in Japanese.
    #[test]
    fn refresh_26_lists_again_keeps_results_and_scans_only_new_and_changed_files() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("");
        // the status line's words, singular and plural
        let counts = |new, removed, renamed, changed| RefreshCounts { new, removed, renamed, changed, scanned: 0 };
        assert_eq!(counts(3, 1, 0, 2).text(), "3 new files, 1 removed, 2 changed");
        assert_eq!(counts(1, 0, 2, 0).text(), "1 new file, 2 renamed");
        assert_eq!(counts(0, 0, 0, 0).text(), "Nothing changed");

        let tmp = std::env::temp_dir().join(format!("rhr-gui-refresh-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Refresh");
        std::fs::create_dir_all(&music).unwrap();
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let p = |n: &str| music.join(n).to_string_lossy().into_owned();
        let noise = |rate: u32, seed: u32| format!("anoisesrc=r={rate}:a=0.2:c=pink:d=4:seed={seed}");
        let cd = |name: &str, seed: u32| {
            ffmpeg(&["-f", "lavfi", "-i", &noise(44100, seed), "-c:a", "pcm_s16le", "-ac", "2", &p(name)])
        };
        let fake = |name: &str, seed: u32| {
            ffmpeg(&["-f", "lavfi", "-i", &noise(44100, seed), "-ar", "96000", "-c:a", "pcm_s24le", "-ac", "2", &p(name)])
        };
        cd("01 a.wav", 1);
        cd("02 b.wav", 2);
        ffmpeg(&["-f", "lavfi", "-i", &noise(96000, 3), "-c:a", "pcm_s24le", "-ac", "2", &p("03 c.wav")]);
        fake("04 d.wav", 4);

        let mut cfg = Settings::default();
        cfg.show_summary_popup = false;
        let ctx = egui::Context::default();
        let dir = music.to_string_lossy().into_owned();
        let mut app = App::new(&ctx, cfg, vec![dir.clone()]);
        narrow_until(&ctx, &mut app, "the first scan", |a| a.results.len() == 4 && !a.scanning && a.can_refresh());
        let path = |app: &App, name: &str| {
            app.all_files().into_iter().find(|f| f.ends_with(name)).unwrap_or_else(|| panic!("{name} is not listed"))
        };
        let (a, b, c, d) = (path(&app, "01 a.wav"), path(&app, "02 b.wav"), path(&app, "03 c.wav"), path(&app, "04 d.wav"));
        assert_eq!(verdict(&app, "02 b.wav"), Verdict::NotHires);
        assert_eq!(verdict(&app, "03 c.wav"), Verdict::Real);
        assert_eq!(verdict(&app, "04 d.wav"), Verdict::Fake);
        // every verdict but fake hi-res, sorted by name the other way round, three files chosen
        app.set_filters(&[Verdict::FakeLossless, Verdict::Suspect, Verdict::Real, Verdict::NotHires, Verdict::Lossy, Verdict::Error]);
        app.sort_col = Col::Name;
        app.sort_rev = true;
        run_narrow(&ctx, &mut app, vec![]);
        assert_eq!(app.rows, [c.clone(), b.clone(), a.clone()]);
        app.selection = [a.clone(), b.clone(), c.clone()].into();
        app.current = Some(c.clone());
        let texts = run_narrow(&ctx, &mut app, vec![]);
        let (button, enabled) = refresh_button_fits(&app, &texts);
        assert!(enabled);
        let tip = hover_narrow(&ctx, &mut app, button.center());
        assert!(tip.iter().any(|(t, _)| t == "Refresh: look for new, changed and removed files"), "the tooltip");

        // a removed, b renamed, c changed (now CD quality), e new (a fake hi-res file)
        std::fs::remove_file(&a).unwrap();
        let b2 = p("02 b renamed.wav");
        std::fs::rename(&b, &b2).unwrap();
        cd("03 c.wav", 5);
        fake("05 e.wav", 6);
        click_narrow(&ctx, &mut app, button.center());
        assert!(app.refresh_job.is_some() || app.last_refresh.is_some(), "Refresh was pressed: {}", app.status);
        narrow_until(&ctx, &mut app, "the scan after the Refresh", |a| a.scanning);
        let b2 = path(&app, "02 b renamed.wav");
        let e = path(&app, "05 e.wav");
        assert_eq!(app.last_refresh, Some(RefreshCounts { new: 1, removed: 1, renamed: 1, changed: 1, scanned: 2 }));
        // greyed out while the scan runs, and the keys do nothing then: F5 and Cmd+R call
        // refresh_files(), which is called here without a frame in between, since a frame
        // can see the scan of two small files end first (the macOS arm64 runner did)
        assert_eq!(app.refresh_button.map(|b| b.1), Some(false));
        assert!(!app.can_refresh());
        app.refresh_files();
        assert!(app.refresh_job.is_none());
        assert!(app.status.starts_with("1 new file, 1 removed, 1 renamed, 1 changed  ·  Scanning: "), "{}", app.status);
        // the renamed file kept its result at once; the file that is gone left the list
        assert!(app.results[&b2].saved.as_ref().is_some_and(|s| s.moved_from.as_deref() == Some(b.as_str())));
        assert!(!app.all_files().contains(&a) && !app.rows.contains(&a) && !app.results.contains_key(&a));
        narrow_until(&ctx, &mut app, "the end of that scan", |a| !a.scanning && a.results.len() == 4 && a.can_refresh());
        // only the new and the changed file were analysed
        let analysed: HashSet<String> = app.scan_order.iter().cloned().collect();
        assert_eq!(analysed, [c.clone(), e.clone()].into());
        assert_eq!(app.results[&c].verdict, Verdict::NotHires);
        assert!(app.results[&c].saved.is_none() && app.results[&e].saved.is_none());
        assert_eq!(app.results[&e].verdict, Verdict::Fake);
        assert!(app.results[&d].saved.is_none(), "the result shown for d stays (it was not looked up again)");
        // the filters (no fake hi-res), the sort and the selection stay; the renamed file stays chosen
        assert_eq!(app.rows, [c.clone(), b2.clone()]);
        assert!(!app.show[index_of(Verdict::Fake)]);
        assert_eq!((app.sort_col, app.sort_rev), (Col::Name, true));
        assert_eq!(app.selection, [b2.clone(), c.clone()].into());
        assert_eq!(app.current.as_deref(), Some(c.as_str()));
        assert!(app.status.starts_with("1 new file, 1 removed, 1 renamed, 1 changed  ·  Finished: 4 files"), "{}", app.status);
        let texts = run_narrow(&ctx, &mut app, vec![]);
        assert!(refresh_button_fits(&app, &texts).1, "enabled again");

        // F5 with nothing changed: nothing is scanned
        key_narrow(&ctx, &mut app, Key::F5, Modifiers::NONE);
        assert_eq!(app.status, "Looking for new, changed and removed files…");
        narrow_until(&ctx, &mut app, "the second Refresh", |a| a.refresh_job.is_none());
        assert_eq!(app.status, "Nothing changed");
        assert_eq!(app.last_refresh, Some(RefreshCounts::default()));
        assert!(!app.scanning && app.results.len() == 4);

        // not while typing in a text field (the find bar)
        app.open_find();
        run_narrow(&ctx, &mut app, vec![]);
        run_narrow(&ctx, &mut app, vec![]);
        assert!(ctx.egui_wants_keyboard_input(), "the find bar has the keyboard");
        app.last_refresh = None;
        key_narrow(&ctx, &mut app, Key::F5, Modifiers::NONE);
        key_narrow(&ctx, &mut app, Key::R, Modifiers::COMMAND);
        assert!(app.refresh_job.is_none() && app.last_refresh.is_none(), "{}", app.status);
        app.find_open = false;
        for _ in 0..3 {
            run_narrow(&ctx, &mut app, vec![]);
        }
        assert!(!ctx.egui_wants_keyboard_input());

        // Ctrl/Cmd+R: two files gone, nothing to scan
        std::fs::remove_file(&d).unwrap();
        std::fs::remove_file(&e).unwrap();
        key_narrow(&ctx, &mut app, Key::R, Modifiers::COMMAND);
        assert!(app.refresh_job.is_some(), "Ctrl/Cmd+R: {}", app.status);
        narrow_until(&ctx, &mut app, "the Refresh of Ctrl/Cmd+R", |a| a.refresh_job.is_none());
        assert_eq!(app.status, "2 removed");
        assert!(!app.scanning);
        assert_eq!(app.rows, [c.clone(), b2.clone()]);
        assert_eq!(app.results.len(), 2);

        // in Japanese: the tooltip, a new file, then nothing changed
        realhires::i18n::set_thread_language("日本語");
        let texts = run_narrow(&ctx, &mut app, vec![]);
        let (button, _) = refresh_button_fits(&app, &texts);
        let tip = hover_narrow(&ctx, &mut app, button.center());
        let want = ja("Refresh: look for new, changed and removed files");
        assert!(tip.iter().any(|(t, _)| *t == want), "the tooltip in Japanese: {want}");
        ja("Not while a scan, a listing or a fix runs.");
        cd("06 f.wav", 7);
        key_narrow(&ctx, &mut app, Key::F5, Modifiers::NONE);
        assert_eq!(app.status, ja("Looking for new, changed and removed files…"));
        narrow_until(&ctx, &mut app, "the Japanese Refresh", |a| a.last_refresh.is_some_and(|c| c.new == 1) && !a.scanning);
        assert!(app.status.starts_with(&ja("1 new file")), "{}", app.status);
        key_narrow(&ctx, &mut app, Key::F5, Modifiers::NONE);
        narrow_until(&ctx, &mut app, "the last Refresh", |a| a.refresh_job.is_none());
        assert_eq!(app.status, ja("Nothing changed"));
        assert_eq!(counts(2, 3, 1, 4).text(), "新しいファイル 2個、削除 3個、名前変更 1個、変更 4個");
        realhires::i18n::set_thread_language("");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// One song on a fake LRCLIB: /api/get answers with its synced lyrics.
    fn fake_lrclib() -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                let mut req = vec![];
                let mut buf = [0u8; 1024];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let line = String::from_utf8_lossy(&req).lines().next().unwrap_or("").to_string();
                let (status, body) = if line.starts_with("GET /api/get?") && line.contains("track_name=Song") {
                    (
                        "200 OK",
                        r#"{"id": 1, "trackName": "Song", "artistName": "Band", "albumName": "", "duration": 4.0, "instrumental": false, "plainLyrics": "la la\nsecond line", "syncedLyrics": "[00:01.00] la la\n[00:02.50] second line"}"#,
                    )
                } else {
                    ("404 Not Found", r#"{"message": "Failed to find specified track"}"#)
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        url
    }
}

/// A .json file dropped onto the window is a theme for the player, not a
/// source to scan.
pub fn is_theme_file(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) && path.is_file()
}
