//! Issue #13 item 9, the phone's full-screen player (the user's asks of 2026-12-13, with another
//! app's player as a layout idea only; corrected 2026-12-14): under the song one row of + (add the
//! song to a playlist or a mood; a check mark once it is in a playlist), the sleep timer, the
//! song's quality in the middle ("24 BIT 48 KHZ 1541 KBPS FLAC"; a tap switches to the short word,
//! "Hi-Res Lossless", and back, kept in `PlayerState::quality_short`; holding it opens Playback
//! info, `phoneinfo.rs`), Shuffle and Repeat, where a tap moves Shuffle or Repeat to its next
//! mode (said for a moment in the quality's place) and holding one opens its menu of modes; at
//! the foot Play On at the left and the queue at the right.  `fullscreen.rs` lays the player out
//! and calls these.
//!
//! The user's ask of 2026-12-14 ("I want the jacket to be seamless ... not a square image"):
//! the player takes the colour of the cover (`jacketcolour::backdrop()`), and held upright its
//! cover fills the top of the screen from edge to edge, under the status bar, fading into that
//! colour above the song's title (`backdrop()`).

use egui::{pos2, vec2, Color32, CornerRadius, Rect, Sense, Ui};
use realhires::i18n;
use realhires::musiclib::Track;
use realhires::playqueue::{repeat_label, shuffle_label, SHUFFLE_MODES};
use realhires::tr;

use crate::fullscreen::icon_at;
use crate::icons::Icon;
use crate::look::{self, Palette};
use crate::player::Player;

/// A row button's side (points): a finger's size.
pub const BUTTON: f32 = 44.0;

/// The order a tap on Repeat goes through (the modes most used first).
pub const REPEAT_CYCLE: [&str; 4] = ["off", "album", "song", "stop"];

/// How long a mode chosen by a tap is said in the row (seconds).
const FLASH_S: f64 = 1.6;

/// How tall the cover may be against the screen's width: a taller room crops its sides no
/// more than this (a cover cut by a quarter of its width already loses its edges' text).
pub const SEAMLESS_MAX: f32 = 1.3;

/// Where the cover lies across the screen `screen` when its fade must end at `bottom`: as
/// wide as the screen at least, as tall as the room down to `bottom` up to `SEAMLESS_MAX`
/// times the width, centred (its sides cropped by the screen), from the screen's top.
pub fn seamless_rect(screen: Rect, bottom: f32) -> Rect {
    let w = screen.width();
    let side = (bottom - screen.top()).clamp(w, w * SEAMLESS_MAX);
    Rect::from_min_size(pos2(screen.center().x - side / 2.0, screen.top()), vec2(side, side))
}

/// A vertical gradient over `rect`: `stops` are (fraction of the height, colour), top first.
pub(crate) fn gradient(p: &egui::Painter, rect: Rect, stops: &[(f32, Color32)]) {
    let mut m = egui::Mesh::default();
    for (f, c) in stops {
        let y = rect.top() + rect.height() * f;
        m.colored_vertex(pos2(rect.left(), y), *c);
        m.colored_vertex(pos2(rect.right(), y), *c);
    }
    for i in 0..stops.len().saturating_sub(1) as u32 {
        let a = 2 * i;
        m.add_triangle(a, a + 1, a + 2);
        m.add_triangle(a + 2, a + 1, a + 3);
    }
    p.add(m);
}

/// The full-screen player's background on a phone, over the whole screen (the status bar
/// and the navigation bar included): the cover's colour, `top` fading to `bottom` below the
/// cover, and with `cover` the cover itself across the top (`seamless_rect()`), its lower part
/// fading into `top` so that no edge of it shows, and a light shade of `top` under the status
/// bar, so that the button and the texts over it can be read.  Returns where the cover lies.
pub fn backdrop(ui: &Ui, top: Color32, bottom: Color32, cover: Option<&egui::TextureHandle>, fade_end: f32) -> Option<Rect> {
    backdrop_sliding(ui, top, bottom, cover, fade_end, 0.0, None, cover.is_some(), None)
}

