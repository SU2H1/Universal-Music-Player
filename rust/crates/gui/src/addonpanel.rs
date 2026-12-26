//! 2.42: an add-on's window (`realhires::addonwindow`), which the player draws from what the
//! add-on's answers say: texts, a song with its cover and a button that opens the player's list
//! of songs, a song's waveform with a marker to move (and its second to type), numbers and
//! buttons.  What the user does goes to the add-on as an `input` message, whose answer brings the
//! window up to date.  One add-on's window is open at a time (`AddonsUi::panel`); it leaves the
//! rest of the app usable, so the music can be steered while it is open.
//!
//! 2.56: an add-on's page and its panel beside the pages (`addonpage.rs`) are drawn from the
//! same controls (`board_ui()`), which also are switches, text to type, lists and cards, colours,
//! folders, pictures and controls side by side.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, CornerRadius, Rect, RichText, Sense, Stroke, Ui, Vec2};
use realhires::addonwindow::{self as w, Control, Place, Style, Window, Wish};
use realhires::addons as a;
use realhires::addons::Want;
use realhires::json::Value;
use realhires::textmatch::Query;
use realhires::tr;

use crate::addonstage::Hands;
use crate::look::{self, Palette};
use crate::phone::PhonePage;
use crate::phonewave::bar_heights;
use crate::player::{cover, fmt_time, Player};

const WAVE_H: f32 = 58.0;
const ROW_H: f32 = 44.0;
const COVER: f32 = 48.0;
/// 2.56: a list's row without a cover and a second line, and what a card has below its cover.
const LINE_H: f32 = 28.0;
const CARD_TEXT: f32 = 44.0;
const CARD_GAP: f32 = 14.0;
/// 2.56: a place is told its new size once it has not changed for this long, and one that
/// wants to be told regularly is not told again before it has answered, or for `PATIENCE`.
const SETTLED: Duration = Duration::from_millis(150);
const PATIENCE: Duration = Duration::from_secs(5);

/// The list of songs a song control's button opened, or a stage shows (2.46).
#[derive(Default)]
pub(crate) struct Picker {
    key: String,
    pub(crate) query: String,
    /// the songs shown, for the words and the library they were worked out for
    pub(crate) shown: Option<(Vec<String>, u64, Arc<Vec<String>>)>,
}

/// What the controls of a window or a stage (`addonstage.rs`) keep between frames.
#[derive(Default)]
pub struct Bench {
    /// the control changed and not told to the add-on yet
    pub changed: Option<String>,
    picker: Option<Picker>,
    /// the bars of the waveforms drawn last, by song
    bars: HashMap<String, (Arc<Vec<u8>>, usize, Vec<f32>)>,
    /// (tests) where the controls were drawn last, by key
    pub rects: HashMap<String, Rect>,
    /// a file chosen for the background of a stage that FFmpeg cannot read
    pub unreadable: Option<String>,
    /// 2.56: what is being typed in the fields, and those that had the keyboard given
    typed: HashMap<String, String>,
    given: HashSet<String>,
    /// 2.56: the pictures' buttons, sliders and so on (`addonstage::place()`)
    pub(crate) hands: Hands,
    /// 2.56: the controls' place, for their ids
    place: &'static str,
}

impl Bench {
    pub(crate) fn of(addon: &str, place: &'static str) -> Bench {
        Bench { hands: Hands::of(addon), place, ..Default::default() }
    }
}

/// An add-on's open window (2.56: or its page or panel, `place`).
#[derive(Default)]
pub struct Panel {
    pub addon: String,
    pub place: Place,
    pub window: Window,
    /// a newer window, shown once nothing is being moved
    pub(crate) newer: Option<Window>,
    pub bench: Bench,
    /// 2.56: the room it has and since when, what the add-on was told of it, when it was told
    /// something last (`Window::every`), and whether it has not answered that yet
    room: Option<(Vec2, Instant)>,
    told_room: Option<Vec2>,
    ticked: Option<Instant>,
    waits: bool,
}

impl Panel {
    pub(crate) fn new(addon: &str, place: Place, window: Window) -> Panel {
        Panel { addon: addon.to_string(), place, window, bench: Bench::of(addon, place.name()), ..Default::default() }
    }

    /// The add-on's answer: how it is now.
    pub(crate) fn follow(&mut self, window: Window) {
        self.newer = Some(window);
        self.waits = false;
    }

    /// The newer one is shown once nothing is being moved.
    pub(crate) fn catch_up(&mut self, ctx: &egui::Context) {
        if self.bench.changed.is_none() && !ctx.input(|i| i.pointer.any_down()) {
            if let Some(newer) = self.newer.take() {
                self.window = newer;
            }
        }
    }

