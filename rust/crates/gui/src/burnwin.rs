//! The Burn Audio CD window (2.27, issue #13 item 3b): songs of the library written to a
//! blank CD-R or CD-RW by `realhires::cdburn`.  "Burn to CD…" in the song, album, group,
//! selection and playlist menus opens it with those songs (another computer's songs are left
//! out).  **Drive** lists the drives that can write CDs (**Look Again** lists them again) and
//! the line under it says what is in the drive; the songs can be put in another order or
//! taken out (**Move up**, **Move down**, **Remove** on the selected row); the length line
//! says how much of the disc they fill; **Gaps** puts the standard 2 seconds between the
//! songs or none (where the system's writer can).  **Burn** first makes the songs CD audio in
//! a temporary folder (**Stop** ends that), then writes the disc, which cannot be stopped;
//! the window cannot be closed while it works.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

use egui::{vec2, Align2, RichText, Ui};
use realhires::cdburn::{self, Gap, Media, Song};
use realhires::cdrip::Drive;
use realhires::i18n::tr_text;
use realhires::tr;

use crate::look::{self, Palette};
use crate::pages::{elided, pill_button};
use crate::player::{plural, Player};
use crate::phone::PhonePage;

pub const WINDOW_ID: &str = "player-burn";

enum Msg {
    Preparing(usize, f32),
    Writing(Option<f32>),
    /// how it ended, with the song a failure was about
    Done(Result<(), (Option<usize>, String)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Idle,
    Preparing,
    Writing,
    Done,
}

pub struct BurnWin {
    pub heading: String,
    pub songs: Vec<Song>,
    pub drives: Vec<Drive>,
    pub drive: usize,
    /// what is in the drive (None while it is being looked at)
    pub media: Option<Result<Media, String>>,
    pub gap: Gap,
    pub stage: Stage,
    /// the song being made CD audio, and its part done
    pub preparing: (usize, f32),
    /// the part of the disc written, when the writer says
    pub writing: Option<f32>,
    /// how the last burn ended
    pub result: Option<Result<(), String>>,
    /// the song the last failure was about
    pub failed_song: Option<usize>,
    pub selected: Option<usize>,
    rx: Option<Receiver<Msg>>,
    media_rx: Option<Receiver<(u64, Result<Media, String>)>>,
    media_run: u64,
    stop: Arc<AtomicBool>,
    /// where its buttons were drawn (for the tests)
    pub burn_rect: egui::Rect,
    pub stop_rect: egui::Rect,
    pub look_rect: egui::Rect,
    /// the height of what is under the songs, as last drawn (the songs get the rest, so the
    /// window keeps its size from frame to frame)
    below: f32,
}

/// A drive's name in the list (the Mac's one drive has no device name).
pub fn drive_label(d: &Drive) -> String {
    if d.path.is_empty() {
        tr_text(&d.model)
    } else {
        d.label()
    }
}

impl BurnWin {
    pub fn new(songs: Vec<Song>, heading: String) -> BurnWin {
        BurnWin {
            heading,
            songs,
            drives: cdburn::burners(),
            drive: 0,
            media: None,
            gap: Gap::TwoSeconds,
            stage: Stage::Idle,
            preparing: (0, 0.0),
            writing: None,
            result: None,
            failed_song: None,
            selected: None,
            rx: None,
            media_rx: None,
            media_run: 0,
            stop: Arc::new(AtomicBool::new(false)),
            burn_rect: egui::Rect::NOTHING,
            stop_rect: egui::Rect::NOTHING,
            look_rect: egui::Rect::NOTHING,
            below: 0.0,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.stage, Stage::Preparing | Stage::Writing)
    }

    /// Look at the chosen drive's disc in a thread (a writer can take seconds to answer).
    pub fn check_media(&mut self, ctx: &egui::Context) {
        self.media_run += 1;
        let Some(drive) = self.drives.get(self.drive).cloned() else {
            self.media = Some(Err(cdburn::NO_BURNER.into()));
            self.media_rx = None;
            return;
        };
        self.media = None;
        let (tx, rx) = mpsc::channel();
        self.media_rx = Some(rx);
        let (run, c) = (self.media_run, ctx.clone());
        let _ = std::thread::Builder::new().name("cd-media".into()).spawn(move || {
            let _ = tx.send((run, cdburn::media(&drive)));
            c.request_repaint();
        });
    }

    /// The sectors the disc holds: what the drive says, else an 80-minute CD-R's.
    pub fn capacity(&self) -> u32 {
        match &self.media {
            Some(Ok(Media::Recordable(Some(c)))) => *c,
            _ => cdburn::CD_80,
        }
    }

