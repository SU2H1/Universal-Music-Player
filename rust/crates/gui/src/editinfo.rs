//! The Properties window (2.0 "Edit Info", `docs/player-spec.md` → "Song
//! information"; called Properties since 2.1): the title, artist, album, album
//! artist, genre, release date, track, disc and composer of one song or of an
//! album's songs.  The tags are read with ffprobe in a thread, the changes are
//! checked with `tagedit::check_changes()` and written in a thread with
//! `tagedit::save_tags()`.  The window can be resized and its fields follow its
//! width; egui keeps its size (under the fixed `WINDOW_ID`) for the session.
//!
//! 2.3: Acquire Metadata… (bottom left) opens the MusicBrainz window for the same
//! songs (`EditInfo::acquire`, done by the player); when that saves,
//! `files_changed()` reads the songs again and updates the fields nothing was
//! typed into.  Each field's Search button opens the browser at
//! `tagedit::web_search_url()` and then watches the clipboard
//! (`crate::web::clipboard_text()`, every `WATCH_POLL_MS` for `WATCH_SECONDS`): the
//! first new text copied is put into that field (`tagedit::clipboard_value()`),
//! which flashes in the accent colour.
//!
//! 2.6 (1as): opened for a song of a list (`EditInfo::set_list()`), the window has Previous
//! and Next with the song's place ("3 of 12"); the player opens the song asked for in its
//! place (`step_to`), skipping songs that left the library.  With unsaved changes they ask
//! first: Save and Go On (steps once the save has finished cleanly), Discard Changes, or
//! Stay Here.
//!
//! APK 1.1: on a phone the window is the tag sheet of `phonetags.rs` (the user's ask of
//! 2026-12-13, "Be able to edit tags like this"): the fields stacked, the file's path and format
//! at the top, the comment too, Cancel and Save at the foot, over the dimmed cover.
//!
//! 2.5: the title bar's X does what Cancel does (Close once saving has finished,
//! nothing while a save runs, as the window's buttons then); the rename window's X
//! closes it once its files are written.  While the clipboard is watched, the note
//! has a small X ("Stop waiting for a copied answer") that stops the watch at once.

use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use egui::{Align2, CornerRadius, RichText, Stroke};
use realhires::i18n::{self, tr_text};
use realhires::probe::Tags;
use realhires::settings::Settings;
use realhires::tagedit::{self, Changes, TagOutcome, FIELDS};
use realhires::{n_, tr};

use crate::icons::{self, Icon};
use crate::look::Palette;
use crate::phone::{PhonePage, PhoneSheet};

// (beside the other modules, so the translation checks read it; a child of this one, so it
// reaches the window's fields)
#[path = "phonetags.rs"]
pub mod phonetags;

enum Msg {
    Read(Vec<Tags>),
    /// APK 1.1: the songs' comment when they all hold the same one (the phone's tag sheet), and
    /// whether it was read again after another window wrote into the songs
    Comment(Option<String>, bool),
    /// the songs read again after another window wrote into them
    Reread(Vec<Tags>),
    Progress(usize, usize),
    Saved(Vec<TagOutcome>),
}

/// The clipboard watch after a field's Search button (2.3).
pub struct Watch {
    /// the field's index in `FIELDS`
    pub field: usize,
    /// what the clipboard held at the click
    pub start: String,
    /// when the watch ends by itself
    pub until: Instant,
    next: Instant,
}

#[derive(PartialEq)]
enum Stage {
    Reading,
    Editing,
    Saving(usize, usize),
    Done(String, Vec<String>),
}

