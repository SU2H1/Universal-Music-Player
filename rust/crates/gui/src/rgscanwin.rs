//! The ReplayGain Scan window (2.18, issue #13 item 5): the scanner of `realhires::rgscan`
//! for the songs of a song's, an album's, a group's or a selection's menu, or for the
//! whole library (Settings → Playback).  It measures the songs at once (up to four at a
//! time, using the loudness the library already knows for unchanged songs), shows each
//! song's loudness, track gain and peak and album gain and peak (**Album gain**: the
//! albums by their tags, or all the songs as one album, worked out again at once when it
//! is changed), and then **Write to Files** writes them into the songs, or **Remove
//! ReplayGain Tags** takes them out.  Each row then says what happened, and the library
//! reads the written songs again.  The window cannot be closed while it writes; closed
//! while it measures, the measuring stops.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use egui::{pos2, vec2, Align2, CornerRadius, Rect, RichText, Sense, Ui};
use realhires::i18n::{tr_name, tr_text};
use realhires::musiclib::Track;
use realhires::replaygain::{self, Measured};
use realhires::rgscan::{self, Gains, Written};
use realhires::settings::Settings;
use realhires::tr;

use crate::look::{self, Palette};
use crate::pages::{elided, pill_button};
use crate::player::Player;
use crate::phone::PhonePage;

pub const WINDOW_ID: &str = "player-replaygain-scan";
const ROW_H: f32 = 24.0;
/// Songs measured at the same time.
pub const JOBS: usize = 4;

enum Msg {
    Measured(usize, Result<Measured, String>),
    MeasuringDone,
    Writing(usize, usize),
    Written(Vec<Written>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Measuring,
    Ready,
    /// (done, total)
    Writing(usize, usize),
    Done,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Waiting,
    Measured,
    /// the reason (the core's sentence, translated when shown)
    Failed(String),
    Written,
    Removed,
}

pub struct Row {
    pub track: Track,
    pub measured: Option<Measured>,
    pub status: Status,
}

pub struct RgScan {
    pub heading: String,
    pub rows: Vec<Row>,
    /// Album gain: all the songs as one album (else the albums by their tags)
    pub one_album: bool,
    pub stage: Stage,
    /// each row's gains for `one_album` (`rgscan::plan()`), made again when it changes
    pub plan: Vec<Option<Gains>>,
    planned: Option<bool>,
    /// the last Write or Remove removed the tags
    pub removed: bool,
    rx: Receiver<Msg>,
    stop: Arc<AtomicBool>,
    pub selected: Option<usize>,
    /// where its buttons were drawn (for the tests)
    pub write_rect: Rect,
    pub remove_rect: Rect,
}

/// "−9.52 LUFS".
pub fn lufs_text(lufs: f64) -> String {
    format!("{:.2} LUFS", lufs).replace('-', "−")
}

/// A gain or a peak as the table shows it ("" when there is none).
fn gain_cell(db: Option<f64>) -> String {
    db.map(replaygain::fmt_db).unwrap_or_default()
}

fn peak_cell(peak: Option<f64>) -> String {
    peak.map(rgscan::peak_text).unwrap_or_default()
}

impl RgScan {
    /// Start measuring `tracks` at once.
    pub fn new(ctx: &egui::Context, tracks: Vec<Track>, heading: String) -> RgScan {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let rows = tracks.iter().map(|t| Row { track: t.clone(), measured: None, status: Status::Waiting }).collect();
        let (c, halt) = (ctx.clone(), stop.clone());
        let jobs = std::thread::available_parallelism().map_or(2, |n| n.get()).min(JOBS);
        let _ = std::thread::Builder::new().name("replaygain-scan".into()).spawn(move || {
            let done = |i: usize, r: Result<Measured, String>| {
                let _ = tx.send(Msg::Measured(i, r));
                c.request_repaint();
            };
            rgscan::measure_all(&tracks, jobs, &halt, &done, &replaygain::measure);
            let _ = tx.send(Msg::MeasuringDone);
            c.request_repaint();
        });
        RgScan {
            heading,
            rows,
            one_album: false,
            stage: Stage::Measuring,
            plan: vec![],
            planned: None,
            removed: false,
            rx,
            stop,
            selected: None,
            write_rect: Rect::NOTHING,
            remove_rect: Rect::NOTHING,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.stage, Stage::Measuring | Stage::Writing(..))
    }

    /// The paths of the songs written (or whose tags were removed) by the last job.
    pub fn written(&self) -> Vec<String> {
        self.rows.iter().filter(|r| matches!(r.status, Status::Written | Status::Removed)).map(|r| r.track.path.clone()).collect()
    }

