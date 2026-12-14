//! Issue #13 item 9, the phone's full-screen player (the user's asks of 2026-12-13, with another
//! app's player as a layout idea only): under the song a row of + (add the song to a playlist or
//! a mood; a check mark once it is in a playlist), the sleep timer, Shuffle and Repeat, where a
//! tap moves Shuffle or Repeat to its next mode (said for a moment in the row) and holding one
//! opens its menu of modes; at the foot Play On at the left, the song's quality in the middle
//! ("24 BIT 48 KHZ 1541 KBPS FLAC"; a tap switches to the short word, "Hi-Res Lossless", and
//! back, kept in `PlayerState::quality_short`; holding it opens Playback info, with the signal
//! path) and the queue at the right.  `fullscreen.rs` lays the player out and calls these.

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
    pub(crate) fn phone_fs_row(&mut self, ui: &mut Ui, pal: &Palette, row: Rect, song: Option<(&str, &str)>, hits: &mut Vec<(&'static str, Rect)>) {
        let at = |x: f32| Rect::from_min_size(pos2(x, row.center().y - BUTTON / 2.0), vec2(BUTTON, BUTTON));
        let gap = 8.0;
        let add = at(row.left());
        let sleep = at(add.right() + gap);
        let repeat = at(row.right() - BUTTON);
        let shuffle = at(repeat.left() - gap - BUTTON);
        // + : the playlists and moods; a check mark once the song is in a playlist
        let in_list = song.is_some_and(|(p, _)| self.state.playlists.iter().any(|l| l.songs.iter().any(|s| s == p)));
        let icon = if in_list { Icon::Check } else { Icon::Plus };
        let tip = if in_list { tr!("In a playlist: add it to another, or to a mood") } else { tr!("Add to a Playlist…") };
        let r = icon_at(ui, add, icon, in_list, song.is_some(), tip, "fs-add");
        hits.push(("add", add));
        if r.clicked() {
            if let Some((path, title)) = song {
                self.phone.card_sheet = Some(crate::phonealbum::CardSheet::AddTo(vec![path.to_string()], title.to_string()));
                self.phone.sheet_more = false;
            }
        }
        // the sleep timer (its menu opens on a tap, as everywhere)
        ui.scope_builder(egui::UiBuilder::new().max_rect(sleep).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt("fs-sleep"), |ui| {
            self.sleep_timer_button(ui, BUTTON / 26.0 * 0.82);
        });
        hits.push(("sleep", sleep));
        // Shuffle: a tap moves to the next mode, holding opens the modes (and the moods)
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
        held_menu(&r).show(|ui| self.shuffle_menu(ui));
        // Repeat, the same way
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
        held_menu(&r).show(|ui| self.repeat_menu(ui));
        // the mode a tap chose, between the buttons, fading away
        let said: Option<(String, f64)> = ui.data(|d| d.get_temp(egui::Id::new("phone-fs-flash")));
        if let Some((text, when)) = said {
            let age = ui.input(|i| i.time) - when;
            if (0.0..FLASH_S).contains(&age) {
                let fade = (((FLASH_S - age) / 0.4).min(1.0)) as f32;
                let room = shuffle.left() - sleep.right() - 12.0;
                let g = crate::pages::elided(ui, &text, look::text(13.0), pal.text, room);
                let pos = pos2((sleep.right() + shuffle.left()) / 2.0 - g.size().x / 2.0, row.center().y - g.size().y / 2.0);
                ui.painter().galley(pos, g, pal.text.gamma_multiply(fade));
                ui.ctx().request_repaint();
            }
        }
    }

    /// The foot line (`foot`): Play On at the left, the song's quality in the middle, the queue
    /// at the right.  True when the queue button was tapped.
    pub(crate) fn phone_fs_foot(&mut self, ui: &mut Ui, pal: &Palette, foot: Rect, track: Option<&Track>, up_next_on: bool, hits: &mut Vec<(&'static str, Rect)>) -> bool {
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
        if let Some(t) = track {
            let short = self.state.quality_short;
            let text = if short { crate::player::quality_label(t) } else { quality_details(t) };
            let colour = pal.quality_of(t);
            let room = foot.width() - 2.0 * (side + 12.0) - 24.0;
            let g = crate::pages::elided(ui, &text, look::title(11.5), colour, room);
            let pill = Rect::from_center_size(pos2(foot.center().x, cy), vec2(g.size().x + 24.0, 28.0));
            let r = ui.interact(pill, ui.scope_id().with("fs-quality"), Sense::click());
            let fill = if r.is_pointer_button_down_on() || r.hovered() { pal.hover } else { Color32::from_black_alpha(60) };
            ui.painter().rect_filled(pill, CornerRadius::same(14), fill);
            ui.painter().galley(pos2(pill.center().x - g.size().x / 2.0, pill.center().y - g.size().y / 2.0), g, colour);
            hits.push(("quality", pill));
            let r = r.on_hover_text(tr!("Tap for the short or the full quality, hold for Playback info"));
            if r.secondary_clicked() {
                self.open_info();
            } else if r.clicked() {
                self.state.quality_short = !short;
                self.save_state();
            }
        }
        tapped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