    /// Why Burn cannot start now, or None.
    pub fn problem(&self) -> Option<String> {
        if self.drives.is_empty() {
            return Some(cdburn::NO_BURNER.into());
        }
        if let Some(why) = cdburn::check(&self.songs, self.gap, self.capacity()) {
            return Some(why.into());
        }
        if self.gap == Gap::None && !cdburn::gapless_available() {
            return Some(cdburn::NO_GAPLESS.into());
        }
        match &self.media {
            None => Some(String::new()),
            Some(Ok(Media::Recordable(_) | Media::Unknown)) => None,
            Some(Ok(Media::NotBlank)) => Some(cdburn::NOT_BLANK.into()),
            Some(Ok(Media::NotRecordable)) => Some(cdburn::NOT_RECORDABLE.into()),
            Some(Err(e)) => Some(e.clone()),
        }
    }

    /// Make the songs CD audio and write them, in a thread.
    pub fn start(&mut self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        let Some(drive) = self.drives.get(self.drive).cloned() else { return };
        self.stop = Arc::new(AtomicBool::new(false));
        self.stage = Stage::Preparing;
        self.preparing = (0, 0.0);
        self.writing = None;
        self.result = None;
        self.failed_song = None;
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let (songs, gap, halt, c) = (self.songs.clone(), self.gap, self.stop.clone(), ctx.clone());
        let _ = std::thread::Builder::new().name("cd-burn".into()).spawn(move || burn_all(drive, songs, gap, halt, tx, c));
    }

