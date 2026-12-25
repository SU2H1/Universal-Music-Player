//! 2.6 (1s): what runs in the background, at the bottom left of the sidebar on every page.
//!
//! The most important job (the library update, then the lyrics window's download, the scan's
//! lyrics, the MusicBrainz lookup, the mood analysis, the loudness measurement and, since
//! 2.33, the artist photos and album information looked up in the background, and since 2.50.4
//! fake songs being fixed) is drawn as
//! a line of text over a thin progress bar, with × to stop it; when more run, "+2 more" opens
//! a small panel above it that lists every job with its own bar and Cancel button.  A job
//! that just ended says what it did for a few seconds (a note: no bar, no ×).

use std::sync::atomic::Ordering;
use std::time::Duration;

use egui::{vec2, Rect, RichText, Ui};
use realhires::tr;

use crate::icons::{self, Icon};
use crate::look::Palette;
use crate::player::{Page, Player};

/// Which job a row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Library,
    /// the Download synced lyrics window's songs (Get lyrics, an album's, the library's)
    Lyrics,
    /// "Download lyrics while scanning"
    ScanLyrics,
    MusicBrainz,
    Moods,
    Loudness,
    /// 2.33: artist photos and album and artist descriptions, looked up in the background
    WebInfo,
    /// 2.8 (item 15): "Version X is out", Update now's download, how the last update went
    Update,
    /// 2.8 (item 13): data from another computer in a library folder, Export/Import My Data
    LibraryData,
    /// 2.8 (item 18): a listening service that wants the user to sign in again, a sign-in that worked
    Scrobbling,
    /// 2.30 (issue #13 1bk): the Rip Audio CD window, minimized (a click opens it again)
    Rip,
    /// 2.43: songs being copied to a phone (`phonesend.rs`)
    Transfer,
    /// 2.45: a phone was connected by USB (`phonesend.rs`)
    Phone,
    /// 2.50.4: fake songs fixed in the background (`autofix.rs`)
    Fix,
    /// 2.56: what an add-on is doing (`addoncalls.rs`), by its place among them
    Addon(usize),
}

/// One row of the area.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub kind: JobKind,
    pub text: String,
    /// the share done, for the thin bar (None: no bar)
    pub fraction: Option<f32>,
    /// whether × or Cancel can stop it
    pub stop: bool,
}

impl Job {
    /// A summary shown for a moment after a job ended (or the MusicBrainz lookup's last
    /// answer): no bar and nothing to stop.
    pub fn is_note(&self) -> bool {
        self.fraction.is_none() && !self.stop
    }

    /// Whether a click on its text opens where it can be followed (`Player::open_job()`).
    fn opens(&self) -> bool {
        !matches!(self.kind, JobKind::Library | JobKind::MusicBrainz | JobKind::Loudness | JobKind::WebInfo | JobKind::Addon(_))
    }

    fn stop_tip(&self) -> String {
        match self.kind {
            JobKind::Library => tr!("Stop updating the library (the songs read so far are kept; the rest are read at the next update)").into(),
            JobKind::Lyrics => tr!("Stop downloading lyrics (lyrics saved so far are kept)").into(),
            JobKind::ScanLyrics => tr!("Stop downloading lyrics (the scan goes on)").into(),
            JobKind::MusicBrainz => tr!("Stop getting song information from MusicBrainz").into(),
            JobKind::Moods => tr!("Stop analysing moods (they carry on after the next library update)").into(),
            JobKind::Loudness => tr!("Stop measuring loudness (it carries on after the next library update)").into(),
            JobKind::WebInfo => {
                tr!("Stop getting artist photos and album information (it carries on after the next library update)")
                    .into()
            }
            JobKind::Update => tr!("Hide this until the next start (a download stops)").into(),
            JobKind::LibraryData => tr!("Hide this (Settings → Library shows the data from another computer again)").into(),
            JobKind::Scrobbling => tr!("Hide this (Settings → Scrobbling shows your services)").into(),
            JobKind::Rip => tr!("Close the Rip Audio CD window").into(),
            JobKind::Phone => tr!("Hide this until the phone is connected again (Network shows it too)").into(),
            JobKind::Transfer | JobKind::Fix if self.fraction.is_none() => tr!("Hide this").into(),
            JobKind::Fix => tr!("Stop fixing (the songs fixed so far stay fixed)").into(),
            JobKind::Addon(_) => tr!("Stop this (the add-on ends it)").into(),
            JobKind::Transfer => tr!("Stop copying (the songs copied so far stay on the phone)").into(),
        }
    }
}

