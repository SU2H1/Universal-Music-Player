//! The Tag Tools window and the All Tags window (2.5, `docs/player-spec.md` "11d"),
//! the port of `realhires/player_tagtools.py`.
//!
//! **Tag Tools…** (every song menu, the album and group menus, a button in Properties)
//! works on a list of songs with one of six operations (`OPS`): fill tags from file
//! names, set a field from a pattern, find and replace, change case, number the tracks,
//! and rename files from tags.  The songs' tags are read in a thread; whenever an
//! option changes the plan is made again (`realhires::tagformat`, pure functions) and
//! shown in the preview table: file, field, before, after, the skipped files with the
//! reason, and "N of M files will change".  Apply writes in a thread
//! (`tagformat::apply_tags()` or `rename_files()`); a failure on one file is listed and
//! does not stop the others.  The window stays open for the next operation.
//!
//! Renamed files take what the app keeps under their path along: the library index, the
//! play history, the moods and the loudness (`Library::rename_path()`) and the saved
//! quality check results (`ResultStore::rename_path()`) in the thread, and the likes,
//! dislikes, playlists, colour labels, the last song, the queue and the moods and loudness
//! the player holds in memory here (`paths_renamed()`).
//!
//! **All Tags…** (a button in the Properties window of one song) lists every tag the
//! file holds (`tagformat::read_all_tags()`); in FLAC, Ogg and Opus files every field,
//! in MP3 files the free ones (TXXX), can be added, changed and removed, and Save
//! writes them (`tagformat::write_all_tags()`).  Pictures and lyrics are only shown.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect, RichText, Sense, Ui};
use realhires::i18n::{self, tr_name, tr_text};
use realhires::paths::file_name;
use realhires::settings::Settings;
use realhires::tagedit::{self, TagError, TagOutcome};
use realhires::tagformat::{self as tf, AllTags, FilePlan, Free, Item, PatternError, PlanRow, RenameOutcome};
use realhires::{n_, tr};

use crate::look::{self, Palette};
use crate::pages::{elided, pill_button};
use crate::player::Player;
use crate::phone::PhonePage;

pub const OPS: [&str; 6] = ["names", "set", "replace", "case", "numbers", "rename"];
pub const NAME_PRESETS: [&str; 6] = [
    "%track%. %artist% - %title%",
    "%track% - %title%",
    "%track% %title%",
    "%artist% - %title%",
    "%artist%/%album%/%track% %title%",
    "%album artist%/%year% - %album%/%track% - %title%",
];
pub const SET_PRESETS: [&str; 6] =
    ["%artist%", "$caps(%title%)", "$trim(%title%)", "%filename%", "$num(%track%,2)", "$if2(%album artist%,%artist%)"];
pub const RENAME_PRESETS: [&str; 5] = [
    "$num(%track%,2). %title%",
    "$num(%track%,2) - %title%",
    "$num(%track%,2) - %artist% - %title%",
    "%artist% - %title%",
    "%title%",
];
/// Find and replace → In: all text fields.
pub const ALL_TEXT: &str = "all";
/// Set a field from a pattern: the field it starts with (the spec's example, Album artist ←
/// %artist%, rather than overwriting every title).
pub const SET_FIELD: &str = "album_artist";
/// Rows the preview draws; the rest is counted.
pub const MAX_ROWS: usize = 600;
/// Sentences of the summary after Apply.
pub const MAX_LINES: usize = 6;
pub const WINDOW_ID: &str = "player-tag-tools";
pub const ALL_TAGS_ID: &str = "player-all-tags";
const ERROR: Color32 = Color32::from_rgb(0xe0, 0x30, 0x30);
const ROW_H: f32 = 24.0;

pub fn op_label(op: &str) -> &'static str {
    match op {
        "names" => n_!("Fill tags from file names"),
        "set" => n_!("Set a field from a pattern"),
        "replace" => n_!("Find and replace"),
        "case" => n_!("Change case"),
        "numbers" => n_!("Number the tracks"),
        _ => n_!("Rename files from tags"),
    }
}

/// The name of a preview row's field: a tag's label, or "File name".
pub fn field_label(f: &str) -> String {
    if f == "file" {
        tr!("File name").to_string()
    } else if tagedit::FIELDS.contains(&f) {
        i18n::tr(tagedit::label(f)).to_string()
    } else {
        f.to_string()
    }
}

/// "3 of 12 files will change", with the skipped files after it.
pub fn count_text(plans: &[FilePlan]) -> String {
    let (changing, skipped, total) = tf::plan_counts(plans);
    let num = |n: usize| realhires::stats::thousands(n as i64);
    let mut text = tr!("{n} of {m} files will change", n = num(changing), m = num(total));
    if skipped > 0 {
        text.push_str(" · ");
        text.push_str(&tr!("{n} skipped", n = num(skipped)));
    }
    text
}

/// The options of the window, kept for the session (`MEMORY`).
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub op: &'static str,
    pub names_pattern: String,
    pub set_field: String,
    pub set_pattern: String,
    pub replace_in: String,
    pub find: String,
    pub replacement: String,
    pub match_case: bool,
    pub whole: bool,
    pub case_mode: String,
    pub case_fields: Vec<String>,
    pub start: String,
    pub total: bool,
    pub disc: String,
    pub rename_pattern: String,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            op: OPS[0],
            names_pattern: NAME_PRESETS[0].into(),
            set_field: SET_FIELD.into(),
            set_pattern: SET_PRESETS[0].into(),
            replace_in: ALL_TEXT.into(),
            find: String::new(),
            replacement: String::new(),
            match_case: false,
            whole: false,
            case_mode: tf::CASE_MODES[0].into(),
            case_fields: vec!["title".into()],
            start: "1".into(),
            total: false,
            disc: String::new(),
            rename_pattern: RENAME_PRESETS[0].into(),
        }
    }
}

/// The options the window was last used with (None until then), for the session.
pub static MEMORY: Mutex<Option<Options>> = Mutex::new(None);
/// A library update is wanted as soon as the one that runs has ended.
static UPDATE_DUE: AtomicBool = AtomicBool::new(false);

