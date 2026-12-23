//! 2.42: an add-on's window (`realhires::addonwindow`), which the player draws from what the
//! add-on's answers say: texts, a song with its cover and a button that opens the player's list
//! of songs, a song's waveform with a marker to move (and its second to type), numbers and
//! buttons.  What the user does goes to the add-on as an `input` message, whose answer brings the
//! window up to date.  One add-on's window is open at a time (`AddonsUi::panel`); it leaves the
//! rest of the app usable, so the music can be steered while it is open.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{pos2, vec2, Align2, CornerRadius, Rect, RichText, Sense, Stroke, Ui};
use realhires::addonwindow::{self as w, Control, Style, Window, Wish};
use realhires::addons as a;
use realhires::addons::Want;
use realhires::json::Value;
use realhires::textmatch::Query;
use realhires::tr;

use crate::look::{self, Palette};
use crate::phone::PhonePage;
use crate::phonewave::bar_heights;
use crate::player::{cover, fmt_time, Player};

const WAVE_H: f32 = 58.0;
const ROW_H: f32 = 44.0;
const COVER: f32 = 48.0;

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
}

/// An add-on's open window.
#[derive(Default)]
pub struct Panel {
    pub addon: String,
    pub window: Window,
    /// a newer window, shown once nothing is being moved
    newer: Option<Window>,
    pub bench: Bench,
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
            Some(Wish::Show(window)) if open => self.addons.panel.as_mut().unwrap().newer = Some(window),
            Some(Wish::Show(window)) if !update => {
                self.close_addon_window(); // (another add-on's)
                self.addons.panel = Some(Panel { addon: addon.to_string(), window, ..Default::default() });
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
    let moving = ctx.input(|i| i.pointer.any_down());
    if !moving && panel.bench.changed.is_none() {
        if let Some(newer) = panel.newer.take() {
            panel.window = newer;
        }
    }
    let mut open = true;
    let mut told: Option<(String, Value)> = None;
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
            let width = 620.0f32.min(screen.width() - 80.0);
            ui.set_width(width);
            if let Some(mut picker) = panel.bench.picker.take() {
                match picker_ui(p, ui, pal, &mut picker, screen.height() - 220.0, true) {
                    Picked::Song(path) => {
                        let song = p.lib.track(&path).map(a::song_json).unwrap_or_else(|| a::path_json(&path));
                        told = Some((picker.key.clone(), song));
                    }
                    Picked::Back => {}
                    Picked::Nothing => panel.bench.picker = Some(picker),
                }
                return;
            }
            // (as high as it needs, up to the screen: egui gives a window 400 points at first)
            let most = (screen.height() - 110.0).max(120.0);
            egui::ScrollArea::vertical().id_salt("addon-window").max_height(most).min_scrolled_height(most).show(ui, |ui| {
                ui.set_width(width - 12.0); // (the scroll bar's room)
                let Panel { window, bench, .. } = &mut panel;
                for c in window.controls.iter_mut() {
                    control_ui(p, ui, pal, c, bench, &mut told);
                }
            });
        });
    if told.is_none() && !ctx.input(|i| i.pointer.any_down()) {
        // a value that was moved or typed, once it is let go of
        if let Some(key) = panel.bench.changed.take() {
            told = panel.window.controls.iter().find_map(|c| match c {
                Control::Waveform { key: k, value, .. } | Control::Number { key: k, value, .. } if *k == key => Some((k.clone(), Value::Float(*value))),
                _ => None,
            });
        }
    }
    if let Some((key, value)) = told {
        p.addons.list.send(&panel.addon, &w::input_json(&key, value), Want::Everything);
    }
    let esc = p.confirm.is_none() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if esc && panel.bench.picker.is_some() {
        panel.bench.picker = None;
    } else if esc {
        open = false;
    }
    p.addons.panel = Some(panel);
    if !open {
        p.close_addon_window();
    }
}

/// One control (`told`: what the user did with it, for the add-on).
pub(crate) fn control_ui(p: &mut Player, ui: &mut Ui, pal: &Palette, c: &mut Control, bench: &mut Bench, told: &mut Option<(String, Value)>) {
    let Bench { changed, picker, bars, rects, .. } = bench;
    match c {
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
        Control::Number { key, label, value, min, max, unit } => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label.as_str()).color(pal.text));
                // halves of a second or a decibel matter, half a percent does not
                let step = if unit.as_str() == "%" { 1.0 } else { 0.5 };
                let r = ui.add(egui::Slider::new(value, *min..=*max).step_by(step).max_decimals(if step < 1.0 { 1 } else { 0 }));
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
                    *told = Some((key.clone(), Value::Str(value.clone())));
                }
            });
        }
        Control::File { key, label, value, choose, none, types } => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label.as_str()).color(pal.text));
                let name = if value.is_empty() { none.clone() } else { std::path::Path::new(value.as_str()).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() };
                let short: String = if name.chars().count() > 22 { name.chars().take(21).chain(['…']).collect() } else { name.clone() };
                ui.label(RichText::new(short).color(pal.secondary)).on_hover_text(name);
                let r = ui.button(choose.as_str());
                rects.insert(key.clone(), r.rect);
                if r.clicked() {
                    let types: Vec<&str> = types.iter().map(String::as_str).collect();
                    let mut dialog = crate::filepick::FileDialog::new().set_title(label.as_str());
                    if !types.is_empty() {
                        dialog = dialog.add_filter(label.as_str(), &types);
                    }
                    if let Some(f) = dialog.pick_file() {
                        *value = f.to_string_lossy().into_owned();
                        *told = Some((key.clone(), Value::Str(value.clone())));
                    }
                }
                if !value.is_empty() && !none.is_empty() && ui.button(none.as_str()).clicked() {
                    value.clear();
                    *told = Some((key.clone(), Value::Str(String::new())));
                }
            });
        }
        Control::Buttons(buttons) => {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for b in buttons {
                    if ui.add_enabled(b.on, egui::Button::new(b.title.as_str())).clicked() {
                        *told = Some((b.key.clone(), Value::Bool(true)));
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
