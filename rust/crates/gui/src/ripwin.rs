//! The Rip Audio CD window (2.26, issue #13 item 3): the CD ripper of `realhires::cdrip`.
//! **Drive** lists the computer's CD drives (**Look Again** lists them again) and **Read
//! Disc** reads the disc's table of contents; the disc is then looked up on MusicBrainz by its
//! disc id (**Release** offers every release found, or the names typed by hand), its
//! checksums are asked of AccurateRip, and the drive's read offset is taken from AccurateRip's
//! list of drives (or set by hand, kept per drive).  Album, album artist, date, genre, disc
//! number and each track's title and artist can be changed; ticked tracks are ripped with
//! **Rip** into `folder/Album Artist/Album/NN Title.ext` in the converter's format (the
//! converter's list of encoders, shared with the Convert window), with their tags and the
//! release's cover from the Cover Art Archive.  Each row says what AccurateRip found; **Stop**
//! ends after the track being read, **Show Folder** opens the folder.  The window cannot be
//! closed while it rips (Stop first); ripped songs in a library folder join the library.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

use egui::{vec2, Align, Align2, Layout, RichText, Ui};
use realhires::cdrip::{self, ArCheck, ArEntry, DiscInfo, DiscRelease, Drive, Ripped, Toc};
use realhires::convert::Encoder;
use realhires::i18n::{tr_name, tr_text};
use realhires::playerstate::PlayerState;
use realhires::tagedit::Changes;
use realhires::tr;

use crate::look::{self, Palette};
use crate::pages::{elided, pill_button};
use crate::player::Player;
use crate::phone::PhonePage;

pub const WINDOW_ID: &str = "player-rip";

type Checksums = Result<Option<Vec<Vec<ArEntry>>>, String>;

enum Msg {
    Disc(Result<Toc, String>),
    Offset(Result<Option<i32>, String>),
    Checksums(Checksums),
    Releases(Result<Vec<DiscRelease>, String>),
    Started(usize),
    Progress(usize, f32),
    Done(usize, Result<Ripped, String>),
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// no disc read yet (or it could not be read: `message` says why)
    Idle,
    Reading,
    Ready,
    Ripping,
    Done,
}

/// Where the read offset in use comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OffsetFrom {
    Unknown,
    Looking,
    /// AccurateRip's list of drives
    List,
    /// set by the user for this drive
    Mine,
    /// the drive is not in the list
    NotListed,
    /// the list could not be had (why)
    Failed(String),
}

/// What MusicBrainz said about the disc.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    None,
    Looking,
    Found,
    NotFound,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum RowStatus {
    Idle,
    Waiting,
    Ripping(f32),
    Ripped(Ripped),
    Failed(String),
}

pub struct RipWin {
    pub drives: Vec<Drive>,
    pub drive: usize,
    /// the disc read, and the drive it was read in
    pub toc: Option<Toc>,
    read_drive: Drive,
    /// why there is no disc ("" when there is one)
    pub message: String,
    pub stage: Stage,
    pub lookup: Lookup,
    pub releases: Vec<DiscRelease>,
    /// the release chosen (None: the names typed)
    pub release: Option<usize>,
    pub info: DiscInfo,
    /// per audio track: ticked, and what happened
    pub on: Vec<bool>,
    pub status: Vec<RowStatus>,
    pub format: String,
    pub folder: String,
    pub offset: i32,
    /// AccurateRip's offset of the drive, when its list has it
    list_offset: Option<i32>,
    pub offset_from: OffsetFrom,
    pub cover: bool,
    pub checksums: Option<Checksums>,
    rx: Option<Receiver<Msg>>,
    stop: Arc<AtomicBool>,
    /// the reading run: answers of an earlier one are left
    run: u64,
    msgs_run: u64,
    pub selected: Option<usize>,
    /// where its buttons were drawn (for the tests)
    pub read_rect: egui::Rect,
    pub rip_rect: egui::Rect,
    pub stop_rect: egui::Rect,
    /// 2.30 (issue #13 1bk): Minimize put the window away; the rip goes on, and a row at the
    /// foot of the sidebar (`jobs.rs`) shows how far it is and opens the window again
    pub minimized: bool,
    pub minimize_rect: egui::Rect,
    /// where the tracks' title fields were drawn last (the tests check their width)
    pub title_rects: Vec<egui::Rect>,
    /// the height of what is under the tracks, as last drawn (the tracks get the rest, so
    /// the window keeps its size from frame to frame)
    below: f32,
}

/// The folder ripped discs go into: the one chosen, else the first library folder, else
/// the Music folder.
pub fn default_folder(state: &PlayerState, library: &[String]) -> String {
    if !state.rip_folder.is_empty() {
        return state.rip_folder.clone();
    }
    if let Some(f) = library.iter().find(|f| !f.trim().is_empty()) {
        return f.clone();
    }
    realhires::settings::home().join("Music").to_string_lossy().into_owned()
}