    /// 2.56: tells the add-on how much room its page or panel has and, regularly, that it is
    /// shown (of its window only when it wants to be told: windows were not told before).
    pub(crate) fn tell_room(&mut self, p: &Player, ctx: &egui::Context, room: Vec2) {
        let wants = self.place != Place::Window || self.window.every > 0.0 || self.window.controls.iter().any(|c| matches!(c, Control::Picture { .. }));
        if !wants {
            return;
        }
        if self.room.is_none_or(|(r, _)| (r - room).abs().max_elem() >= 1.0) {
            self.room = Some((room, Instant::now()));
        }
        let (room, since) = self.room.unwrap_or((room, Instant::now()));
        let say = |event: &str, want: Want| p.addons.list.send(&self.addon, &w::place_json(self.place, event, room.x, room.y), want);
        match self.told_room {
            None => {
                let first = if self.place == Place::Window { "size" } else { "open" };
                if say(first, Want::Update) {
                    (self.told_room, self.ticked, self.waits) = (Some(room), Some(Instant::now()), true);
                }
            }
            Some(told) if told != room => {
                if since.elapsed() < SETTLED {
                    ctx.request_repaint_after(SETTLED);
                } else if say("size", Want::Update) {
                    self.told_room = Some(room);
                }
            }
            _ => {}
        }
        if self.window.every > 0.0 {
            let (every, since) = (Duration::from_secs_f32(self.window.every), self.ticked.map_or(PATIENCE, |t| t.elapsed()));
            if since >= every && (!self.waits || since >= PATIENCE.max(every)) && say("tick", Want::Update) {
                (self.ticked, self.waits) = (Some(Instant::now()), true);
            }
            ctx.request_repaint_after(every.saturating_sub(since).max(Duration::from_millis(8)));
        }
    }

    /// Sends the add-on what the user did, besides a value that was moved, once it is let go of.
    pub(crate) fn tell(&mut self, p: &Player, ctx: &egui::Context, mut told: Vec<Value>) {
        told.append(&mut self.bench.hands.told);
        if told.is_empty() && !ctx.input(|i| i.pointer.any_down()) {
            if let Some(key) = self.bench.changed.take() {
                told.extend(value_of(&self.window.controls, &key).map(|v| w::input_json(&key, v)));
            }
        }
        for message in told {
            p.addons.list.send(&self.addon, &w::input_in(self.place, message), Want::Everything);
        }
    }

    /// The list of songs is shown instead of the controls (Esc then goes back to them).
    pub(crate) fn picks(&self) -> bool {
        self.bench.picker.is_some()
    }

    pub(crate) fn stop_picking(&mut self) {
        self.bench.picker = None;
    }
}

/// The value of the control `key`, wherever it is among them.
pub(crate) fn value_of(controls: &[Control], key: &str) -> Option<Value> {
    controls.iter().find_map(|c| match c {
        Control::Waveform { key: k, value, .. } | Control::Number { key: k, value, .. } if k == key => Some(Value::Float(*value)),
        Control::Colour { key: k, value, .. } if k == key => Some(Value::Str(value.clone())),
        Control::Row { controls, .. } => value_of(controls, key),
        _ => None,
    })
}