/// `backdrop()` with the cover moved `dx` sideways by a finger (APK 1.2, `Player::cover_slide()`)
/// and `beside` (the next song's cover when it moves left, the previous one's when it moves
/// right, None while it is on its way) coming in after it, a cover's width away. `across`: a
/// picture lies across the top, `cover` or the jacket turning there (`jacket.rs`), so `top`
/// alone reaches down to its foot and `bottom` begins only below it (Android 1.3.0, the
/// user's report of 2026-12-15, "Weird artifact during rotation of jacket": while the jacket
/// turned, the colours began at the screen's top, so the turn's fade into `top` ended on a
/// darker colour, a hard edge across the screen).
#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
pub fn backdrop_sliding(ui: &Ui, top: Color32, bottom: Color32, cover: Option<&egui::TextureHandle>, fade_end: f32, dx: f32, beside: Option<&egui::TextureHandle>, across: bool, tilt: Option<(egui::Vec2, f32)>) -> Option<Rect> {
    let screen = ui.ctx().viewport_rect();
    let p = crate::phone::painter_in(ui, screen);
    let rect = seamless_rect(screen, fade_end);
    let from = if across { rect.bottom().min(screen.bottom()) } else { screen.top() };
    p.rect_filled(Rect::from_min_max(screen.min, pos2(screen.right(), from)), 0.0, top);
    gradient(&p, Rect::from_min_max(pos2(screen.left(), from), screen.max), &[(0.0, top), (1.0, bottom)]);
    let tex = cover?;
    // (the picture stays in the cover's place: moved with the phone's tilt, it never shows under
    // the fade)
    let p = p.with_clip_rect(p.clip_rect().intersect(Rect::from_min_max(pos2(screen.left(), screen.top().min(rect.top())), pos2(screen.right(), rect.bottom()))));
    let paint = |t: &egui::TextureHandle, r: Rect| {
        p.add(egui::epaint::RectShape::filled(r, CornerRadius::ZERO, Color32::WHITE).with_texture(t.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
    };
    // (Android 1.3.0: following the phone's tilt, the picture is drawn as much larger on each
    // side as the tilt's strength moves it at most, and moved, so no edge shows, `phonetilt.rs`)
    let (picture, shift) = match tilt {
        Some((t, max)) => (rect.expand(max), t),
        None => (rect, vec2(0.0, 0.0)),
    };
    paint(tex, picture.translate(vec2(dx, 0.0) + shift));
    if dx != 0.0 {
        if let Some(b) = beside {
            let away = if dx < 0.0 { rect.width() } else { -rect.width() };
            paint(b, picture.translate(vec2(dx + away, 0.0) + shift));
        }
    }
    cover_fade(&p, rect, top);
    let clear = top.gamma_multiply(0.0);
    // (a light shade under the status bar and ⌄, so they read on a bright cover)
    let shade = Rect::from_min_max(screen.min, pos2(screen.right(), ui.max_rect().top() + 72.0));
    gradient(&p, shade, &[(0.0, top.gamma_multiply(0.45)), (1.0, clear)]);
    Some(rect)
}

/// The seamless cover's foot (`rect`, the cover across the screen) melting into the player's
/// colour `top`: clear for most of its height, the tint over its last third. Also over the
/// jacket while it turns (`jacket.rs`).
pub fn cover_fade(p: &egui::Painter, rect: Rect, top: Color32) {
    let clear = top.gamma_multiply(0.0);
    let fade = Rect::from_min_max(pos2(p.clip_rect().left().max(rect.left()), rect.top() + rect.height() * 0.62), pos2(p.clip_rect().right().min(rect.right()), rect.bottom()));
    gradient(p, fade, &[(0.0, clear), (0.4, top.gamma_multiply(0.35)), (0.75, top.gamma_multiply(0.85)), (1.0, top)]);
}

/// The shuffle mode after `mode`, for a tap on Shuffle (back to Off after the last).
pub fn next_shuffle(mode: &str) -> &'static str {
    let i = SHUFFLE_MODES.iter().position(|m| *m == mode).unwrap_or(0);
    SHUFFLE_MODES[(i + 1) % SHUFFLE_MODES.len()]
}

/// The repeat mode after `mode`, for a tap on Repeat.
pub fn next_repeat(mode: &str) -> &'static str {
    let i = REPEAT_CYCLE.iter().position(|m| *m == mode).unwrap_or(0);
    REPEAT_CYCLE[(i + 1) % REPEAT_CYCLE.len()]
}