pub struct EditInfo {
    pub paths: Vec<String>,
    /// the song's title (or the album's), and "artist · album" (or "artist · 12 songs")
    pub heading: String,
    pub subheading: String,
    /// Album Properties (the MusicBrainz window of Acquire Metadata… looks the album up)
    pub album: bool,
    focus_done: bool,
    rx: Receiver<Msg>,
    stage: Stage,
    initial: Vec<Option<String>>,
    pub text: Vec<String>,
    pub error: String,
    /// Acquire Metadata… was clicked: the player opens the MusicBrainz window (and clears this)
    pub acquire: bool,
    /// 2.5: All Tags… or Tag Tools… was clicked: the player opens that window (and clears this)
    pub all_tags: bool,
    pub tag_tools: bool,
    /// the clipboard watch of a Search button
    pub watch: Option<Watch>,
    /// the line under the fields: "Copy the answer…", "Filled in from the clipboard."
    pub note: String,
    /// the field filled in from the clipboard last, and when (it flashes)
    pub filled: Option<(usize, Instant)>,
    /// where each field's Search button was drawn last (tests click them)
    pub search_rects: Vec<egui::Rect>,
    /// Where each field's name and the field itself were drawn (2.40.0, for the tests).
    pub field_rects: Vec<(egui::Rect, egui::Rect)>,
    /// where the X of the clipboard-watch note was drawn last (2.5; None without a watch)
    pub watch_x: Option<egui::Rect>,
    /// 2.6 (1as): the songs of the list Properties was opened from, and this song's place
    pub list: Vec<String>,
    pub at: usize,
    /// the place in `list` and the direction Previous (-1) or Next (1) asked for: the player
    /// opens the next song from there that is still in the library, in place of this window
    pub step_to: Option<(usize, i32)>,
    /// Previous or Next asked while there are unsaved changes: the question is shown
    ask_step: Option<i32>,
    /// Save and Go On started a save: step once it has finished cleanly
    step_after_save: Option<i32>,
    /// where Previous and Next were drawn last (the tests click them)
    pub step_rects: [Option<egui::Rect>; 2],
    /// 2.6 (1e): the tab shown, and where OK was drawn last (the tests click it)
    pub tab: PropTab,
    pub ok_rect: Option<egui::Rect>,
    /// 2.9 (item 11): the genre map's help under the Genre field, whether the setting
    /// "Only allow genres on the genre map" is on (as the player's settings say), and its
    /// checkbox under the field clicked: the player changes the setting (and clears this)
    pub genre_help: crate::genretyping::GenreHelp,
    pub map_only: bool,
    pub set_map_only: Option<bool>,
    /// APK 1.1, the phone's tag sheet (`phonetags.rs`): whether the comment is read and shown,
    /// its value when the songs share one, and the field
    with_comment: bool,
    comment_initial: Option<String>,
    pub comment: String,
    /// the file's path and its format, as the sheet's first lines show them (set by the player)
    pub facts: (String, String),
    /// the library's genres, for the Genre field's list (set by the player)
    pub genres: Vec<String>,
    /// where the sheet's parts were drawn last (the tests tap them)
    pub sheet: phonetags::SheetHits,
    ctx: egui::Context,
}

/// 2.6 (1e): the tabs of Properties.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropTab {
    Info,
    Cover,
    File,
    Lyrics,
}

