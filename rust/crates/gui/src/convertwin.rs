//! The Convert window (2.19, issue #13 item 4): the converter of `realhires::convert` for
//! the songs of a song's, an album's, a group's or a selection's menu.  **Format** lists
//! FFmpeg's encoders this FFmpeg has (FLAC, ALAC, WAV, AIFF, WavPack, MP3, AAC, Opus, Ogg
//! Vorbis) and the command-line encoders the user added with **Add Command-Line Encoder…**
//! (a ready-made template for LAME, qaac, opusenc, flac or oggenc, or one's own: the
//! program, its parameters with `%s` and `%d`, the extension and the bits it is given);
//! **Edit…** and **Remove** change the chosen one.  **Destination** is a "Converted" folder
//! beside the first song, or a folder chosen with **Choose…**.  **Convert** converts the
//! songs (several at a time), each row says what happened, **Stop** leaves the songs not yet
//! started, and **Show Folder** opens the destination.  The songs are never changed; the
//! encoders, the format and a chosen folder are kept in player.json.  The window cannot be
//! closed while it converts (Stop first).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use egui::{pos2, vec2, Align2, CornerRadius, Rect, RichText, Sense, Ui};
use realhires::convert::{self, Converted, Encoder, How};
use realhires::i18n::{tr_name, tr_text};
use realhires::playerstate::PlayerState;
use realhires::tr;

use crate::look::{self, Palette};
use crate::pages::{elided, pill_button};
use crate::player::Player;
use crate::phone::PhonePage;

pub const WINDOW_ID: &str = "player-convert";
const ROW_H: f32 = 24.0;
/// Songs converted at the same time, at most.
pub const JOBS: usize = 8;
/// The format chosen when none was (FFmpeg always has FLAC).
pub const DEFAULT_FORMAT: &str = "FLAC";

enum Msg {
    Started(usize),
    Done(usize, Converted),
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Ready,
    Converting,
    Done,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Waiting,
    Converting,
    /// the new file, and a note (the core's sentence) or ""
    Converted(String, String),
    /// the reason (the core's sentence, or FFmpeg's or the encoder's words)
    Failed(String),
}

pub struct Row {
    pub path: String,
    pub title: String,
    pub status: Status,
}

/// The fields of Add Command-Line Encoder… (and Edit…).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EncoderForm {
    pub name: String,
    pub program: String,
    pub params: String,
    pub ext: String,
    pub bits: u32,
    /// the name of the encoder being edited (None: a new one)
    pub editing: Option<String>,
    pub error: String,
}

impl EncoderForm {
    fn new() -> EncoderForm {
        EncoderForm { bits: 16, ..Default::default() }
    }

    fn of(e: &Encoder) -> EncoderForm {
        let How::Command { program, params, bits } = &e.how else { return EncoderForm::new() };
        EncoderForm {
            name: e.name.clone(),
            program: program.clone(),
            params: params.clone(),
            ext: e.ext.trim_start_matches('.').to_string(),
            bits: *bits,
            editing: Some(e.name.clone()),
            error: String::new(),
        }
    }

    /// Fill in a ready-made template (`convert::PRESETS`); the program stays as chosen.
    pub fn preset(&mut self, i: usize) {
        if let Some((name, params, ext, bits)) = convert::PRESETS.get(i) {
            self.name = name.to_string();
            self.params = params.to_string();
            self.ext = ext.to_string();
            self.bits = *bits;
            self.error.clear();
        }
    }
}

/// Save the form into `encoders` (a full sentence when it cannot be).
pub fn save_encoder(encoders: &mut Vec<Encoder>, form: &EncoderForm) -> Result<Encoder, String> {
    let e = convert::command_encoder(&form.name, &form.program, &form.params, &form.ext, form.bits)?;
    let builtin = convert::builtin_all().iter().any(|b| b.name.eq_ignore_ascii_case(&e.name));
    let other = encoders.iter().any(|x| x.name.eq_ignore_ascii_case(&e.name) && Some(&x.name) != form.editing.as_ref());
    if builtin || other {
        return Err(tr!("An encoder with this name is already in the list.").to_string());
    }
    match form.editing.as_ref().and_then(|n| encoders.iter().position(|x| &x.name == n)) {
        Some(i) => encoders[i] = e.clone(),
        None if encoders.len() >= convert::MAX_ENCODERS => {
            return Err(tr!("The list holds at most {n} command-line encoders.", n = convert::MAX_ENCODERS).to_string())
        }
        None => encoders.push(e.clone()),
    }
    Ok(e)
}