/// A second of a song as the window shows it: 1:23.4.
pub fn clock(second: f64) -> String {
    let tenths = (second.max(0.0) * 10.0).round() as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

/// What the user typed as a second: "1:23.4" or "83.4".
pub fn seconds_of(text: &str) -> Option<f64> {
    let mut total = 0.0;
    for part in text.trim().replace(',', ".").split(':') {
        total = total * 60.0 + part.trim().parse::<f64>().ok().filter(|n| *n >= 0.0 && n.is_finite())?;
    }
    Some(total)
}

impl Player {
    /// What an answer of the add-on says about its window (`update`: the answer to a message the
    /// user did not cause, which only an open window follows).
    pub(crate) fn addon_window_says(&mut self, addon: &str, answer: &Value, update: bool) {
        let open = self.addons.panel.as_ref().is_some_and(|p| p.addon == addon);
        match w::wish(answer) {
            Some(Wish::Close) if open => self.addons.panel = None,
            Some(Wish::Show(window)) if open => self.addons.panel.as_mut().unwrap().follow(window),
            Some(Wish::Show(window)) if !update => {
                self.close_addon_window(); // (another add-on's)
                self.addons.panel = Some(Panel::new(addon, Place::Window, window));
            }
            _ => {}
        }
    }

    /// Open… in Settings → Add-ons: the add-on answers with its window.
    pub fn open_addon_window(&mut self, addon: &str) {
        self.addons.list.send(addon, &w::window_json("open"), Want::Everything);
    }

    /// The user closed the window: the add-on is told.
    pub fn close_addon_window(&mut self) {
        if let Some(p) = self.addons.panel.take() {
            self.addons.list.send(&p.addon, &w::window_json("closed"), Want::Nothing);
        }
    }

    /// The cover of a song of the library, once it is there.
    pub(crate) fn song_cover(&mut self, path: &str) -> Option<egui::TextureHandle> {
        let track = self.lib.track(path)?;
        let key = track.song().album_key();
        let paths = self.lib.album_of(path).map(|a| a.tracks.iter().map(|t| t.path.clone()).collect()).unwrap_or_else(|| vec![path.to_string()]);
        self.covers.get(&key, &paths)
    }

    /// The songs the picker shows for the words typed, sorted by title.
    pub(crate) fn picker_songs(&self, picker: &mut Picker) -> Arc<Vec<String>> {
        let q = Query::new(&picker.query);
        if let Some((words, gen, songs)) = &picker.shown {
            if *gen == self.lib.gen && words.as_slice() == q.words() {
                return songs.clone();
            }
        }
        let mut songs: Vec<(String, &str)> = self
            .lib
            .tracks
            .iter()
            .filter(|t| q.is_empty() || q.matches(&[&t.display_title(), &t.artist, &t.album, &t.album_artist]))
            .map(|t| (t.display_title().to_lowercase(), t.path.as_str()))
            .collect();
        songs.sort();
        let songs = Arc::new(songs.into_iter().map(|(_, p)| p.to_string()).collect::<Vec<_>>());
        picker.shown = Some((q.words().to_vec(), self.lib.gen, songs.clone()));
        songs
    }
}

/// The add-on's window, when one is open.
pub fn addon_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) {
    let Some(mut panel) = p.addons.panel.take() else { return };
    if p.addons.list.status(&panel.addon) != a::Status::Running {
        return; // switched off or removed
    }
    panel.catch_up(ctx);
    let mut open = true;
    let mut told: Vec<Value> = vec![];
    let screen = ctx.content_rect();
    let title = panel.window.title.clone();
    egui::Window::new(&title)
        .id(egui::Id::unique(("player-addon-window", &panel.addon)))
        .collapsible(false)
        .resizable(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .max_height(screen.height() - 40.0)
        .phone_page(ctx, &mut open, title.as_str())
        .show(ctx, |ui| {
            let wide = if panel.window.width > 0.0 { panel.window.width.max(240.0) } else { 620.0 };
            let width = wide.min(screen.width() - 80.0);
            ui.set_width(width);
            // (as high as it needs, up to the screen: egui gives a window 400 points at first)
            let most = (screen.height() - 110.0).max(120.0);
            panel.tell_room(p, ctx, vec2(width - 12.0, most));
            board_ui(p, ui, pal, &mut panel, width - 12.0, most, screen.height() - 220.0, &mut told);
        });
    panel.tell(p, ctx, told);
    let esc = p.confirm.is_none() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if esc && panel.picks() {
        panel.stop_picking();
    } else if esc {
        open = false;
    }
    p.addons.panel = Some(panel);
    if !open {
        p.close_addon_window();
    }
}

/// The controls of an add-on's window, page or panel, `width` points wide in a part of `height`
/// that scrolls (`list`: as high as the player's list of songs may be, which a song control opens).
#[allow(clippy::too_many_arguments)]
pub(crate) fn board_ui(p: &mut Player, ui: &mut Ui, pal: &Palette, panel: &mut Panel, width: f32, height: f32, list: f32, told: &mut Vec<Value>) {
    if let Some(mut picker) = panel.bench.picker.take() {
        match picker_ui(p, ui, pal, &mut picker, list, true) {
            Picked::Song(path) => {
                let song = p.lib.track(&path).map(a::song_json).unwrap_or_else(|| a::path_json(&path));
                told.push(w::input_json(&picker.key, song));
            }
            Picked::Back => {}
            Picked::Nothing => panel.bench.picker = Some(picker),
        }
        return;
    }
    let whole = panel.place != Place::Window; // (a page is as high as it can be)
    let area = egui::ScrollArea::vertical().id_salt(("addon", panel.place.name(), &panel.addon)).max_height(height).min_scrolled_height(height);
    area.auto_shrink([!whole, !whole]).show(ui, |ui| {
        ui.set_width(width); // (without the scroll bar's room)
        if whole {
            ui.spacing_mut().item_spacing.y = 10.0;
        }
        let Panel { window, bench, .. } = panel;
        bench.hands.begin();
        for c in window.controls.iter_mut() {
            control_ui(p, ui, pal, c, bench, told);
        }
        bench.hands.end();
    });
}

/// One control (`told`: what the user did with it, for the add-on).
pub(crate) fn control_ui(p: &mut Player, ui: &mut Ui, pal: &Palette, c: &mut Control, bench: &mut Bench, told: &mut Vec<Value>) {
    let Bench { changed, picker, bars, rects, .. } = bench;
    match c {
        Control::Row { controls, shares } => {
            let gap = 14.0;
            let room = ui.available_width() - gap * (controls.len() - 1) as f32;
            let all: f32 = shares.iter().sum();
            let spacing = ui.spacing().item_spacing;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (c, share) in controls.iter_mut().zip(shares) {
                    let width = room * *share / all;
                    ui.allocate_ui_with_layout(vec2(width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing = spacing;
                        control_ui(p, ui, pal, c, bench, told);
                    });
                }
            });
        }
        Control::List { key, rows, card, height, menu } => {
            let salt = (bench.place, key.as_str());
            if *height > 0.0 {
                let area = egui::ScrollArea::vertical().id_salt(("addon-list", salt)).max_height(*height).min_scrolled_height(*height);
                area.auto_shrink([false, true]).show(ui, |ui| list_ui(p, ui, pal, key, rows, *card, menu, bench, told));
            } else {
                list_ui(p, ui, pal, key, rows, *card, menu, bench, told);
            }
        }
        Control::Picture { key, height, shapes } => {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), *height), Sense::hover());
            rects.insert(key.clone(), r);
            if ui.is_rect_visible(r) {
                bench.hands.salt = format!("{}/{key}", bench.place);
                let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(r));
                inner.set_clip_rect(r.intersect(ui.clip_rect()));
                for shape in shapes.iter() {
                    crate::addonstage::place(p, &mut inner, r.min, shape, &mut bench.hands);
                }
            }
        }
        Control::Field { key, label, value, hint, lines, secret, focus } => {
            let mut text = bench.typed.get(key.as_str()).unwrap_or(value).clone();
            let id = egui::Id::unique(("addon-field", bench.place, key.as_str()));
            let mut field = |ui: &mut Ui| {
                let edit = if *lines > 1 { egui::TextEdit::multiline(&mut text).desired_rows(*lines) } else { egui::TextEdit::singleline(&mut text) };
                ui.add(edit.id(id).password(*secret && *lines == 1).hint_text(hint.as_str()).char_limit(w::MAX_TYPED).desired_width(ui.available_width()))
            };
            let title = RichText::new(label.as_str()).color(pal.text);
            let r = if label.is_empty() {
                field(ui)
            } else if *lines > 1 {
                ui.label(title);
                field(ui)
            } else {
                ui.horizontal(|ui| {
                    ui.label(title);
                    field(ui)
                })
                .inner
            };
            bench.rects.insert(key.clone(), r.rect);
            if *focus && bench.given.insert(key.clone()) {
                r.request_focus();
            }
            if r.changed() {
                bench.typed.insert(key.clone(), text.clone());
                told.push(w::input_json(key, Value::Str(text.clone())));
            }
            if r.lost_focus() {
                // (what the add-on says from here on counts, such as an emptied field)
                bench.typed.remove(key.as_str());
                *value = text;
                if *lines == 1 && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    if let Value::Object(mut m) = w::input_json(key, Value::Str(value.clone())) {
                        m.push(("entered".into(), true.into()));
                        told.push(Value::Object(m));
                    }
                    if *focus {
                        r.request_focus();
                    }
                }
            }
        }
        Control::Toggle { key, label, value } => {
            let r = ui.checkbox(value, RichText::new(label.as_str()).color(pal.text));
            rects.insert(key.clone(), r.rect);
            if r.changed() {
                told.push(w::input_json(key, Value::Bool(*value)));
            }
        }
        Control::Progress { label, value } => {
            ui.horizontal(|ui| {
                if value.is_none() {
                    ui.spinner();
                }
                if !label.is_empty() {
                    ui.add(egui::Label::new(RichText::new(label.as_str()).color(pal.secondary)).wrap());
                }
            });
            if let Some(v) = value {
                ui.add(egui::ProgressBar::new(*v).desired_height(6.0).fill(pal.accent));
            }
        }
        Control::Colour { key, label, value } => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label.as_str()).color(pal.text));
                let mut rgb = rgb_of(value);
                let r = ui.color_edit_button_srgb(&mut rgb);
                rects.insert(key.clone(), r.rect);
                if r.changed() {
                    *value = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
                    *changed = Some(key.clone());
                }
            });
        }
        Control::Folder { key, label, value, choose, save, types } => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label.as_str()).color(pal.text));
                ui.label(RichText::new(short_name(value)).color(pal.secondary)).on_hover_text(value.as_str());
                let r = ui.button(choose.as_str());
                rects.insert(key.clone(), r.rect);
                if r.clicked() {
                    if let Some(chosen) = choose_folder(label, save.as_deref(), types) {
                        *value = chosen;
                        told.push(w::input_json(key, Value::Str(value.clone())));
                    }
                }
            });
        }
        Control::Line => {
            ui.separator();
        }
        Control::Space(height) => {
            ui.add_space(*height);
        }
        Control::Text { text, style } => {
            let t = RichText::new(text.as_str());
            let t = match style {
                Style::Normal => t.color(pal.text),
                Style::Heading => {
                    ui.add_space(4.0);
                    t.font(look::title(15.0)).color(pal.text)
                }
                Style::Weak => t.color(pal.secondary),
                Style::Error => t.color(crate::style::error_color(pal)),
            };
            ui.add(egui::Label::new(t).wrap());
        }
        Control::Song { key, song, empty, choose } => {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(COVER, COVER), Sense::hover());
                let track = song.as_ref().and_then(|s| p.lib.track(s)).cloned();
                let tex = track.as_ref().and_then(|t| p.song_cover(&t.path));
                cover(ui.painter(), r, tex.as_ref(), "", 6);
                let button = if choose.is_empty() { 0.0 } else { 150.0 };
                ui.allocate_ui_with_layout(vec2((ui.available_width() - button).max(80.0), COVER), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.add_space(5.0);
                    let (title, line) = match (&track, song.as_ref()) {
                        (Some(t), _) => (t.display_title().to_string(), [t.artist.as_str(), t.album.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" — ")),
                        (None, Some(path)) => (realhires::paths::stem(path), String::new()),
                        (None, None) => (empty.clone(), String::new()),
                    };
                    let colour = if song.is_some() { pal.text } else { pal.secondary };
                    ui.add(egui::Label::new(RichText::new(title).color(colour)).truncate());
                    ui.add(egui::Label::new(RichText::new(line).small().color(pal.secondary)).truncate());
                });
                if !choose.is_empty() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(choose.as_str()).clicked() {
                            *picker = Some(Picker { key: key.clone(), ..Default::default() });
                        }
                    });
                }
            });
        }
        Control::Waveform { key, song, label, value, length, out } => {
            let duration = p.lib.track(song).map(|t| t.duration).unwrap_or(0.0);
            ui.add_space(2.0);
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), WAVE_H), Sense::click_and_drag());
            rects.insert(key.clone(), r);
            if duration > 0.0 {
                if let Some(at) = resp.interact_pointer_pos() {
                    let to = ((at.x - r.left()) / r.width()).clamp(0.0, 1.0) as f64 * duration;
                    *value = (to * 10.0).round() / 10.0;
                    *changed = Some(key.clone());
                }
            }
            let shape = p.wave_shape(ui.ctx(), song);
            let count = (r.width() / 4.0) as usize;
            let heights = shape.map(|s| {
                let kept = bars.entry(song.clone()).or_insert_with(|| (s.clone(), 0, vec![]));
                if kept.1 != count || !Arc::ptr_eq(&kept.0, &s) {
                    *kept = (s.clone(), count, bar_heights(&s, count));
                }
                &kept.2
            });
            let playing = p.now.as_ref().filter(|n| n.active && n.path == *song).and_then(|_| p.engine.position());
            paint_wave(ui, pal, r, heights.map(|h| h.as_slice()), count, duration, *value, *length, *out, playing);
            if playing.is_some() && p.is_playing() {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(label.as_str()).color(pal.text));
                let top = if duration > 0.0 { duration } else { f64::MAX };
                let field = egui::DragValue::new(value)
                    .range(0.0..=top)
                    .speed(0.1)
                    .custom_formatter(|v, _| clock(v))
                    .custom_parser(seconds_of);
                let f = ui.add(field).on_hover_text(tr!("Minutes, seconds and tenths, as 1:23.4: click to type them, drag to change them."));
                rects.insert(format!("{key}:time"), f.rect);
                if f.changed() {
                    *changed = Some(key.clone());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let text = match playing {
                        Some(at) => format!("{} / {}", fmt_time(at), fmt_time(duration)),
                        None => fmt_time(duration),
                    };
                    ui.label(RichText::new(text).color(pal.secondary));
                });
            });
            ui.add_space(4.0);
        }
        Control::Number { key, label, value, min, max, step, unit } => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label.as_str()).color(pal.text));
                // halves of a second or a decibel matter, half a percent does not
                let step = if *step > 0.0 { *step } else if unit.as_str() == "%" { 1.0 } else { 0.5 };
                let decimals = (0..3).find(|d| (step * 10f64.powi(*d)).fract() < 1e-6).unwrap_or(3) as usize;
                let r = ui.add(egui::Slider::new(value, *min..=*max).step_by(step).max_decimals(decimals));
                rects.insert(key.clone(), r.rect);
                if r.changed() {
                    *changed = Some(key.clone());
                }
                ui.label(RichText::new(unit.as_str()).color(pal.secondary));
            });
        }
        Control::Choice { key, label, value, choices } => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label.as_str()).color(pal.text));
                let mut chosen = value.clone();
                let r = egui::ComboBox::from_id_salt(("addon-choice", key.as_str())).width(150.0).truncate().selected_text(value.as_str()).show_ui(ui, |ui| {
                    for c in choices.iter() {
                        ui.selectable_value(&mut chosen, c.clone(), c.as_str());
                    }
                });
                rects.insert(key.clone(), r.response.rect);
                if chosen != *value {
                    *value = chosen;
                    told.push(w::input_json(key, Value::Str(value.clone())));
                }
            });
        }
        Control::File { key, label, value, choose, none, types } => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label.as_str()).color(pal.text));
                let name = if value.is_empty() { none.clone() } else { std::path::Path::new(value.as_str()).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() };
                ui.label(RichText::new(short_name(&name)).color(pal.secondary)).on_hover_text(name);
                let r = ui.button(choose.as_str());
                rects.insert(key.clone(), r.rect);
                if r.clicked() {
                    if let Some(f) = choose_file(label, types) {
                        *value = f;
                        told.push(w::input_json(key, Value::Str(value.clone())));
                    }
                }
                if !value.is_empty() && !none.is_empty() && ui.button(none.as_str()).clicked() {
                    value.clear();
                    told.push(w::input_json(key, Value::Str(String::new())));
                }
            });
        }
        Control::Buttons(buttons) => {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for b in buttons {
                    if ui.add_enabled(b.on, egui::Button::new(b.title.as_str())).clicked() {
                        told.push(w::input_json(&b.key, Value::Bool(true)));
                    }
                }
            });
        }
    }
}