impl PropTab {
    /// Each tab and its English name (shown with `i18n::tr()`).
    pub const ALL: [(PropTab, &'static str); 4] =
        [(PropTab::Info, n_!("Song info")), (PropTab::Cover, n_!("Cover")), (PropTab::File, n_!("File")), (PropTab::Lyrics, n_!("Lyrics"))];
}

/// The question of Previous and Next while the song has unsaved changes (2.6, 1as).
pub const UNSAVED: &str = n_!("This song has changes that are not saved.");

/// While a Search button watches the clipboard (translated where it is shown).
pub const WATCHING: &str = n_!("Copy the answer in your browser and it will be filled in here.");
/// The tooltip of the small X beside that note (2.5).
pub const STOP_WATCHING: &str = n_!("Stop waiting for a copied answer");
/// After a copied text was put into a field.
pub const FILLED: &str = n_!("Filled in from the clipboard.");
/// How long a filled-in field flashes.
const FLASH: Duration = Duration::from_millis(1200);

/// What the window asks of the player after a frame.
pub enum Outcome {
    Open,
    Closed,
    /// files were written: the library must be read again
    Saved { close: bool },
}

/// Shown (translated) in a field whose songs have different values.
pub const SEVERAL: &str = n_!("Several values: kept unless you type here");
/// The window's title (2.1: "Properties", as the menu items "Properties…" and
/// "Album Properties…"), English; shown with `i18n::tr()`.
pub const TITLE: &str = n_!("Properties");
/// One id for every Properties window, so its size and place stay for the session.
pub const WINDOW_ID: &str = "player-edit-info";
/// The narrowest a field gets.
const MIN_FIELD: f32 = 220.0;
/// The side of a field's Search button.
const SEARCH_BUTTON: f32 = 24.0;

impl EditInfo {
    pub fn new(ctx: &egui::Context, paths: Vec<String>, heading: String, subheading: String, album: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let with_comment = crate::phone::is_phone(ctx);
        read_tags(ctx, paths.clone(), tx, false, with_comment);
        EditInfo {
            paths,
            heading,
            subheading,
            album,
            focus_done: false,
            rx,
            stage: Stage::Reading,
            initial: vec![Some(String::new()); FIELDS.len()],
            text: vec![String::new(); FIELDS.len()],
            error: String::new(),
            acquire: false,
            all_tags: false,
            tag_tools: false,
            watch: None,
            note: String::new(),
            filled: None,
            search_rects: vec![egui::Rect::NOTHING; FIELDS.len()],
            field_rects: vec![(egui::Rect::NOTHING, egui::Rect::NOTHING); FIELDS.len()],
            watch_x: None,
            list: vec![],
            at: 0,
            step_to: None,
            ask_step: None,
            step_after_save: None,
            step_rects: [None, None],
            tab: PropTab::Info,
            ok_rect: None,
            genre_help: Default::default(),
            map_only: false,
            set_map_only: None,
            with_comment,
            comment_initial: Some(String::new()),
            comment: String::new(),
            facts: Default::default(),
            genres: vec![],
            sheet: Default::default(),
            ctx: ctx.clone(),
        }
    }

    /// 2.6 (1as): the window of one song of `list` (as shown where it was opened) gets
    /// Previous and Next.
    pub fn set_list(&mut self, list: Vec<String>) {
        if let Some(at) = list.iter().position(|p| self.paths.len() == 1 && *p == self.paths[0]) {
            self.at = at;
            self.list = list;
        }
    }

    /// Whether there is a song before (-1) or after (1) this one in the list.
    pub fn can_step(&self, dir: i32) -> bool {
        self.list.len() > 1 && if dir < 0 { self.at > 0 } else { self.at + 1 < self.list.len() }
    }

    /// Previous or Next: at once without unsaved changes, else the question first.
    pub fn step(&mut self, dir: i32) {
        if !self.editing() || !self.can_step(dir) {
            return;
        }
        if self.changes().is_empty() {
            self.step_to = Some(((self.at as i64 + dir as i64) as usize, dir));
        } else {
            self.ask_step = Some(dir);
        }
    }

    pub fn editing(&self) -> bool {
        self.stage == Stage::Editing
    }

    /// APK 1.1: the tag sheet is up (not the summary after saving).
    pub fn editing_or_reading(&self) -> bool {
        !matches!(self.stage, Stage::Done(..))
    }

    /// Other windows (MusicBrainz) wrote into these files: read the songs again and
    /// show the new values in the fields nothing was typed into.
    pub fn files_changed(&mut self, paths: &[String]) {
        if !self.editing() || !paths.iter().any(|p| self.paths.contains(p)) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.rx = rx;
        read_tags(&self.ctx, self.paths.clone(), tx, true, self.with_comment);
    }

    /// What the Search buttons search with: the fields as they are now (several
    /// songs: without the title, so the album is searched for).
    pub fn search_values(&self) -> Vec<(&'static str, String)> {
        ["title", "artist", "album", "album_artist"]
            .into_iter()
            .map(|f| {
                let i = FIELDS.iter().position(|x| *x == f).unwrap_or(0);
                let v = if f == "title" && self.paths.len() > 1 { String::new() } else { tagedit::clean_value(&self.text[i]) };
                (f, v)
            })
            .collect()
    }

    /// The Google search of a field's Search button.
    pub fn search_url(&self, field: &str) -> String {
        let values = self.search_values();
        let refs: Vec<(&str, &str)> = values.iter().map(|(k, v)| (*k, v.as_str())).collect();
        tagedit::web_search_url(field, &refs, i18n::language())
    }

    /// A field's Search button: the browser searches for it, and the next text
    /// copied within two minutes is put into the field.
    pub fn search(&mut self, field: usize) {
        if !self.editing() {
            return;
        }
        self.stop_watch();
        let url = self.search_url(FIELDS[field]);
        if let Err(e) = crate::web::open_url(&url) {
            self.note = tr!("The browser could not be opened: {error}", error = e);
            return;
        }
        let now = Instant::now();
        self.watch = Some(Watch {
            field,
            start: crate::web::clipboard_text(),
            until: now + Duration::from_secs(tagedit::WATCH_SECONDS),
            next: now + Duration::from_millis(tagedit::WATCH_POLL_MS),
        });
        self.note = i18n::tr(WATCHING).to_string();
        self.ctx.request_repaint_after(Duration::from_millis(tagedit::WATCH_POLL_MS));
    }

    pub fn stop_watch(&mut self) {
        if self.watch.take().is_some() {
            self.note.clear();
        }
    }

    /// Look at the clipboard once (`now` is the time to compare with the watch's
    /// end); the field filled in, or None.
    pub fn watch_step(&mut self, now: Instant) -> Option<usize> {
        let w = self.watch.as_ref()?;
        if now > w.until {
            self.stop_watch();
            return None;
        }
        let text = crate::web::clipboard_text();
        let value = if text != w.start { tagedit::clipboard_value(&text) } else { String::new() };
        if value.is_empty() {
            return None;
        }
        let field = w.field;
        self.stop_watch();
        self.text[field] = value;
        self.filled = Some((field, Instant::now()));
        self.note = i18n::tr(FILLED).to_string();
        self.ctx.request_repaint();
        Some(field)
    }

    /// The watch's look at the clipboard when it is due (every `WATCH_POLL_MS`).
    fn tick(&mut self) {
        let Some(w) = self.watch.as_mut() else { return };
        let now = Instant::now();
        if now >= w.next {
            w.next = now + Duration::from_millis(tagedit::WATCH_POLL_MS);
            self.watch_step(now);
        }
        if let Some(w) = &self.watch {
            self.ctx.request_repaint_after(w.next.saturating_duration_since(now));
        }
    }

    pub fn reading(&self) -> bool {
        self.stage == Stage::Reading
    }

    pub fn saving(&self) -> bool {
        matches!(self.stage, Stage::Saving(..))
    }

    /// The fields whose text differs from what they started with (compared as
    /// `clean_value()`s; a "several values" field when anything was typed).
    pub fn changes(&self) -> Changes {
        let mut out: Changes =
            FIELDS.iter().enumerate().filter(|(i, _)| self.changed(*i)).map(|(i, f)| (f.to_string(), self.text[i].clone())).collect();
        if self.comment_changed() {
            out.push((tagedit::COMMENT.to_string(), self.comment.clone()));
        }
        out
    }

    /// APK 1.1: the comment was changed on the phone's tag sheet.
    fn comment_changed(&self) -> bool {
        if !self.with_comment {
            return false;
        }
        let now = tagedit::clean_value(&self.comment);
        match &self.comment_initial {
            Some(v) => now != tagedit::clean_value(v),
            None => !now.is_empty(),
        }
    }

    fn changed(&self, i: usize) -> bool {
        let now = tagedit::clean_value(&self.text[i]);
        match &self.initial[i] {
            Some(v) => now != tagedit::clean_value(v),
            None => !now.is_empty(),
        }
    }

    pub fn set(&mut self, field: &str, value: &str) {
        if let Some(i) = FIELDS.iter().position(|f| *f == field) {
            self.text[i] = value.to_string();
        } else if field == tagedit::COMMENT {
            self.comment = value.to_string();
        }
    }

    /// Check and start saving; Ok(false) when nothing changed.
    pub fn save(&mut self, ctx: &egui::Context, cfg: &Settings) -> bool {
        self.stop_watch();
        let changes = self.changes();
        if changes.is_empty() {
            return false;
        }
        if let Err(e) = tagedit::check_changes(&changes) {
            self.error = e.0;
            return true;
        }
        // 2.9 (item 11): with "Only allow genres on the genre map", a genre the map does not
        // have under exactly that name is refused
        if cfg.genre_map_only {
            if let Some((_, genre)) = changes.iter().find(|(f, _)| f == "genre") {
                let off = crate::genretyping::off_map(genre);
                if !off.is_empty() {
                    self.error = crate::genretyping::refusal(&off);
                    return true;
                }
            }
        }
        self.error.clear();
        let (tx, rx) = mpsc::channel();
        self.rx = rx;
        self.stage = Stage::Saving(0, self.paths.len());
        let (paths, cfg, ctx) = (self.paths.clone(), cfg.clone(), ctx.clone());
        let _ = std::thread::Builder::new().name("edit-info-save".into()).spawn(move || {
            let progress = tx.clone();
            let c = ctx.clone();
            let out = tagedit::save_tags(&paths, &changes, Some(&cfg), move |i, n, _| {
                let _ = progress.send(Msg::Progress(i, n));
                c.request_repaint();
            });
            let _ = tx.send(Msg::Saved(out));
            ctx.request_repaint();
        });
        true
    }

    /// Take what the threads posted; Some(close) once saving has finished.
    fn poll(&mut self) -> Option<bool> {
        let mut finished = None;
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Read(tags) => {
                    for (i, (_, v)) in tagedit::common_values(&tags).into_iter().enumerate() {
                        self.text[i] = v.clone().unwrap_or_default();
                        self.initial[i] = v;
                    }
                    self.stage = Stage::Editing;
                }
                Msg::Reread(tags) => {
                    if self.stage != Stage::Editing {
                        continue;
                    }
                    for (i, (_, v)) in tagedit::common_values(&tags).into_iter().enumerate() {
                        if !self.changed(i) {
                            self.text[i] = v.clone().unwrap_or_default();
                        }
                        self.initial[i] = v;
                    }
                }
                Msg::Comment(v, again) => {
                    if !again || !self.comment_changed() {
                        self.comment = v.clone().unwrap_or_default();
                    }
                    self.comment_initial = v;
                }
                Msg::Progress(i, n) => self.stage = Stage::Saving(i, n),
                Msg::Saved(out) => {
                    let (head, lines) = tagedit::save_summary(&out);
                    let clean = out.iter().all(|o| o.ok && o.message.is_empty());
                    self.stage = Stage::Done(head, lines);
                    finished = Some(clean);
                }
            }
        }
        finished
    }