/// The quality in full, "24 BIT 48 KHZ 1541 KBPS FLAC" (a lossy song without its bits; parts
/// not known are left out).
pub fn quality_details(t: &Track) -> String {
    let mut parts: Vec<String> = vec![];
    if !t.is_lossy && t.bits > 0 {
        parts.push(if t.is_float { tr!("{n} BIT FLOAT", n = t.bits) } else { tr!("{n} BIT", n = t.bits) });
    }
    if t.sample_rate > 0 {
        parts.push(tr!("{n} KHZ", n = realhires::pyfmt::g(t.sample_rate as f64 / 1000.0)));
    }
    if t.bit_rate > 0 {
        parts.push(tr!("{n} KBPS", n = realhires::pyfmt::round_int(t.bit_rate as f64 / 1000.0)));
    }
    let format = crate::player::format_label(t);
    if !format.is_empty() {
        parts.push(format);
    }
    parts.join(" ")
}

/// Says `text` in the row for a moment (a mode chosen by a tap).
fn flash(ui: &Ui, text: String) {
    let now = ui.input(|i| i.time);
    ui.data_mut(|d| d.insert_temp(egui::Id::new("phone-fs-flash"), (text, now)));
}

/// Opens a row button's menu when it is held (or right-clicked), closes it on a tap.
fn held_menu(r: &egui::Response) -> egui::Popup<'static> {
    use egui::SetOpenCommand;
    let set = if r.secondary_clicked() {
        Some(SetOpenCommand::Bool(true))
    } else if r.clicked() {
        Some(SetOpenCommand::Bool(false))
    } else {
        None
    };
    egui::Popup::menu(r).open_memory(set)
}