enum Msg {
    Read(u64, Vec<Item>, Vec<String>),
    Progress(usize, usize),
    Tags(Vec<TagOutcome>),
    Renamed(Vec<RenameOutcome>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Busy {
    No,
    Read,
    /// writing; true: renaming
    Apply(bool),
}

/// What the window asks of the player after a frame.
#[derive(Default)]
pub struct Events {
    pub close: bool,
    /// tags were written into these files
    pub saved: Vec<String>,
    /// files were renamed: (old path, new path)
    pub renamed: Vec<(String, String)>,
}

pub struct TagTools {
    pub heading: String,
    /// the songs the window was opened for, and the list they stand in (a song's menu)
    pub own: Vec<String>,
    pub listed: Option<Vec<String>>,
    pub scope_listed: bool,
    items: HashMap<String, Item>,
    existing: Vec<String>,
    pub o: Options,
    planned: Option<(Options, String, bool)>,
    pub plans: Vec<FilePlan>,
    pub rows: Vec<PlanRow>,
    /// what is wrong with the options (a core sentence, translated when shown)
    pub error: String,
    pub busy: Busy,
    progress: (usize, usize),
    pub headline: String,
    pub lines: Vec<String>,
    pub selected: Option<usize>,
    auto_names: bool,
    gen: u64,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// the song that plays, as the rename thread asks for it before each file
    playing: Arc<Mutex<String>>,
    cfg: Settings,
    ctx: egui::Context,
    /// where the window and its buttons were drawn last (tests click them)
    pub window_rect: Rect,
    pub apply_rect: Rect,
    pub close_rect: Rect,
}

impl TagTools {
    pub fn new(ctx: &egui::Context, cfg: &Settings, own: Vec<String>, heading: String, listed: Option<Vec<String>>) -> Self {
        let (tx, rx) = mpsc::channel();
        let memory = MEMORY.lock().map(|m| m.clone()).unwrap_or(None);
        let mut w = TagTools {
            heading,
            own,
            listed,
            scope_listed: false,
            items: HashMap::new(),
            existing: vec![],
            auto_names: memory.is_none(),
            o: memory.unwrap_or_default(),
            planned: None,
            plans: vec![],
            rows: vec![],
            error: String::new(),
            busy: Busy::Read,
            progress: (0, 0),
            headline: String::new(),
            lines: vec![],
            selected: None,
            gen: 0,
            tx,
            rx,
            playing: Arc::new(Mutex::new(String::new())),
            cfg: cfg.clone(),
            ctx: ctx.clone(),
            window_rect: Rect::NOTHING,
            apply_rect: Rect::NOTHING,
            close_rect: Rect::NOTHING,
        };
        w.read();
        w
    }

    /// The songs the operation works on, in their order.
    pub fn paths(&self) -> Vec<String> {
        match (&self.listed, self.scope_listed) {
            (Some(l), true) => l.clone(),
            _ => self.own.clone(),
        }
    }

    /// "own" (the songs the window was opened for) or the whole list.
    pub fn set_scope(&mut self, listed: bool) {
        if self.listed.is_some() && self.scope_listed != listed && !matches!(self.busy, Busy::Apply(_)) {
            self.scope_listed = listed;
            self.read();
        }
    }

    /// Read the songs' tags, and what is in their folders, in a thread.
    fn read(&mut self) {
        self.gen += 1;
        let (gen, paths, tx, ctx) = (self.gen, self.paths(), self.tx.clone(), self.ctx.clone());
        let todo: Vec<String> = paths.iter().filter(|p| !self.items.contains_key(*p)).cloned().collect();
        self.busy = Busy::Read;
        self.progress = (0, todo.len());
        let _ = std::thread::Builder::new().name("tag-tools-read".into()).spawn(move || {
            let items = realhires::fix::run_parallel(&todo, 4, |p| tf::read_item(p));
            let _ = tx.send(Msg::Read(gen, items, tf::folder_paths(&paths)));
            ctx.request_repaint();
        });
    }

    /// The plan of the chosen operation for the songs.
    pub fn make_plan(&self, playing: &str) -> Result<Vec<FilePlan>, PatternError> {
        let o = &self.o;
        let items: Vec<Item> = self
            .paths()
            .into_iter()
            .map(|p| self.items.get(&p).cloned().unwrap_or(Item { path: p, tags: vec![] }))
            .collect();
        match o.op {
            "names" => tf::plan_from_names(&items, &o.names_pattern),
            "set" => tf::plan_set_field(&items, &o.set_field, &o.set_pattern),
            "replace" => {
                let fields: Vec<String> = if o.replace_in == ALL_TEXT {
                    tf::TEXT_FIELDS.iter().map(|f| f.to_string()).collect()
                } else {
                    vec![o.replace_in.clone()]
                };
                tf::plan_replace(&items, &fields, &o.find, &o.replacement, o.match_case, o.whole)
            }
            "case" => Ok(tf::plan_case(&items, &o.case_fields, &o.case_mode)),
            "numbers" => {
                let start = o.start.trim();
                if start.is_empty() || !start.bytes().all(|b| b.is_ascii_digit()) || start.len() > 9 {
                    return Err(PatternError("Write the number to start at, such as 1.".into()));
                }
                Ok(tf::plan_numbers(&items, start.parse().unwrap_or(1), o.total, &o.disc))
            }
            _ => tf::plan_rename(&items, &o.rename_pattern, &self.existing, playing),
        }
    }

    /// Make the plan from the options, for the preview.
    pub fn replan(&mut self, playing: &str) {
        if self.busy != Busy::No {
            return;
        }
        if let Ok(mut m) = MEMORY.lock() {
            *m = Some(self.o.clone());
        }
        match self.make_plan(playing) {
            Ok(plans) => {
                self.plans = plans;
                self.error.clear();
            }
            Err(e) => {
                self.plans.clear();
                self.error = e.0;
            }
        }
        self.rows = tf::plan_rows(&self.plans);
        self.selected = None;
        self.planned = Some((self.o.clone(), playing.to_string(), self.scope_listed));
    }

    /// A preview row as the table shows it: file, field, before, after.
    pub fn row_text(row: &PlanRow) -> [String; 4] {
        let after = match row.kind {
            "skip" => tr!("Skipped: {reason}", reason = tr_text(&row.after)),
            "same" => tr!("No change").to_string(),
            _ => row.after.clone(),
        };
        let field = if row.field.is_empty() { String::new() } else { field_label(&row.field) };
        [file_name(&row.path), field, row.before.clone(), after]
    }

    pub fn can_apply(&self) -> bool {
        self.busy == Busy::No && self.error.is_empty() && self.plans.iter().any(|p| p.changed())
    }

    /// Write the plan on show in a thread; false when there is nothing to do.
    pub fn apply(&mut self) -> bool {
        if !self.can_apply() {
            return false;
        }
        let rename = self.o.op == "rename";
        let (plans, cfg, tx, ctx, playing) = (self.plans.clone(), self.cfg.clone(), self.tx.clone(), self.ctx.clone(), self.playing.clone());
        self.busy = Busy::Apply(rename);
        self.progress = (0, plans.iter().filter(|p| p.changed()).count());
        self.headline.clear();
        self.lines.clear();
        let _ = std::thread::Builder::new().name("tag-tools-apply".into()).spawn(move || {
            let (ptx, pctx) = (tx.clone(), ctx.clone());
            let progress = move |i: usize, n: usize, _: &str| {
                let _ = ptx.send(Msg::Progress(i, n));
                pctx.request_repaint();
            };
            let msg = if rename {
                Msg::Renamed(tf::rename_files(&plans, progress, &|| playing.lock().map(|p| p.clone()).unwrap_or_default(), Some(&cfg)))
            } else {
                Msg::Tags(tf::apply_tags(&plans, Some(&cfg), progress))
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
        true
    }

    /// Until a pattern was chosen, Fill tags from file names starts with the first of
    /// its patterns that fits the first song's file name.
    fn first_pattern(&mut self) {
        if !std::mem::take(&mut self.auto_names) {
            return;
        }
        let Some(first) = self.paths().first().cloned() else { return };
        for preset in NAME_PRESETS {
            if tf::compile_name_pattern(preset).ok().and_then(|p| tf::parse_name(&p, &first)).is_some() {
                self.o.names_pattern = preset.to_string();
                break;
            }
        }
    }

    fn poll(&mut self, events: &mut Events) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Read(gen, items, existing) => {
                    for it in items {
                        self.items.insert(it.path.clone(), it);
                    }
                    if gen == self.gen {
                        self.existing = existing;
                        self.busy = Busy::No;
                        self.first_pattern();
                        self.planned = None;
                    }
                }
                Msg::Progress(i, n) => self.progress = (i, n),
                Msg::Tags(out) => {
                    (self.headline, self.lines) = tagedit::save_summary(&out);
                    for o in out.iter().filter(|o| o.ok) {
                        self.items.remove(&o.path);
                        events.saved.push(o.path.clone());
                    }
                    self.read(); // the files as they are now, for the next operation
                }
                Msg::Renamed(out) => {
                    (self.headline, self.lines) = tf::rename_summary(&out);
                    let moved: HashMap<String, String> =
                        out.iter().filter(|o| o.new_path != o.path).map(|o| (o.path.clone(), o.new_path.clone())).collect();
                    let follow = |list: &mut Vec<String>| {
                        for p in list.iter_mut() {
                            if let Some(new) = moved.get(p) {
                                *p = new.clone();
                            }
                        }
                    };
                    follow(&mut self.own);
                    if let Some(l) = self.listed.as_mut() {
                        follow(l);
                    }
                    for o in out.iter().filter(|o| o.new_path != o.path) {
                        self.items.remove(&o.path);
                        events.renamed.push((o.path.clone(), o.new_path.clone()));
                    }
                    self.read();
                }
            }
        }
    }

    fn pattern_row(ui: &mut Ui, value: &mut String, presets: &[&str], id: &str) {
        ui.label(tr!("Pattern"));
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 110.0).max(160.0);
            ui.add(egui::TextEdit::singleline(value).desired_width(width).id_salt(id));
            ui.menu_button(tr!("Examples"), |ui| {
                for p in presets {
                    if ui.button(*p).clicked() {
                        *value = p.to_string();
                        ui.close();
                    }
                }
            });
        });
        ui.end_row();
    }

    fn choice_row(ui: &mut Ui, label: &str, value: &mut String, values: &[&str], shown: &[String], id: &str) {
        ui.label(label);
        let now = values.iter().position(|v| *v == value.as_str()).unwrap_or(0);
        egui::ComboBox::from_id_salt(id).selected_text(shown[now].clone()).show_ui(ui, |ui| {
            for (v, s) in values.iter().zip(shown) {
                if ui.selectable_label(*v == value.as_str(), s).clicked() {
                    *value = v.to_string();
                }
            }
        });
        ui.end_row();
    }

    fn options_ui(&mut self, ui: &mut Ui) {
        let o = &mut self.o;
        let fields: Vec<&str> = tagedit::FIELDS.to_vec();
        let names: Vec<String> = fields.iter().map(|f| i18n::tr(tagedit::label(f)).to_string()).collect();
        egui::Grid::new(("tag-tools-options", o.op)).num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| match o.op {
            "names" => Self::pattern_row(ui, &mut o.names_pattern, &NAME_PRESETS, "tt-names"),
            "set" => {
                Self::choice_row(ui, tr!("Field"), &mut o.set_field, &fields, &names, "tt-set-field");
                Self::pattern_row(ui, &mut o.set_pattern, &SET_PRESETS, "tt-set");
            }
            "replace" => {
                let mut values = vec![ALL_TEXT];
                values.extend(&fields);
                let mut shown = vec![tr!("All text fields").to_string()];
                shown.extend(names.iter().cloned());
                Self::choice_row(ui, tr!("In"), &mut o.replace_in, &values, &shown, "tt-replace-in");
                ui.label(tr!("Find"));
                ui.add(egui::TextEdit::singleline(&mut o.find).desired_width(ui.available_width().max(160.0)));
                ui.end_row();
                ui.label(tr!("Replace with"));
                ui.add(egui::TextEdit::singleline(&mut o.replacement).desired_width(ui.available_width().max(160.0)));
                ui.end_row();
                ui.label("");
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut o.match_case, tr!("Match case"));
                    ui.checkbox(&mut o.whole, tr!("Whole text only"));
                });
                ui.end_row();
            }
            "case" => {
                let modes: Vec<&str> = tf::CASE_MODES.to_vec();
                let shown: Vec<String> = modes.iter().map(|m| i18n::tr(tf::case_label(m)).to_string()).collect();
                Self::choice_row(ui, tr!("Case"), &mut o.case_mode, &modes, &shown, "tt-case");
                ui.label(tr!("Fields"));
                ui.horizontal_wrapped(|ui| {
                    for f in tf::TEXT_FIELDS {
                        let mut on = o.case_fields.iter().any(|x| x == f);
                        if ui.checkbox(&mut on, i18n::tr(tagedit::label(f))).changed() {
                            o.case_fields.retain(|x| x != f);
                            if on {
                                o.case_fields.push(f.to_string());
                            }
                        }
                    }
                });
                ui.end_row();
            }
            "numbers" => {
                ui.label(tr!("Start at"));
                ui.add(egui::TextEdit::singleline(&mut o.start).desired_width(60.0));
                ui.end_row();
                ui.label("");
                ui.checkbox(&mut o.total, tr!("Write the number of tracks too (3/12)"));
                ui.end_row();
                ui.label(tr!("Disc"));
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut o.disc).desired_width(60.0));
                    ui.label(RichText::new(tr!("empty: the disc number stays as it is")).small().weak());
                });
                ui.end_row();
            }
            _ => Self::pattern_row(ui, &mut o.rename_pattern, &RENAME_PRESETS, "tt-rename"),
        });
    }

    /// What the grey lines under the options say about the chosen operation.
    pub fn help_text(&self) -> String {
        match self.o.op {
            "names" => tr!(
                "Fields: {fields}. Put a / between folder names and the file's name, as in %artist%/%album%/%track% %title%.",
                fields = tf::name_field_list()
            ),
            "set" | "rename" => {
                let mut text = tr!(
                    "Fields: {fields}. Functions: {functions}. Write %% for a percent sign, and put other signs between apostrophes.",
                    fields = tf::field_list(),
                    functions = tf::FUNCTION_LIST
                );
                if self.o.op == "rename" {
                    text.push(' ');
                    text.push_str(tr!("A file keeps its folder and its extension, its lyrics files (.lrc, .txt) follow it, a name that is taken gets “ (2)”, and the song that is playing is left alone."));
                }
                text
            }
            "numbers" => tr!("The songs are numbered in the order of the list below.").to_string(),
            "case" => tr!("Title Case gives every word a capital; Sentence case only the first. Words written all in capitals (USA) stay as they are unless the whole text is.").to_string(),
            _ => String::new(),
        }
    }

    fn preview(&mut self, ui: &mut Ui, pal: &Palette, height: f32) {
        let w = ui.available_width();
        let cols = [0.27, 0.13, 0.25, 0.35];
        let heads = [tr!("File"), tr!("Field"), tr!("Before"), tr!("After")];
        let (rect, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
        let mut x = rect.left();
        for (c, h) in cols.iter().zip(heads) {
            ui.painter().text(pos2(x + 4.0, rect.center().y), Align2::LEFT_CENTER, h, look::title(11.5), pal.secondary);
            x += c * w;
        }
        let shown = self.rows.len().min(MAX_ROWS);
        let more = self.rows.len() - shown;
        let total = shown + usize::from(more > 0);
        let mut clicked = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(height).id_salt("tag-tools-preview").show_rows(ui, ROW_H, total, |ui, range| {
            let w = ui.available_width();
            for i in range {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::click());
                if i >= shown {
                    let text = tr!("… and {n} more.", n = realhires::stats::thousands(more as i64));
                    ui.painter().text(pos2(rect.left() + 4.0, rect.center().y), Align2::LEFT_CENTER, text, look::text(12.5), pal.secondary);
                    continue;
                }
                if self.selected == Some(i) {
                    ui.painter().rect_filled(rect, CornerRadius::same(4), pal.selection);
                } else if i % 2 == 1 {
                    ui.painter().rect_filled(rect, CornerRadius::same(4), pal.zebra);
                }
                let row = &self.rows[i];
                let color = match row.kind {
                    "change" => pal.text,
                    "side" => pal.secondary,
                    "skip" => ERROR,
                    _ => pal.disabled,
                };
                let mut x = rect.left();
                for (k, text) in Self::row_text(row).iter().enumerate() {
                    // the changed cell stands out: the new value in the stronger face
                    let font = if k == 3 && row.kind == "change" { look::title(12.5) } else { look::text(12.5) };
                    let g = elided(ui, text, font, color, cols[k] * w - 10.0);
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

    /// The row chosen in the preview, in full (a skipped file's reason is longer than its cell).
    pub fn detail(&self) -> String {
        let Some(row) = self.selected.and_then(|i| self.rows.get(i)) else { return String::new() };
        let [name, field, before, after] = Self::row_text(row);
        if field.is_empty() { format!("{name}: {after}") } else { format!("{name}: {field}: {before} → {after}") }
    }

    /// The line above the buttons: reading, the progress, or how many files will change.
    pub fn status(&self) -> String {
        let num = |n: usize| realhires::stats::thousands(n as i64);
        match self.busy {
            Busy::Read => match self.progress.1 {
                0 => String::new(),
                1 => tr!("Reading the tags of 1 song…").to_string(),
                n => tr!("Reading the tags of {n} songs…", n = num(n)),
            },
            Busy::Apply(rename) => {
                let (i, n) = self.progress;
                let i = num((i + 1).min(n.max(1)));
                if rename { tr!("Renaming {i} of {n}…", i = i, n = num(n)) } else { tr!("Saving {i} of {n}…", i = i, n = num(n)) }
            }
            Busy::No if !self.error.is_empty() => String::new(),
            Busy::No => count_text(&self.plans),
        }
    }

    /// Draw the window; `playing`: the song that plays now; `keys`: whether Esc belongs to it.
    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette, playing: &str, keys: bool) -> Events {
        let mut events = Events::default();
        self.poll(&mut events);
        if let Ok(mut p) = self.playing.lock() {
            if *p != playing {
                *p = playing.to_string();
            }
        }
        if self.busy == Busy::No && self.planned.as_ref().is_none_or(|(o, p, s)| *o != self.o || p != playing || *s != self.scope_listed) {
            self.replan(playing);
        }
        let applying = matches!(self.busy, Busy::Apply(_));
        let screen = ctx.content_rect();
        let size = vec2((screen.width() - 40.0).min(900.0), (screen.height() - 60.0).min(640.0));
        let mut apply = false;
        let mut scope = None;
        let mut open = true;
        let shown = egui::Window::new(tr!("Tag Tools"))
            .id(egui::Id::new(WINDOW_ID))
            
            .collapsible(false)
            .resizable([true, true])
            .default_size(size)
            .min_width(size.x.min(620.0))
            .min_height(size.y.min(440.0))
            .max_size(screen.size() - vec2(20.0, 40.0))
            .constrain_to(screen)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .phone_page(ctx, &mut open, tr!("Tag Tools"))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let heading = if self.heading.is_empty() { tr!("Tag Tools").to_string() } else { tr_name(&self.heading).to_string() };
                    ui.label(RichText::new(heading).font(look::title(18.0)).color(pal.text));
                    if let Some(listed) = &self.listed {
                        ui.add_space(12.0);
                        let own = if self.own.len() == 1 {
                            tr!("This song").to_string()
                        } else {
                            tr!("{n} songs", n = realhires::stats::thousands(self.own.len() as i64))
                        };
                        let all = tr!("All {n} songs of this list", n = realhires::stats::thousands(listed.len() as i64));
                        if ui.add_enabled(!applying, egui::RadioButton::new(!self.scope_listed, own)).clicked() {
                            scope = Some(false);
                        }
                        if ui.add_enabled(!applying, egui::RadioButton::new(self.scope_listed, all)).clicked() {
                            scope = Some(true);
                        }
                    }
                });
                ui.add_space(6.0);
                ui.add_enabled_ui(!applying, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            for op in OPS {
                                ui.radio_value(&mut self.o.op, op, i18n::tr(op_label(op)));
                            }
                        });
                        ui.add_space(14.0);
                        ui.vertical(|ui| self.options_ui(ui));
                    });
                });
                let help = self.help_text();
                if !help.is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(help).small().color(pal.secondary));
                }
                if !self.error.is_empty() {
                    // the core's sentence about the pattern, translated when shown
                    ui.label(RichText::new(tr_text(&self.error)).small().color(ERROR));
                }
                ui.add_space(4.0);
                // what stands under the preview keeps its room: the preview takes the rest
                let lines = 1 + self.lines.len().min(MAX_LINES) + usize::from(self.lines.len() > MAX_LINES);
                let below = 96.0 + if self.headline.is_empty() { 0.0 } else { 16.0 * lines as f32 };
                let height = (ui.available_height() - below - 24.0).max(70.0);
                self.preview(ui, pal, height);
                ui.add_space(4.0);
                ui.label(RichText::new(self.detail()).small().color(pal.secondary));
                ui.label(RichText::new(self.status()).color(pal.text));
                if applying {
                    let (i, n) = self.progress;
                    ui.add(egui::ProgressBar::new(if n > 0 { i as f32 / n as f32 } else { 0.0 }).desired_height(6.0));
                }
                if !self.headline.is_empty() {
                    // `save_summary()` / `rename_summary()`: English, translated when shown
                    ui.label(RichText::new(tr_text(&self.headline)).small().color(pal.secondary));
                    for l in self.lines.iter().take(MAX_LINES) {
                        ui.label(RichText::new(tr_text(l)).small().color(pal.secondary));
                    }
                    if self.lines.len() > MAX_LINES {
                        let more = realhires::stats::thousands((self.lines.len() - MAX_LINES) as i64);
                        ui.label(RichText::new(tr!("… and {n} more.", n = more)).small().color(pal.secondary));
                    }
                }
                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // the window cannot be closed while it writes
                    let r = pill_button(ui, pal, None, tr!("Close"), false, !applying);
                    self.close_rect = r.rect;
                    if r.clicked() || (keys && !applying && ui.input(|i| i.key_pressed(egui::Key::Escape))) {
                        events.close = true;
                    }
                    let r = pill_button(ui, pal, None, tr!("Apply"), true, self.can_apply());
                    self.apply_rect = r.rect;
                    apply = r.clicked();
                });
            });
        if let Some(r) = shown {
            self.window_rect = r.response.rect;
        }
        // 2.5: the title bar's X is Close; while the files are written it does nothing, as Close then
        if !open && !applying {
            events.close = true;
        }
        if let Some(listed) = scope {
            self.set_scope(listed);
        }
        if apply {
            self.apply();
        }
        events
    }
}