pub struct ConvertWin {
    pub heading: String,
    pub rows: Vec<Row>,
    /// the chosen encoder's name
    pub format: String,
    /// where the files go
    pub folder: String,
    /// whether `folder` was chosen (else the "Converted" folder beside the first song)
    pub chosen_folder: bool,
    pub stage: Stage,
    pub form: Option<EncoderForm>,
    rx: Option<Receiver<Msg>>,
    stop: Arc<AtomicBool>,
    pub selected: Option<usize>,
    /// where its buttons were drawn (for the tests)
    pub convert_rect: Rect,
    pub stop_rect: Rect,
}

/// The encoders the Format list offers: FFmpeg's, then the user's.
pub fn encoders(state: &PlayerState) -> Vec<Encoder> {
    let mut all = convert::builtin(convert::ffmpeg_encoders());
    all.extend(state.encoders.iter().cloned());
    all
}

impl ConvertWin {
    pub fn new(rows: Vec<(String, String)>, heading: String, state: &PlayerState) -> ConvertWin {
        let first = rows.first().map(|r| r.0.clone()).unwrap_or_default();
        let chosen_folder = !state.convert_folder.is_empty();
        let folder = if chosen_folder { state.convert_folder.clone() } else { convert::default_folder(&first) };
        let known = encoders(state);
        let format = if known.iter().any(|e| e.name == state.convert_format) { state.convert_format.clone() } else { DEFAULT_FORMAT.to_string() };
        ConvertWin {
            heading,
            rows: rows.into_iter().map(|(path, title)| Row { path, title, status: Status::Waiting }).collect(),
            format,
            folder,
            chosen_folder,
            stage: Stage::Ready,
            form: None,
            rx: None,
            stop: Arc::new(AtomicBool::new(false)),
            selected: None,
            convert_rect: Rect::NOTHING,
            stop_rect: Rect::NOTHING,
        }
    }

    pub fn busy(&self) -> bool {
        self.stage == Stage::Converting
    }

    /// The new files of the last run.
    pub fn converted(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter_map(|r| match &r.status {
                Status::Converted(dst, _) => Some(dst.clone()),
                _ => None,
            })
            .collect()
    }

