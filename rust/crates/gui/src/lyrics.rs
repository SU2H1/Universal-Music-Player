//! The Download synced lyrics window and the dashboard's Lyrics tab (the
//! counterparts of `LyricsDialog` and `App._show_lyrics` in `realhires/gui.py`).
//! Songs are looked up on LRCLIB one at a time by one worker thread, and their
//! lyrics are saved as `<name>.lrc` next to them, as LRCGET does.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use egui::text::LayoutJob;
use egui::{Align2, Color32, FontId, RichText, TextFormat, Vec2};
use realhires::eta::{fmt_about, ScanEta};
use realhires::lyrics::{
    default_interval, existing_lyrics, lyrics_summary, read_lyrics_file, read_track, save_lyrics, short_skip,
    short_status, sidecar, skip_reason, splitlines, track_from_tags, LookupNames, Lyrics, LyricsOutcome, Status,
    Track, CREDIT, EXISTING_CHOICES,
};
use realhires::i18n::{self, tr_text};
use realhires::paths::file_name;
use realhires::probe::tag;
use realhires::tr;
use realhires::settings::Settings;
use realhires::verdict::FileResult;

use crate::app::App;
use crate::app::LyricsProgress;
use crate::look::{self, mix, Palette};
use crate::style::{
    flat_button, heading_text, hex, on_page, pal, primary_button, progress, reveal_in_file_manager, secondary,
    window_heading,
};
use crate::phone::PhonePage;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Ready,
    Ok,
    Plain,
    Skip,
    Miss,
    Fail,
    Busy,
}

impl Look {
    fn of(s: Status) -> Look {
        match s {
            Status::Synced | Status::Instrumental => Look::Ok,
            Status::Plain => Look::Plain,
            Status::Skipped => Look::Skip,
            Status::NoTags | Status::NotFound | Status::PlainOnly => Look::Miss,
            Status::Failed => Look::Fail,
        }
    }

    fn color(self, pal: &Palette) -> Color32 {
        let c = match self {
            Look::Ready => return pal.text,
            Look::Skip => return pal.secondary,
            Look::Ok => hex(0x2e7d32),
            Look::Plain => hex(0x1565c0),
            Look::Miss => hex(0x9a6700),
            Look::Fail => hex(0xc62828),
            Look::Busy => hex(0x0b62c4),
        };
        on_page(c, pal)
    }
}

struct Row {
    path: String,
    name: String,
    song: String,
    status: String,
    saved: String,
    look: Look,
}

static RUNS: AtomicU64 = AtomicU64::new(1);

pub struct LyricsWindow {
    paths: Vec<String>,
    pub todo: Vec<String>,
    rows: Vec<Row>,
    messages: HashMap<String, String>,
    selected: Option<String>,
    scroll_to: Option<String>,
    pub outcomes: Vec<LyricsOutcome>,
    pub saved_paths: Vec<String>,
    pub running: bool,
    pub run: u64,
    stop: Arc<AtomicBool>,
    eta: Option<ScanEta>,
    status_time: Instant,
    existing: String,
    plain: bool,
    instrumental: bool,
    search: bool,
    pub head: String,
    pub note: String,
    pub status: String,
    /// 2.6 (12): when each failed song's failure was received (`applog::stamp()`), for Show in
    /// Log, and where that link was drawn (tests)
    pub failed_at: HashMap<String, String>,
    pub log_link: Option<egui::Rect>,
    /// 2.6 (1ak): the names typed for each song's lookup (filled from its tags), LRCLIB's
    /// search results offered for a song those names matched none of exactly, and the track
    /// they were looked up as (a pick is saved with it)
    pub names: HashMap<String, LookupNames>,
    pub candidates: HashMap<String, Vec<Lyrics>>,
    /// 2.12 (Choose Lyrics): the songs whose `candidates` are all of LRCLIB's lyrics for
    /// them, listed for the user to choose from; a pick replaces the song's lyrics
    pub choosing: HashSet<String>,
    /// 2.36 (the user's "allow user to choose which lyrics and its content"): the result
    /// whose lyrics are shown under its row, so its words can be read before it is picked
    pub preview: HashMap<String, usize>,
    tracks: HashMap<String, Track>,
    /// the songs of the run under way (all to do, or the one looked up with other names)
    run_len: usize,
    /// where Search again, Show all results (2.12) and each "Use these lyrics" were drawn (tests)
    pub search_again: Option<egui::Rect>,
    pub show_all: Option<egui::Rect>,
    pub picks: Vec<egui::Rect>,
    /// where each result's Show lyrics / Hide lyrics was drawn (tests, 2.36)
    pub previews: Vec<egui::Rect>,
    /// 2.6 (1s): closed while it downloads, the window is hidden and goes on; the row at
    /// the bottom left of the sidebar shows its progress, stops it, and shows it again.
    pub hidden: bool,
    /// when its last run ended (the row then says what it saved for a few seconds)
    pub ended: Option<Instant>,
}