/// Files were renamed: the likes, dislikes, playlists, colour labels, the last song, the
/// queue, and the moods and loudness kept in memory follow them, the caches of the play
/// history are made again, and the library is read again (its index knows the new paths).
pub fn paths_renamed(p: &mut Player, pairs: &[(String, String)]) {
    if pairs.is_empty() {
        return;
    }
    let mut changed = false;
    for (old, new) in pairs {
        changed |= p.state.rename_path(old, new);
        if let Some(q) = p.queue.as_mut() {
            q.rename_path(old, new);
        }
        if let Some(n) = p.now.as_mut().filter(|n| n.path == *old) {
            n.path = new.clone();
        }
        if p.selected_song.as_deref() == Some(old.as_str()) {
            p.selected_song = Some(new.clone());
        }
        if p.scanner.lyrics_missing.remove(old) {
            p.scanner.lyrics_missing.insert(new.clone()); // 2.6 (1s)
        }
        if p.selected_songs.remove(old) {
            p.selected_songs.insert(new.clone()); // 2.6 (1k)
        }
        p.phone.wave.rename(old, new); // (Android 1.3.0)
        p.phones.rename(old, new); // 2.43
        crate::checked::renamed(old, new); // 2.50.4
    }
    if changed {
        p.likes_gen += 1;
        p.save_state();
    }
    realhires::profiles::songs_renamed(pairs, Some(&realhires::profiles::active())); // 2.61
    // an open Properties or All Tags window (Tag Tools… is one of their buttons) goes on with the new names
    let moved: HashMap<&str, &str> = pairs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    if let Some(e) = p.edit_info.as_mut() {
        for path in e.paths.iter_mut() {
            if let Some(new) = moved.get(path.as_str()) {
                *path = new.to_string();
            }
        }
    }
    if let Some(a) = p.alltags.as_mut() {
        if let Some(new) = moved.get(a.path.as_str()) {
            a.path = new.to_string();
        }
    }
    if p.queue.is_some() && !p.playing_path().is_empty() {
        p.update_next(); // the engine may hold the song that follows gaplessly under its old path
    }
    p.moods_renamed(pairs);
    p.loudness_renamed(pairs);
    p.history_gen += 1; // Recently Played, Your Stats, Most Played and For You read the history again
    request_update(p);
}