    /// Stop making the songs CD audio (writing the disc cannot be stopped).
    pub fn stop(&self) {
        if self.stage == Stage::Preparing {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Take what the threads posted; true when a burn has just ended.
    fn poll(&mut self, ctx: &egui::Context) -> bool {
        if let Some(rx) = &self.media_rx {
            if let Ok((run, m)) = rx.try_recv() {
                if run == self.media_run {
                    self.media = Some(m);
                }
                self.media_rx = None;
            }
        }
        let Some(rx) = &self.rx else { return false };
        let mut got = vec![];
        while let Ok(m) = rx.try_recv() {
            got.push(m);
        }
        let mut ended = false;
        for m in got {
            match m {
                Msg::Preparing(k, f) => self.preparing = (k, f),
                Msg::Writing(p) => {
                    self.stage = Stage::Writing;
                    self.writing = p;
                }
                Msg::Done(r) => {
                    self.stage = Stage::Done;
                    self.rx = None;
                    ended = true;
                    match r {
                        Ok(()) => self.result = Some(Ok(())),
                        Err((k, e)) => {
                            self.failed_song = k;
                            self.result = Some(Err(e));
                        }
                    }
                }
            }
        }
        if ended {
            // the disc came out (or was written): look again
            self.check_media(ctx);
        }
        ended
    }

    /// The line under the drive: what is in it.
    pub fn media_line(&self) -> String {
        match &self.media {
            None => tr!("Looking at the disc in the drive…").to_string(),
            Some(Ok(Media::Recordable(Some(c)))) => tr!("A blank CD that holds {length}.", length = cdburn::length_text(*c)),
            Some(Ok(Media::Recordable(None))) => tr!("A blank CD is in the drive.").to_string(),
            Some(Ok(Media::Unknown)) => tr!("The disc is checked when burning starts.").to_string(),
            Some(Ok(Media::NotBlank)) => tr_text(cdburn::NOT_BLANK),
            Some(Ok(Media::NotRecordable)) => tr_text(cdburn::NOT_RECORDABLE),
            Some(Err(e)) => tr_text(e),
        }
    }

    /// What the window is doing, or how the last burn ended.
    pub fn status_line(&self) -> String {
        match self.stage {
            Stage::Idle => String::new(),
            Stage::Preparing => {
                let (k, _) = self.preparing;
                tr!("Preparing song {i} of {n}…", i = k + 1, n = self.songs.len())
            }
            Stage::Writing => match self.writing {
                Some(p) => tr!("Writing the disc… {p} %", p = (p * 100.0).floor() as u32),
                None => tr!("Writing the disc…").to_string(),
            },
            Stage::Done => match &self.result {
                Some(Ok(())) => tr!("The CD is ready.").to_string(),
                Some(Err(e)) => match self.failed_song.and_then(|k| self.songs.get(k).map(|s| (k, s))) {
                    Some((k, s)) => format!("{}. {}: {}", k + 1, s.title, tr_text(e)),
                    None => tr_text(e),
                },
                None => String::new(),
            },
        }
    }

    fn table(&mut self, ui: &mut Ui, pal: &Palette, height: f32) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(height).id_salt("burn-rows").show(ui, |ui| {
            let w = ui.available_width();
            let title_w = (w * 0.45).max(140.0);
            let artist_w = (w * 0.3).max(100.0);
            egui::Grid::new("burn-table").num_columns(4).striped(true).spacing([10.0, 3.0]).show(ui, |ui| {
                ui.label(RichText::new("#").color(pal.secondary));
                ui.label(RichText::new(tr!("Title")).color(pal.secondary));
                ui.label(RichText::new(tr!("Artist")).color(pal.secondary));
                ui.label(RichText::new(tr!("Length")).color(pal.secondary));
                ui.end_row();
                for k in 0..self.songs.len() {
                    let failed = self.failed_song == Some(k) && matches!(self.result, Some(Err(_)));
                    let now = self.stage == Stage::Preparing && self.preparing.0 == k;
                    let color = if failed {
                        crate::style::error_color(pal)
                    } else if self.selected == Some(k) || now {
                        pal.accent
                    } else {
                        pal.text
                    };
                    let s = &self.songs[k];
                    ui.label(RichText::new(format!("{}", k + 1)).color(pal.secondary));
                    let g = elided(ui, &s.title, look::text(13.0), color, title_w);
                    let r1 = ui.add(egui::Label::new(g).sense(egui::Sense::click()));
                    let g = elided(ui, &s.artist, look::text(13.0), pal.secondary, artist_w);
                    let r2 = ui.add(egui::Label::new(g).sense(egui::Sense::click()));
                    ui.label(RichText::new(crate::ripwin::length_text(s.seconds)).color(pal.secondary));
                    if r1.clicked() || r2.clicked() {
                        self.selected = if self.selected == Some(k) { None } else { Some(k) };
                    }
                    ui.end_row();
                }
            });
        });
    }

    /// Move the selected song by `by` places, or take it out.
    pub fn move_selected(&mut self, by: isize) {
        let Some(k) = self.selected.filter(|k| *k < self.songs.len()) else { return };
        let to = k as isize + by;
        if to < 0 || to as usize >= self.songs.len() {
            return;
        }
        self.songs.swap(k, to as usize);
        self.selected = Some(to as usize);
        self.result = None;
        self.failed_song = None;
    }

    pub fn remove_selected(&mut self) {
        let Some(k) = self.selected.filter(|k| *k < self.songs.len()) else { return };
        self.songs.remove(k);
        self.selected = if self.songs.is_empty() { None } else { Some(k.min(self.songs.len() - 1)) };
        self.result = None;
        self.failed_song = None;
    }

    /// Draw the window; `keys`: whether Esc belongs to it.  Returns whether to keep it open.
    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette, keys: bool) -> bool {
        self.poll(ctx);
        let busy = self.busy();
        let screen = ctx.content_rect();
        let size = vec2((screen.width() - 40.0).min(780.0), (screen.height() - 60.0).min(620.0));
        let mut open = true;
        let mut close = false;
        let mut start = false;
        let mut look_again = false;
        let mut drive_changed = false;
        egui::Window::new(tr!("Burn Audio CD"))
            .id(egui::Id::new(WINDOW_ID))
            
            .collapsible(false)
            .resizable([true, true])
            .default_size(size)
            .min_width(size.x.min(560.0))
            .min_height(size.y.min(400.0))
            .max_size(screen.size() - vec2(20.0, 40.0))
            .constrain_to(screen)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .phone_page(ctx, &mut open, tr!("Burn Audio CD"))
            .show(ctx, |ui| {
                ui.label(RichText::new(&self.heading).strong().color(pal.text));
                ui.add_enabled_ui(!busy, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr!("Drive:")).color(pal.text));
                        let shown = self.drives.get(self.drive).map(drive_label).unwrap_or_else(|| tr!("No drive found").to_string());
                        let before = self.drive;
                        egui::ComboBox::from_id_salt("burn-drive").selected_text(shown).width(360.0).show_ui(ui, |ui| {
                            for (i, d) in self.drives.iter().enumerate() {
                                ui.selectable_value(&mut self.drive, i, drive_label(d));
                            }
                        });
                        drive_changed = self.drive != before;
                        let r = ui.button(tr!("Look Again"));
                        self.look_rect = r.rect;
                        if r.clicked() {
                            look_again = true;
                        }
                    });
                });
                let bad = matches!(&self.media, Some(Err(_)) | Some(Ok(Media::NotBlank | Media::NotRecordable)));
                let color = if bad { crate::style::error_color(pal) } else { pal.secondary };
                ui.label(RichText::new(self.media_line()).color(color));
                ui.add_space(4.0);
                let below = if self.below > 0.0 { self.below } else { 240.0 };
                let height = (ui.available_height() - below).max(100.0);
                ui.add_enabled_ui(!busy, |ui| self.table(ui, pal, height));
                let top = ui.cursor().top();
                ui.add_enabled_ui(!busy, |ui| {
                    ui.horizontal(|ui| {
                        let some = self.selected.is_some_and(|k| k < self.songs.len());
                        let k = self.selected.unwrap_or(0);
                        if ui.add_enabled(some && k > 0, egui::Button::new(tr!("Move up")).small()).clicked() {
                            self.move_selected(-1);
                        }
                        if ui.add_enabled(some && k + 1 < self.songs.len(), egui::Button::new(tr!("Move down")).small()).clicked() {
                            self.move_selected(1);
                        }
                        if ui.add_enabled(some, egui::Button::new(tr!("Remove")).small()).clicked() {
                            self.remove_selected();
                        }
                    });
                });
                ui.add_space(2.0);
                let length = cdburn::estimate(&self.songs, self.gap);
                let text = tr!(
                    "{songs}, {length} of the {capacity} the disc holds.",
                    songs = plural(self.songs.len(), "song"),
                    length = cdburn::length_text(length),
                    capacity = cdburn::length_text(self.capacity())
                );
                let over = cdburn::check(&self.songs, self.gap, self.capacity());
                ui.label(RichText::new(text).color(pal.text));
                if let Some(why) = over {
                    ui.label(RichText::new(tr_text(why)).color(crate::style::error_color(pal)));
                }
                ui.add_enabled_ui(!busy, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr!("Gaps:")).color(pal.text));
                        ui.radio_value(&mut self.gap, Gap::TwoSeconds, tr!("2 seconds between songs"));
                        let gapless = cdburn::gapless_available();
                        if ui.add_enabled(gapless, egui::RadioButton::new(self.gap == Gap::None, tr!("No gaps (for live albums and mixes)"))).clicked() {
                            self.gap = Gap::None;
                        }
                        if !gapless {
                            if self.gap == Gap::None {
                                self.gap = Gap::TwoSeconds;
                            }
                            ui.label(RichText::new(tr!("This computer's CD writer always puts 2 seconds between songs.")).small().color(pal.secondary));
                        }
                    });
                });
                ui.label(
                    RichText::new(tr!(
                        "The songs are written as they are, without the equalizer, effects or ReplayGain. Once writing has started it cannot be stopped, and the disc comes out when it is done."
                    ))
                    .small()
                    .color(pal.secondary),
                );
                // the status line and the bar always take their place, so nothing jumps
                let failed = matches!(self.result, Some(Err(_))) && self.stage == Stage::Done;
                let color = if failed { crate::style::error_color(pal) } else { pal.text };
                ui.label(RichText::new(format!("{} ", self.status_line())).color(color));
                match self.stage {
                    Stage::Preparing => {
                        let (k, f) = self.preparing;
                        let part = (k as f32 + f) / self.songs.len().max(1) as f32;
                        ui.add(egui::ProgressBar::new(part).desired_height(6.0));
                    }
                    Stage::Writing => {
                        let mut bar = egui::ProgressBar::new(self.writing.unwrap_or(0.0)).desired_height(6.0);
                        if self.writing.is_none() {
                            bar = bar.animate(true);
                        }
                        ui.add(bar);
                    }
                    _ => {
                        ui.allocate_space(vec2(ui.available_width(), 6.0));
                    }
                }
                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let r = pill_button(ui, pal, None, tr!("Close"), false, !busy);
                    if r.clicked() || (keys && !busy && ui.input(|i| i.key_pressed(egui::Key::Escape))) {
                        close = true;
                    }
                    match self.stage {
                        Stage::Preparing => {
                            let r = pill_button(ui, pal, None, tr!("Stop"), true, !self.stop.load(Ordering::Relaxed));
                            self.stop_rect = r.rect;
                            if r.clicked() {
                                self.stop();
                            }
                        }
                        Stage::Writing => {}
                        _ => {
                            let r = pill_button(ui, pal, None, tr!("Burn"), true, self.problem().is_none());
                            self.burn_rect = r.rect;
                            if r.clicked() {
                                start = true;
                            }
                        }
                    }
                });
                self.below = ui.cursor().top() - top;
            });
        if (!open || close) && !busy {
            self.media_run += 1;
            return false;
        }
        if look_again {
            self.drives = cdburn::burners();
            self.drive = self.drive.min(self.drives.len().saturating_sub(1));
            self.check_media(ctx);
        } else if drive_changed {
            self.check_media(ctx);
        }
        if start && self.problem().is_none() {
            self.start(ctx);
        }
        true
    }
}