/// "47:12"
pub fn length_text(seconds: f64) -> String {
    let s = seconds.round().max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

impl RipWin {
    pub fn new(state: &PlayerState, library: &[String]) -> RipWin {
        let known = crate::convertwin::encoders(state);
        let format = if known.iter().any(|e| e.name == state.convert_format) {
            state.convert_format.clone()
        } else {
            crate::convertwin::DEFAULT_FORMAT.to_string()
        };
        RipWin {
            drives: cdrip::drives(),
            drive: 0,
            toc: None,
            read_drive: Drive::default(),
            message: String::new(),
            stage: Stage::Idle,
            lookup: Lookup::None,
            releases: vec![],
            release: None,
            info: DiscInfo::default(),
            on: vec![],
            status: vec![],
            format,
            folder: default_folder(state, library),
            offset: 0,
            list_offset: None,
            offset_from: OffsetFrom::Unknown,
            cover: true,
            checksums: None,
            rx: None,
            stop: Arc::new(AtomicBool::new(false)),
            run: 0,
            msgs_run: 0,
            selected: None,
            read_rect: egui::Rect::NOTHING,
            rip_rect: egui::Rect::NOTHING,
            stop_rect: egui::Rect::NOTHING,
            minimized: false,
            minimize_rect: egui::Rect::NOTHING,
            title_rects: vec![],
            below: 0.0,
        }
    }

    pub fn busy(&self) -> bool {
        self.stage == Stage::Ripping
    }

    /// The new files of the last run.
    pub fn ripped(&self) -> Vec<String> {
        self.status
            .iter()
            .filter_map(|s| match s {
                RowStatus::Ripped(r) => Some(r.dst.clone()),
                _ => None,
            })
            .collect()
    }

    /// The offset set by hand for a drive.
    fn my_offset(state: &PlayerState, d: &Drive) -> Option<i32> {
        let key = d.key();
        state.cd_offsets.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
    }

    /// Read the chosen drive's disc in a thread, then ask AccurateRip and MusicBrainz.
    pub fn read_disc(&mut self, ctx: &egui::Context, state: &PlayerState, mb_server: &str) {
        if self.busy() {
            return;
        }
        let Some(drive) = self.drives.get(self.drive).cloned() else {
            self.message = cdrip::NO_DRIVE.into();
            self.stage = Stage::Idle;
            return;
        };
        self.stop.store(true, Ordering::Relaxed);
        self.stop = Arc::new(AtomicBool::new(false));
        self.run += 1;
        self.stage = Stage::Reading;
        self.message.clear();
        self.toc = None;
        self.read_drive = drive.clone();
        self.lookup = Lookup::None;
        self.releases.clear();
        self.release = None;
        self.checksums = None;
        self.status.clear();
        self.on.clear();
        self.selected = None;
        let mine = Self::my_offset(state, &drive);
        self.list_offset = None;
        match mine {
            Some(v) => {
                self.offset = v;
                self.offset_from = OffsetFrom::Mine;
            }
            None => {
                self.offset = 0;
                self.offset_from = OffsetFrom::Looking;
            }
        }
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.msgs_run = self.run;
        let (c, halt, server) = (ctx.clone(), self.stop.clone(), mb_server.to_string());
        let _ = std::thread::Builder::new().name("cd-read".into()).spawn(move || {
            let send = |m: Msg| {
                let _ = tx.send(m);
                c.request_repaint();
            };
            let toc = cdrip::open(&drive).and_then(|mut d| d.toc());
            let ok = toc.clone().ok();
            send(Msg::Disc(toc));
            let Some(toc) = ok else { return };
            // the read offset first (Rip waits for it), then the checksums and the names
            send(Msg::Offset(cdrip::fetch_offset(&drive.vendor, &drive.model)));
            if halt.load(Ordering::Relaxed) {
                return;
            }
            send(Msg::Checksums(cdrip::fetch_checksums(&toc.accuraterip())));
            if halt.load(Ordering::Relaxed) {
                return;
            }
            let mut client = realhires::musicbrainz::MusicBrainzClient::new(&server).with_stop(halt.clone());
            send(Msg::Releases(cdrip::lookup(&mut client, &toc).map_err(|e| e.to_string())));
        });
    }

    fn disc_read(&mut self, toc: Result<Toc, String>) {
        match toc {
            Ok(t) => {
                let n = t.audio_count();
                self.info = DiscInfo::blank(n);
                self.on = vec![true; n];
                self.status = vec![RowStatus::Idle; n];
                self.toc = Some(t);
                self.stage = Stage::Ready;
                self.lookup = Lookup::Looking;
            }
            Err(e) => {
                self.message = e;
                self.stage = Stage::Idle;
                self.offset_from = OffsetFrom::Unknown;
            }
        }
    }

    /// Take what the threads posted; true when a rip has just finished.
    fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        let mut got = vec![];
        while let Ok(m) = rx.try_recv() {
            got.push(m);
        }
        let mut finished = false;
        for m in got {
            match m {
                Msg::Disc(t) => self.disc_read(t),
                Msg::Offset(r) => {
                    let found = r.clone().ok().flatten();
                    self.list_offset = found;
                    if self.offset_from != OffsetFrom::Mine {
                        self.offset_from = match r {
                            Ok(Some(v)) => {
                                self.offset = v;
                                OffsetFrom::List
                            }
                            Ok(None) => OffsetFrom::NotListed,
                            Err(e) => OffsetFrom::Failed(e),
                        };
                    }
                }
                Msg::Checksums(c) => self.checksums = Some(c),
                Msg::Releases(r) => match r {
                    Ok(list) if !list.is_empty() => {
                        self.releases = list;
                        self.choose_release(Some(0));
                        self.lookup = Lookup::Found;
                    }
                    Ok(_) => self.lookup = Lookup::NotFound,
                    Err(e) => self.lookup = Lookup::Failed(e),
                },
                Msg::Started(k) => {
                    if let Some(s) = self.status.get_mut(k) {
                        *s = RowStatus::Ripping(0.0);
                    }
                }
                Msg::Progress(k, p) => {
                    if let Some(s @ RowStatus::Ripping(_)) = self.status.get_mut(k) {
                        *s = RowStatus::Ripping(p);
                    }
                }
                Msg::Done(k, r) => {
                    if let Some(s) = self.status.get_mut(k) {
                        *s = match r {
                            Ok(r) if r.message.is_empty() => RowStatus::Ripped(r),
                            Ok(r) => RowStatus::Failed(r.message),
                            Err(m) => RowStatus::Failed(m),
                        };
                    }
                }
                Msg::Finished => {
                    finished = true;
                    self.stage = Stage::Done;
                }
            }
        }
        finished
    }

    /// Use a release's names (None: keep the names as they are, to be typed).
    pub fn choose_release(&mut self, i: Option<usize>) {
        self.release = i.filter(|i| *i < self.releases.len());
        if let (Some(i), Some(toc)) = (self.release, &self.toc) {
            self.info = DiscInfo::of(&self.releases[i], toc.audio_count());
        }
    }

    /// Rip the ticked tracks with `e` in a thread.
    pub fn start(&mut self, ctx: &egui::Context, e: Encoder) {
        let Some(toc) = self.toc.clone() else { return };
        if self.busy() || self.stage == Stage::Reading {
            return;
        }
        let mut taken = vec![];
        let jobs: Vec<(usize, PathBuf, Changes)> = (0..self.on.len())
            .filter(|k| self.on[*k])
            .map(|k| (k, self.info.path(&self.folder, k, &e.ext, &mut taken), self.info.tags(k)))
            .collect();
        if jobs.is_empty() {
            return;
        }
        for (k, s) in self.status.iter_mut().enumerate() {
            *s = if self.on[k] { RowStatus::Waiting } else { RowStatus::Idle };
        }
        self.stage = Stage::Ripping;
        self.stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let cover_of = self.release.filter(|_| self.cover).map(|i| self.releases[i].detail.release.id.clone()).filter(|id| !id.is_empty());
        let (drive, offset, checksums) = (self.read_drive.clone(), self.offset, self.checksums.clone());
        let (c, halt) = (ctx.clone(), self.stop.clone());
        let _ = std::thread::Builder::new().name("cd-rip".into()).spawn(move || rip_all(drive, toc, offset, e, jobs, cover_of, checksums, halt, tx, c));
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// The line above the buttons.
    pub fn status_line(&self) -> String {
        let num = |n: usize| realhires::stats::thousands(n as i64);
        let ticked = self.on.iter().filter(|o| **o).count();
        let ripped: Vec<&Ripped> = self.status.iter().filter_map(|s| if let RowStatus::Ripped(r) = s { Some(r) } else { None }).collect();
        let failed = self.status.iter().filter(|s| matches!(s, RowStatus::Failed(_))).count();
        match self.stage {
            Stage::Idle if !self.message.is_empty() => tr_text(&self.message),
            Stage::Idle => tr!("Put an audio CD into the drive and read it.").to_string(),
            Stage::Reading => tr!("Reading the disc…").to_string(),
            Stage::Ready if ticked == 1 => tr!("1 track to rip to {format}.", format = tr_name(&self.format)).to_string(),
            Stage::Ready => tr!("{n} tracks to rip to {format}.", n = num(ticked), format = tr_name(&self.format)).to_string(),
            Stage::Ripping if self.stop.load(Ordering::Relaxed) => tr!("Stopping after the track being read…").to_string(),
            Stage::Ripping => {
                let done = ripped.len() + failed;
                tr!("Ripped {i} of {n} tracks…", i = num(done), n = num(ticked)).to_string()
            }
            Stage::Done if ripped.is_empty() => tr!("No track was ripped; the rows say why.").to_string(),
            Stage::Done => {
                let accurate = ripped.iter().filter(|r| matches!(r.check, ArCheck::Accurate { .. })).count();
                let mut text = if ripped.len() == 1 {
                    tr!("1 track was ripped.").to_string()
                } else {
                    tr!("{n} tracks were ripped.", n = num(ripped.len())).to_string()
                };
                if ripped.iter().any(|r| matches!(r.check, ArCheck::Accurate { .. } | ArCheck::NotAccurate { .. })) {
                    text = format!("{text} {}", tr!("AccurateRip confirms {a} of them.", a = num(accurate)));
                }
                if failed == 1 {
                    text = format!("{text} {}", tr!("1 track was not ripped; its row says why."));
                } else if failed > 1 {
                    text = format!("{text} {}", tr!("{n} tracks were not ripped; their rows say why.", n = num(failed)));
                }
                text
            }
        }
    }

    /// The Status cell of a track, and the full sentence for its tooltip.
    pub fn status_cell(&self, k: usize) -> (String, String) {
        match self.status.get(k) {
            Some(RowStatus::Waiting) => (tr!("Waiting…").to_string(), String::new()),
            Some(RowStatus::Ripping(p)) => (tr!("Ripping… {p} %", p = (p * 100.0).round() as u32).to_string(), String::new()),
            Some(RowStatus::Ripped(r)) => {
                let cell = match &r.check {
                    ArCheck::Accurate { confidence, .. } => tr!("Accurate ({n})", n = confidence).to_string(),
                    ArCheck::NotAccurate { .. } => tr!("Not accurate").to_string(),
                    ArCheck::NotInDatabase => tr!("Ripped; not in AccurateRip").to_string(),
                    ArCheck::Unknown(_) => tr!("Ripped").to_string(),
                };
                let mut full = vec![tr!("Ripped: {name}", name = r.dst.clone()).to_string()];
                let check = cdrip::check_text(&r.check);
                if !check.is_empty() {
                    full.push(tr_text(&check));
                }
                if !r.note.is_empty() {
                    full.push(tr_text(&r.note));
                }
                (cell, full.join(" "))
            }
            Some(RowStatus::Failed(why)) => (tr_text(why), tr_text(why)),
            _ => (String::new(), String::new()),
        }
    }

    fn offset_note(&self) -> String {
        match &self.offset_from {
            OffsetFrom::Unknown => String::new(),
            OffsetFrom::Looking => tr!("Looking for the drive in AccurateRip's list of drives…").to_string(),
            OffsetFrom::List => tr!("From AccurateRip's list of drives.").to_string(),
            OffsetFrom::Mine => tr!("Set by you for this drive.").to_string(),
            OffsetFrom::NotListed => tr!(
                "This drive is not in AccurateRip's list. Set its read offset if you know it; with a wrong one, AccurateRip cannot confirm the tracks."
            )
            .to_string(),
            OffsetFrom::Failed(e) => tr_text(e),
        }
    }

    fn lookup_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        match self.lookup.clone() {
            Lookup::None => {}
            Lookup::Looking => {
                ui.label(RichText::new(tr!("Looking the disc up on MusicBrainz…")).color(pal.secondary));
            }
            Lookup::NotFound => {
                ui.label(RichText::new(tr!("MusicBrainz does not know this disc. Type its names below.")).color(pal.secondary));
            }
            Lookup::Failed(e) => {
                ui.label(RichText::new(tr_text(&e)).color(crate::style::error_color(pal)));
            }
            Lookup::Found => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(tr!("Release:")).color(pal.text));
                    let none = tr!("None of these (type the names)").to_string();
                    let shown = self.release.map(|i| self.releases[i].describe()).unwrap_or_else(|| none.clone());
                    let mut pick = None;
                    egui::ComboBox::from_id_salt("rip-release").selected_text(shown).width(480.0).show_ui(ui, |ui| {
                        for (i, r) in self.releases.iter().enumerate() {
                            if ui.selectable_label(self.release == Some(i), r.describe()).clicked() {
                                pick = Some(Some(i));
                            }
                        }
                        if ui.selectable_label(self.release.is_none(), none).clicked() {
                            pick = Some(None);
                        }
                    });
                    if let Some(p) = pick {
                        if p.is_some() {
                            self.choose_release(p);
                        } else {
                            self.release = None;
                        }
                    }
                });
            }
        }
    }

    /// The album's fields, two to a row.  2.30 (issue #13 1bj): rows of their own instead of
    /// a grid, so the fields share the window's width (the grid kept the widths of its first
    /// frame, and the fields stayed narrow).
    fn fields_ui(&mut self, ui: &mut Ui) {
        let (album, album_artist, date, genre, disc) = (tr!("Album:"), tr!("Album artist:"), tr!("Date:"), tr!("Genre:"), tr!("Disc:"));
        let label_w = [album, album_artist, date, genre, disc].iter().map(|t| crate::pages::text_width(ui, t, &egui::TextStyle::Body.resolve(ui.style()))).fold(0.0f32, f32::max) + 6.0;
        let gap = ui.spacing().item_spacing.x;
        let field_w = ((ui.available_width() - 2.0 * label_w - 4.0 * gap - 12.0) / 2.0).max(120.0);
        let h = ui.spacing().interact_size.y;
        let label = |ui: &mut Ui, text: &str| {
            ui.allocate_ui_with_layout(vec2(label_w, h), Layout::left_to_right(Align::Center), |ui| ui.label(text));
        };
        ui.horizontal(|ui| {
            label(ui, album);
            ui.add(egui::TextEdit::singleline(&mut self.info.album).desired_width(field_w));
            ui.add_space(12.0);
            label(ui, album_artist);
            ui.add(egui::TextEdit::singleline(&mut self.info.album_artist).desired_width(field_w));
        });
        ui.horizontal(|ui| {
            label(ui, date);
            ui.add(egui::TextEdit::singleline(&mut self.info.date).desired_width(field_w));
            ui.add_space(12.0);
            label(ui, genre);
            ui.add(egui::TextEdit::singleline(&mut self.info.genre).desired_width(field_w));
        });
        ui.horizontal(|ui| {
            label(ui, disc);
            ui.add(egui::DragValue::new(&mut self.info.disc).range(1..=99));
            ui.label(tr!("of"));
            ui.add(egui::DragValue::new(&mut self.info.discs).range(1..=99));
        });
        self.info.discs = self.info.discs.max(self.info.disc);
    }

    /// The tracks: a row each with its tick, number, title, artist, length and status.  2.30
    /// (issue #13 1bj): the columns are worked out from the list's width (a grid kept the
    /// widths of its first frame: the titles were cut to two characters while the right of
    /// the window stayed empty).
    fn table(&mut self, ui: &mut Ui, pal: &Palette, height: f32) {
        let Some(toc) = self.toc.clone() else { return };
        let audio = toc.audio_indexes();
        let mut rects = vec![];
        egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(height).id_salt("rip-rows").show(ui, |ui| {
            let gap = 8.0;
            let w = ui.available_width();
            let (check_w, num_w, len_w) = (24.0, 26.0, 52.0);
            let status_w = (w * 0.22).clamp(120.0, 260.0);
            let rest = (w - check_w - num_w - len_w - status_w - 5.0 * gap).max(200.0);
            let title_w = rest * 0.6;
            let artist_w = rest - title_w;
            let widths = [check_w, num_w, title_w, artist_w, len_w, status_w];
            let h = ui.spacing().interact_size.y + 4.0;
            let cells = |ui: &mut Ui, zebra: bool, add: &mut dyn FnMut(usize, &mut Ui)| {
                let (rect, _) = ui.allocate_exact_size(vec2(w, h), egui::Sense::hover());
                if zebra {
                    ui.painter().rect_filled(rect, egui::CornerRadius::same(4), pal.zebra);
                }
                let mut x = rect.left();
                for (i, cw) in widths.iter().enumerate() {
                    let r = egui::Rect::from_min_size(egui::pos2(x, rect.top()), vec2(*cw, h));
                    ui.scope_builder(egui::UiBuilder::new().max_rect(r).layout(Layout::left_to_right(Align::Center)), |ui| add(i, ui));
                    x += cw + gap;
                }
            };
            cells(ui, false, &mut |i, ui| {
                let head = ["", "#", tr!("Title"), tr!("Artist"), tr!("Length"), tr!("Status")][i];
                ui.label(RichText::new(head).color(pal.secondary));
            });
            for k in 0..self.on.len() {
                let (cell, full) = self.status_cell(k);
                let failed = matches!(self.status.get(k), Some(RowStatus::Failed(_)))
                    || matches!(self.status.get(k), Some(RowStatus::Ripped(r)) if matches!(r.check, ArCheck::NotAccurate { .. }));
                let color = if failed { crate::style::error_color(pal) } else { pal.secondary };
                let length = length_text(audio.get(k).map_or(0.0, |i| toc.seconds(*i)));
                let mut clicked = false;
                let mut title_rect = None;
                let (on, tracks) = (&mut self.on, &mut self.info.tracks);
                cells(ui, k % 2 == 1, &mut |i, ui| match i {
                    0 => {
                        ui.checkbox(&mut on[k], "");
                    }
                    1 => {
                        ui.label(format!("{}", k + 1));
                    }
                    2 => {
                        if let Some((title, _)) = tracks.get_mut(k) {
                            title_rect = Some(ui.add(egui::TextEdit::singleline(title).desired_width(title_w - 4.0)).rect);
                        }
                    }
                    3 => {
                        if let Some((_, artist)) = tracks.get_mut(k) {
                            ui.add(egui::TextEdit::singleline(artist).desired_width(artist_w - 4.0).hint_text(tr!("Album artist")));
                        }
                    }
                    4 => {
                        ui.label(&length);
                    }
                    _ => {
                        let g = elided(ui, &cell, look::text(12.5), color, status_w);
                        let r = ui.add(egui::Label::new(g).sense(egui::Sense::click()));
                        let r = if full.is_empty() { r } else { r.on_hover_text(&full) };
                        clicked |= r.clicked();
                    }
                });
                if clicked {
                    self.selected = Some(k);
                }
                rects.extend(title_rect);
            }
        });
        self.title_rects = rects;
    }

    /// Draw the window; `keys`: whether Esc belongs to it.  Returns (keep it open, a rip has
    /// just finished, player.json must be saved).
    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette, state: &mut PlayerState, mb_server: &str, keys: bool) -> (bool, bool, bool) {
        let finished = self.poll();
        if self.minimized {
            return (true, finished, false); // 2.30 (1bk): only the row at the foot of the sidebar
        }
        let ripping = self.busy();
        let list = crate::convertwin::encoders(state);
        if !list.iter().any(|e| e.name == self.format) {
            self.format = crate::convertwin::DEFAULT_FORMAT.into();
        }
        let screen = ctx.content_rect();
        let size = vec2((screen.width() - 40.0).min(900.0), (screen.height() - 60.0).min(680.0));
        let mut open = true;
        let mut close = false;
        let mut start = false;
        let mut save = false;
        let mut read = false;
        egui::Window::new(tr!("Rip Audio CD"))
            .id(egui::Id::new(WINDOW_ID))
            
            .collapsible(false)
            .resizable([true, true])
            .default_size(size)
            .min_width(size.x.min(620.0))
            .min_height(size.y.min(420.0))
            .max_size(screen.size() - vec2(20.0, 40.0))
            .constrain_to(screen)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .phone_page(ctx, &mut open, tr!("Rip Audio CD"))
            .show(ctx, |ui| {
                ui.add_enabled_ui(!ripping, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr!("Drive:")).color(pal.text));
                        let shown = self.drives.get(self.drive).map(Drive::label).unwrap_or_else(|| tr!("No drive found").to_string());
                        egui::ComboBox::from_id_salt("rip-drive").selected_text(shown).width(360.0).show_ui(ui, |ui| {
                            for (i, d) in self.drives.iter().enumerate() {
                                ui.selectable_value(&mut self.drive, i, d.label());
                            }
                        });
                        if ui.button(tr!("Look Again")).clicked() {
                            self.drives = cdrip::drives();
                            self.drive = self.drive.min(self.drives.len().saturating_sub(1));
                        }
                        let r = ui.add_enabled(self.stage != Stage::Reading, egui::Button::new(tr!("Read Disc")));
                        self.read_rect = r.rect;
                        if r.clicked() {
                            read = true;
                        }
                    });
                    if let Some(toc) = &self.toc {
                        let total: f64 = toc.audio_indexes().iter().map(|i| toc.seconds(*i)).sum();
                        let text = tr!("Audio CD: {n} tracks, {length}.", n = toc.audio_count(), length = length_text(total));
                        ui.label(RichText::new(text).color(pal.secondary));
                    }
                    self.lookup_ui(ui, pal);
                    if self.toc.is_some() {
                        self.fields_ui(ui);
                    }
                });
                ui.add_space(4.0);
                let below = if self.below > 0.0 { self.below } else { 240.0 };
                let height = (ui.available_height() - below).max(100.0);
                ui.add_enabled_ui(!ripping, |ui| self.table(ui, pal, height));
                let top = ui.cursor().top();
                ui.add_space(4.0);
                ui.add_enabled_ui(!ripping, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr!("Format:")).color(pal.text));
                        let before = self.format.clone();
                        egui::ComboBox::from_id_salt("rip-format").selected_text(tr_name(&self.format)).width(240.0).show_ui(ui, |ui| {
                            for e in &list {
                                ui.selectable_value(&mut self.format, e.name.clone(), tr_name(&e.name));
                            }
                        });
                        if self.format != before {
                            state.convert_format = self.format.clone();
                            save = true;
                        }
                        ui.label(RichText::new(tr!("Destination:")).color(pal.text));
                        let max = (ui.available_width() - 120.0).max(160.0);
                        let g = elided(ui, &self.folder, look::text(12.5), pal.text, max);
                        ui.label(g);
                        let clicked = ui.button(tr!("Choose…")).clicked();
                        if let Some(d) = crate::folderbrowse::folder(ui.ctx(), clicked, "rip-folder", tr!("Folder for ripped CDs")) {
                            self.folder = d.to_string_lossy().into_owned();
                            state.rip_folder = self.folder.clone();
                            save = true;
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr!("Read offset:")).color(pal.text));
                        let before = self.offset;
                        ui.add_enabled(
                            self.offset_from != OffsetFrom::Looking,
                            egui::DragValue::new(&mut self.offset).range(-cdrip::MAX_OFFSET..=cdrip::MAX_OFFSET),
                        );
                        ui.label(tr!("samples"));
                        if self.offset != before {
                            let key = self.read_drive_or_chosen().key();
                            state.cd_offsets.retain(|(k, _)| *k != key);
                            state.cd_offsets.push((key, self.offset));
                            self.offset_from = OffsetFrom::Mine;
                            save = true;
                        }
                        if self.offset_from == OffsetFrom::Mine {
                            if let Some(v) = self.list_offset {
                                if ui.button(tr!("Use AccurateRip's")).clicked() {
                                    let key = self.read_drive_or_chosen().key();
                                    state.cd_offsets.retain(|(k, _)| *k != key);
                                    self.offset = v;
                                    self.offset_from = OffsetFrom::List;
                                    save = true;
                                }
                            }
                        }
                        ui.label(RichText::new(self.offset_note()).small().color(pal.secondary));
                    });
                    let has_cover = self.release.is_some();
                    ui.add_enabled(has_cover, egui::Checkbox::new(&mut self.cover, tr!("Add the cover from the Cover Art Archive")));
                });
                ui.label(
                    RichText::new(tr!(
                        "Each track is compared with AccurateRip, which keeps the checksums of other people's rips of the same disc. Only the disc's ids are sent to MusicBrainz and AccurateRip."
                    ))
                    .small()
                    .color(pal.secondary),
                );
                if let Some(k) = self.selected.filter(|k| *k < self.status.len()) {
                    let (_, full) = self.status_cell(k);
                    if !full.is_empty() {
                        ui.label(RichText::new(format!("{}: {full}", k + 1)).small().color(pal.secondary));
                    }
                }
                ui.label(RichText::new(self.status_line()).color(pal.text));
                if ripping {
                    let ticked = self.on.iter().filter(|o| **o).count().max(1) as f32;
                    let done: f32 = self
                        .status
                        .iter()
                        .map(|s| match s {
                            RowStatus::Ripped(_) | RowStatus::Failed(_) => 1.0,
                            RowStatus::Ripping(p) => *p,
                            _ => 0.0,
                        })
                        .sum();
                    ui.add(egui::ProgressBar::new(done / ticked).desired_height(6.0));
                }
                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let r = pill_button(ui, pal, None, tr!("Close"), false, !ripping);
                    if r.clicked() || (keys && !ripping && ui.input(|i| i.key_pressed(egui::Key::Escape))) {
                        close = true;
                    }
                    // 2.30 (issue #13 1bk): out of the way while it rips; the sidebar's row brings it back
                    let r = pill_button(ui, pal, None, tr!("Minimize"), false, true)
                        .on_hover_text(tr!("Put this window away; the rip goes on, and the row at the bottom of the sidebar opens it again."));
                    self.minimize_rect = r.rect;
                    if r.clicked() {
                        self.minimized = true;
                    }
                    if ripping {
                        let r = pill_button(ui, pal, None, tr!("Stop"), true, !self.stop.load(Ordering::Relaxed));
                        self.stop_rect = r.rect;
                        if r.clicked() {
                            self.stop();
                        }
                    } else {
                        let ok = self.toc.is_some()
                            && matches!(self.stage, Stage::Ready | Stage::Done)
                            && self.on.iter().any(|o| *o)
                            && self.offset_from != OffsetFrom::Looking
                            && !self.folder.trim().is_empty()
                            && list.iter().any(|e| e.name == self.format);
                        let r = pill_button(ui, pal, None, tr!("Rip"), true, ok);
                        self.rip_rect = r.rect;
                        if r.clicked() {
                            start = true;
                        }
                    }
                    if let Some(f) = self.ripped().into_iter().next().filter(|_| !ripping) {
                        if pill_button(ui, pal, None, tr!("Show Folder"), false, true).clicked() {
                            crate::style::reveal_in_file_manager(&f);
                        }
                    }
                });
                self.below = ui.cursor().top() - top;
            });
        if (!open || close) && !ripping {
            self.stop();
            return (false, finished, save);
        }
        if read {
            self.read_disc(ctx, state, mb_server);
        }
        if start {
            if let Some(e) = list.into_iter().find(|e| e.name == self.format) {
                self.start(ctx, e);
            }
        }
        (true, finished, save)
    }

    /// The drive the disc was read in, else the one chosen.
    fn read_drive_or_chosen(&self) -> Drive {
        if self.toc.is_some() {
            self.read_drive.clone()
        } else {
            self.drives.get(self.drive).cloned().unwrap_or_default()
        }
    }
}