/// Where the area was drawn last (tests click them): the bottom row first, then the panel's
/// rows, each with its text and its × or Cancel; and "+N more".
#[derive(Clone, Debug, Default)]
pub struct JobHits {
    pub rows: Vec<(JobKind, Rect, Option<Rect>)>,
    pub more: Option<Rect>,
}

impl Player {
    /// The jobs that run, most important first, then the notes of jobs that just ended.
    pub fn jobs(&self) -> Vec<Job> {
        let mut jobs = vec![];
        if let Some((done, total)) = self.lib_progress {
            jobs.push(Job {
                kind: JobKind::Library,
                text: self.library_status().unwrap_or_default(),
                fraction: (total > 0).then(|| done as f32 / total as f32),
                stop: !self.lib_stop.load(Ordering::Relaxed),
            });
        }
        let lyrics = |kind, p: Option<crate::app::LyricsProgress>| {
            p.map(|p| Job { kind, text: p.text, fraction: p.fraction, stop: p.stop })
        };
        jobs.extend(lyrics(JobKind::Lyrics, self.scanner.window_lyrics_progress()));
        jobs.extend(lyrics(JobKind::ScanLyrics, self.scanner.lyrics_progress()));
        match self.mb_progress {
            Some((i, n)) if i < n => jobs.push(Job {
                kind: JobKind::MusicBrainz,
                text: tr!(
                    "Getting song information from MusicBrainz: {i} of {n} albums",
                    i = realhires::stats::thousands(i as i64 + 1),
                    n = realhires::stats::thousands(n as i64)
                ),
                fraction: Some(i as f32 / n as f32),
                stop: !self.mb_stop.load(Ordering::Relaxed),
            }),
            None if !self.mb_summary.is_empty() => jobs.push(Job {
                kind: JobKind::MusicBrainz,
                text: realhires::i18n::tr_text(&self.mb_summary),
                fraction: None,
                stop: false,
            }),
            _ => {}
        }
        if let (Some(text), Some((i, n))) = (self.mood_status_line(), self.moods.progress) {
            jobs.push(Job {
                kind: JobKind::Moods,
                text,
                fraction: Some(i as f32 / n.max(1) as f32),
                stop: !self.moods.stop.load(Ordering::Relaxed),
            });
        }
        if let (Some(text), Some((i, n))) = (self.loudness_status_line(), self.audio.progress) {
            jobs.push(Job {
                kind: JobKind::Loudness,
                text,
                fraction: Some(i as f32 / n.max(1) as f32),
                stop: !self.audio.stop.load(Ordering::Relaxed),
            });
        }
        if let Some((i, n)) = self.webinfo_progress() {
            jobs.push(Job {
                kind: JobKind::WebInfo,
                text: tr!(
                    "Getting artist photos and album information: {i} of {n}",
                    i = realhires::stats::thousands((i + 1).min(n) as i64),
                    n = realhires::stats::thousands(n as i64)
                ),
                fraction: Some(i as f32 / n as f32),
                stop: true,
            });
        }
        if let Some((text, fraction)) = self.updates.row(crate::phone::is_phone(&self.ctx)) {
            jobs.push(Job { kind: JobKind::Update, text, fraction, stop: true });
        }
        if let Some(text) = self.libdata.row() {
            let busy = self.libdata.exporting() || self.libdata.importing();
            jobs.push(Job { kind: JobKind::LibraryData, text, fraction: None, stop: !busy });
        }
        if let Some(text) = self.scrobble.row() {
            jobs.push(Job { kind: JobKind::Scrobbling, text, fraction: None, stop: true });
        }
        if let Some((text, fraction)) = self.rip_win.as_ref().and_then(|w| w.job_row()) {
            // while it rips: its bar, and no × (Stop is in the window); after: × closes it
            jobs.push(Job { kind: JobKind::Rip, text, fraction, stop: fraction.is_none() });
        }
        jobs.extend(self.fix_job()); // 2.50.4
        jobs.extend(self.phone_job()); // 2.43
        jobs.extend(self.plugged_job()); // 2.45
        jobs.extend(self.addon_jobs()); // 2.56
        // the jobs that run before the notes, each group in the order above
        jobs.sort_by_key(|j| j.is_note());
        jobs
    }