/// The name of a file or folder, cut to the room beside a button.
fn short_name(path: &str) -> String {
    let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string());
    if name.chars().count() > 22 {
        name.chars().take(21).chain(['…']).collect()
    } else {
        name
    }
}

/// The colour `#rrggbb`.
pub(crate) fn rgb_of(colour: &str) -> [u8; 3] {
    let part = |k: usize| colour.get(k..k + 2).and_then(|h| u8::from_str_radix(h, 16).ok()).unwrap_or(0);
    [part(1), part(3), part(5)]
}

/// The system's dialog for a file that ends with one of `types`.
pub(crate) fn choose_file(title: &str, types: &[String]) -> Option<String> {
    let mut dialog = crate::filepick::FileDialog::new().set_title(title);
    if !types.is_empty() {
        dialog = dialog.add_filter(title, types);
    }
    dialog.pick_file().map(|f| f.to_string_lossy().into_owned())
}

/// 2.56: ... for a folder, or for a file to be written (`save`: the name offered).
pub(crate) fn choose_folder(title: &str, save: Option<&str>, types: &[String]) -> Option<String> {
    let mut dialog = crate::filepick::FileDialog::new().set_title(title);
    let chosen = match save {
        None => dialog.pick_folder(),
        Some(name) => {
            if !types.is_empty() {
                dialog = dialog.add_filter(title, types);
            }
            dialog.set_file_name(name).save_file()
        }
    };
    chosen.map(|f| f.to_string_lossy().into_owned())
}