impl Drop for RipWin {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The rip thread: the ticked tracks one after another.
#[allow(clippy::too_many_arguments)]
fn rip_all(
    drive: Drive,
    toc: Toc,
    offset: i32,
    e: Encoder,
    jobs: Vec<(usize, PathBuf, Changes)>,
    cover_of: Option<String>,
    checksums: Option<Checksums>,
    halt: Arc<AtomicBool>,
    tx: Sender<Msg>,
    c: egui::Context,
) {
    let send = |m: Msg| {
        let _ = tx.send(m);
        c.request_repaint();
    };
    let fail_all = |why: &str| {
        for (k, ..) in &jobs {
            send(Msg::Done(*k, Err(why.to_string())));
        }
        send(Msg::Finished);
    };
    let mut disc = match cdrip::open(&drive) {
        Ok(d) => d,
        Err(why) => return fail_all(&why),
    };
    match disc.toc() {
        Ok(t) if t == toc => {}
        Ok(_) => return fail_all(cdrip::DISC_CHANGED),
        Err(why) => return fail_all(&why),
    }
    let checksums = checksums.unwrap_or_else(|| cdrip::fetch_checksums(&toc.accuraterip()));
    let cover = cover_of.and_then(|id| realhires::coverart::CoverArtClient::new(None).with_stop(halt.clone()).front(&id, false).ok().flatten());
    let mut gone: Option<String> = None; // 2.38.1: the disc was taken out
    for (k, dst, tags) in &jobs {
        if halt.load(Ordering::Relaxed) {
            send(Msg::Done(*k, Err(cdrip::STOPPED.into())));
            continue;
        }
        if let Some(why) = &gone {
            send(Msg::Done(*k, Err(why.clone())));
            continue;
        }
        send(Msg::Started(*k));
        let mut last = 0.0f32;
        let mut progress = |p: f32| {
            if p - last >= 0.02 || p >= 1.0 {
                last = p;
                send(Msg::Progress(*k, p));
            }
        };
        let r = cdrip::rip_track(disc.as_mut(), &toc, *k, offset, &e, tags, cover.as_deref(), dst, &checksums, &halt, &mut progress);
        if !r.message.is_empty() {
            gone = cdrip::still_there(disc.as_mut(), &toc, &halt).err();
        }
        send(Msg::Done(*k, Ok(r)));
    }
    send(Msg::Finished);
}

impl Player {
    /// Settings → Library → Rip an Audio CD…: one window at a time; it reads the first
    /// drive's disc at once.
    pub fn open_rip(&mut self, ctx: &egui::Context) {
        if self.files_elsewhere() || self.rip_win.is_some() {
            return; // 2.16: while another computer's library is in use, nothing is written here
        }
        let mut w = RipWin::new(&self.state, &self.scanner.cfg.library_folders);
        if !w.drives.is_empty() {
            w.read_disc(ctx, &self.state, &self.scanner.cfg.musicbrainz_server);
        } else {
            w.message = cdrip::NO_DRIVE.into();
        }
        self.rip_win = Some(w);
    }
}

/// Draw the Rip Audio CD window, if open; true when it was (Esc then belonged to it).
pub fn rip_window(p: &mut Player, ctx: &egui::Context, pal: &Palette, keys: bool) -> bool {
    let Some(mut w) = p.rip_win.take() else { return false };
    let shown = !w.minimized;
    let server = p.scanner.cfg.musicbrainz_server.clone();
    let (keep, finished, save) = w.show(ctx, pal, &mut p.state, &server, keys);
    if save {
        p.save_state();
    }
    if finished && !w.ripped().is_empty() {
        // tracks ripped into a library folder join the library
        p.update_library();
    }
    if keep {
        p.rip_win = Some(w);
    }
    shown
}

impl RipWin {
    /// 2.30 (issue #13 1bk): the row of a minimized window at the foot of the sidebar: what it
    /// does, and how far the rip is (None when it does not rip).
    pub fn job_row(&self) -> Option<(String, Option<f32>)> {
        if !self.minimized {
            return None;
        }
        let text = tr!("Rip Audio CD: {status}", status = self.status_line()).to_string();
        if !self.busy() {
            return Some((text, None));
        }
        let ticked = self.on.iter().filter(|o| **o).count().max(1) as f32;
        let done: f32 = self
            .status
            .iter()
            .map(|s| match s {
                RowStatus::Ripped(_) | RowStatus::Failed(_) => 1.0,
                RowStatus::Ripping(p) => *p,
                _ => 0.0,
            })
            .sum();
        Some((text, Some((done / ticked).clamp(0.0, 1.0))))
    }
}