impl Drop for LyricsWindow {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst); // a closed window stops its downloads
    }
}

/// "artist – title" from a scan result's tags, "" when either is missing.
fn song(results: &HashMap<String, FileResult>, path: &str) -> String {
    let Some(r) = results.get(path) else { return String::new() };
    let get = |k: &str| tag(&r.tags, k).filter(|v| !v.is_empty());
    match (get("artist").or_else(|| get("album_artist")), get("title")) {
        (Some(a), Some(t)) => format!("{a} – {t}"),
        _ => String::new(),
    }
}

impl LyricsWindow {
    pub fn new(app: &App, paths: Vec<String>) -> LyricsWindow {
        let mut seen = HashSet::new();
        let paths: Vec<String> = paths.into_iter().filter(|p| seen.insert(p.clone())).collect();
        let cfg = &app.cfg;
        let mut w = LyricsWindow {
            paths,
            todo: vec![],
            rows: vec![],
            messages: HashMap::new(),
            selected: None,
            scroll_to: None,
            outcomes: vec![],
            saved_paths: vec![],
            running: false,
            run: 0,
            stop: Arc::new(AtomicBool::new(false)),
            eta: None,
            status_time: Instant::now(),
            existing: cfg.lyrics_existing.clone(),
            plain: cfg.lyrics_plain,
            instrumental: cfg.lyrics_instrumental,
            search: cfg.lyrics_search,
            head: String::new(),
            note: String::new(),
            status: String::new(),
            failed_at: HashMap::new(),
            log_link: None,
            names: HashMap::new(),
            candidates: HashMap::new(),
            choosing: HashSet::new(),
            preview: HashMap::new(),
            tracks: HashMap::new(),
            run_len: 0,
            search_again: None,
            show_all: None,
            picks: vec![],
            previews: vec![],
            hidden: false,
            ended: None,
        };
        w.replan(app);
        w
    }

    fn cfg(&self, base: &Settings) -> Settings {
        let mut c = base.clone();
        c.lyrics_existing = self.existing.clone();
        c.lyrics_plain = self.plain;
        c.lyrics_instrumental = self.instrumental;
        c.lyrics_search = self.search;
        c
    }

    fn replan(&mut self, app: &App) {
        if self.running {
            return;
        }
        let cfg = self.cfg(&app.cfg);
        self.rows.clear();
        self.messages.clear();
        let mut todo = vec![];
        let mut skipped = vec![];
        for p in &self.paths {
            let why = skip_reason(p, &cfg);
            if why.is_empty() {
                todo.push(p.clone());
            } else {
                skipped.push((p.clone(), why));
            }
        }
        for p in &todo {
            self.rows.push(Row {
                path: p.clone(),
                name: file_name(p),
                song: song(&app.results, p),
                status: tr!("Ready").into(),
                saved: String::new(),
                look: Look::Ready,
            });
            self.messages.insert(p.clone(), format!("{p}\n{}", tr!("Will be looked up on LRCLIB by its tags.")));
        }
        for (p, why) in &skipped {
            // listed last, in grey, as in the Fix window
            let (lrc, txt) = existing_lyrics(p);
            self.rows.push(Row {
                path: p.clone(),
                name: file_name(p),
                song: song(&app.results, p),
                status: tr_text(&short_skip(why)),
                saved: lrc.or(txt).map(|f| file_name(&f)).unwrap_or_default(),
                look: Look::Skip,
            });
            self.messages.insert(p.clone(), format!("{p}\n{}", tr_text(why)));
        }
        let n = todo.len();
        self.todo = todo;
        self.head = if n == 1 {
            tr!("Download synced lyrics for 1 song").into()
        } else if n > 0 {
            tr!("Download synced lyrics for {n} songs", n = n)
        } else {
            tr!("Nothing to look up").into()
        };
        let interval = default_interval(&cfg.lyrics_server);
        let mut lines = vec![];
        if n > 0 {
            let secs = n as f64 * (interval + 0.35) * if cfg.lyrics_search { 1.3 } else { 1.0 };
            lines.push(tr!(
                "LRCLIB asks programs to send one request at a time, so this takes {about}.",
                about = tr_text(&fmt_about(secs))
            ));
        }
        if !skipped.is_empty() {
            lines.push(if skipped.len() == 1 {
                tr!(
                    "1 song already has lyrics and is skipped (listed last, in grey); choose 'Download again and \
                     replace them' to look them up again."
                )
                .to_string()
            } else {
                tr!(
                    "{n} songs already have lyrics and are skipped (listed last, in grey); choose 'Download again \
                     and replace them' to look them up again.",
                    n = skipped.len()
                )
            });
        }
        lines.push(tr!("Songs without title and artist tags cannot be looked up. Lyrics files are never deleted.").into());
        // the credit to LRCLIB and LRCGET (test_lrclib_and_lrcget_are_credited), in the language in use
        let credit: String = CREDIT.into();
        lines.push(tr_text(&credit));
        self.note = lines.join("\n");
        self.status.clear();
    }