/// Read the library again, now or as soon as the update that runs has ended.
fn request_update(p: &mut Player) {
    if p.lib_progress.is_some() {
        UPDATE_DUE.store(true, Ordering::Relaxed);
    } else {
        p.update_library();
    }
}

impl Player {
    /// The Tag Tools window for these songs (`rows`: the list a song's menu was opened
    /// in, which the window can work on instead); one at a time.
    pub fn tag_tools(&mut self, paths: Vec<String>, heading: String, rows: &[String]) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        let here = |p: &String| std::path::Path::new(p).is_file();
        let paths: Vec<String> = paths.into_iter().filter(here).collect();
        if self.tagtools.is_some() || paths.is_empty() {
            return;
        }
        let rows: Vec<String> = rows.iter().filter(|p| here(p)).cloned().collect();
        let listed = (rows.len() > paths.len()).then_some(rows);
        let cfg = self.scanner.cfg.clone();
        self.tagtools = Some(TagTools::new(&self.ctx, &cfg, paths, heading, listed));
    }

    /// Tag Tools… of a song's menu: the song, or the list it stands in.
    pub fn tag_tools_song(&mut self, path: &str, rows: &[String]) {
        let heading = self.lib.track(path).map(|t| t.display_title()).unwrap_or_else(|| file_name(path));
        self.tag_tools(vec![path.to_string()], heading, rows);
    }

    /// The All Tags window of a song; one at a time.
    pub fn all_tags(&mut self, path: &str) {
        if self.alltags.as_ref().is_some_and(|w| w.saving) || !std::path::Path::new(path).is_file() {
            return;
        }
        let title = self.lib.track(path).map(|t| t.display_title()).unwrap_or_else(|| file_name(path));
        self.alltags = Some(AllTagsWin::new(&self.ctx, path.to_string(), title));
    }

    /// The song that plays now ("" when none does): its file is not renamed.
    pub fn playing_path(&self) -> String {
        self.now.as_ref().filter(|n| n.active).map(|n| n.path.clone()).unwrap_or_default()
    }
}

/// Draw the Tag Tools and All Tags windows, if open, and do what they ask; true when
/// one of them was open this frame (Esc then belonged to it).
pub fn windows(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    if UPDATE_DUE.load(Ordering::Relaxed) && p.lib_progress.is_none() {
        UPDATE_DUE.store(false, Ordering::Relaxed);
        p.update_library();
    }
    let mut open = false;
    if let Some(mut w) = p.tagtools.take() {
        open = true;
        let playing = p.playing_path();
        let keys = p.alltags.is_none() && p.name_dialog.is_none() && p.confirm.is_none();
        let events = w.show(ctx, pal, &playing, keys);
        if !events.saved.is_empty() {
            request_update(p);
            // an open Properties window shows what was written
            if let Some(e) = p.edit_info.as_mut() {
                e.files_changed(&events.saved);
            }
        }
        paths_renamed(p, &events.renamed);
        if !events.close {
            p.tagtools = Some(w);
        }
    }
    if let Some(mut w) = p.alltags.take() {
        open = true;
        let cfg = p.scanner.cfg.clone();
        let (keep, saved) = w.show(ctx, pal, &cfg);
        if saved {
            request_update(p);
            if let Some(e) = p.edit_info.as_mut() {
                e.files_changed(std::slice::from_ref(&w.path));
            }
        }
        if keep {
            p.alltags = Some(w);
        }
    }
    open
}

// ------------------------------------------------------------------ all tags ---

/// A row of the All Tags window.  `origin`: which of the file's free fields it was
/// (None for an added one, and for rows that are only shown).
#[derive(Clone, Debug, PartialEq)]
pub struct WorkRow {
    pub free: bool,
    pub origin: Option<usize>,
    pub name: String,
    pub value: String,
    pub kind: &'static str,
}

/// The small window that asks for a field's name and value (Add…, Edit…).
pub struct FieldDialog {
    /// the row that is edited, None for a new field
    pub index: Option<usize>,
    pub name: String,
    pub value: String,
    pub error: String,
    focused: bool,
}

pub struct AllTagsWin {
    pub path: String,
    pub title: String,
    pub tags: Option<AllTags>,
    pub work: Vec<WorkRow>,
    pub initial: Vec<WorkRow>,
    seen: usize,
    pub saving: bool,
    pub outcome: Option<TagOutcome>,
    pub selected: Option<usize>,
    /// "Saved." after a save, until the next change
    pub saved_note: bool,
    /// why the save failed (a core sentence, translated when shown)
    pub error: String,
    pub dialog: Option<FieldDialog>,
    rx: Receiver<AllMsg>,
    tx: Sender<AllMsg>,
    ctx: egui::Context,
    pub window_rect: Rect,
    /// Add…, Edit…, Remove, Save, Close as drawn last (tests click them)
    pub button_rects: [Rect; 5],
}

enum AllMsg {
    Read(AllTags),
    Saved(TagOutcome),
}

impl AllTagsWin {
    pub fn new(ctx: &egui::Context, path: String, title: String) -> Self {
        let (tx, rx) = mpsc::channel();
        let w = AllTagsWin {
            path,
            title,
            tags: None,
            work: vec![],
            initial: vec![],
            seen: 0,
            saving: false,
            outcome: None,
            selected: None,
            saved_note: false,
            error: String::new(),
            dialog: None,
            rx,
            tx,
            ctx: ctx.clone(),
            window_rect: Rect::NOTHING,
            button_rects: [Rect::NOTHING; 5],
        };
        w.read();
        w
    }

    fn read(&self) {
        let (path, tx, ctx) = (self.path.clone(), self.tx.clone(), self.ctx.clone());
        let _ = std::thread::Builder::new().name("all-tags-read".into()).spawn(move || {
            let _ = tx.send(AllMsg::Read(tf::read_all_tags(&path)));
            ctx.request_repaint();
        });
    }

    fn loaded(&mut self, tags: AllTags) {
        let writable = tags.writable();
        let mut k = 0;
        self.work = tags
            .rows
            .iter()
            .map(|r| {
                let free = r.free() && writable;
                let origin = free.then_some(k);
                k += usize::from(free);
                WorkRow { free, origin, name: r.name.clone(), value: r.value.clone(), kind: if free || !r.free() { r.kind } else { "fixed" } }
            })
            .collect();
        self.seen = k;
        self.initial = self.work.clone();
        self.selected = None;
        self.tags = Some(tags);
    }

    pub fn writable(&self) -> bool {
        self.tags.as_ref().is_some_and(|t| t.writable()) && !self.saving
    }

    pub fn dirty(&self) -> bool {
        self.work != self.initial
    }