/// 2.56: the rows of a list, or its cards `card` points wide: only those on the screen are drawn.
#[allow(clippy::too_many_arguments)]
fn list_ui(p: &mut Player, ui: &mut Ui, pal: &Palette, key: &str, rows: &[w::Row], card: f32, menu: &[w::Button], bench: &mut Bench, told: &mut Vec<Value>) {
    let covers = rows.iter().any(|r| !r.song.is_empty() || !r.image.is_empty());
    let room = ui.available_width();
    let (columns, high) = match card > 0.0 {
        true => ((room / (card + CARD_GAP)).floor().max(1.0) as usize, card + CARD_TEXT + CARD_GAP),
        false if covers || rows.iter().any(|r| !r.line.is_empty()) => (1, ROW_H),
        false => (1, LINE_H),
    };
    let (all, _) = ui.allocate_exact_size(vec2(room, rows.len().div_ceil(columns) as f32 * high), Sense::hover());
    bench.rects.insert(key.to_string(), all);
    let clip = ui.clip_rect();
    let line = |y: f32| ((y - all.top()) / high).max(0.0);
    let (first, last) = (line(clip.top()).floor() as usize * columns, line(clip.bottom()).ceil() as usize * columns);
    let small = egui::TextStyle::Small.resolve(ui.style());
    let body = egui::TextStyle::Body.resolve(ui.style());
    for (i, row) in rows.iter().enumerate().take(last).skip(first) {
        let corner = all.min + vec2((i % columns) as f32 * room / columns as f32, (i / columns) as f32 * high);
        let size = if card > 0.0 { vec2(card.min(room), card + CARD_TEXT) } else { vec2(room, high) };
        let r = Rect::from_min_size(corner, size);
        let resp = ui.interact(r, egui::Id::unique(("addon-row", bench.place, key, i)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, row.selected, row.title.as_str()));
        bench.rects.insert(format!("{key}/{}", row.key), r);
        if row.selected || resp.hovered() {
            let fill = if row.selected { pal.accent.gamma_multiply(0.2) } else { pal.zebra };
            ui.painter().rect_filled(r, CornerRadius::same(6), fill);
        }
        let side = if card > 0.0 { r.width() } else { high - 8.0 };
        let left = if covers && card <= 0.0 { side + 14.0 } else { 8.0 };
        if covers || card > 0.0 {
            let at = if card > 0.0 { r.min } else { r.min + vec2(4.0, 4.0) };
            let picture = if row.image.is_empty() { p.song_cover(&row.song) } else { p.addons.pictures.file(ui.ctx(), &row.image, false) };
            cover(ui.painter(), Rect::from_min_size(at, vec2(side, side)), picture.as_ref(), "", if card > 0.0 { 8 } else { 4 });
        }
        let painter = ui.painter();
        let end = if row.end.is_empty() || card > 0.0 { 0.0 } else { painter.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, &row.end, body.clone(), pal.secondary).width() + 12.0 };
        let cut = |text: &str, font: &egui::FontId, colour| {
            let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font.clone(), colour);
            job.wrap = egui::text::TextWrapping::truncate_at_width((r.width() - left - 8.0 - end).max(10.0));
            painter.layout_job(job)
        };
        let (title, below) = (cut(&row.title, &body, pal.text), cut(&row.line, &small, pal.secondary));
        let two = if row.line.is_empty() { 0.0 } else { below.size().y };
        let top = if card > 0.0 { r.top() + side + 4.0 } else { r.center().y - (title.size().y + two) / 2.0 };
        let under = top + title.size().y;
        painter.galley(pos2(r.left() + left, top), title, pal.text);
        if two > 0.0 {
            painter.galley(pos2(r.left() + left, under), below, pal.secondary);
        }
        let mut say = |what: &str| told.push(w::input_json(key, w::row_json(&row.key, what)));
        if resp.double_clicked() {
            say("open");
        } else if resp.clicked() {
            say("click");
        }
        if resp.clicked() {
            resp.surrender_focus(); // (Space plays and pauses, not this row)
        }
        if !menu.is_empty() {
            resp.context_menu(|ui| {
                for b in menu {
                    if ui.add_enabled(b.on, egui::Button::new(b.title.as_str())).clicked() {
                        say(&b.key);
                        ui.close();
                    }
                }
            });
        }
    }
}