    pub fn start(&mut self, app: &mut App) {
        if self.running || self.todo.is_empty() {
            return;
        }
        let cfg = self.cfg(&app.cfg);
        // remember the chosen options
        app.cfg.lyrics_existing = cfg.lyrics_existing.clone();
        app.cfg.lyrics_plain = cfg.lyrics_plain;
        app.cfg.lyrics_instrumental = cfg.lyrics_instrumental;
        app.cfg.lyrics_search = cfg.lyrics_search;
        app.save_settings();
        self.running = true;
        self.stop = Arc::new(AtomicBool::new(false));
        self.outcomes.clear();
        self.failed_at.clear();
        self.run = RUNS.fetch_add(1, Ordering::SeqCst);
        self.run_len = self.todo.len();
        let todo = self.todo.clone();
        for r in self.rows.iter_mut().filter(|r| todo.contains(&r.path)) {
            r.status = tr!("Waiting…").into();
        }
        self.eta = Some(ScanEta::new(todo.iter().map(|p| (p.clone(), 1u64)).collect()));
        self.update_status();
        // read by the worker thread, never changed by it
        let results: HashMap<String, FileResult> =
            todo.iter().filter_map(|p| app.results.get(p).map(|r| (p.clone(), r.clone()))).collect();
        // 2.6 (1y): through the app's one LRCLIB worker, before the songs of the scan, which
        // pause after the song they are looking up and carry on afterwards
        let post = crate::work::job_poster(self.run, app.post.clone());
        app.lyrics_queue.submit(todo, cfg, results, self.stop.clone(), post);
    }

    /// Search again (2.6, 1ak): the song looked up with the names typed instead of its tags,
    /// through the app's one LRCLIB worker; the names are never written into the song.
    /// 2.12: with `choose` (Show all results, Choose Lyrics…) every lyrics LRCLIB has for
    /// them is listed to pick from, also when one matches, and nothing is saved meanwhile.
    pub fn start_named(&mut self, app: &mut App, path: &str, choose: bool) {
        let Some(mut names) = self.names.get(path).cloned() else { return };
        if self.running || names.title.trim().is_empty() || names.artist.trim().is_empty() {
            return;
        }
        names.choose = choose;
        self.choosing.remove(path);
        let cfg = self.cfg(&app.cfg);
        self.running = true;
        self.stop = Arc::new(AtomicBool::new(false));
        self.outcomes.clear();
        self.failed_at.remove(path);
        self.candidates.remove(path);
        self.preview.remove(path);
        self.run = RUNS.fetch_add(1, Ordering::SeqCst);
        self.run_len = 1;
        if let Some(r) = self.rows.iter_mut().find(|r| r.path == path) {
            r.status = tr!("Waiting…").into();
        }
        self.eta = Some(ScanEta::new(HashMap::from([(path.to_string(), 1u64)])));
        self.update_status();
        let results: HashMap<String, FileResult> = app.results.get(path).map(|r| (path.to_string(), r.clone())).into_iter().collect();
        let post = crate::work::job_poster(self.run, app.post.clone());
        app.lyrics_queue.submit_named(path.to_string(), names, cfg, results, self.stop.clone(), post);
    }

    /// Choose Lyrics… (2.12): the song selected and all of LRCLIB's lyrics for its names (from
    /// its tags) listed at once, whatever lyrics it has, for the user to pick from.
    pub fn choose(&mut self, app: &mut App, path: &str) {
        self.selected = Some(path.to_string());
        self.scroll_to = Some(path.to_string());
        self.names_of(app, path);
        self.start_named(app, path, true);
    }

    /// A search result picked for a song (2.6, 1ak): saved as lyrics found are, no request.
    /// 2.12: one chosen from all of LRCLIB's lyrics replaces the song's lyrics (its .lrc,
    /// .txt or the lyrics inside it, per Settings → Lyrics); no lyrics file is deleted.
    fn pick(&mut self, app: &mut App, path: &str, lyr: &Lyrics) {
        let mut cfg = self.cfg(&app.cfg);
        if self.choosing.remove(path) {
            cfg.lyrics_existing = EXISTING_CHOICES[2].to_string();
        }
        let o = save_lyrics(path, lyr, &cfg, self.tracks.get(path).cloned(), false);
        if o.saved() {
            app.lyrics_saved(path);
        }
        self.done(o);
    }