    fn replan(&mut self) {
        if self.planned == Some(self.one_album) && self.plan.len() == self.rows.len() {
            return;
        }
        let mode_changed = self.planned.is_some_and(|p| p != self.one_album);
        let tracks: Vec<Track> = self.rows.iter().map(|r| r.track.clone()).collect();
        let measured: Vec<Option<Measured>> = self.rows.iter().map(|r| r.measured).collect();
        self.plan = rgscan::plan(&tracks, &measured, self.one_album);
        self.planned = Some(self.one_album);
        if mode_changed && self.stage == Stage::Done {
            // the gains shown are no longer the ones written: they can be written again
            for r in &mut self.rows {
                if matches!(r.status, Status::Written | Status::Removed) {
                    r.status = Status::Measured;
                }
            }
            self.stage = Stage::Ready;
        }
    }

    /// Take what the threads posted; the paths written when a write has finished.
    fn poll(&mut self) -> Option<Vec<String>> {
        let mut finished = None;
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Measured(i, r) => {
                    if let Some(row) = self.rows.get_mut(i) {
                        match r {
                            Ok(m) => {
                                row.measured = Some(m);
                                row.status = if m.silent() { Status::Failed(rgscan::SILENT.into()) } else { Status::Measured };
                            }
                            Err(e) => row.status = Status::Failed(e),
                        }
                    }
                    self.planned = None;
                }
                Msg::MeasuringDone => {
                    if self.stage == Stage::Measuring {
                        self.stage = Stage::Ready;
                    }
                }
                Msg::Writing(i, n) => self.stage = Stage::Writing(i, n),
                Msg::Written(out) => {
                    for w in out {
                        if let Some(row) = self.rows.iter_mut().find(|r| r.track.path == w.path) {
                            row.status = if !w.ok {
                                Status::Failed(w.message)
                            } else if self.removed {
                                Status::Removed
                            } else {
                                Status::Written
                            };
                        }
                    }
                    self.stage = Stage::Done;
                    finished = Some(self.written());
                }
            }
        }
        finished
    }

    /// What Write to Files writes: the songs with gains.
    pub fn to_write(&mut self) -> Vec<(String, Option<Gains>, Option<Measured>)> {
        self.replan();
        self.rows
            .iter()
            .zip(&self.plan)
            .filter_map(|(r, g)| g.map(|g| (r.track.path.clone(), Some(g), r.measured)))
            .collect()
    }

    /// Write the gains (`remove`: take every song's ReplayGain tags out) in a thread.
    pub fn start_writing(&mut self, ctx: &egui::Context, cfg: &Settings, remove: bool) {
        if self.busy() {
            return;
        }
        let items: Vec<(String, Option<Gains>, Option<Measured>)> = if remove {
            self.rows.iter().map(|r| (r.track.path.clone(), None, r.measured)).collect()
        } else {
            self.to_write()
        };
        if items.is_empty() {
            return;
        }
        self.removed = remove;
        self.stage = Stage::Writing(0, items.len());
        let (tx, rx) = mpsc::channel();
        self.rx = rx;
        let (cfg, c) = (cfg.clone(), ctx.clone());
        let _ = std::thread::Builder::new().name("replaygain-write".into()).spawn(move || {
            let progress = tx.clone();
            let c2 = c.clone();
            let out = rgscan::write_all(&items, Some(&cfg), move |i, n, _| {
                let _ = progress.send(Msg::Writing(i, n));
                c2.request_repaint();
            });
            let _ = tx.send(Msg::Written(out));
            c.request_repaint();
        });
    }

    /// The line above the buttons.
    pub fn status_line(&self) -> String {
        let num = |n: usize| realhires::stats::thousands(n as i64);
        let n = self.rows.len();
        let measured = self.rows.iter().filter(|r| r.status != Status::Waiting).count();
        let failed = self.rows.iter().filter(|r| matches!(r.status, Status::Failed(_))).count();
        match self.stage {
            Stage::Measuring => tr!("Measuring {i} of {n} songs…", i = num((measured + 1).min(n)), n = num(n)),
            Stage::Ready if failed == 0 => tr!("Measured {n} songs. Write their gains into the files, or remove the ReplayGain tags they have.", n = num(n)),
            Stage::Ready => tr!(
                "Measured {n} songs; {failed} of them get nothing written, as their rows say. Write the others' gains into the files, or remove the ReplayGain tags they have.",
                n = num(n),
                failed = num(failed)
            ),
            Stage::Writing(i, total) => tr!("Writing {i} of {n}…", i = num((i + 1).min(total.max(1))), n = num(total)),
            Stage::Done => {
                let done = self.rows.iter().filter(|r| matches!(r.status, Status::Written | Status::Removed)).count();
                let head = if self.removed {
                    tr!("The ReplayGain tags were removed from {n} songs.", n = num(done))
                } else {
                    tr!("ReplayGain was written into {n} songs.", n = num(done))
                };
                if failed == 0 {
                    head
                } else {
                    format!("{head} {}", tr!("{n} songs were left as they were; their rows say why.", n = num(failed)))
                }
            }
        }
    }

    fn cells(&self, i: usize) -> [String; 7] {
        let r = &self.rows[i];
        let g = self.plan.get(i).copied().flatten();
        let status = match &r.status {
            Status::Waiting => {
                if self.stage == Stage::Measuring {
                    tr!("Waiting…").to_string()
                } else {
                    tr!("Not measured").to_string()
                }
            }
            Status::Measured => String::new(),
            Status::Failed(why) => tr_text(why),
            Status::Written => tr!("Written").to_string(),
            Status::Removed => tr!("Removed").to_string(),
        };
        [
            tr_name(&r.track.display_title()).to_string(),
            r.measured.map(|m| lufs_text(m.lufs)).unwrap_or_default(),
            gain_cell(g.map(|g| g.track_gain)),
            peak_cell(g.and_then(|g| g.track_peak)),
            gain_cell(g.and_then(|g| g.album_gain)),
            peak_cell(g.and_then(|g| g.album_peak)),
            status,
        ]
    }

    fn table(&mut self, ui: &mut Ui, pal: &Palette, height: f32) {
        let w = ui.available_width();
        let cols = [0.25, 0.12, 0.11, 0.1, 0.11, 0.1, 0.21];
        let heads = [tr!("Song"), tr!("Loudness"), tr!("Track gain"), tr!("Track peak"), tr!("Album gain"), tr!("Album peak"), tr!("Status")];
        let (rect, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
        let mut x = rect.left();
        for (c, h) in cols.iter().zip(heads) {
            ui.painter().text(pos2(x + 4.0, rect.center().y), Align2::LEFT_CENTER, h, look::title(11.5), pal.secondary);
            x += c * w;
        }
        let mut clicked = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(height).id_salt("replaygain-rows").show_rows(ui, ROW_H, self.rows.len(), |ui, range| {
            let w = ui.available_width();
            for i in range {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::click());
                if self.selected == Some(i) {
                    ui.painter().rect_filled(rect, CornerRadius::same(4), pal.selection);
                } else if i % 2 == 1 {
                    ui.painter().rect_filled(rect, CornerRadius::same(4), pal.zebra);
                }
                let failed = matches!(self.rows[i].status, Status::Failed(_));
                let mut x = rect.left();
                for (k, text) in self.cells(i).iter().enumerate() {
                    let color = if k == 6 && failed { crate::style::error_color(pal) } else if k == 6 { pal.secondary } else { pal.text };
                    let g = elided(ui, text, look::text(12.5), color, cols[k] * w - 10.0);
                    ui.painter_at(rect).galley(pos2(x + 4.0, rect.center().y - g.size().y / 2.0), g, color);
                    x += cols[k] * w;
                }
                if resp.clicked() {
                    clicked = Some(i);
                }
            }
        });
        if clicked.is_some() {
            self.selected = clicked;
        }
    }

    /// Draw the window; `keys`: whether Esc belongs to it.  Returns (keep it open, the songs
    /// written when a write has just finished).
    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette, cfg: &Settings, keys: bool) -> (bool, Vec<String>) {
        let written = self.poll().unwrap_or_default();
        self.replan();
        let writing = matches!(self.stage, Stage::Writing(..));
        let screen = ctx.content_rect();
        let size = vec2((screen.width() - 40.0).min(900.0), (screen.height() - 60.0).min(600.0));
        let mut open = true;
        let mut close = false;
        let mut write = None;
        egui::Window::new(tr!("ReplayGain Scan"))
            .id(egui::Id::new(WINDOW_ID))
            
            .collapsible(false)
            .resizable([true, true])
            .default_size(size)
            .min_width(size.x.min(620.0))
            .min_height(size.y.min(380.0))
            .max_size(screen.size() - vec2(20.0, 40.0))
            .constrain_to(screen)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .phone_page(ctx, &mut open, tr!("ReplayGain Scan"))
            .show(ctx, |ui| {
                ui.label(RichText::new(tr_name(&self.heading)).font(look::title(18.0)).color(pal.text));
                ui.add_space(6.0);
                ui.add_enabled_ui(!writing, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr!("Album gain:")).color(pal.text));
                        ui.radio_value(&mut self.one_album, false, tr!("The albums by their tags"));
                        ui.radio_value(&mut self.one_album, true, tr!("All these songs as one album"));
                    });
                });
                ui.label(
                    RichText::new(tr!(
                        "Gains bring each song (or album) to −18 LUFS, measured with FFmpeg's EBU R128 meter; the peaks are true peaks. Opus files get R128 gains. Only the tags change, never the audio."
                    ))
                    .small()
                    .color(pal.secondary),
                );
                ui.add_space(4.0);
                let height = (ui.available_height() - 96.0).max(80.0);
                self.table(ui, pal, height);
                ui.add_space(4.0);
                if let Some(i) = self.selected.filter(|i| *i < self.rows.len()) {
                    // the chosen row's status in full (a reason is longer than its cell)
                    let c = self.cells(i);
                    let text = if c[6].is_empty() { c[0].clone() } else { format!("{}: {}", c[0], c[6]) };
                    ui.label(RichText::new(text).small().color(pal.secondary));
                }
                ui.label(RichText::new(self.status_line()).color(pal.text));
                if let Stage::Writing(i, n) = self.stage {
                    ui.add(egui::ProgressBar::new(if n > 0 { i as f32 / n as f32 } else { 0.0 }).desired_height(6.0));
                }
                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let r = pill_button(ui, pal, None, tr!("Close"), false, !writing);
                    if r.clicked() || (keys && !writing && ui.input(|i| i.key_pressed(egui::Key::Escape))) {
                        close = true;
                    }
                    let ready = matches!(self.stage, Stage::Ready | Stage::Done);
                    let can_write = ready && self.plan.iter().any(Option::is_some);
                    let r = pill_button(ui, pal, None, tr!("Write to Files"), true, can_write);
                    self.write_rect = r.rect;
                    if r.clicked() {
                        write = Some(false);
                    }
                    let r = pill_button(ui, pal, None, tr!("Remove ReplayGain Tags"), false, ready);
                    self.remove_rect = r.rect;
                    if r.clicked() {
                        write = Some(true);
                    }
                });
            });
        // the title bar's X is Close; while the files are written it does nothing, as Close then
        if (!open || close) && !writing {
            self.stop.store(true, Ordering::Relaxed);
            return (false, written);
        }
        if let Some(remove) = write {
            self.start_writing(ctx, cfg, remove);
        }
        (true, written)
    }
}