    /// Draw the window; `keys`: whether Esc and Enter belong to it this frame (not
    /// while the MusicBrainz window of Acquire Metadata… is open over it).  2.6 (1e): the
    /// player draws what is not the tags: `extra(ui, tab)` draws the Cover, File and Lyrics
    /// tabs, and on Song info the rows under the fields (the song's equalizer).
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        pal: &Palette,
        cfg: &Settings,
        keys: bool,
        extra: &mut dyn FnMut(&mut egui::Ui, PropTab),
    ) -> Outcome {
        let saved = self.poll();
        self.tick();
        self.map_only = cfg.genre_map_only;
        // 2.6 (1as): Save and Go On: the next song once the save has finished cleanly
        if let Some(dir) = self.step_after_save.take() {
            match saved {
                Some(true) => self.step_to = Some(((self.at as i64 + dir as i64) as usize, dir)),
                Some(false) => {}
                None => self.step_after_save = Some(dir),
            }
        }
        let mut result = match saved {
            Some(close) => Outcome::Saved { close },
            None => Outcome::Open,
        };
        let mut close = false;
        let mut open = true;
        self.watch_x = None;
        let n = self.paths.len();
        // the tab's content scrolls when it is taller than the screen allows
        let body_max = (ctx.content_rect().height() - 250.0).max(200.0);
        // APK 1.1: on a phone, the tag sheet (`phonetags.rs`), without the title bar
        let phone = crate::phone::is_phone(ctx);
        let mut window = egui::Window::new(i18n::tr(TITLE))
            .id(egui::Id::new(WINDOW_ID))
            .title_bar(!phone)
            .collapsible(false)
            .resizable([true, true])
            .default_width(620.0)
            .min_width(540.0) // 2.5: room for All Tags… and Tag Tools… beside Acquire Metadata…
            .pivot(Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .open(&mut open)
            .phone_sheet(ctx);
        if phone {
            window = window.frame(phonetags::frame(pal)).vscroll(false);
        }
        window.show(ctx, |ui| {
                let editing = self.stage == Stage::Editing;
                if phone && !matches!(self.stage, Stage::Done(..)) {
                    close |= self.phone_sheet_ui(ui, pal, cfg, extra);
                    return;
                }
                ui.label(RichText::new(&self.heading).font(crate::look::title(18.0)).color(pal.text));
                if !self.subheading.is_empty() {
                    ui.label(RichText::new(&self.subheading).color(pal.secondary));
                }
                ui.add_space(8.0);
                if let Stage::Done(head, lines) = &self.stage {
                    // `tagedit::save_summary()`'s English texts, translated when shown
                    ui.label(RichText::new(tr_text(head)).strong());
                    for l in lines {
                        ui.label(tr_text(l));
                    }
                    ui.add_space(8.0);
                    if ui.button(tr!("Close")).clicked() || (keys && ui.input(|i| i.key_pressed(egui::Key::Escape))) {
                        close = true;
                    }
                    return;
                }
                // 2.6 (1e): the tabs, in the look of the Equalizer window's Graphic / Parametric
                let labels: Vec<&str> = PropTab::ALL.iter().map(|(_, l)| i18n::tr(l)).collect();
                let at = PropTab::ALL.iter().position(|(t, _)| *t == self.tab).unwrap_or(0);
                if let Some(i) = crate::style::segmented(ui, "properties-tabs", &labels, at, false) {
                    self.tab = PropTab::ALL[i].0;
                }
                ui.add_space(10.0);
                egui::ScrollArea::vertical()
                    .id_salt(("properties-tab", at))
                    .max_height(body_max)
                    .auto_shrink([false, true])
                    .show(ui, |ui| match self.tab {
                        PropTab::Info => self.info_tab(ui, pal, n, editing, extra),
                        tab => extra(ui, tab),
                    });
                // 2.6 (1as): Previous or Next with unsaved changes asks first
                if let Some(dir) = self.ask_step.filter(|_| editing) {
                    ui.add_space(6.0);
                    ui.label(RichText::new(i18n::tr(UNSAVED)).color(pal.text));
                    ui.horizontal(|ui| {
                        if ui.button(RichText::new(tr!("Save and Go On")).strong()).clicked() {
                            self.ask_step = None;
                            if !self.save(ctx, cfg) {
                                self.step_to = Some(((self.at as i64 + dir as i64) as usize, dir));
                            } else if self.saving() {
                                self.step_after_save = Some(dir);
                            }
                        }
                        if ui.button(tr!("Discard Changes")).clicked() {
                            self.ask_step = None;
                            self.step_to = Some(((self.at as i64 + dir as i64) as usize, dir));
                        }
                        if ui.button(tr!("Stay Here")).clicked() {
                            self.ask_step = None;
                        }
                    });
                }
                ui.add_space(10.0);
                // 2.6 (1e): Previous, the place and Next at the bottom left (1as), OK (filled with
                // the accent colour) and Cancel at the bottom right
                self.step_rects = [None, None];
                let mut asked = None;
                ui.horizontal(|ui| {
                    let saving = self.saving();
                    if self.list.len() > 1 {
                        let prev = crate::style::flat_button(ui, tr!("Previous"), editing && self.can_step(-1));
                        let place = tr!("{n} of {total}", n = self.at + 1, total = self.list.len());
                        ui.label(RichText::new(place).color(pal.secondary));
                        let next = crate::style::flat_button(ui, tr!("Next"), editing && self.can_step(1));
                        self.step_rects = [Some(prev.rect), Some(next.rect)];
                        if prev.clicked() {
                            asked = Some(-1);
                        }
                        if next.clicked() {
                            asked = Some(1);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let ok = crate::style::primary_button(ui, tr!("OK"), editing);
                        self.ok_rect = Some(ok.rect);
                        if ok.clicked() || (keys && editing && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                            if !self.save(ctx, cfg) {
                                close = true;
                            }
                        }
                        if crate::style::flat_button(ui, tr!("Cancel"), !saving).clicked()
                            || (keys && !saving && ui.input(|i| i.key_pressed(egui::Key::Escape)))
                        {
                            close = true;
                        }
                    });
                });
                if let Some(dir) = asked {
                    self.step(dir);
                }
            });
        // 2.5: the title bar's X does what Cancel does (and Close after saving); while a save
        // runs it does nothing, as the window's own buttons then
        if !open && !self.saving() {
            close = true;
        }
        if close {
            self.stop_watch();
            result = match result {
                Outcome::Saved { .. } => Outcome::Saved { close: true },
                _ => Outcome::Closed,
            };
        }
        result
    }

    /// The Song info tab: the fields with their Search buttons, the player's rows under them
    /// (`extra`: the song's equalizer), the notes, and Acquire Metadata…, All Tags… and Tag
    /// Tools… (2.6, 1e: in the tab, the bottom row holds Previous, Next, OK and Cancel).
    fn info_tab(&mut self, ui: &mut egui::Ui, pal: &Palette, n: usize, editing: bool, extra: &mut dyn FnMut(&mut egui::Ui, PropTab)) {
        match &self.stage {
            Stage::Reading => {
                let text = if n == 1 {
                    tr!("Reading the information of 1 song…").to_string()
                } else {
                    tr!("Reading the information of {n} songs…", n = realhires::stats::thousands(n as i64))
                };
                ui.label(RichText::new(text).color(pal.secondary));
            }
            Stage::Saving(i, total) => {
                let text = tr!("Saving {i} of {n}…", i = (i + 1).min(*total), n = total);
                ui.label(RichText::new(text).color(pal.secondary));
            }
            _ => {}
        }
        let mut search = None;
        let watching = self.watch.as_ref().map(|w| w.field);
        let flash = self.filled.filter(|(_, t)| t.elapsed() < FLASH);
        egui::Grid::new("edit-info-fields").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
            // 2.40.0: the name, the field and its Search button are centred on one line of this
            // height, at the top of the row: the grid centred the name on the whole row, so with
            // a hint or a checkbox under the field it stood between two fields
            let line = ui.spacing().interact_size.y.max(SEARCH_BUTTON).max(ui.text_style_height(&egui::TextStyle::Body) + 4.0);
            let middle = egui::Layout::left_to_right(egui::Align::Center);
            for (i, f) in FIELDS.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.allocate_ui_with_layout(egui::vec2(0.0, line), middle, |ui| {
                        ui.set_min_height(line);
                        self.field_rects[i].0 = ui.add(egui::Label::new(i18n::tr(tagedit::label(f))).extend()).rect;
                    });
                });
                ui.vertical(|ui| {
                    let field = ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), line), middle, |ui| {
                        ui.set_min_height(line);
                        // the fields grow with the window (the grid's last column takes the rest),
                        // with room for the Search button at their right end
                        let width = (ui.available_width() - 32.0).max(MIN_FIELD);
                        let mut edit = egui::TextEdit::singleline(&mut self.text[i]).desired_width(width);
                        if self.initial[i].is_none() {
                            edit = edit.hint_text(i18n::tr(SEVERAL));
                        }
                        let r = ui.add_enabled(editing, edit);
                        self.field_rects[i].1 = r.rect;
                        // the cursor starts in Title for one song, in Album for an album
                        let first = if n == 1 { "title" } else { "album" };
                        if editing && !self.focus_done && *f == first {
                            r.request_focus();
                            self.focus_done = true;
                        }
                        // a field just filled in from the clipboard flashes in the accent colour
                        if let Some((_, t)) = flash.filter(|(fi, _)| *fi == i) {
                            let a = 1.0 - t.elapsed().as_secs_f32() / FLASH.as_secs_f32();
                            let p = ui.painter();
                            p.rect_filled(r.rect, CornerRadius::same(4), pal.accent.gamma_multiply(0.30 * a));
                            p.rect_stroke(r.rect, CornerRadius::same(4), Stroke::new(2.0, pal.accent.gamma_multiply(a)), egui::StrokeKind::Outside);
                            ui.ctx().request_repaint();
                        }
                        // 2.3: search the web for this field ("Search the web for the composer")
                        let tip = tr!("Search the web for the {field}", field = tagedit::search_name(f, i18n::language()));
                        let b = icons::button(ui, Icon::Search, SEARCH_BUTTON, watching == Some(i), editing, &tip);
                        self.search_rects[i] = b.rect;
                        if b.clicked() {
                            search = Some(i);
                        }
                        r
                    });
                    // 2.9 (item 11): the genre map's names for the genre typed, Did you mean,
                    // and the optional rule to take only genres on the map
                    if *f == "genre" && editing {
                        let text = self.text[i].clone();
                        // 2.9.1: floating under the field, as on the Song Map, so the rows
                        // below never move when it shows or hides (a click on the checkbox
                        // under it used to land where the checkbox had been)
                        let pos = field.inner.rect.left_bottom() + egui::vec2(0.0, 2.0);
                        let help = &mut self.genre_help;
                        let picked = egui::Area::new(field.inner.id.with("genre-help"))
                            .order(egui::Order::Foreground)
                            .fixed_pos(pos)
                            .show(ui.ctx(), |ui| help.ui(ui, pal, &text, &field.inner))
                            .inner;
                        if let Some(new) = picked {
                            self.text[i] = new;
                        }
                    }
                    let h = tagedit::hint(f);
                    if !h.is_empty() {
                        ui.label(RichText::new(i18n::tr(h)).small().color(pal.secondary));
                    }
                    if *f == "genre" {
                        let mut on = self.map_only;
                        let c = ui.add_enabled(editing, egui::Checkbox::new(&mut on, tr!("Only allow genres on the genre map")));
                        if c.changed() {
                            self.map_only = on;
                            self.set_map_only = Some(on);
                        }
                    }
                    // what is under a field stands nearer to it than to the next one
                    if !h.is_empty() || *f == "genre" {
                        ui.add_space(4.0);
                    }
                });
                ui.end_row();
            }
        });
        if let Some(i) = search {
            self.search(i);
        }
        if !self.note.is_empty() {
            ui.add_space(4.0);
            let mut stop = false;
            ui.horizontal(|ui| {
                ui.label(RichText::new(&self.note).small().color(pal.secondary));
                // 2.5: while the clipboard is watched, a small X ends the wait at once
                if self.watch.is_some() {
                    let b = icons::button(ui, Icon::Close, 18.0, false, true, i18n::tr(STOP_WATCHING));
                    self.watch_x = Some(b.rect);
                    stop = b.clicked();
                }
            });
            if stop {
                self.stop_watch();
            }
        }
        if !self.error.is_empty() {
            ui.add_space(4.0);
            // `tagedit::check_changes()`'s English message, translated when shown
            ui.label(RichText::new(tr_text(&self.error)).color(egui::Color32::from_rgb(0xe0, 0x30, 0x30)));
        }
        // 2.6 (1e): the song's own equalizer (drawn by the player)
        ui.add_space(8.0);
        extra(ui, PropTab::Info);
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let saving = self.saving();
            // 2.3: the MusicBrainz window for the same songs
            if crate::style::flat_button(ui, tr!("Acquire Metadata…"), !saving).clicked() {
                self.acquire = true;
            }
            // 2.5: every tag of the file (one song), and the Tag Tools window for the songs
            if n == 1 && crate::style::flat_button(ui, tr!("All Tags…"), !saving).clicked() {
                self.all_tags = true;
            }
            // (not on a phone: Tag Tools is the desktop's, APK 1.2)
            if !crate::phone::is_phone(ui.ctx()) && crate::style::flat_button(ui, tr!("Tag Tools…"), !saving).clicked() {
                self.tag_tools = true;
            }
        });
    }
}