    /// The songs' tags were edited (2.6.1, `App::library_tags()`): their names and tracks are
    /// read again from the tags they have now, unless the lyrics are being looked up.
    pub fn tags_changed(&mut self, paths: &[String]) {
        if self.running {
            return;
        }
        for p in paths {
            self.names.remove(p);
            self.tracks.remove(p);
        }
    }

    /// The names a song is looked up with, filled once from its tags (2.6, 1ak).
    fn names_of(&mut self, app: &App, path: &str) -> LookupNames {
        if let Some(n) = self.names.get(path) {
            return n.clone();
        }
        let track = self.tracks.get(path).cloned().or_else(|| match app.results.get(path) {
            Some(r) if !r.tags.is_empty() => track_from_tags(path, &r.tags, r.duration).ok(),
            _ => read_track(path, app.results.get(path)).ok().and_then(Result::ok),
        });
        let n = track.map(|t| LookupNames { title: t.title, artist: t.artist, album: t.album, choose: false }).unwrap_or_default();
        self.names.insert(path.to_string(), n.clone());
        n
    }

    fn update_status(&mut self) {
        let (done, n) = (self.outcomes.len(), self.run_len);
        self.status_time = Instant::now();
        self.status = format!(
            "{} {}",
            tr!("Looking up {n} of {total}…", n = (done + 1).min(n), total = n),
            tr_text(&self.eta.as_ref().map(ScanEta::text).unwrap_or_default())
        );
    }

    pub fn started(&mut self, path: &str) {
        if let Some(r) = self.rows.iter_mut().find(|r| r.path == path) {
            r.status = tr!("Looking up…").into();
            r.look = Look::Busy;
            self.scroll_to = Some(path.to_string());
        }
    }

    pub fn done(&mut self, o: LyricsOutcome) {
        if let Some(e) = self.eta.as_mut() {
            e.add(&o.path);
        }
        if let Some(t) = &o.track {
            self.tracks.insert(o.path.clone(), t.clone());
        }
        self.preview.remove(&o.path);
        if o.candidates.is_empty() {
            self.candidates.remove(&o.path);
            self.choosing.remove(&o.path);
        } else {
            self.candidates.insert(o.path.clone(), o.candidates.clone());
            if o.how == "choose" {
                self.choosing.insert(o.path.clone());
            }
        }
        if let Some(r) = self.rows.iter_mut().find(|r| r.path == o.path) {
            if let Some(t) = &o.track {
                r.song = t.label();
            }
            r.status = tr_text(&short_status(&o));
            r.saved = o.written.first().map(|f| file_name(f)).unwrap_or_default();
            r.look = Look::of(o.status);
            self.messages.insert(o.path.clone(), format!("{}\n{}", o.path, tr_text(&o.message)));
        }
        if o.status == Status::Failed {
            // 2.6 (12): its entry in the log is the newest "lyrics" one written before now
            self.failed_at.insert(o.path.clone(), realhires::applog::stamp(&chrono::Local::now().naive_local()));
        }
        if o.saved() {
            self.saved_paths.push(o.written[0].clone());
        }
        self.outcomes.push(o);
        if self.running {
            self.update_status();
        }
    }

    pub fn finished(&mut self, stopped: bool) {
        self.running = false;
        self.ended = Some(Instant::now());
        let text = tr_text(&lyrics_summary(&self.outcomes));
        let mut c = text.chars();
        let cap = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
        self.status = if stopped { tr!("Stopped. {summary}", summary = cap) } else { cap };
        let n = self.run_len;
        let saved = self.outcomes.iter().filter(|o| o.saved()).count();
        if !stopped && n == 1 && self.outcomes.iter().any(|o| o.how == "choose") {
            // 2.12: all of LRCLIB's lyrics listed, none saved yet
            self.status = tr!("Pick the lyrics to use from LRCLIB's results below.").into();
            self.head = tr!("Choose lyrics").into();
            return;
        }
        self.head = if n == 1 {
            tr!("Lyrics saved for {saved} of 1 song", saved = saved)
        } else {
            tr!("Lyrics saved for {saved} of {n} songs", saved = saved, n = n)
        };
    }

    pub fn stop(&mut self) {
        if self.running {
            self.stop.store(true, Ordering::SeqCst);
            self.status = tr!("Stopping after the current song…").into();
        }
    }