    /// Take what the threads posted; true when the run has just finished.
    fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        let mut finished = false;
        while let Ok(m) = rx.try_recv() {
            match m {
                Msg::Started(i) => {
                    if let Some(r) = self.rows.get_mut(i) {
                        r.status = Status::Converting;
                    }
                }
                Msg::Done(i, c) => {
                    if let Some(r) = self.rows.get_mut(i) {
                        r.status = if c.message.is_empty() { Status::Converted(c.dst, c.note) } else { Status::Failed(c.message) };
                    }
                }
                Msg::Finished => finished = true,
            }
        }
        if finished {
            self.rx = None;
            self.stage = Stage::Done;
        }
        finished
    }

    /// Convert every song with `e` in a thread.
    pub fn start(&mut self, ctx: &egui::Context, e: Encoder) {
        if self.busy() || self.rows.is_empty() {
            return;
        }
        for r in &mut self.rows {
            r.status = Status::Waiting;
        }
        self.stage = Stage::Converting;
        self.stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let songs: Vec<String> = self.rows.iter().map(|r| r.path.clone()).collect();
        let (folder, halt, c) = (self.folder.clone(), self.stop.clone(), ctx.clone());
        let jobs = std::thread::available_parallelism().map_or(2, |n| n.get()).min(JOBS);
        let _ = std::thread::Builder::new().name("convert".into()).spawn(move || {
            let tx2 = tx.clone();
            let c2 = c.clone();
            let started = move |i: usize| {
                let _ = tx2.send(Msg::Started(i));
                c2.request_repaint();
            };
            let tx3 = tx.clone();
            let c3 = c.clone();
            let done = move |i: usize, r: Converted| {
                let _ = tx3.send(Msg::Done(i, r));
                c3.request_repaint();
            };
            convert::convert_all(&e, &songs, &folder, jobs, &halt, &started, &done);
            let _ = tx.send(Msg::Finished);
            c.request_repaint();
        });
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// The line above the buttons.
    pub fn status_line(&self) -> String {
        let num = |n: usize| realhires::stats::thousands(n as i64);
        let n = self.rows.len();
        let finished = self.rows.iter().filter(|r| matches!(r.status, Status::Converted(..) | Status::Failed(_))).count();
        let failed = self.rows.iter().filter(|r| matches!(r.status, Status::Failed(_))).count();
        match self.stage {
            Stage::Ready => tr!("{n} songs to convert to {format}.", n = num(n), format = tr_name(&self.format)).to_string(),
            Stage::Converting if self.stop.load(Ordering::Relaxed) => tr!("Stopping after the songs being converted…").to_string(),
            Stage::Converting => tr!("Converted {i} of {n} songs…", i = num(finished), n = num(n)).to_string(),
            Stage::Done if failed == n => tr!("None of the {n} songs was converted; their rows say why.", n = num(n)).to_string(),
            Stage::Done => {
                let head = tr!("{n} songs were converted.", n = num(n - failed)).to_string();
                if failed == 0 {
                    head
                } else {
                    format!("{head} {}", tr!("{n} songs were not converted; their rows say why.", n = num(failed)))
                }
            }
        }
    }

    fn status_cell(&self, i: usize) -> String {
        match &self.rows[i].status {
            Status::Waiting if self.stage == Stage::Converting => tr!("Waiting…").to_string(),
            Status::Waiting => String::new(),
            Status::Converting => tr!("Converting…").to_string(),
            Status::Converted(dst, note) => {
                let name = realhires::paths::file_name(dst);
                if note.is_empty() {
                    tr!("Converted: {name}", name = name).to_string()
                } else {
                    format!("{} {}", tr!("Converted: {name}", name = name), tr_text(note))
                }
            }
            Status::Failed(why) => tr_text(why).to_string(),
        }
    }

    fn table(&mut self, ui: &mut Ui, pal: &Palette, height: f32) {
        let w = ui.available_width();
        let cols = [0.42, 0.58];
        let heads = [tr!("Song"), tr!("Status")];
        let (rect, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
        let mut x = rect.left();
        for (c, h) in cols.iter().zip(heads) {
            ui.painter().text(pos2(x + 4.0, rect.center().y), Align2::LEFT_CENTER, h, look::title(11.5), pal.secondary);
            x += c * w;
        }
        let mut clicked = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(height).id_salt("convert-rows").show_rows(ui, ROW_H, self.rows.len(), |ui, range| {
            let w = ui.available_width();
            for i in range {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::click());
                if self.selected == Some(i) {
                    ui.painter().rect_filled(rect, CornerRadius::same(4), pal.selection);
                } else if i % 2 == 1 {
                    ui.painter().rect_filled(rect, CornerRadius::same(4), pal.zebra);
                }
                let failed = matches!(self.rows[i].status, Status::Failed(_));
                let cells = [tr_name(&self.rows[i].title).to_string(), self.status_cell(i)];
                let mut x = rect.left();
                for (k, text) in cells.iter().enumerate() {
                    let color = if k == 1 && failed { crate::style::error_color(pal) } else if k == 1 { pal.secondary } else { pal.text };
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

    /// The fields of Add Command-Line Encoder…; true when the encoders changed.
    fn form_ui(&mut self, ui: &mut Ui, pal: &Palette, state: &mut PlayerState) -> bool {
        let Some(form) = self.form.as_mut() else { return false };
        let mut changed = false;
        let mut close = false;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            let title = if form.editing.is_some() { tr!("Edit Command-Line Encoder") } else { tr!("Add Command-Line Encoder") };
            ui.label(RichText::new(title).strong().color(pal.text));
            egui::Grid::new("convert-encoder-form").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                ui.label(tr!("Ready-made:"));
                egui::ComboBox::from_id_salt("convert-preset").selected_text(tr!("Choose a template…")).width(260.0).show_ui(ui, |ui| {
                    for (i, (name, ..)) in convert::PRESETS.iter().enumerate() {
                        if ui.selectable_label(false, *name).clicked() {
                            form.preset(i);
                        }
                    }
                });
                ui.end_row();
                ui.label(tr!("Name:"));
                ui.add(egui::TextEdit::singleline(&mut form.name).char_limit(convert::MAX_NAME).desired_width(320.0));
                ui.end_row();
                ui.label(tr!("Program:"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut form.program).desired_width(320.0));
                    if ui.button(tr!("Browse…")).clicked() {
                        if let Some(f) = crate::filepick::FileDialog::new().set_title(tr!("Choose the encoder's program")).pick_file() {
                            form.program = f.to_string_lossy().into_owned();
                        }
                    }
                });
                ui.end_row();
                ui.label(tr!("Parameters:"));
                ui.add(egui::TextEdit::singleline(&mut form.params).desired_width(420.0).font(egui::TextStyle::Monospace));
                ui.end_row();
                ui.label(tr!("Extension:"));
                ui.add(egui::TextEdit::singleline(&mut form.ext).char_limit(10).desired_width(80.0));
                ui.end_row();
                ui.label(tr!("Bit depth:"));
                ui.horizontal(|ui| {
                    ui.radio_value(&mut form.bits, 16, tr!("16-bit"));
                    ui.radio_value(&mut form.bits, 24, tr!("24-bit"));
                    ui.radio_value(&mut form.bits, 32, tr!("32-bit float"));
                });
                ui.end_row();
            });
            ui.label(
                RichText::new(tr!(
                    "%d is the new file and %s the song as a WAV file; without %s the encoder reads the WAV from its standard input (write - where its input goes). The app writes the song's tags and picture into the new file."
                ))
                .small()
                .color(pal.secondary),
            );
            if !form.error.is_empty() {
                ui.label(RichText::new(tr_text(&form.error)).color(crate::style::error_color(pal)));
            }
            ui.horizontal(|ui| {
                if ui.button(tr!("Save")).clicked() {
                    match save_encoder(&mut state.encoders, form) {
                        Ok(e) => {
                            // a renamed encoder stays the chosen one
                            self.format = e.name;
                            changed = true;
                            close = true;
                        }
                        Err(m) => form.error = m,
                    }
                }
                if ui.button(tr!("Cancel")).clicked() {
                    close = true;
                }
            });
        });
        if close {
            self.form = None;
        }
        changed
    }

    /// Draw the window; `keys`: whether Esc belongs to it.  Returns (keep it open, the run
    /// has just finished, player.json must be saved).
    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette, state: &mut PlayerState, keys: bool) -> (bool, bool, bool) {
        let finished = self.poll();
        let converting = self.busy();
        let list = encoders(state);
        if !list.iter().any(|e| e.name == self.format) {
            self.format = DEFAULT_FORMAT.into();
        }
        let screen = ctx.content_rect();
        let size = vec2((screen.width() - 40.0).min(820.0), (screen.height() - 60.0).min(620.0));
        let mut open = true;
        let mut close = false;
        let mut start = false;
        let mut save = false;
        egui::Window::new(tr!("Convert"))
            .id(egui::Id::new(WINDOW_ID))
            
            .collapsible(false)
            .resizable([true, true])
            .default_size(size)
            .min_width(size.x.min(600.0))
            .min_height(size.y.min(400.0))
            .max_size(screen.size() - vec2(20.0, 40.0))
            .constrain_to(screen)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .phone_page(ctx, &mut open, tr!("Convert"))
            .show(ctx, |ui| {
                ui.label(RichText::new(tr_name(&self.heading)).font(look::title(18.0)).color(pal.text));
                ui.add_space(6.0);
                ui.add_enabled_ui(!converting, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr!("Format:")).color(pal.text));
                        let before = self.format.clone();
                        egui::ComboBox::from_id_salt("convert-format").selected_text(tr_name(&self.format)).width(240.0).show_ui(ui, |ui| {
                            let mut mine = false;
                            for e in &list {
                                if e.is_command() && !mine {
                                    mine = true;
                                    ui.separator();
                                }
                                ui.selectable_value(&mut self.format, e.name.clone(), tr_name(&e.name));
                            }
                        });
                        if self.format != before {
                            state.convert_format = self.format.clone();
                            save = true;
                        }
                        let chosen = list.iter().find(|e| e.name == self.format);
                        if let Some(e) = chosen.filter(|e| e.is_command()) {
                            if ui.button(tr!("Edit…")).clicked() {
                                self.form = Some(EncoderForm::of(e));
                            }
                            if ui.button(tr!("Remove")).clicked() {
                                let name = e.name.clone();
                                state.encoders.retain(|x| x.name != name);
                                self.format = DEFAULT_FORMAT.into();
                                state.convert_format.clear();
                                save = true;
                            }
                        }
                        if self.form.is_none() && ui.button(tr!("Add Command-Line Encoder…")).clicked() {
                            self.form = Some(EncoderForm::new());
                        }
                    });
                    if self.form_ui(ui, pal, state) {
                        state.convert_format = self.format.clone();
                        save = true;
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr!("Destination:")).color(pal.text));
                        let max = (ui.available_width() - 260.0).max(160.0);
                        let g = elided(ui, &self.folder, look::text(12.5), pal.text, max);
                        ui.label(g);
                        let clicked = ui.button(tr!("Choose…")).clicked();
                        if let Some(d) = crate::folderbrowse::folder(ui.ctx(), clicked, "convert-folder", tr!("Folder for the converted songs")) {
                            self.folder = d.to_string_lossy().into_owned();
                            self.chosen_folder = true;
                            state.convert_folder = self.folder.clone();
                            save = true;
                        }
                        if self.chosen_folder && ui.button(tr!("Beside the Songs")).clicked() {
                            self.folder = convert::default_folder(self.rows.first().map_or("", |r| r.path.as_str()));
                            self.chosen_folder = false;
                            state.convert_folder.clear();
                            save = true;
                        }
                    });
                });
                ui.label(
                    RichText::new(tr!(
                        "Lossless formats keep each song's sample rate and bit depth. The songs themselves are never changed; a name that is taken in the folder gets a number."
                    ))
                    .small()
                    .color(pal.secondary),
                );
                ui.add_space(4.0);
                let height = (ui.available_height() - 96.0).max(80.0);
                self.table(ui, pal, height);
                ui.add_space(4.0);
                if let Some(i) = self.selected.filter(|i| *i < self.rows.len()) {
                    // the chosen row in full (a reason is longer than its cell)
                    let status = match &self.rows[i].status {
                        Status::Converted(dst, note) if note.is_empty() => dst.clone(),
                        Status::Converted(dst, note) => format!("{dst} {}", tr_text(note)),
                        _ => self.status_cell(i),
                    };
                    let title = tr_name(&self.rows[i].title);
                    let text = if status.is_empty() { title.to_string() } else { format!("{title}: {status}") };
                    ui.label(RichText::new(text).small().color(pal.secondary));
                }
                ui.label(RichText::new(self.status_line()).color(pal.text));
                if converting {
                    let n = self.rows.len().max(1);
                    let done = self.rows.iter().filter(|r| matches!(r.status, Status::Converted(..) | Status::Failed(_))).count();
                    ui.add(egui::ProgressBar::new(done as f32 / n as f32).desired_height(6.0));
                }
                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let r = pill_button(ui, pal, None, tr!("Close"), false, !converting);
                    if r.clicked() || (keys && !converting && self.form.is_none() && ui.input(|i| i.key_pressed(egui::Key::Escape))) {
                        close = true;
                    }
                    if converting {
                        let r = pill_button(ui, pal, None, tr!("Stop"), true, !self.stop.load(Ordering::Relaxed));
                        self.stop_rect = r.rect;
                        if r.clicked() {
                            self.stop();
                        }
                    } else {
                        let ok = list.iter().any(|e| e.name == self.format) && self.form.is_none();
                        let r = pill_button(ui, pal, None, tr!("Convert"), true, ok);
                        self.convert_rect = r.rect;
                        if r.clicked() {
                            start = true;
                        }
                    }
                    let first = self.converted().into_iter().next();
                    if let Some(f) = first.filter(|_| !converting) {
                        if pill_button(ui, pal, None, tr!("Show Folder"), false, true).clicked() {
                            crate::style::reveal_in_file_manager(&f);
                        }
                    }
                });
            });
        // the title bar's X is Close; while songs are converted it does nothing, as Close then
        if (!open || close) && !converting {
            self.stop();
            return (false, finished, save);
        }
        if start {
            if let Some(e) = list.into_iter().find(|e| e.name == self.format) {
                self.start(ctx, e);
            }
        }
        (true, finished, save)
    }
}