/// Read the songs' tags with ffprobe in a thread (`again`: after another window wrote them;
/// `comment`: APK 1.1's tag sheet shows the comment, read first).
fn read_tags(ctx: &egui::Context, paths: Vec<String>, tx: mpsc::Sender<Msg>, again: bool, comment: bool) {
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new().name("edit-info-read".into()).spawn(move || {
        if comment {
            let mut values: Vec<String> = paths.iter().map(|p| tagedit::clean_value(&tagedit::read_comment(p))).collect();
            values.sort();
            values.dedup();
            let common = match values.len() {
                0 => Some(String::new()),
                1 => values.pop(),
                _ => None,
            };
            let _ = tx.send(Msg::Comment(common, again));
        }
        let tags = paths.iter().map(|p| realhires::probe::probe(p).map(|i| i.tags).unwrap_or_default()).collect();
        let _ = tx.send(if again { Msg::Reread(tags) } else { Msg::Read(tags) });
        ctx.request_repaint();
    });
}

enum JobMsg {
    Progress(usize, usize),
    Saved(Vec<TagOutcome>),
}

/// Renaming a genre, composer or year, or merging genres (2.1): `tagedit::rename_group()`
/// writes the new name into every file in a thread; the window shows how far it is, then
/// the outcome as Edit Info does (`tagedit::save_summary()`, files that could not be
/// changed included).  The player reads the library again when it is done.
pub struct RenameJob {
    pub title: String,
    pub kind: &'static str,
    pub name: String,
    pub paths: Vec<String>,
    rx: Receiver<JobMsg>,
    progress: (usize, usize),
    pub outcomes: Option<Vec<TagOutcome>>,
    reported: bool,
}