/// A song's waveform, the marker at second `value`, and from there on `length` seconds of a fade.
#[allow(clippy::too_many_arguments)]
fn paint_wave(ui: &Ui, pal: &Palette, r: Rect, heights: Option<&[f32]>, count: usize, duration: f64, value: f64, length: f64, out: bool, playing: Option<f64>) {
    let p = ui.painter().with_clip_rect(r.expand(1.0));
    p.rect_filled(r, CornerRadius::same(6), pal.zebra);
    let x_of = |second: f64| r.left() + (second / duration.max(0.001)).clamp(0.0, 1.0) as f32 * r.width();
    let (from, to) = (x_of(value), x_of(value + length));
    // what is heard of the song: up to the end of the fade, or from its beginning on
    let heard = |x: f32| if out { x <= to } else { x >= from };
    let step = r.width() / count.max(1) as f32;
    for k in 0..count {
        let x = r.left() + (k as f32 + 0.5) * step;
        // (dots until the shape is known)
        let h = heights.and_then(|h| h.get(k)).map_or(2.0, |h| (h * (r.height() - 10.0)).max(2.0));
        let bar = Rect::from_center_size(pos2(x, r.center().y), vec2((step - 1.6).max(1.0), h));
        let colour = if heard(x) { pal.accent } else { pal.secondary.gamma_multiply(0.45) };
        p.rect_filled(bar, CornerRadius::same(1), colour);
    }
    let line = Stroke::new(2.0, pal.text);
    if to > from + 1.0 {
        p.rect_filled(Rect::from_x_y_ranges(from..=to, r.y_range()), CornerRadius::ZERO, pal.text.gamma_multiply(0.12));
        let (a, b) = if out { (r.top() + 3.0, r.bottom() - 3.0) } else { (r.bottom() - 3.0, r.top() + 3.0) };
        p.line_segment([pos2(from, a), pos2(to, b)], Stroke::new(1.5, pal.text));
    }
    p.line_segment([pos2(from, r.top()), pos2(from, r.bottom())], line);
    p.add(egui::Shape::convex_polygon(vec![pos2(from - 5.0, r.top()), pos2(from + 5.0, r.top()), pos2(from, r.top() + 7.0)], pal.text, Stroke::NONE));
    if let Some(at) = playing {
        let x = x_of(at);
        p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], Stroke::new(1.0, pal.text));
        p.circle_filled(pos2(x, r.bottom() - 3.0), 3.0, pal.text);
    }
}