impl Player {
    /// The row under the song (`row`, one finger high): +, the sleep timer, then Shuffle and
    /// Repeat at the right.  `song` is the song playing and its title.
    pub(crate) fn phone_fs_row(&mut self, ui: &mut Ui, pal: &Palette, row: Rect, song: Option<(&str, &str)>, track: Option<&Track>, hits: &mut Vec<(&'static str, Rect)>) {
        let at = |x: f32| Rect::from_min_size(pos2(x, row.center().y - BUTTON / 2.0), vec2(BUTTON, BUTTON));
        let gap = 8.0;
        let add = at(row.left());
        let sleep = at(add.right() + gap);
        let repeat = at(row.right() - BUTTON);
        let shuffle = at(repeat.left() - gap - BUTTON);
        self.fs_add(ui, pal, add, song.map(|(p, _)| p), hits);
        self.fs_sleep(ui, sleep, hits);
        self.fs_shuffle(ui, shuffle, hits);
        self.fs_repeat(ui, repeat, hits);
        // the song's quality between the buttons (the user's words of 2026-12-13: "queue, timer
        // (in between playback or Audio quality) then shuffle repeat buttons"; 2026-12-14: "Why is
        // audio quality pill not in-between the 4 buttons?")
        let room = Rect::from_min_max(pos2(sleep.right() + 6.0, row.top()), pos2(shuffle.left() - 6.0, row.bottom()));
        self.fs_quality(ui, pal, room, track, hits);
    }

    /// + : the playlists and moods pop out of it (the user's word of 2026-12-14); a check mark
    /// once the song is in a playlist.
    pub(crate) fn fs_add(&mut self, ui: &mut Ui, pal: &Palette, add: Rect, song: Option<&str>, hits: &mut Vec<(&'static str, Rect)>) {
        let in_list = song.is_some_and(|p| self.state.playlists.iter().any(|l| l.songs.iter().any(|s| s == p)));
        let icon = if in_list { Icon::Check } else { Icon::Plus };
        let tip = if in_list { tr!("In a playlist: add it to another, or to a mood") } else { tr!("Add to Playlist or Mood…") };
        let r = icon_at(ui, add, icon, in_list, song.is_some(), tip, "fs-add");
        hits.push(("add", add));
        if let Some(path) = song {
            let one = vec![path.to_string()];
            self.phone_add_popup(&r, pal, |_| one);
        }
    }

    /// The sleep timer (its menu opens on a tap, as everywhere).
    pub(crate) fn fs_sleep(&mut self, ui: &mut Ui, sleep: Rect, hits: &mut Vec<(&'static str, Rect)>) {
        ui.scope_builder(egui::UiBuilder::new().max_rect(sleep).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt("fs-sleep"), |ui| {
            self.sleep_timer_button(ui, BUTTON / 26.0 * 0.82);
        });
        hits.push(("sleep", sleep));
    }

    /// Shuffle: a tap moves to the next mode (said for a moment in the quality's place), holding
    /// opens the modes (and the moods).
    pub(crate) fn fs_shuffle(&mut self, ui: &mut Ui, shuffle: Rect, hits: &mut Vec<(&'static str, Rect)>) {
        let mode = self.state.shuffle.clone();
        let tip = tr!("Shuffle: {mode}", mode = i18n::tr(shuffle_label(&mode)));
        let r = icon_at(ui, shuffle, Icon::Shuffle, mode != "off", true, &tip, "fs-shuffle");
        self.shuffle_button = shuffle;
        hits.push(("shuffle", shuffle));
        if r.clicked() {
            let next = next_shuffle(&mode);
            self.set_shuffle(next);
            flash(ui, tr!("Shuffle: {mode}", mode = i18n::tr(shuffle_label(next))));
        }
        crate::popmenu::show(&r, held_menu(&r), |ui| self.shuffle_menu(ui));
    }

    /// Repeat, the same way.
    pub(crate) fn fs_repeat(&mut self, ui: &mut Ui, repeat: Rect, hits: &mut Vec<(&'static str, Rect)>) {
        let mode = self.state.repeat.clone();
        let icon = match mode.as_str() {
            "song" => Icon::RepeatOne,
            "stop" => Icon::RepeatStop,
            _ => Icon::Repeat,
        };
        let tip = tr!("Repeat: {mode}", mode = i18n::tr(repeat_label(&mode)));
        let r = icon_at(ui, repeat, icon, mode != "off", true, &tip, "fs-repeat");
        hits.push(("repeat", repeat));
        if r.clicked() {
            let next = next_repeat(&mode);
            self.set_repeat(next);
            flash(ui, tr!("Repeat: {mode}", mode = i18n::tr(repeat_label(next))));
        }
        crate::popmenu::show(&r, held_menu(&r), |ui| self.repeat_menu(ui));
    }

    /// The song's quality as a pill in the middle of `room` (a tap: the short word or the whole
    /// quality; holding it: Playback info); a mode a tap on Shuffle or Repeat chose is said in its
    /// place for a moment.
    pub(crate) fn fs_quality(&mut self, ui: &mut Ui, pal: &Palette, room: Rect, track: Option<&Track>, hits: &mut Vec<(&'static str, Rect)>) {
        let said: Option<(String, f64)> = ui.data(|d| d.get_temp(egui::Id::new("phone-fs-flash")));
        let said = said.and_then(|(text, when)| {
            let age = ui.input(|i| i.time) - when;
            (0.0..FLASH_S).contains(&age).then(|| (text, (((FLASH_S - age) / 0.4).min(1.0)) as f32))
        });
        if let Some((text, fade)) = &said {
            let g = crate::pages::elided(ui, text, look::text(13.0), pal.text, room.width());
            ui.painter().galley(room.center() - g.size() / 2.0, g, pal.text.gamma_multiply(*fade));
            ui.ctx().request_repaint();
        } else if let Some(t) = track {
            let short = self.state.quality_short;
            let text = if short { crate::player::quality_label(t) } else { quality_details(t) };
            let colour = pal.quality_of(t);
            // the whole quality in one line: a smaller letter before cutting it short
            let inside = room.width() - 16.0;
            let mut g = crate::pages::elided(ui, &text, look::title(11.0), colour, f32::INFINITY);
            if g.size().x > inside {
                g = crate::pages::elided(ui, &text, look::title(9.5), colour, inside);
            }
            let pill = Rect::from_center_size(room.center(), vec2((g.size().x + 16.0).min(room.width()), 28.0));
            let r = ui.interact(pill, ui.scope_id().with("fs-quality"), Sense::click());
            let fill = if r.is_pointer_button_down_on() || r.hovered() { pal.hover } else { Color32::from_black_alpha(60) };
            ui.painter().rect_filled(pill, CornerRadius::same(14), fill);
            ui.painter().galley(pill.center() - g.size() / 2.0, g, colour);
            hits.push(("quality", pill));
            let r = r.on_hover_text(tr!("Tap for the short or the full quality, hold for Playback info"));
            if r.secondary_clicked() {
                self.open_info();
            } else if r.clicked() {
                self.state.quality_short = !short;
                self.save_state();
            }
        }
    }

    /// The foot line (`foot`): Play On at the left, the queue at the right (the user's words of
    /// 2026-12-13: "on left should be remote control or internet play thingy and right should be
    /// queue").  True when the queue button was tapped.
    pub(crate) fn phone_fs_foot(&mut self, ui: &mut Ui, pal: &Palette, foot: Rect, up_next_on: bool, hits: &mut Vec<(&'static str, Rect)>) -> bool {
        let side = 40.0;
        let cy = foot.center().y;
        let play_on = Rect::from_center_size(pos2(foot.left() + side / 2.0, cy), vec2(side, side));
        ui.scope_builder(egui::UiBuilder::new().max_rect(play_on).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt("fs-play-on"), |ui| {
            self.play_on_button(ui, pal, side);
        });
        hits.push(("play_on", play_on));
        let queue = Rect::from_center_size(pos2(foot.right() - side / 2.0, cy), vec2(side, side));
        let tapped = icon_at(ui, queue, Icon::UpNext, up_next_on, true, tr!("Up Next"), "fs-queue").clicked();
        hits.push(("up_next", queue));
        tapped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cover_fills_the_screen_from_edge_to_edge() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(412.0, 915.0));
        // a tall room: as tall as allowed, its sides cropped evenly
        let r = seamless_rect(screen, 629.0);
        assert_eq!(r.top(), 0.0);
        assert!((r.width() - 412.0 * SEAMLESS_MAX).abs() < 0.01 && (r.width() - r.height()).abs() < 0.01, "{r:?}");
        assert!((r.center().x - 206.0).abs() < 0.01 && r.left() < 0.0 && r.right() > 412.0, "{r:?}");
        // a room just taller than the screen is wide: the cover reaches the room's foot
        let r = seamless_rect(screen, 480.0);
        assert!((r.height() - 480.0).abs() < 0.01, "{r:?}");
        // a short room: never narrower than the screen
        let r = seamless_rect(screen, 200.0);
        assert!((r.width() - 412.0).abs() < 0.01 && r.left() == 0.0, "{r:?}");
    }

    #[test]
    fn a_tap_goes_through_every_mode_and_back_to_off() {
        let mut m = "off";
        let mut seen = vec![];
        for _ in 0..SHUFFLE_MODES.len() {
            m = next_shuffle(m);
            seen.push(m);
        }
        assert_eq!(seen.last(), Some(&"off"));
        assert!(SHUFFLE_MODES.iter().all(|x| seen.contains(x)), "{seen:?}");
        assert_eq!(next_repeat("off"), "album");
        assert_eq!(next_repeat("album"), "song");
        assert_eq!(next_repeat("song"), "stop");
        assert_eq!(next_repeat("stop"), "off");
        assert_eq!(next_shuffle("nonsense"), "songs");
    }

    #[test]
    fn the_quality_in_full_reads_like_the_users_example() {
        i18n::set_thread_language("English");
        let t = Track { codec: "flac".into(), bits: 24, sample_rate: 48000, bit_rate: 1_541_000, ..Default::default() };
        assert_eq!(quality_details(&t), "24 BIT 48 KHZ 1541 KBPS FLAC");
        let t = Track { codec: "mp3".into(), is_lossy: true, bits: 16, sample_rate: 44100, bit_rate: 320_000, ..Default::default() };
        assert_eq!(quality_details(&t), "44.1 KHZ 320 KBPS MP3");
        let t = Track { codec: "pcm_f32le".into(), bits: 32, is_float: true, sample_rate: 96000, ..Default::default() };
        assert_eq!(quality_details(&t), "32 BIT FLOAT 96 KHZ PCM");
    }
}