impl Drop for ConvertWin {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Player {
    /// Convert… of a menu: the songs of this computer among `paths` (another computer's
    /// songs are left out); one window at a time.
    pub fn convert_songs(&mut self, paths: &[String], heading: String) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library stay there
        }
        if self.convert_win.is_some() {
            return;
        }
        let rows: Vec<(String, String)> = paths
            .iter()
            .filter(|p| !realhires::upnp::is_network_path(p) && std::path::Path::new(p.as_str()).is_file())
            .map(|p| {
                let title = self.lib.track(p).map(|t| t.display_title()).unwrap_or_else(|| realhires::paths::file_name(p));
                (p.clone(), title)
            })
            .collect();
        if rows.is_empty() {
            return;
        }
        self.convert_win = Some(ConvertWin::new(rows, heading, &self.state));
    }

    /// The menus' entry.
    pub fn convert_entry(&mut self, ui: &mut Ui, paths: &[String], heading: &str) {
        if ui.add_enabled(self.convert_win.is_none(), egui::Button::new(tr!("Convert…"))).clicked() {
            self.convert_songs(paths, heading.to_string());
            ui.close();
        }
    }
}

/// Draw the Convert window, if open; true when it was (Esc then belonged to it).
pub fn convert_window(p: &mut Player, ctx: &egui::Context, pal: &Palette, keys: bool) -> bool {
    let Some(mut w) = p.convert_win.take() else { return false };
    let (keep, finished, save) = w.show(ctx, pal, &mut p.state, keys);
    if save {
        p.save_state();
    }
    if finished && !w.converted().is_empty() {
        // songs converted into a library folder join the library
        p.update_library();
    }
    if keep {
        p.convert_win = Some(w);
    }
    true
}