    pub fn is_stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// 2.6 (1s): the window's download for the sidebar's row: "Getting lyrics: 3 of 12" with
    /// its share done and × while it runs, "Lyrics: 10 saved, 2 not found" for a few seconds
    /// after it ended (`LYRICS_SUMMARY`), else None.
    pub fn progress(&self) -> Option<LyricsProgress> {
        if self.running {
            let (done, total) = (self.outcomes.len(), self.run_len.max(1));
            let text = if self.is_stopping() {
                tr!("Stopping after the current song…").to_string()
            } else {
                tr!(
                    "Getting lyrics: {done} of {total}",
                    done = realhires::stats::thousands(done as i64),
                    total = realhires::stats::thousands(total as i64)
                )
            };
            return Some(LyricsProgress {
                text,
                fraction: Some(done as f32 / total as f32),
                stop: !self.is_stopping(),
            });
        }
        let ended = self.ended?;
        (ended.elapsed() < crate::app::LYRICS_SUMMARY).then(|| {
            let saved = self.outcomes.iter().filter(|o| o.saved()).count();
            let not_found = self.outcomes.iter().filter(|o| o.status == Status::NotFound).count();
            LyricsProgress {
                text: tr!("Lyrics: {saved} saved, {not_found} not found", saved = saved, not_found = not_found),
                fraction: None,
                stop: false,
            }
        })
    }

    /// Whether this song waits for its lookup in the run under way (2.6, 1s).
    pub fn waiting(&self, path: &str) -> bool {
        self.running && !self.is_stopping() && self.todo.iter().any(|p| p == path) && !self.outcomes.iter().any(|o| o.path == path)
    }