    fn kind(&self) -> &'static str {
        self.tags.as_ref().map(|t| t.kind).unwrap_or("vorbis")
    }

    /// A new field (an error when its name or value cannot be written).
    pub fn add(&mut self, name: &str, value: &str) -> Result<(), TagError> {
        let (name, value) = tf::check_free_tag(self.kind(), name, value)?;
        self.work.push(WorkRow { free: true, origin: None, name, value, kind: "text" });
        self.selected = Some(self.work.len() - 1);
        self.saved_note = false;
        Ok(())
    }

    pub fn edit(&mut self, index: usize, name: &str, value: &str) -> Result<(), TagError> {
        let kind = self.kind();
        let Some(row) = self.work.get_mut(index).filter(|r| r.free) else { return Ok(()) };
        if row.kind != "text" {
            return Err(TagError("A value of several lines cannot be changed here; it can be removed.".into()));
        }
        if (name, value) != (row.name.as_str(), row.value.as_str()) {
            (row.name, row.value) = tf::check_free_tag(kind, name, value)?;
            self.saved_note = false;
        }
        Ok(())
    }

    pub fn remove(&mut self, index: usize) {
        if self.work.get(index).is_some_and(|r| r.free) {
            self.work.remove(index);
            self.selected = None;
            self.saved_note = false;
        }
    }

    /// What `write_all_tags()` gets: the free fields on show, in their order.
    pub fn free_rows(&self) -> Vec<Free> {
        self.work.iter().filter(|r| r.free).map(|r| (r.origin, r.name.clone(), r.value.clone())).collect()
    }

    pub fn save(&mut self, cfg: &Settings) -> bool {
        if !self.writable() || !self.dirty() {
            return false;
        }
        self.saving = true;
        self.error.clear();
        let (path, new, seen, cfg, tx, ctx) = (self.path.clone(), self.free_rows(), self.seen, cfg.clone(), self.tx.clone(), self.ctx.clone());
        let _ = std::thread::Builder::new().name("all-tags-save".into()).spawn(move || {
            let _ = tx.send(AllMsg::Saved(tf::write_all_tags(&path, &new, seen, Some(&cfg))));
            ctx.request_repaint();
        });
        true
    }

    /// What a row's name cell shows: an MP3 frame that holds a field of Properties gets the
    /// field's name beside its id ("TIT2 (Title)").
    pub fn shown_name(&self, row: &WorkRow) -> String {
        match tf::id3_field(&row.name).filter(|_| self.kind() == "id3") {
            Some(field) => format!("{} ({})", row.name, i18n::tr(tagedit::label(field))),
            None => row.name.clone(),
        }
    }

    /// What a row's value cell shows.
    pub fn shown_value(row: &WorkRow) -> String {
        match row.kind {
            "picture" => tr!("(a picture)").to_string(),
            "lyrics" => tr!("(lyrics)").to_string(),
            "data" => tr!("({n} bytes)", n = row.value),
            _ => row.value.clone(),
        }
    }

    /// The grey lines above the table: why not everything can be changed here.
    pub fn note(&self) -> String {
        let Some(tags) = &self.tags else { return tr!("Reading the tags of 1 song…").to_string() };
        if self.saved_note {
            return tr!("Saved.").to_string();
        }
        let mut notes = vec![];
        if !tags.note.is_empty() {
            notes.push(tr_text(&tags.note).to_string());
        }
        if tags.writable() && tags.rows.iter().any(|r| r.kind == "picture" || r.kind == "lyrics") {
            notes.push(tr_text(tf::PROTECTED_NOTE).to_string());
        }
        if tags.writable() && tags.rows.is_empty() {
            notes.push(tr!("This file has no tags yet.").to_string());
        }
        notes.join(" ")
    }

    fn dialog_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.dialog.take() else { return };
        let mut done: Option<bool> = None;
        let title = if d.index.is_some() { tr!("Edit the field") } else { tr!("Add a field") };
        let mut open = true;
        egui::Window::new(title.clone())
            .id(egui::Id::new("player-all-tags-field"))
            
            .collapsible(false)
            .resizable(false)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .phone_page(ctx, &mut open, title)
            .show(ctx, |ui| {
                crate::phone::max_width(ui, 420.0);
                egui::Grid::new("all-tags-field").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    ui.label(tr!("Name"));
                    let r = ui.add(egui::TextEdit::singleline(&mut d.name).desired_width(300.0));
                    if !d.focused && d.index.is_none() {
                        r.request_focus();
                        d.focused = true;
                    }
                    ui.end_row();
                    ui.label(tr!("Value"));
                    let r = ui.add(egui::TextEdit::singleline(&mut d.value).desired_width(300.0));
                    if !d.focused {
                        r.request_focus();
                        d.focused = true;
                    }
                    ui.end_row();
                });
                if !d.error.is_empty() {
                    ui.label(RichText::new(tr_text(&d.error)).small().color(ERROR));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let ok = if d.index.is_some() { tr!("OK") } else { tr!("Add") };
                    if ui.button(ok).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        done = Some(true);
                    }
                    if ui.button(tr!("Cancel")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        done = Some(false);
                    }
                });
            });
        if !open && done.is_none() {
            done = Some(false); // 2.5: the title bar's X is Cancel
        }
        match done {
            Some(true) => {
                let result = match d.index {
                    Some(i) => self.edit(i, &d.name, &d.value),
                    None => self.add(&d.name, &d.value),
                };
                if let Err(e) = result {
                    d.error = e.0;
                    self.dialog = Some(d);
                }
            }
            Some(false) => {}
            None => self.dialog = Some(d),
        }
    }

    /// Draw the window; (still open, the file was just written).
    pub fn show(&mut self, ctx: &egui::Context, pal: &Palette, cfg: &Settings) -> (bool, bool) {
        let mut saved = false;
        while let Ok(m) = self.rx.try_recv() {
            match m {
                AllMsg::Read(tags) => self.loaded(tags),
                AllMsg::Saved(out) => {
                    self.saving = false;
                    if out.ok {
                        saved = true;
                        self.saved_note = true;
                        self.read();
                    } else {
                        self.error = out.message.clone();
                    }
                    self.outcome = Some(out);
                }
            }
        }
        let had_dialog = self.dialog.is_some();
        let mut close = false;
        let screen = ctx.content_rect();
        let size = vec2((screen.width() - 40.0).min(700.0), (screen.height() - 60.0).min(560.0));
        let ok = self.writable();
        let kind = self.selected.and_then(|i| self.work.get(i)).filter(|r| r.free).map(|r| r.kind).unwrap_or("");
        let mut open = true;
        let shown = egui::Window::new(tr!("All Tags"))
            .id(egui::Id::new(ALL_TAGS_ID))
            
            .collapsible(false)
            .resizable([true, true])
            .default_size(size)
            .min_width(size.x.min(480.0))
            .min_height(size.y.min(360.0))
            .max_size(screen.size() - vec2(20.0, 40.0))
            .constrain_to(screen)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .phone_page(ctx, &mut open, tr!("All Tags"))
            .show(ctx, |ui| {
                ui.label(RichText::new(tr_name(&self.title)).font(look::title(18.0)).color(pal.text));
                ui.label(RichText::new(file_name(&self.path)).small().color(pal.secondary));
                let note = self.note();
                if !note.is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(note).small().color(pal.secondary));
                }
                ui.add_space(6.0);
                let w = ui.available_width();
                let (rect, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
                let name_w = (w * 0.34).min(260.0);
                ui.painter().text(pos2(rect.left() + 4.0, rect.center().y), Align2::LEFT_CENTER, tr!("Name"), look::title(11.5), pal.secondary);
                ui.painter().text(pos2(rect.left() + name_w + 4.0, rect.center().y), Align2::LEFT_CENTER, tr!("Value"), look::title(11.5), pal.secondary);
                let below = 62.0 + if self.error.is_empty() { 0.0 } else { 34.0 };
                let height = (ui.available_height() - below).max(80.0);
                let mut clicked = None;
                let mut double = None;
                egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(height).id_salt("all-tags-rows").show_rows(ui, ROW_H, self.work.len(), |ui, range| {
                    let w = ui.available_width();
                    for i in range {
                        let row = &self.work[i];
                        let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::click());
                        if self.selected == Some(i) {
                            ui.painter().rect_filled(rect, CornerRadius::same(4), pal.selection);
                        } else if i % 2 == 1 {
                            ui.painter().rect_filled(rect, CornerRadius::same(4), pal.zebra);
                        }
                        let color = if row.free { pal.text } else { pal.secondary };
                        let g = elided(ui, &self.shown_name(row), look::text(12.5), color, name_w - 10.0);
                        ui.painter_at(rect).galley(pos2(rect.left() + 4.0, rect.center().y - g.size().y / 2.0), g, color);
                        let g = elided(ui, &Self::shown_value(row), look::text(12.5), color, w - name_w - 10.0);
                        ui.painter_at(rect).galley(pos2(rect.left() + name_w + 4.0, rect.center().y - g.size().y / 2.0), g, color);
                        if resp.clicked() {
                            clicked = Some(i);
                        }
                        if resp.double_clicked() {
                            double = Some(i);
                        }
                    }
                });
                if clicked.is_some() {
                    self.selected = clicked;
                }
                if !self.error.is_empty() {
                    ui.label(RichText::new(tr_text(&self.error)).small().color(ERROR));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let add = pill_button(ui, pal, None, tr!("Add…"), false, ok);
                    let edit = pill_button(ui, pal, None, tr!("Edit…"), false, ok && kind == "text");
                    let remove = pill_button(ui, pal, None, tr!("Remove"), false, ok && !kind.is_empty());
                    self.button_rects[0] = add.rect;
                    self.button_rects[1] = edit.rect;
                    self.button_rects[2] = remove.rect;
                    if add.clicked() {
                        self.dialog = Some(FieldDialog { index: None, name: String::new(), value: String::new(), error: String::new(), focused: false });
                    }
                    let edit_row = if edit.clicked() { self.selected } else { double.filter(|i| ok && self.work[*i].free && self.work[*i].kind == "text") };
                    if let Some(i) = edit_row {
                        let row = &self.work[i];
                        self.dialog = Some(FieldDialog { index: Some(i), name: row.name.clone(), value: row.value.clone(), error: String::new(), focused: false });
                    }
                    if remove.clicked() {
                        if let Some(i) = self.selected {
                            self.remove(i);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let r = pill_button(ui, pal, None, tr!("Close"), false, !self.saving);
                        self.button_rects[4] = r.rect;
                        if r.clicked() || (!had_dialog && !self.saving && ui.input(|i| i.key_pressed(egui::Key::Escape))) {
                            close = true;
                        }
                        let r = pill_button(ui, pal, None, tr!("Save"), true, ok && self.dirty());
                        self.button_rects[3] = r.rect;
                        if r.clicked() {
                            self.save(cfg);
                        }
                    });
                });
            });
        if let Some(r) = shown {
            self.window_rect = r.response.rect;
        }
        // 2.5: the title bar's X is Close; while the file is written it does nothing, as Close then
        if !open && !self.saving {
            close = true;
        }
        if close {
            self.dialog = None; // its field dialog goes with it
        } else {
            self.dialog_ui(ctx);
        }
        (!close, saved)
    }
}

#[cfg(test)]
mod tests {
    //! Tag Tools and All Tags in the egui player, headlessly at 1024 x 740, as
    //! `tests/test_tagtools_25.py` checks them in the Tk one: Tag Tools… in the song,
    //! album and group menus, the first pattern that fits, a broken pattern explained,
    //! the preview following the options, Apply (case, set, rename) with the files, the
    //! library, the likes, the playlist, the colour label and the queue following, the
    //! song that plays left alone, the session's memory, All Tags… and Tag Tools… in
    //! Properties, adding, editing and removing free fields, and Japanese.
    use super::*;
    use crate::player::Page;
    use realhires::{musiclib, playerstate};
    use std::time::{Duration, Instant};