impl Drop for RgScan {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Player {
    /// ReplayGain Scan… of a menu: the songs of this computer among `paths` (another
    /// computer's songs are left out); one window at a time.
    pub fn replaygain_scan(&mut self, paths: &[String], heading: String) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        if self.rg_scan.is_some() {
            return;
        }
        let tracks: Vec<Track> = paths
            .iter()
            .filter(|p| !realhires::upnp::is_network_path(p) && std::path::Path::new(p.as_str()).is_file())
            .filter_map(|p| self.lib.track(p).cloned())
            .collect();
        if tracks.is_empty() {
            return;
        }
        self.rg_scan = Some(RgScan::new(&self.ctx, tracks, heading));
    }

    /// Settings → Playback: every song of the library.
    pub fn replaygain_scan_library(&mut self) {
        let paths: Vec<String> = self.lib.tracks.iter().map(|t| t.path.clone()).collect();
        self.replaygain_scan(&paths, tr!("The whole library").to_string());
    }

    /// The menus' entry.
    pub fn replaygain_entry(&mut self, ui: &mut Ui, paths: &[String], heading: &str) {
        if ui.add_enabled(self.rg_scan.is_none(), egui::Button::new(tr!("ReplayGain Scan…"))).clicked() {
            self.replaygain_scan(paths, heading.to_string());
            ui.close();
        }
    }
}

/// Draw the ReplayGain Scan window, if open; true when it was (Esc then belonged to it).
pub fn rg_scan_window(p: &mut Player, ctx: &egui::Context, pal: &Palette, keys: bool) -> bool {
    let Some(mut w) = p.rg_scan.take() else { return false };
    let cfg = p.scanner.cfg.clone();
    let (keep, written) = w.show(ctx, pal, &cfg, keys);
    if !written.is_empty() {
        p.update_library();
        // an open Properties window shows what was written
        if let Some(e) = p.edit_info.as_mut() {
            e.files_changed(&written);
        }
    }
    if keep {
        p.rg_scan = Some(w);
    }
    true
}