    /// Draws the window; false when it is closed.
    pub fn show(&mut self, app: &mut App, ctx: &egui::Context) -> bool {
        if self.hidden {
            if self.running || self.ended.is_some_and(|e| e.elapsed() < crate::app::LYRICS_SUMMARY) {
                ctx.request_repaint_after(std::time::Duration::from_millis(500)); // the sidebar's row
            }
            return true; // 2.6 (1s): it goes on, shown again from the sidebar's row
        }
        if self.running && self.status_time.elapsed().as_secs_f64() > 1.0 {
            self.update_status(); // the time left keeps counting down between songs
        }
        if self.running {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        let mut open = true;
        let mut close = false;
        let before = (self.existing.clone(), self.plain, self.instrumental, self.search);
        egui::Window::new(tr!("Download synced lyrics"))
            .id(egui::Id::unique("lyrics-window"))
            
            .collapsible(false)
            .default_width(860.0)
            .resizable(true)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .phone_page(ctx, &mut open, tr!("Download synced lyrics"))
            .show(ctx, |ui| {
                let pal = pal(ui);
                ui.label(window_heading(&self.head, &pal));
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(secondary(
                        tr!(
                            "Each song is looked up by the title, artist, album and length in its tags on LRCLIB \
                             (lrclib.net), a free, open lyrics database, and its synced lyrics are saved as an .lrc file \
                             with the same name next to it. Most music players find that file and show the lyrics line by \
                             line in time with the music. The audio files themselves are not changed."
                        ),
                        &pal,
                    ))
                    .wrap(),
                );
                ui.add_space(8.0);
                ui.scope(|ui| {
                    // a chosen row is shown like a selected song: in the hover colour, its text keeps its colour
                    ui.visuals_mut().selection.bg_fill = pal.hover;
                    egui::ScrollArea::vertical().max_height(260.0).id_salt("lyricsrows").show(ui, |ui| {
                        egui::Grid::new("lyricsgrid").num_columns(4).striped(true).spacing([14.0, 4.0]).show(
                            ui,
                            |ui| {
                                for h in [tr!("File"), tr!("Artist – title"), tr!("Status"), tr!("Saved as")] {
                                    ui.label(heading_text(h, &pal));
                                }
                                ui.end_row();
                                for r in &self.rows {
                                    let color = r.look.color(&pal);
                                    let sel = self.selected.as_deref() == Some(r.path.as_str());
                                    let cell = |ui: &mut egui::Ui, text: &str, width: f32| {
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(width, 18.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.set_width(width);
                                                ui.add(
                                                    egui::Label::new(RichText::new(text).color(color))
                                                        .truncate()
                                                        .sense(egui::Sense::click()),
                                                )
                                                .on_hover_text(text)
                                            },
                                        )
                                        .inner
                                    };
                                    let name =
                                        ui.add(egui::Button::selectable(sel, RichText::new(&r.name).color(color)));
                                    let a = cell(ui, &r.song, 210.0);
                                    let b = cell(ui, &r.status, 280.0);
                                    let c = cell(ui, &r.saved, 170.0);
                                    if self.scroll_to.as_deref() == Some(r.path.as_str()) {
                                        name.scroll_to_me(Some(egui::Align::Center));
                                    }
                                    if name.clicked() || a.clicked() || b.clicked() || c.clicked() {
                                        self.selected = Some(r.path.clone());
                                    }
                                    ui.end_row();
                                }
                            },
                        );
                    });
                });
                self.scroll_to = None;
                let detail = self
                    .selected
                    .as_ref()
                    .and_then(|p| self.messages.get(p).cloned())
                    .unwrap_or_else(|| tr!("Select a song to see the details.").into());
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(detail).color(pal.text)).wrap());
                // 2.6 (12): a failed song's entry in the log
                self.log_link = None;
                if let Some(at) = self.selected.as_ref().and_then(|p| self.failed_at.get(p)) {
                    let link = ui.link(tr!("Show in Log"));
                    self.log_link = Some(link.rect);
                    if link.clicked() {
                        app.log_request = Some((at.clone(), "lyrics"));
                    }
                }
                // 2.6 (1ak): the selected song looked up with other names than its tags
                self.search_again = None;
                self.picks.clear();
                self.previews.clear();
                if let Some(path) = self.selected.clone() {
                    ui.add_space(6.0);
                    self.other_names(ui, app, &pal, &path);
                }
                ui.add_space(8.0);
                ui.add_enabled_ui(!self.running, |ui| {
                    egui::Frame::new().fill(pal.lcd).corner_radius(10).inner_margin(egui::Margin::same(12)).show(
                        ui,
                        |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(tr!("Options")).font(look::title(13.0)).color(pal.text));
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                ui.label(tr!("Songs that already have lyrics:"));
                                // the setting's values stay English; the menu shows them translated
                                egui::ComboBox::from_id_salt("lyrics_existing")
                                    .selected_text(i18n::tr(&self.existing))
                                    .width(300.0)
                                    .show_ui(ui, |ui| {
                                        for c in EXISTING_CHOICES {
                                            ui.selectable_value(&mut self.existing, c.to_string(), i18n::tr(c));
                                        }
                                    });
                            });
                            ui.checkbox(&mut self.plain, tr!("Save plain lyrics as .txt when a song has no synced lyrics"));
                            ui.checkbox(
                                &mut self.instrumental,
                                tr!("Mark instrumental songs with an .lrc holding [au: instrumental]"),
                            );
                            ui.checkbox(
                                &mut self.search,
                                tr!("Search by title and artist when there is no exact match (same length ±2 s)"),
                            );
                        },
                    );
                });
                ui.add_space(6.0);
                ui.add(egui::Label::new(secondary(self.note.clone(), &pal)).wrap());
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let n = self.run_len.max(1);
                    progress(ui, self.outcomes.len() as f32 / n as f32, 200.0);
                    ui.label(RichText::new(&self.status).color(pal.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if flat_button(ui, tr!("Close"), true).clicked() {
                            close = true;
                        }
                        if flat_button(ui, tr!("Stop"), self.running && !self.is_stopping()).clicked() {
                            self.stop();
                        }
                        let can_start = !self.running && !self.todo.is_empty();
                        if primary_button(ui, tr!("Download lyrics"), can_start).clicked() {
                            self.start(app);
                        }
                        let can_show = !self.running && !self.saved_paths.is_empty();
                        // (a phone has no file manager to show it in, APK 1.2)
                        if !crate::phone::is_phone(ui.ctx()) && flat_button(ui, tr!("Show in folder"), can_show).clicked() {
                            reveal_in_file_manager(&self.saved_paths[0]);
                        }
                    });
                });
            });
        if (self.existing.clone(), self.plain, self.instrumental, self.search) != before {
            self.replan(app);
        }
        if !open || close {
            if self.running {
                // 2.6 (1s): the download goes on; the sidebar's row shows it, stops it with its
                // ×, and a click on it shows this window again
                self.hidden = true;
                return true;
            }
            return false;
        }
        true
    }
}