    const WIDTH: f32 = 1024.0;
    const HEIGHT: f32 = 740.0;

    fn song(dir: &std::path::Path, n: usize, title: &str, album: &str, artist: &str, genre: &str) -> String {
        std::fs::create_dir_all(dir).unwrap();
        let out = dir.join(format!("{n:02} {title}.flac"));
        let mut args: Vec<String> = ["-v", "error", "-y", "-f", "lavfi", "-i"].iter().map(|s| s.to_string()).collect();
        args.push(format!("sine=frequency={}:duration=2", 220 * n));
        for m in [
            format!("title={title}"),
            format!("artist={artist}"),
            format!("album={album}"),
            format!("album_artist={artist}"),
            format!("genre={genre}"),
            format!("track={n}/4"),
            "composer=Lena Frost".to_string(),
        ] {
            args.extend(["-metadata".to_string(), m]);
        }
        args.extend(["-ac".to_string(), "2".to_string(), out.to_string_lossy().into_owned()]);
        assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
        realhires::paths::abspath(&out.to_string_lossy())
    }

    fn input(events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, HEIGHT))), events, ..Default::default() }
    }

    fn frame_with(ctx: &egui::Context, p: &mut Player, events: Vec<egui::Event>) {
        ctx.run_ui(input(events), |ui| p.ui(ui)).drop_without_applying_deltas();
    }

    fn frame(ctx: &egui::Context, p: &mut Player) {
        frame_with(ctx, p, vec![]);
    }

    /// Every text the last of a few frames drew and where, in drawing order.
    fn placed(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        for _ in 0..3 {
            frame(ctx, p);
        }
        let output = ctx.run_ui(input(vec![]), |ui| p.ui(ui));
        let mut out = vec![];
        output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
        output.drop_without_applying_deltas();
        out
    }

    fn names(texts: &[(String, Rect)]) -> Vec<&str> {
        texts.iter().map(|(t, _)| t.as_str()).collect()
    }

    fn has(texts: &[(String, Rect)], text: &str) -> bool {
        texts.iter().any(|(t, _)| t == text)
    }

    fn last(texts: &[(String, Rect)], text: &str) -> Rect {
        texts.iter().rev().find(|(t, _)| t == text).unwrap_or_else(|| panic!("no {text:?} in {:?}", names(texts))).1
    }

    /// The lowest place a text was drawn at (the page's row or card, not the playback bar).
    fn lowest(texts: &[(String, Rect)], text: &str) -> Rect {
        let found = texts.iter().filter(|(t, _)| t == text).map(|(_, r)| *r).max_by(|a, b| a.top().total_cmp(&b.top()));
        found.unwrap_or_else(|| panic!("no {text:?} in {:?}", names(texts)))
    }

    fn new_texts(before: &[(String, Rect)], after: &[(String, Rect)]) -> Vec<String> {
        let mut rest = names(before);
        let mut out = vec![];
        for (t, r) in after {
            // the sidebar's last entries come and go with background jobs' lines (2.30)
            if r.right() <= realhires::layout::SIDEBAR_WIDTH as f32 {
                continue;
            }
            match rest.iter().position(|b| b == t) {
                Some(i) => {
                    rest.remove(i);
                }
                None => out.push(t.clone()),
            }
        }
        out
    }

    fn press(ctx: &egui::Context, p: &mut Player, at: egui::Pos2, button: egui::PointerButton) {
        frame_with(ctx, p, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            frame_with(ctx, p, vec![egui::Event::PointerButton { pos: at, button, pressed, modifiers: Default::default() }]);
        }
    }

    fn click(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
        press(ctx, p, at, egui::PointerButton::Primary);
    }

    /// Right-click at `at`: the texts of the menu that opens, and where everything is.
    fn menu_at(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) -> (Vec<String>, Vec<(String, Rect)>) {
        frame_with(ctx, p, vec![egui::Event::PointerMoved(at)]);
        let before = placed(ctx, p);
        press(ctx, p, at, egui::PointerButton::Secondary);
        let after = placed(ctx, p);
        (new_texts(&before, &after), after)
    }

    fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
        let t0 = Instant::now();
        while !done(p) {
            assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for {what}");
            frame(ctx, p);
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn idle(p: &Player) -> bool {
        p.tagtools.as_ref().is_some_and(|w| w.busy == Busy::No) && p.lib_progress.is_none()
    }

    fn tools(p: &mut Player) -> &mut TagTools {
        p.tagtools.as_mut().expect("the Tag Tools window")
    }

    fn rows(p: &Player) -> Vec<[String; 4]> {
        p.tagtools.as_ref().unwrap().rows.iter().map(TagTools::row_text).collect()
    }

    fn row(a: &str, b: &str, c: &str, d: &str) -> [String; 4] {
        [a.to_string(), b.to_string(), c.to_string(), d.to_string()]
    }

    fn tag(path: &str, field: &str) -> String {
        tf::current_value(&tf::read_item(path).tags, field)
    }

    fn title_is(p: &Player, path: &str, title: &str) -> bool {
        p.lib.track(path).is_some_and(|t| t.title == title)
    }

    #[test]
    fn tag_tools_and_all_tags_in_the_player() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_thread_language("en");
        *MEMORY.lock().unwrap() = None;
        let tmp = std::env::temp_dir().join(format!("rhr-tagtools-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let lights = tmp.join("Music").join("Aurora Fields").join("Northern Lights");
        let titles = ["First Light", "Glacier Song", "Midnight Sun", "Polar Drift"];
        let album: Vec<String> =
            titles.iter().enumerate().map(|(i, t)| song(&lights, i + 1, t, "Northern Lights", "Aurora Fields", "Ambient")).collect();
        let (light, glacier, sun, drift) = (album[0].clone(), album[1].clone(), album[2].clone(), album[3].clone());
        std::fs::write(lights.join("02 Glacier Song.lrc"), "[00:00.50] Blue ice\n").unwrap();
        let kettle = song(&tmp.join("Music").join("June Harbor").join("Small Hours"), 1, "Blue Kettle", "Small Hours", "June Harbor", "Jazz");
        let mut cfg = Settings::default();
        cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 5 && p.lib_progress.is_none());
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, HEIGHT));

        // ---- a song on its album's page: Tag Tools… of its Properties (2.6, 1e: no longer in the
        // song's menu), with the page's list
        let key = p.lib.album_of(&light).unwrap().key.clone();
        p.go(Page::Album(key));
        let shown = placed(&ctx, &mut p);
        let (items, after) = menu_at(&ctx, &mut p, lowest(&shown, "First Light").center());
        assert!(!items.iter().any(|t| t == "Tag Tools…") && items.iter().any(|t| t == "Properties…"), "{items:?}");
        click(&ctx, &mut p, last(&after, "Properties…").center());
        run_until(&ctx, &mut p, "Properties", |p| p.edit_info.as_ref().is_some_and(|e| e.editing()));
        let shown = placed(&ctx, &mut p);
        click(&ctx, &mut p, last(&shown, "Tag Tools…").center());
        p.edit_info = None;
        p.prop_closed();
        assert_eq!(tools(&mut p).own, vec![light.clone()]);
        assert_eq!(tools(&mut p).listed.as_ref().map(Vec::len), Some(4), "the album page's list");
        p.tag_tools(vec![drift.clone()], String::new(), &[]);
        assert_eq!(tools(&mut p).own, vec![light.clone()], "one at a time");
        run_until(&ctx, &mut p, "the song's tags", idle);
        frame(&ctx, &mut p);

        // ---- the first pattern that fits "01 First Light", and the window on the screen
        {
            let w = tools(&mut p);
            assert_eq!((w.o.op, w.o.names_pattern.as_str()), ("names", "%track% %title%"));
            assert!(screen.contains_rect(w.window_rect), "{:?}", w.window_rect);
            assert!(w.window_rect.contains_rect(w.apply_rect) && w.window_rect.contains_rect(w.close_rect));
            assert!(!w.can_apply());
        }
        assert_eq!(rows(&p), vec![row("01 First Light.flac", "", "", "No change")]);
        let shown = placed(&ctx, &mut p);
        for s in [
            "Tag Tools",
            "First Light",
            "This song",
            "All 4 songs of this list",
            "Fill tags from file names",
            "Rename files from tags",
            "0 of 1 files will change",
            "Apply",
            "Close",
            "No change",
        ] {
            assert!(has(&shown, s), "{s}: {:?}", names(&shown));
        }
        // a broken pattern is explained, and nothing can be applied
        tools(&mut p).o.names_pattern = "%track% %title".into();
        frame(&ctx, &mut p);
        assert!(tools(&mut p).error.starts_with("The pattern has a % without its partner") && !tools(&mut p).can_apply());
        assert!(rows(&p).is_empty() && tools(&mut p).status().is_empty());
        tools(&mut p).o.names_pattern = "%track% - %title%".into();
        frame(&ctx, &mut p);
        assert_eq!(rows(&p)[0][3], "Skipped: The file's name does not fit the pattern.");
        assert_eq!(tools(&mut p).status(), "0 of 1 files will change · 1 skipped");
        tools(&mut p).selected = Some(0);
        assert_eq!(tools(&mut p).detail(), "01 First Light.flac: Skipped: The file's name does not fit the pattern.");

        // ---- Change case, applied with the Apply button
        tools(&mut p).o.op = "case";
        tools(&mut p).o.case_mode = "upper".into();
        frame(&ctx, &mut p);
        assert_eq!(rows(&p), vec![row("01 First Light.flac", "Title", "First Light", "FIRST LIGHT")]);
        let shown = placed(&ctx, &mut p);
        assert!(has(&shown, "FIRST LIGHT") && has(&shown, "1 of 1 files will change"), "{:?}", names(&shown));
        let apply = tools(&mut p).apply_rect.center();
        click(&ctx, &mut p, apply);
        assert!(matches!(tools(&mut p).busy, Busy::Apply(false)));
        let close = tools(&mut p).close_rect.center();
        click(&ctx, &mut p, close);
        assert!(p.tagtools.is_some(), "it cannot be closed while it writes");
        run_until(&ctx, &mut p, "the case change", |p| idle(p) && title_is(p, &light, "FIRST LIGHT"));
        assert_eq!(tag(&light, "title"), "FIRST LIGHT");
        assert_eq!(tools(&mut p).headline, "Saved the information of 1 song.");
        frame(&ctx, &mut p);
        assert_eq!(rows(&p)[0][3], "No change", "read again: nothing left to do");

        // ---- the whole list instead of the one song
        tools(&mut p).set_scope(true);
        run_until(&ctx, &mut p, "the list's tags", idle);
        frame(&ctx, &mut p);
        assert_eq!(tools(&mut p).paths(), album);
        {
            let o = &mut tools(&mut p).o;
            o.op = "set";
            o.set_field = "title".into();
            o.set_pattern = "$caps(%title%)".into();
        }
        frame(&ctx, &mut p);
        assert_eq!(rows(&p)[0], row("01 First Light.flac", "Title", "FIRST LIGHT", "First Light"));
        assert_eq!(tools(&mut p).status(), "1 of 4 files will change");
        // Find and replace in all text fields
        {
            let o = &mut tools(&mut p).o;
            o.op = "replace";
            o.find = "northern".into();
            o.replacement = "Southern".into();
        }
        frame(&ctx, &mut p);
        let shown = rows(&p);
        assert!(shown.len() == 4 && shown.iter().all(|r| r[1..] == row("", "Album", "Northern Lights", "Southern Lights")[1..]), "{shown:?}");
        tools(&mut p).o.match_case = true;
        frame(&ctx, &mut p);
        assert_eq!(tools(&mut p).status(), "0 of 4 files will change");
        tools(&mut p).o.find.clear();
        frame(&ctx, &mut p);
        assert_eq!(tools(&mut p).error, "Write the text to find.");
        // Number the tracks from 5 with the number of tracks, and a disc
        {
            let o = &mut tools(&mut p).o;
            o.op = "numbers";
            o.start = "5".into();
            o.total = true;
            o.disc = "2".into();
        }
        frame(&ctx, &mut p);
        assert_eq!(rows(&p)[0], row("01 First Light.flac", "Track", "1/4", "5/8"));
        assert_eq!(rows(&p)[1], row("01 First Light.flac", "Disc", "", "2"));
        tools(&mut p).o.start = "x".into();
        frame(&ctx, &mut p);
        assert_eq!(tools(&mut p).error, "Write the number to start at, such as 1.");
        {
            let o = &mut tools(&mut p).o;
            o.start = "1".into();
            o.total = false;
            o.disc.clear();
        }
        frame(&ctx, &mut p);
        assert_eq!(tools(&mut p).status(), "0 of 4 files will change");
        // every operation's options fit the window
        for op in OPS {
            tools(&mut p).o.op = op;
            frame(&ctx, &mut p);
            frame(&ctx, &mut p);
            let w = tools(&mut p);
            assert!(screen.contains_rect(w.window_rect) && w.window_rect.contains_rect(w.apply_rect), "{op}: {:?} {:?}", w.window_rect, w.apply_rect);
        }
        // the title set back, for the list
        tools(&mut p).o.op = "set";
        frame(&ctx, &mut p);
        assert!(tools(&mut p).apply());
        run_until(&ctx, &mut p, "the title set back", |p| idle(p) && title_is(p, &light, "First Light"));

        // ---- Rename files from tags: what the app keeps under the paths follows
        p.toggle_like(&glacier);
        let pid = p.new_playlist("Road", &[glacier.clone(), light.clone()]);
        p.set_label("song", &glacier, Some("#34c759"));
        // a play, the mood, the loudness and a saved quality check result of Midnight Sun
        let (size, mtime) = realhires::store::stat(&sun).unwrap();
        let sun_track = p.lib.track(&sun).unwrap().clone();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
        assert!(p.history.as_ref().unwrap().add_play(&sun_track, now - 600.0, 60.0));
        p.history_gen += 1;
        let mood = realhires::moods::Mood { bpm: 123, mood: "Calm".into(), ..Default::default() };
        realhires::moods::MoodStore::open(None).unwrap().put(&sun, size, mtime, &mood).unwrap();
        let mut map = (*p.moods.analysed).clone();
        map.insert(sun.clone(), mood.clone());
        p.moods.analysed = std::sync::Arc::new(map);
        p.moods_changed();
        let loud = realhires::replaygain::Measured { lufs: -14.5, peak_db: Some(-1.0), duration: 2.0 };
        realhires::replaygain::LoudnessStore::open(None).unwrap().put(&sun, size, mtime, Some(&loud)).unwrap();
        p.audio.book.lock().unwrap().songs.insert(sun.clone(), loud);
        let scan_cfg = p.scanner.cfg.clone();
        let skey = realhires::store::settings_key(&scan_cfg);
        {
            let mut results = realhires::store::open_store(&scan_cfg).unwrap();
            assert!(results.put(&realhires::verdict::analyze_file(&sun, None, false, false, Some(&scan_cfg)), &skey, None, None));
        }
        assert_eq!(p.recently_played()[0].0, sun);
        p.play_list(album.clone(), Some(&drift), "Northern Lights");
        run_until(&ctx, &mut p, "the song playing", |p| p.playing_path() == drift);
        p.toggle_play(); // paused, so the short song stays the current one
        p.queue_songs(&[glacier.clone()], true);
        {
            let o = &mut tools(&mut p).o;
            o.op = "rename";
            o.rename_pattern = "$num(%track%,2) - %artist% - %title%".into();
        }
        frame(&ctx, &mut p);
        let shown = rows(&p);
        assert_eq!(shown[0], row("01 First Light.flac", "File name", "01 First Light.flac", "01 - Aurora Fields - First Light.flac"));
        assert!(shown.contains(&row("02 Glacier Song.flac", "File name", "02 Glacier Song.lrc", "02 - Aurora Fields - Glacier Song.lrc")), "{shown:?}");
        assert_eq!(shown.last().unwrap()[3], "Skipped: This song is playing; a file is not renamed while it plays.");
        assert_eq!(tools(&mut p).status(), "3 of 4 files will change · 1 skipped");
        // Properties and All Tags of Midnight Sun are open while it is renamed (over the Apply button,
        // so it is pressed directly)
        p.edit_song_info(&sun);
        p.all_tags(&sun);
        run_until(&ctx, &mut p, "Properties", |p| p.edit_info.as_ref().is_some_and(|e| e.editing()));
        assert!(tools(&mut p).apply());
        assert!(matches!(tools(&mut p).busy, Busy::Apply(true)));
        let new = |name: &str| realhires::paths::abspath(&lights.join(name).to_string_lossy());
        let (new_light, new_glacier, new_sun) =
            (new("01 - Aurora Fields - First Light.flac"), new("02 - Aurora Fields - Glacier Song.flac"), new("03 - Aurora Fields - Midnight Sun.flac"));
        run_until(&ctx, &mut p, "renaming", |p| idle(p) && p.lib.track(&new_glacier).is_some() && p.lib.track(&glacier).is_none());
        let mut found: Vec<String> = std::fs::read_dir(&lights).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        found.sort();
        assert_eq!(
            found,
            [
                "01 - Aurora Fields - First Light.flac",
                "02 - Aurora Fields - Glacier Song.flac",
                "02 - Aurora Fields - Glacier Song.lrc",
                "03 - Aurora Fields - Midnight Sun.flac",
                "04 Polar Drift.flac"
            ]
        );
        assert_eq!(tools(&mut p).headline, "Renamed 3 files.");
        assert_eq!(tools(&mut p).paths(), vec![new_light.clone(), new_glacier.clone(), new_sun.clone(), drift.clone()]);
        // the playing song goes on, and the queue knows the next one under its new name
        assert_eq!(p.playing_path(), drift);
        assert_eq!(p.queue.as_ref().unwrap().up_next(50)[0], new_glacier);
        assert_eq!(p.engine.next_path(), Some(new_glacier.clone()), "the gapless next song too");
        // the like, the playlist, the colour label and the library followed, and they are saved
        assert!(p.state.is_liked(&new_glacier) && !p.state.is_liked(&glacier));
        assert_eq!(p.playlist_songs(&pid), vec![new_glacier.clone(), new_light.clone()]);
        assert!(p.label_of("song", &new_glacier).is_some() && p.label_of("song", &glacier).is_none());
        assert!(title_is(&p, &new_light, "First Light") && p.lib.track(&light).is_none());
        assert!(p.lib.track(&sun).is_none() && p.lib.track(&new_sun).is_some());
        // the open Properties and All Tags windows go on with the new name
        assert_eq!(p.edit_info.as_ref().map(|e| e.paths.clone()), Some(vec![new_sun.clone()]));
        assert_eq!(p.alltags.as_ref().map(|a| a.path.clone()), Some(new_sun.clone()));
        assert!(has(&placed(&ctx, &mut p), "03 - Aurora Fields - Midnight Sun.flac"));
        p.alltags = None;
        p.edit_info = None;
        let saved = playerstate::load(None);
        assert_eq!(saved.liked, vec![new_glacier.clone()]);
        assert_eq!(saved.playlists[0].songs, vec![new_glacier.clone(), new_light.clone()]);
        // the play history, the mood, the loudness and the saved result of Midnight Sun follow it too
        let recent: Vec<String> = p.recently_played().into_iter().map(|(path, _)| path).collect();
        assert!(recent[0] == new_sun && !recent.contains(&sun), "{recent:?}");
        assert!(p.moods.map.get(&new_sun).is_some_and(|m| m.bpm == 123) && !p.moods.map.contains_key(&sun));
        assert_eq!(crate::moodpages::cell(&new_sun, false), "123");
        {
            let mut book = p.audio.book.lock().unwrap();
            assert_eq!(book.lookup(&new_sun).0.map(|m| m.lufs), Some(-14.5));
            assert!(!book.songs.contains_key(&sun));
        }
        assert_eq!(realhires::moods::MoodStore::open(None).unwrap().get(&new_sun).map(|m| m.bpm), Some(123));
        assert_eq!(realhires::replaygain::LoudnessStore::open(None).unwrap().get(&new_sun).map(|m| m.lufs), Some(-14.5));
        let found = realhires::store::open_store(&scan_cfg).unwrap().lookup(&new_sun, &skey, None).expect("the saved result");
        assert_eq!(found.saved.map(|s| s.moved_from), Some(None));
        frame(&ctx, &mut p);
        assert_eq!(tools(&mut p).status(), "0 of 4 files will change · 1 skipped", "only the song that plays is left");
        let close = tools(&mut p).close_rect.center();
        click(&ctx, &mut p, close);
        assert!(p.tagtools.is_none());

        // ---- an album's menu: its songs in track order, no list to choose, the session's operation
        p.go(Page::Albums);
        let shown = placed(&ctx, &mut p);
        let card = lowest(&shown, "Northern Lights");
        let (items, after) = menu_at(&ctx, &mut p, pos2(card.left() + 60.0, card.top() - 80.0));
        let at = items.iter().position(|t| t == "Tag Tools…").unwrap_or_else(|| panic!("{items:?}"));
        assert_eq!(items[at - 2..at], ["Change Cover…", "Search Cover Online"], "{items:?}");
        click(&ctx, &mut p, last(&after, "Tag Tools…").center());
        {
            let w = tools(&mut p);
            assert_eq!(w.own, vec![new_light.clone(), new_glacier.clone(), new_sun.clone(), drift.clone()]);
            assert!(w.listed.is_none() && w.heading == "Northern Lights" && w.o.op == "rename");
        }
        p.tagtools = None;
        // a genre's menu has it too, for the genre's songs
        p.go(Page::Genres);
        let shown = placed(&ctx, &mut p);
        let card = lowest(&shown, "Ambient");
        let (items, after) = menu_at(&ctx, &mut p, pos2(card.left() + 60.0, card.top() - 80.0));
        assert!(items.iter().any(|t| t == "Tag Tools…"), "{items:?}");
        click(&ctx, &mut p, last(&after, "Tag Tools…").center());
        assert_eq!((tools(&mut p).own.len(), tools(&mut p).heading.as_str()), (4, "Ambient"));
        p.tagtools = None;

        // ---- Properties: All Tags… for one song, Tag Tools… for its songs
        p.go(Page::AllSongs);
        p.edit_song_info(&kettle);
        run_until(&ctx, &mut p, "Properties", |p| p.edit_info.as_ref().is_some_and(|e| e.editing()));
        let shown = placed(&ctx, &mut p);
        let window = ctx.memory(|m| m.area_rect(egui::Id::new(crate::editinfo::WINDOW_ID))).unwrap();
        for s in ["Acquire Metadata…", "All Tags…", "Tag Tools…", "OK", "Cancel"] {
            let r = last(&shown, s);
            assert!(window.contains_rect(r) && screen.contains_rect(r), "{s}: {r:?} in {window:?}");
        }
        click(&ctx, &mut p, last(&shown, "Tag Tools…").center());
        assert_eq!(tools(&mut p).own, vec![kettle.clone()]);
        p.tagtools = None;
        let shown = placed(&ctx, &mut p);
        click(&ctx, &mut p, last(&shown, "All Tags…").center());
        assert_eq!(p.alltags.as_ref().map(|w| w.path.clone()), Some(kettle.clone()));
        run_until(&ctx, &mut p, "every tag", |p| p.alltags.as_ref().is_some_and(|w| w.tags.is_some()));
        let shown = placed(&ctx, &mut p);
        for s in ["All Tags", "01 Blue Kettle.flac", "Name", "Value", "Lena Frost", "Add…", "Edit…", "Remove", "Save", "Close"] {
            assert!(has(&shown, s), "{s}: {:?}", names(&shown));
        }
        {
            let w = p.alltags.as_mut().unwrap();
            assert!(screen.contains_rect(w.window_rect), "{:?}", w.window_rect);
            assert!(w.button_rects.iter().all(|r| w.window_rect.contains_rect(*r)), "{:?} {:?}", w.window_rect, w.button_rects);
            assert!(w.writable() && !w.dirty());
            let find = |w: &AllTagsWin, name: &str| w.work.iter().position(|r| r.name.eq_ignore_ascii_case(name)).unwrap();
            assert_eq!(w.work[find(w, "title")].value, "Blue Kettle");
            w.add("mood", "calm and  blue").unwrap();
            assert_eq!(w.work.last().map(|r| (r.name.as_str(), r.value.as_str())), Some(("MOOD", "calm and blue")));
            let title = find(w, "title");
            let name = w.work[title].name.clone();
            w.edit(title, &name, "Blue Kettle (Live)").unwrap();
            let composer = find(w, "composer");
            w.remove(composer);
            assert!(w.add("x=y", "v").unwrap_err().0.starts_with("A field's name can hold plain letters"));
            assert!(w.dirty());
        }
        frame(&ctx, &mut p);
        let save = p.alltags.as_ref().unwrap().button_rects[3].center();
        click(&ctx, &mut p, save);
        run_until(&ctx, &mut p, "saving every tag", |p| {
            let w = p.alltags.as_ref().unwrap();
            !w.saving && w.outcome.is_some() && !w.dirty() && p.lib_progress.is_none() && title_is(p, &w.path, "Blue Kettle (Live)")
        });
        assert!(p.alltags.as_ref().unwrap().outcome.as_ref().unwrap().ok);
        assert_eq!((tag(&kettle, "title"), tag(&kettle, "composer")), ("Blue Kettle (Live)".to_string(), String::new()));
        let shown = placed(&ctx, &mut p);
        assert!(has(&shown, "calm and blue") && has(&shown, "Saved."), "{:?}", names(&shown));
        // the Properties window read the song again
        run_until(&ctx, &mut p, "Properties reading the song again", |p| p.edit_info.as_ref().is_some_and(|e| e.text[0] == "Blue Kettle (Live)"));
        // Add… asks for a name and a value, and says what is wrong with them
        let add = p.alltags.as_ref().unwrap().button_rects[0].center();
        click(&ctx, &mut p, add);
        assert!(p.alltags.as_ref().unwrap().dialog.is_some());
        let shown = placed(&ctx, &mut p);
        assert!(has(&shown, "Add a field") && has(&shown, "Add"), "{:?}", names(&shown));
        p.alltags.as_mut().unwrap().dialog.as_mut().unwrap().value = "v".into();
        click(&ctx, &mut p, last(&shown, "Add").center());
        assert_eq!(p.alltags.as_ref().unwrap().dialog.as_ref().map(|d| d.error.as_str()), Some("Give the field a name."));
        let shown = placed(&ctx, &mut p);
        click(&ctx, &mut p, last(&shown, "Cancel").center());
        assert!(p.alltags.as_ref().unwrap().dialog.is_none() && !p.alltags.as_ref().unwrap().dirty());
        let close = p.alltags.as_ref().unwrap().button_rects[4].center();
        click(&ctx, &mut p, close);
        assert!(p.alltags.is_none() && p.edit_info.is_some());
        p.edit_info = None;
        // an MP3 file: its frames are shown under their ids, with the field a frame holds
        let mp3 = tmp.join("frames.mp3");
        let made = std::process::Command::new(realhires::probe::tool("ffmpeg"))
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=duration=1", "-c:a", "libmp3lame", "-metadata", "title=Frames", "-metadata", "artist=Ada"])
            .arg(&mp3)
            .status()
            .is_ok_and(|s| s.success());
        if made {
            p.all_tags(&mp3.to_string_lossy());
            run_until(&ctx, &mut p, "the MP3's tags", |p| p.alltags.as_ref().is_some_and(|w| w.tags.is_some()));
            let shown = placed(&ctx, &mut p);
            for s in ["TIT2 (Title)", "TPE1 (Artist)", "Frames", "Ada", tf::ID3_NOTE] {
                assert!(has(&shown, s), "{s}: {:?}", names(&shown));
            }
            p.alltags = None;
        } else {
            eprintln!("no MP3 encoder: the MP3 part of All Tags is skipped");
        }

        // ---- in Japanese
        i18n::set_thread_language("日本語");
        *MEMORY.lock().unwrap() = None;
        p.tag_tools(vec![new_light.clone(), new_glacier.clone()], "Northern Lights".into(), &[]);
        run_until(&ctx, &mut p, "the tags", idle);
        {
            let o = &mut tools(&mut p).o;
            o.op = "case";
            o.case_mode = "upper".into();
        }
        frame(&ctx, &mut p);
        assert_eq!(tools(&mut p).status(), "2ファイル中2ファイルが変更されます");
        assert_eq!(rows(&p)[0][1], "タイトル");
        let shown = placed(&ctx, &mut p);
        for s in ["タグツール", "適用", "閉じる", "大文字と小文字を変更", "2ファイル中2ファイルが変更されます"] {
            assert!(has(&shown, s), "{s}: {:?}", names(&shown));
        }
        for op in OPS {
            tools(&mut p).o.op = op;
            frame(&ctx, &mut p);
            frame(&ctx, &mut p);
            let w = tools(&mut p);
            assert!(screen.contains_rect(w.window_rect) && w.window_rect.contains_rect(w.apply_rect), "{op}: {:?} {:?}", w.window_rect, w.apply_rect);
            assert!(!w.help_text().starts_with("Fields") && !w.help_text().starts_with("The songs"), "{}", w.help_text());
        }
        tools(&mut p).o.op = "names";
        tools(&mut p).o.names_pattern = "%track%. %title%".into();
        frame(&ctx, &mut p);
        assert_eq!(rows(&p)[0][3], "スキップ：ファイル名がパターンに合いません。");
        p.tagtools = None;
        i18n::set_thread_language("en");
        *MEMORY.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