impl Drop for BurnWin {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The burn thread: the disc is looked at first (nothing is made ready for a drive that
/// cannot write), then the songs are made CD audio and written.
fn burn_all(drive: Drive, songs: Vec<Song>, gap: Gap, halt: Arc<AtomicBool>, tx: Sender<Msg>, c: egui::Context) {
    let send = |m: Msg| {
        let _ = tx.send(m);
        c.request_repaint();
    };
    let fail = |why: &str| send(Msg::Done(Err((None, why.to_string()))));
    let capacity = match cdburn::media(&drive) {
        Ok(Media::Recordable(c)) => c,
        Ok(Media::Unknown) => None,
        Ok(Media::NotBlank) => return fail(cdburn::NOT_BLANK),
        Ok(Media::NotRecordable) => return fail(cdburn::NOT_RECORDABLE),
        Err(e) => return fail(&e),
    };
    if let Some(why) = cdburn::check(&songs, gap, capacity.unwrap_or(cdburn::CD_80)) {
        return fail(why);
    }
    let dir = match cdburn::TempFolder::new() {
        Ok(d) => d,
        Err(e) => return fail(&format!("The temporary folder could not be made: {e}.")),
    };
    let layout = cdburn::layout();
    let tracks = match cdburn::prepare(&songs, gap, layout, &dir.0, &halt, &mut |k, f| send(Msg::Preparing(k, f))) {
        Ok(t) => t,
        Err((k, e)) => {
            let k = if e == cdburn::STOPPED { None } else { Some(k) };
            return send(Msg::Done(Err((k, e))));
        }
    };
    if capacity.is_some_and(|cap| cdburn::disc_sectors(&tracks, gap, layout) > cap) {
        return fail(cdburn::TOO_LONG);
    }
    if halt.load(Ordering::Relaxed) {
        return fail(cdburn::STOPPED);
    }
    send(Msg::Writing(None));
    let mut shown: Option<f32> = None;
    let r = cdburn::burn(&drive, &tracks, gap, &halt, &mut |p| {
        let changed = match (shown, p) {
            (None, Some(_)) => true,
            (Some(a), Some(b)) => b - a >= 0.005 || b >= 1.0,
            _ => false,
        };
        if changed {
            shown = p;
            send(Msg::Writing(p));
        }
    });
    drop(dir);
    send(Msg::Done(r.map_err(|e| (None, e))));
}

impl Player {
    /// Burn to CD… of a menu: the songs of this computer among `paths` (another computer's
    /// songs are left out); one window at a time.
    pub fn burn_songs(&mut self, ctx: &egui::Context, paths: &[String], heading: String) {
        if self.files_elsewhere() || self.burn_win.is_some() {
            return; // 2.16: the songs of another computer's library stay there
        }
        let songs: Vec<Song> = paths
            .iter()
            .filter(|p| !realhires::upnp::is_network_path(p) && std::path::Path::new(p.as_str()).is_file())
            .map(|p| {
                let t = self.lib.track(p);
                Song {
                    path: p.clone(),
                    title: t.map(|t| t.display_title()).unwrap_or_else(|| realhires::paths::stem(p)),
                    artist: t.map(|t| t.display_artist()).unwrap_or_default(),
                    seconds: t.map_or(0.0, |t| t.duration),
                }
            })
            .collect();
        if songs.is_empty() {
            return;
        }
        let mut w = BurnWin::new(songs, heading);
        w.check_media(ctx);
        self.burn_win = Some(w);
    }

    /// The menus' entry.
    pub fn burn_entry(&mut self, ui: &mut Ui, paths: &[String], heading: &str) {
        if ui.add_enabled(self.burn_win.is_none(), egui::Button::new(tr!("Burn to CD…"))).clicked() {
            let ctx = ui.ctx().clone();
            self.burn_songs(&ctx, paths, heading.to_string());
            ui.close();
        }
    }
}

/// Draw the Burn Audio CD window, if open; true when it was (Esc then belonged to it).
pub fn burn_window(p: &mut Player, ctx: &egui::Context, pal: &Palette, keys: bool) -> bool {
    let Some(mut w) = p.burn_win.take() else { return false };
    if w.show(ctx, pal, keys) {
        p.burn_win = Some(w);
    }
    true
}