impl LyricsWindow {
    /// The selected song's Title, Artist and Album to look it up with, Search again, and the
    /// search results to pick from when those names matched none exactly (2.6, 1ak).
    fn other_names(&mut self, ui: &mut egui::Ui, app: &mut App, pal: &Palette, path: &str) {
        let mut names = self.names_of(app, path);
        let mut go = false;
        let mut all = false;
        let mut picked: Option<Lyrics> = None;
        egui::Frame::new().fill(pal.lcd).corner_radius(10).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(tr!("Search with other names")).font(look::title(13.0)).color(pal.text));
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                for (label, text, width) in [
                    (tr!("Title"), &mut names.title, 190.0),
                    (tr!("Artist"), &mut names.artist, 160.0),
                    (tr!("Album"), &mut names.album, 150.0),
                ] {
                    ui.label(label);
                    let edit = ui.add(egui::TextEdit::singleline(text).desired_width(width));
                    go |= edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                }
                let can = !self.running && !names.title.trim().is_empty() && !names.artist.trim().is_empty();
                let b = flat_button(ui, tr!("Search again"), can);
                self.search_again = Some(b.rect);
                go = can && (go || b.clicked());
                // 2.12: every lyrics LRCLIB has for these names, to choose from
                let b = flat_button(ui, tr!("Show all results"), can)
                    .on_hover_text(tr!("Lists every lyrics LRCLIB has for these names, also when one matches, so you can choose which the song uses."));
                self.show_all = Some(b.rect);
                all = can && b.clicked();
            });
            ui.add(
                egui::Label::new(secondary(
                    tr!("LRCLIB is asked with these names and the song's length; the song's tags are not changed."),
                    pal,
                ))
                .wrap(),
            );
            let found = self.candidates.get(path).cloned().unwrap_or_default();
            if !found.is_empty() {
                ui.add_space(4.0);
                let choosing = self.choosing.contains(path);
                ui.label(
                    RichText::new(if choosing {
                        tr!("All of LRCLIB's lyrics for these names; the ones you pick replace the song's lyrics:")
                    } else {
                        tr!("LRCLIB's search results:")
                    })
                    .color(pal.text),
                );
                let open = self.preview.get(path).copied().filter(|i| *i < found.len());
                let mut toggle: Option<usize> = None;
                // 2.36: taller while one result's lyrics are shown under its row
                let height = if open.is_some() { 330.0 } else { 120.0 };
                egui::ScrollArea::vertical().max_height(height).id_salt("lyrics-candidates").show(ui, |ui| {
                    for (i, c) in found.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let b = flat_button(ui, tr!("Use these lyrics"), !self.running);
                            self.picks.push(b.rect);
                            if b.clicked() {
                                picked = Some(c.clone());
                            }
                            // 2.36: read the words before picking them
                            let shown = open == Some(i);
                            let b = flat_button(ui, if shown { tr!("Hide lyrics") } else { tr!("Show lyrics") }, true)
                                .on_hover_text(tr!("Shows these lyrics here, with their timing, before you pick them."));
                            self.previews.push(b.rect);
                            if b.clicked() {
                                toggle = Some(i);
                            }
                            let kind = if !c.synced.is_empty() {
                                tr!("Synced lyrics")
                            } else if !c.plain.is_empty() {
                                tr!("Plain lyrics")
                            } else {
                                tr!("Instrumental")
                            };
                            let length = c.duration.map(|d| format!("{}:{:02}", (d.round() as i64) / 60, (d.round() as i64) % 60)).unwrap_or_default();
                            // 2.12: LRCLIB's answer for exactly these names and the song's length
                            let exact = if choosing && c.how == "exact" { tr!("Exact match").to_string() } else { String::new() };
                            // 2.49.1: a verse squeezed into a few seconds, so the current line would race
                            // (said first, because a long row is cut at its end)
                            let wrong = realhires::lyrics::squeezed_from(&c.synced)
                                .map(|ms| tr!("Wrong times from {time} on", time = format!("{}:{:02}", ms / 60_000, ms / 1000 % 60)))
                                .unwrap_or_default();
                            let parts: Vec<String> = [wrong, format!("{} — {}", c.title, c.artist), c.album.clone(), length, kind.to_string(), exact]
                                .into_iter()
                                .filter(|p| !p.is_empty())
                                .collect();
                            ui.add(egui::Label::new(RichText::new(parts.join("  ·  ")).color(pal.text)).truncate())
                                .on_hover_text(format!("#{}", i + 1));
                        });
                        if open == Some(i) {
                            egui::Frame::new()
                                .fill(pal.bg)
                                .corner_radius(8)
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    egui::ScrollArea::vertical().max_height(200.0).id_salt(("lyrics-preview", i)).show(ui, |ui| {
                                        ui.add(egui::Label::new(preview_job(c, pal)).wrap());
                                    });
                                });
                            ui.add_space(4.0);
                        }
                    }
                });
                if let Some(i) = toggle {
                    if open == Some(i) {
                        self.preview.remove(path);
                    } else {
                        self.preview.insert(path.to_string(), i);
                    }
                }
            }
        });
        self.names.insert(path.to_string(), names);
        if go || all {
            self.start_named(app, path, all);
        }
        if let Some(c) = picked {
            self.pick(app, path, &c);
        }
    }
}