    /// × or Cancel on a job: it stops, and what it did so far is kept.
    pub fn stop_job(&mut self, kind: JobKind) {
        match kind {
            JobKind::Library => self.lib_stop.store(true, Ordering::Relaxed),
            JobKind::Lyrics => self.scanner.stop_window_lyrics(),
            JobKind::ScanLyrics => self.scanner.stop_scan_lyrics(),
            JobKind::MusicBrainz => self.mb_stop.store(true, Ordering::Relaxed),
            JobKind::Moods => self.stop_moods(),
            JobKind::Loudness => self.stop_loudness(),
            JobKind::WebInfo => self.webinfo_stop_background(),
            JobKind::Update => {
                if self.updates.downloading() {
                    self.stop_update();
                } else if self.updates.notice && crate::phone::is_phone(&self.ctx) {
                    self.update_later();
                } else {
                    self.updates.done = None;
                }
            }
            JobKind::LibraryData => {
                if !self.libdata.hidden && !self.libdata.found.is_empty() {
                    self.libdata.hidden = true;
                } else {
                    self.libdata.message = None;
                }
            }
            JobKind::Scrobbling => {
                if self.scrobble.note.is_some() {
                    self.scrobble.note = None;
                } else {
                    self.scrobble.row_hidden = true;
                }
            }
            JobKind::Rip => {
                if !self.rip_win.as_ref().is_some_and(|w| w.busy()) {
                    self.rip_win = None;
                }
            }
            JobKind::Transfer => self.phone_job_stop(),
            JobKind::Phone => self.plugged_seen(false),
            JobKind::Fix => self.fix_job_stop(),
            JobKind::Addon(i) => self.stop_addon_job(i),
        }
    }

    /// A click on a job's text: where it can be followed (the lyrics window, the Quality
    /// Check page for the scan's lyrics, the Moods page).
    fn open_job(&mut self, kind: JobKind) {
        match kind {
            JobKind::Lyrics => {
                let ctx = self.ctx.clone();
                self.scanner.show_lyrics_window(&ctx);
            }
            JobKind::ScanLyrics => self.go(Page::Quality),
            JobKind::Moods => self.go(Page::Moods),
            JobKind::Update => {
                if self.updates.newer().is_some() {
                    self.updates.window = true;
                }
            }
            JobKind::LibraryData => {
                if !self.libdata.hidden && !self.libdata.found.is_empty() {
                    self.open_library_data();
                }
            }
            JobKind::Scrobbling => {
                self.scrobble.note = None;
                self.open_scrobbling_settings();
            }
            JobKind::Rip => {
                if let Some(w) = self.rip_win.as_mut() {
                    w.minimized = false;
                }
            }
            JobKind::Transfer => {
                if let Some(s) = &self.phones.sending {
                    let key = crate::phonesend::phone_key(&s.location);
                    self.go(Page::Network(key));
                }
            }
            JobKind::Phone => self.plugged_seen(true),
            JobKind::Fix => self.fix_job_open(),
            JobKind::Library | JobKind::MusicBrainz | JobKind::Loudness | JobKind::WebInfo | JobKind::Addon(_) => {}
        }
    }