impl RenameJob {
    /// `values`: for genres and (2.9.1) composers, each song's new field (2.6, 1d: only the
    /// genre renamed changes in a field of several); empty for years.
    pub fn new(ctx: &egui::Context, title: String, kind: &'static str, paths: Vec<String>, values: Vec<String>, name: String, cfg: Settings) -> Self {
        let (list, new) = (paths.clone(), name.clone());
        Self::start(ctx, title, kind, paths, name, move |progress| {
            if (kind == "genres" || kind == "composers") && values.len() == list.len() {
                let items: Vec<(String, String)> = list.iter().cloned().zip(values).collect();
                tagedit::rename_fields(kind, &items, Some(&cfg), progress)
            } else {
                tagedit::rename_group(kind, &list, &new, Some(&cfg), progress)
            }
        })
    }

    /// 2.6 (1o): renaming or merging artists, album artists or albums: each song of `items`
    /// gets its own changes (`musiclib::artist_changes()`, `merged_album_changes()`).
    pub fn with_items(ctx: &egui::Context, title: String, kind: &'static str, items: Vec<(String, Changes)>, name: String, cfg: Settings) -> Self {
        let paths = items.iter().map(|(p, _)| p.clone()).collect();
        Self::start(ctx, title, kind, paths, name, move |progress| tagedit::save_tags_each(&items, Some(&cfg), progress))
    }