/// What the Lyrics tab shows for a song: the .lrc (or .txt) next to it, with
/// the timestamps in grey, in the colours of the theme in use.
pub fn lyrics_job(path: Option<&str>, pal: &Palette) -> LayoutJob {
    let mut job = LayoutJob::default();
    let muted = TextFormat { font_id: look::text(12.5), color: pal.secondary, ..Default::default() };
    let Some(path) = path else { return job };
    match read_lyrics_file(path) {
        None => {
            let acc = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
            job.append(&format!("{}\n\n", tr!("No lyrics next to this song yet.")), 0.0, muted.clone());
            job.append(
                &tr!(
                    "Get lyrics… ({key}) looks the song up on LRCLIB and saves its synced lyrics as {file} next to it.",
                    key = format!("{acc}+L"),
                    file = file_name(&sidecar(path, ".lrc"))
                ),
                0.0,
                muted,
            );
        }
        Some((kind, text, file)) => {
            let head = match kind {
                Status::Synced => tr!("Synced lyrics"),
                Status::Plain => tr!("Plain lyrics (no timing)"),
                _ => tr!("Instrumental"),
            };
            job.append(&format!("{head} · {}\n\n", file_name(&file)), 0.0, muted.clone());
            if kind == Status::Instrumental {
                job.append(tr!("LRCLIB lists this song as instrumental: it has no lyrics."), 0.0, muted);
                return job;
            }
            append_lines(&mut job, &text, kind == Status::Synced, pal);
        }
    }
    job
}

/// The lines of lyrics, with the timestamps of synced ones in grey.
fn append_lines(job: &mut LayoutJob, text: &str, synced: bool, pal: &Palette) {
    let muted = TextFormat { font_id: look::text(12.5), color: pal.secondary, ..Default::default() };
    let time =
        TextFormat { font_id: FontId::monospace(11.5), color: mix(pal.secondary, pal.bg, 0.25), ..Default::default() };
    let plain = TextFormat { font_id: look::text(14.0), color: pal.text, ..Default::default() };
    for line in splitlines(text) {
        let split = if synced { bracket_prefix(line) } else { None };
        match split {
            Some((stamps, rest)) if is_time(stamps) => {
                job.append(&format!("{}  ", stamps.trim()), 0.0, time.clone());
                job.append(&format!("{rest}\n"), 0.0, plain.clone());
            }
            // plain text, or an LRC header such as [ar: ...]
            Some(_) => job.append(&format!("{line}\n"), 0.0, muted.clone()),
            None => job.append(&format!("{line}\n"), 0.0, plain.clone()),
        }
    }
}

/// 2.36: what a result of Choose Lyrics or of a search holds, shown under its row before it
/// is picked: the synced lyrics that would be saved (else the plain ones), or that LRCLIB
/// lists the song as instrumental.
pub fn preview_job(c: &Lyrics, pal: &Palette) -> LayoutJob {
    let mut job = LayoutJob::default();
    let muted = TextFormat { font_id: look::text(12.5), color: pal.secondary, ..Default::default() };
    if !c.synced.is_empty() {
        append_lines(&mut job, &c.synced, true, pal);
    } else if !c.plain.is_empty() {
        append_lines(&mut job, &c.plain, false, pal);
    } else {
        job.append(tr!("LRCLIB lists this song as instrumental: it has no lyrics."), 0.0, muted);
    }
    job
}

/// `^((?:\s*\[[^\]]*\])+)\s?(.*)$`: (the bracketed prefix, the rest).
fn bracket_prefix(line: &str) -> Option<(&str, &str)> {
    let mut pos = 0;
    loop {
        let rest = &line[pos..];
        let after = rest.trim_start_matches(char::is_whitespace);
        if !after.starts_with('[') {
            break;
        }
        match after[1..].find(']') {
            Some(j) => pos += rest.len() - after.len() + j + 2,
            None => break,
        }
    }
    if pos == 0 {
        return None;
    }
    let mut rest = &line[pos..];
    if let Some(c) = rest.chars().next().filter(|c| c.is_whitespace()) {
        rest = &rest[c.len_utf8()..];
    }
    Some((&line[..pos], rest))
}

/// `\s*\[\d`: a timestamp rather than a header such as `[ar: ...]`.
fn is_time(stamps: &str) -> bool {
    let s = stamps.trim_start();
    s.strip_prefix('[').and_then(|r| r.chars().next()).is_some_and(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyrics_lines_split_timestamps_from_words() {
        assert_eq!(bracket_prefix("[00:01.00][00:02.00]  la la"), Some(("[00:01.00][00:02.00]", " la la")));
        assert_eq!(bracket_prefix("[ar: The Band]"), Some(("[ar: The Band]", "")));
        assert_eq!(bracket_prefix("no stamps"), None);
        assert!(is_time(" [00:01.00]") && !is_time("[ar: x]"));
    }
}