pub(crate) enum Picked {
    Song(String),
    Back,
    Nothing,
}

/// The library's songs with a search box; a click chooses one (`back`: with a Back button).
pub(crate) fn picker_ui(p: &mut Player, ui: &mut Ui, pal: &Palette, picker: &mut Picker, height: f32, back: bool) -> Picked {
    let mut picked = Picked::Nothing;
    ui.horizontal(|ui| {
        if back && ui.button(tr!("Back")).clicked() {
            picked = Picked::Back;
        }
        let first = picker.shown.is_none();
        let field = ui.add(egui::TextEdit::singleline(&mut picker.query).hint_text(tr!("Search your songs")).desired_width(ui.available_width()));
        if first {
            field.request_focus();
        }
    });
    let songs = p.picker_songs(picker);
    if songs.is_empty() {
        ui.label(RichText::new(tr!("No song matches your search.")).color(pal.secondary));
    }
    ui.add_space(4.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().id_salt("addon-window-songs").auto_shrink([false, false]).max_height(height.max(120.0)).show_rows(ui, ROW_H, songs.len(), |ui, range| {
        for i in range {
            let Some(t) = p.lib.track(&songs[i]).cloned() else { continue };
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r, CornerRadius::same(6), pal.zebra);
            }
            let c = Rect::from_min_size(r.min + vec2(4.0, 4.0), vec2(ROW_H - 8.0, ROW_H - 8.0));
            let tex = p.song_cover(&t.path);
            cover(ui.painter(), c, tex.as_ref(), "", 4);
            let text = Rect::from_min_max(pos2(c.right() + 10.0, r.top() + 4.0), pos2(r.right() - 60.0, r.bottom() - 4.0));
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(text).layout(egui::Layout::top_down(egui::Align::Min)));
            inner.add(egui::Label::new(RichText::new(t.display_title()).color(pal.text)).truncate().selectable(false));
            inner.add(egui::Label::new(RichText::new(t.artist.as_str()).small().color(pal.secondary)).truncate().selectable(false));
            ui.painter().text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, fmt_time(t.duration), egui::TextStyle::Body.resolve(ui.style()), pal.secondary);
            if resp.clicked() {
                picked = Picked::Song(t.path.clone());
            }
        }
    });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_are_shown_and_typed_as_minutes_and_tenths() {
        assert_eq!((clock(83.44), clock(0.0), clock(59.96), clock(3600.0)), ("1:23.4".into(), "0:00.0".into(), "1:00.0".into(), "60:00.0".into()));
        assert_eq!((seconds_of("1:23.4"), seconds_of(" 83,5 "), seconds_of("1:00:01")), (Some(83.4), Some(83.5), Some(3601.0)));
        assert_eq!((seconds_of("soon"), seconds_of("-3"), seconds_of("")), (None, None, None));
    }
}