    fn start(
        ctx: &egui::Context,
        title: String,
        kind: &'static str,
        paths: Vec<String>,
        name: String,
        work: impl FnOnce(Box<dyn FnMut(usize, usize, &str)>) -> Vec<TagOutcome> + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let ctx2 = ctx.clone();
        let _ = std::thread::Builder::new().name("rename-group".into()).spawn(move || {
            let progress_tx = tx.clone();
            let ctx3 = ctx2.clone();
            let progress = move |i, n, _: &str| {
                let _ = progress_tx.send(JobMsg::Progress(i, n));
                ctx3.request_repaint();
            };
            let out = work(Box::new(progress));
            let _ = tx.send(JobMsg::Saved(out));
            ctx2.request_repaint();
        });
        let n = paths.len();
        RenameJob { title, kind, name, paths, rx, progress: (0, n), outcomes: None, reported: false }
    }

    pub fn done(&self) -> bool {
        self.outcomes.is_some()
    }

    /// Draw the window; (still open, the files were just written).
    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette) -> (bool, bool) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                JobMsg::Progress(i, n) => self.progress = (i, n),
                JobMsg::Saved(out) => self.outcomes = Some(out),
            }
        }
        let finished = self.outcomes.is_some() && !self.reported;
        if finished {
            self.reported = true;
        }
        let mut close = false;
        let mut open = true;
        let n = self.paths.len();
        // "Giving 3 songs the genre “Jazz”", whole sentences per grouping (as the Python app's)
        let (one, many) = match self.kind {
            "genres" => (n_!("Giving 1 song the genre “{name}”"), n_!("Giving {n} songs the genre “{name}”")),
            "composers" => (n_!("Giving 1 song the composer “{name}”"), n_!("Giving {n} songs the composer “{name}”")),
            // 2.6 (1o)
            "artists" | "album_artists" => (n_!("Giving 1 song the artist “{name}”"), n_!("Giving {n} songs the artist “{name}”")),
            "albums" => (n_!("Giving 1 song the album “{name}”"), n_!("Giving {n} songs the album “{name}”")),
            "tags" => (n_!("Changing the tags of 1 song"), n_!("Changing the tags of {n} songs")), // 2.56
            _ => (n_!("Giving 1 song the year “{name}”"), n_!("Giving {n} songs the year “{name}”")),
        };
        let heading = i18n::fill(
            i18n::tr(if n == 1 { one } else { many }),
            &[("n", realhires::stats::thousands(n as i64)), ("name", self.name.clone())],
        );
        egui::Window::new(self.title.clone())
            .id(egui::Id::new("player-rename-job"))
            
            .collapsible(false)
            .resizable(false)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .phone_page(ctx, &mut open, self.title.clone())
            .show(ctx, |ui| {
                crate::phone::max_width(ui, 460.0);
                ui.label(RichText::new(heading).strong());
                ui.add_space(6.0);
                match &self.outcomes {
                    None => {
                        let (i, total) = self.progress;
                        let text = tr!(
                            "Saving {i} of {n}…",
                            i = realhires::stats::thousands((i + 1).min(total.max(1)) as i64),
                            n = realhires::stats::thousands(total as i64)
                        );
                        ui.label(RichText::new(text).color(pal.secondary));
                        ui.add(egui::ProgressBar::new(if total > 0 { i as f32 / total as f32 } else { 0.0 }));
                    }
                    Some(out) => {
                        // `tagedit::save_summary()`'s English texts, translated when shown
                        let (head, lines) = tagedit::save_summary(out);
                        ui.label(tr_text(&head));
                        for l in lines.iter().take(12) {
                            ui.label(RichText::new(tr_text(l)).color(pal.secondary));
                        }
                        if lines.len() > 12 {
                            let more = realhires::stats::thousands((lines.len() - 12) as i64);
                            ui.label(RichText::new(tr!("… and {n} more.", n = more)).color(pal.secondary));
                        }
                        ui.add_space(6.0);
                        if ui.button(tr!("Close")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            close = true;
                        }
                    }
                }
            });
        // 2.5: the title bar's X is Close; while the files are being written the window stays
        if !open && self.outcomes.is_some() {
            close = true;
        }
        (!close, finished)
    }
}