    /// The area, drawn bottom-up at the foot of the sidebar: the bar, the text with its ×, and
    /// "+N more" above them when other jobs run.
    pub(crate) fn jobs_area(&mut self, ui: &mut Ui, pal: &Palette) {
        let jobs = self.jobs();
        let mut hits = JobHits::default();
        self.lyrics_row_hits = None;
        let Some(first) = jobs.first().cloned() else {
            self.job_hits = hits;
            return;
        };
        if jobs.iter().any(|j| j.is_note() || j.kind == JobKind::Lyrics) {
            ui.ctx().request_repaint_after(Duration::from_millis(500)); // notes go by themselves
        }
        let w = ui.available_width() - 8.0;
        if let Some(f) = first.fraction {
            bar(ui, pal, w, f);
            ui.add_space(2.0);
        }
        let (text, x) = self.job_row(ui, pal, &first, w, true);
        hits.rows.push((first.kind, text, x));
        if first.kind == JobKind::ScanLyrics {
            self.lyrics_row_hits = Some((text, x)); // 2.6 (1y)
        }
        if jobs.len() > 1 {
            let label = tr!("+{n} more", n = jobs.len() - 1);
            let more = ui
                .horizontal(|ui| {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(label).small().color(pal.accent)).sense(egui::Sense::click()))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(tr!("Everything that runs in the background"))
                })
                .inner;
            hits.more = Some(more.rect);
            let width = (w + 8.0).max(260.0);
            let mut rows = vec![];
            egui::Popup::from_toggle_button_response(&more)
                .align(egui::RectAlign::TOP_START)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .width(width)
                .show(|ui| {
                    ui.set_width(width - 16.0);
                    ui.label(RichText::new(tr!("Running in the background")).strong().color(pal.text));
                    ui.add_space(4.0);
                    for (i, job) in jobs.iter().enumerate() {
                        if i > 0 {
                            ui.separator();
                        }
                        let (text, cancel) = self.panel_row(ui, pal, job, width - 16.0);
                        rows.push((job.kind, text, cancel));
                    }
                });
            hits.rows.extend(rows);
        }
        self.job_hits = hits;
        ui.add_space(4.0);
    }

    /// The bottom row's text and × (`bottom`: the text is drawn small and secondary).
    fn job_row(&mut self, ui: &mut Ui, pal: &Palette, job: &Job, w: f32, bottom: bool) -> (Rect, Option<Rect>) {
        let mut hits = (Rect::NOTHING, None);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            let text_w = if job.stop { w - 22.0 } else { w };
            let opens = job.opens();
            let label = ui
                .scope(|ui| {
                    ui.set_max_width(text_w);
                    let text = RichText::new(&job.text).small().color(if bottom { pal.secondary } else { pal.text });
                    ui.add(egui::Label::new(text).wrap().sense(egui::Sense::click()))
                })
                .inner;
            let label = if opens { label.on_hover_cursor(egui::CursorIcon::PointingHand) } else { label };
            hits.0 = label.rect;
            if label.clicked() && opens {
                self.open_job(job.kind);
            }
            if job.stop {
                ui.add_space((text_w - label.rect.width()).max(0.0));
                let x = icons::button(ui, Icon::Close, 18.0, false, true, &job.stop_tip());
                hits.1 = Some(x.rect);
                if x.clicked() {
                    self.stop_job(job.kind);
                }
            }
        });
        hits
    }

    /// A row of the panel: the text, its bar and Cancel.
    fn panel_row(&mut self, ui: &mut Ui, pal: &Palette, job: &Job, w: f32) -> (Rect, Option<Rect>) {
        let mut hits = (Rect::NOTHING, None);
        ui.horizontal(|ui| {
            let cancel_w = if job.stop { 70.0 } else { 0.0 };
            let opens = job.opens();
            let label = ui
                .scope(|ui| {
                    ui.set_max_width(w - cancel_w);
                    ui.add(egui::Label::new(RichText::new(&job.text).color(pal.text)).wrap().sense(egui::Sense::click()))
                })
                .inner;
            let label = if opens { label.on_hover_cursor(egui::CursorIcon::PointingHand) } else { label };
            hits.0 = label.rect;
            if label.clicked() && opens {
                self.open_job(job.kind);
            }
            if job.stop {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let b = crate::style::flat_button(ui, tr!("Cancel"), true).on_hover_text(job.stop_tip());
                    hits.1 = Some(b.rect);
                    if b.clicked() {
                        self.stop_job(job.kind);
                    }
                });
            }
        });
        if let Some(f) = job.fraction {
            ui.add_space(2.0);
            bar(ui, pal, w - 8.0, f);
        }
        hits
    }
}

/// The thin progress bar of a job.
fn bar(ui: &mut Ui, pal: &Palette, w: f32, f: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(w, 3.0), egui::Sense::hover());
    let rect = rect.translate(vec2(4.0, 0.0));
    ui.painter().rect_filled(rect, 1.5, pal.separator);
    let mut done = rect;
    done.set_width((rect.width() * f.clamp(0.0, 1.0)).max(2.0));
    ui.painter().rect_filled(done, 1.5, pal.accent);
}
