//! 2.28 (the user: "can you improve on playback info UI"): the top of the Playback info
//! window (`eqwin::info_window()` draws the rest).
//!
//! * `header()`: the song playing with its cover, its artist and album, and its format.
//! * `signal_path()`: the stages the sound goes through, from the file to the device, as a
//!   row of tiles joined by arrows; a stage that changes the sound is drawn in the accent
//!   colour, one that leaves it alone (off, 100 %, the song's own rate) in grey.
//! * `score_card()`: the fidelity score and the DSP score as two cards side by side: the
//!   points large, the word in the colour of how good it is, a bar, and every point taken off
//!   on a row of its own with its points at the right.
//!
//! The texts stay what Copy copies (`audioinfo::fidelity_text()`, `Player::dsp_score_text()`):
//! the cards only lay them out.

use egui::{vec2, Align, Color32, CornerRadius, Layout, RichText, Sense, Stroke};
use realhires::bitperfect::fmt_khz;
use realhires::fidelity::{self, Facts, Score};
use realhires::i18n::{self, tr_text};
use realhires::musiclib::Track;
use realhires::{n_, tr};

use crate::audio::OutputInfo;
use crate::look::{self, Palette};
use crate::player::{count, cover, quality_label, Player};

/// The height of the header's cover.
const COVER: f32 = 56.0;

/// The song playing: its cover, title, "artist — album" and format, with the quality badge.
pub fn header(p: &mut Player, ui: &mut egui::Ui, pal: &Palette, t: &Track) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(COVER, COVER), Sense::hover());
        let key = t.song().album_key();
        let paths: Vec<String> =
            p.lib.album_of(&t.path).map(|a| a.tracks.iter().map(|x| x.path.clone()).collect()).unwrap_or_else(|| vec![t.path.clone()]);
        let tex = p.covers.get(&key, &paths);
        cover(ui.painter(), rect, tex.as_ref(), &t.display_album(), 6);
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(t.display_title()).font(look::title(17.0)).color(pal.text)).truncate());
            ui.add(egui::Label::new(RichText::new(crate::player::artist_album(t)).color(pal.secondary)).truncate());
            let badge = quality_label(t);
            if !badge.is_empty() {
                ui.label(RichText::new(badge).small().color(pal.quality_of(t)));
            }
        });
    });
}

/// A stage of the signal path: its name (English, translated when drawn), what it does there,
/// and whether it changes the sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    pub name: &'static str,
    pub detail: String,
    pub changes: bool,
}

/// The stages of the path `f` (from `audioinfo::path_facts()`), on the device of `out`.
pub fn stages(f: &Facts, out: &OutputInfo) -> Vec<Stage> {
    let mut v = vec![];
    let bits = if f.lossy {
        String::new()
    } else if f.song_float {
        tr!("32-bit float").to_string()
    } else if f.song_bits > 0 {
        tr!("{n}-bit", n = f.song_bits)
    } else {
        String::new()
    };
    let file = [f.codec.trim().to_string(), bits, fmt_khz(f.song_rate)].into_iter().filter(|x| !x.is_empty() && x != "—").collect::<Vec<_>>();
    v.push(Stage { name: n_!("File"), detail: file.join(" · "), changes: false });
    if f.smaller {
        v.push(Stage { name: n_!("Data saver"), detail: smaller_text(), changes: true });
    }
    let gain = f.replaygain_db.filter(|db| db.abs() >= 0.005);
    v.push(Stage {
        name: n_!("ReplayGain"),
        detail: gain.map(crate::eqwin::db).unwrap_or_else(|| tr!("Off").to_string()),
        changes: gain.is_some(),
    });
    v.push(Stage { name: n_!("Equalizer"), detail: on_off(f.eq), changes: f.eq });
    let effects = if f.dsp > 0 { count(f.dsp, n_!("1 effect"), n_!("{n} effects")) } else { tr!("Off").to_string() };
    v.push(Stage { name: n_!("DSP chain"), detail: effects, changes: f.dsp > 0 });
    if !f.vst.is_empty() {
        v.push(Stage { name: n_!("VST plugins"), detail: f.vst.join(", "), changes: true });
    }
    if !f.addons.is_empty() {
        v.push(Stage { name: n_!("Add-ons"), detail: f.addons.join(", "), changes: true });
    }
    let volume = if f.volume <= 0.0 { tr!("Muted").to_string() } else { format!("{}%", (f.volume * 100.0).round() as u32) };
    v.push(Stage { name: n_!("Volume"), detail: volume, changes: f.volume < 0.9995 });
    let resampled = f.song_rate != 0 && f.out_rate != 0 && f.song_rate != f.out_rate;
    v.push(Stage {
        name: n_!("Resampling"),
        detail: if resampled {
            tr!("{from} → {to}", from = fmt_khz(f.song_rate), to = fmt_khz(f.out_rate))
        } else {
            tr!("None").to_string()
        },
        changes: resampled,
    });
    if f.song_channels > f.out_channels.max(1) {
        v.push(Stage {
            name: n_!("Channels"),
            detail: tr!("{from} mixed down to {to}", from = f.song_channels, to = f.out_channels.max(1)),
            changes: true,
        });
    }
    let mode = if f.exclusive { tr!("Exclusive mode") } else { tr!("Shared mode") };
    v.push(Stage {
        name: n_!("Device"),
        // 2.34.1: with the sample format the device gets ("16-bit integer in 32-bit")
        detail: format!("{} · {} · {} · {mode}", i18n::tr(&out.device), crate::eqwin::khz(out.rate as i64), tr_text(&out.format)),
        changes: !f.exclusive,
    });
    v
}

/// 2.58: what a smaller version of a song is ("Opus · 256 kbps").
pub fn smaller_text() -> String {
    format!("Opus · {}", tr!("{n} kbps", n = realhires::smaller::KBITS))
}

fn on_off(on: bool) -> String {
    if on {
        tr!("On").to_string()
    } else {
        tr!("Off").to_string()
    }
}

/// The signal path as tiles joined by arrows, wrapping to the window's width; the tiles that
/// change the sound in the accent colour.
pub fn signal_path(ui: &mut egui::Ui, pal: &Palette, stages: &[Stage]) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr!("Signal path")).font(look::title(13.0)).color(pal.text));
        ui.label(RichText::new(tr!("Stages that change the sound are highlighted.")).small().color(pal.secondary));
    });
    ui.add_space(2.0);
    // 2.30 (issue #13 1bg): every box as tall as the tallest one (a device name that wraps to
    // two lines), its text in the middle, so the boxes and the arrows between them line up.
    // The boxes' own heights are measured in each frame and used in the next one (a frame
    // whose heights changed is drawn again before it is shown).
    let key = ui.scope_id().with("signal-path-heights");
    let (tallest, own, outer): (f32, Vec<f32>, f32) = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let mut measured = vec![0.0f32; stages.len()];
    let mut boxes = 0.0f32;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 6.0);
        for (i, s) in stages.iter().enumerate() {
            if i > 0 {
                // the arrow in the middle of a cell as tall as the boxes
                let h = outer.max(ui.spacing().interact_size.y);
                ui.allocate_ui_with_layout(vec2(14.0, h), Layout::centered_and_justified(egui::Direction::TopDown), |ui| {
                    ui.label(RichText::new("→").color(pal.secondary));
                });
            }
            let (stroke, fill, text) = if s.changes {
                (pal.accent, pal.accent.gamma_multiply(0.12), pal.text)
            } else {
                (pal.separator, Color32::TRANSPARENT, pal.secondary)
            };
            let framed = egui::Frame::new()
                .fill(fill)
                .stroke(Stroke::new(1.0, stroke))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(7, 3))
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let pad = ((tallest - own.get(i).copied().unwrap_or(tallest)) / 2.0).max(0.0);
                    ui.vertical(|ui| {
                        ui.add_space(pad);
                        let inner = ui.vertical(|ui| {
                            ui.label(RichText::new(i18n::tr(s.name)).small().color(if s.changes { pal.accent } else { pal.secondary }));
                            ui.label(RichText::new(&s.detail).color(text));
                        });
                        measured[i] = inner.response.rect.height();
                        ui.add_space(pad);
                    });
                });
            boxes = boxes.max(framed.response.rect.height());
        }
    });
    let top = measured.iter().copied().fold(0.0f32, f32::max);
    let moved = (top - tallest).abs() > 0.5
        || (boxes - outer).abs() > 0.5
        || own.len() != measured.len()
        || own.iter().zip(&measured).any(|(a, b)| (a - b).abs() > 0.5);
    if moved {
        ui.data_mut(|d| d.insert_temp(key, (top, measured, boxes)));
        // the next frame lines them up (not `request_discard()`, which handles a click twice)
        ui.ctx().request_repaint();
    }
}

/// What a score card shows: a score, or why there is none ("Measuring…", nothing plays...).
pub enum Card<'a> {
    Score(&'a Score),
    Note(String),
}

impl<'a> Card<'a> {
    /// The fidelity score's card (`audioinfo::fidelity_score()`).
    pub fn fidelity(score: &'a Result<Score, &'static str>) -> Card<'a> {
        match score {
            Ok(s) => Card::Score(s),
            Err(why) => Card::Note(i18n::tr(why).to_string()),
        }
    }

    /// The DSP score's card (`Player::dsp_score()`; None: nothing plays here).
    pub fn dsp(score: &'a Option<Result<Score, String>>) -> Card<'a> {
        match score {
            None => Card::Note(i18n::tr(fidelity::NOT_PLAYING).to_string()),
            Some(Ok(s)) => Card::Score(s),
            Some(Err(why)) if why == fidelity::MEASURING || why == fidelity::NETWORK => Card::Note(i18n::tr(why).to_string()),
            Some(Err(why)) => Card::Note(tr!("Could not be measured: {why}", why = tr_text(why))),
        }
    }
}

/// The colour of a score's word: good (the two best words), middling, or poor.
fn word_colour(pal: &Palette, word: &str) -> Color32 {
    let rank = fidelity::WORDS.iter().position(|w| *w == word).or_else(|| fidelity::DSP_WORDS.iter().position(|w| *w == word));
    match rank {
        Some(0 | 1) => pal.verdict_real_hires,
        Some(2) => pal.verdict_suspicious,
        Some(_) => pal.verdict_fake_lossless,
        None => pal.secondary,
    }
}

/// A line of a score as the card shows it: the sentence and its points apart ("(−10)" at the
/// end of the English and the Japanese sentences).
pub fn split_points(line: &str) -> (String, String) {
    let line = line.trim_end();
    for (open, close) in [(" (", ')'), ("（", '）')] {
        if line.ends_with(close) {
            if let Some(at) = line.rfind(open) {
                let inner = &line[at + open.len()..line.len() - close.len_utf8()];
                if inner.starts_with('−') && inner[3..].chars().all(|c| c.is_ascii_digit()) && inner.len() > 3 {
                    return (line[..at].trim_end().to_string(), inner.to_string());
                }
            }
        }
    }
    (line.to_string(), String::new())
}

/// A score as a card: the title, the points large with the word under the title, a bar, and a
/// row for every point taken off.
pub fn score_card(ui: &mut egui::Ui, pal: &Palette, title: &str, card: Card) {
    egui::Frame::new()
        .fill(pal.lcd)
        .stroke(Stroke::new(1.0, pal.separator))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let score = match &card {
                Card::Score(s) => Some(*s),
                Card::Note(_) => None,
            };
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).font(look::title(14.0)).color(pal.text));
                    match &card {
                        Card::Score(s) => {
                            ui.label(RichText::new(i18n::tr(s.word)).font(look::title(15.0)).color(word_colour(pal, s.word)));
                        }
                        Card::Note(note) => {
                            ui.add(egui::Label::new(RichText::new(note).color(pal.secondary)).wrap());
                        }
                    }
                });
                if let Some(s) = score {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(s.points.to_string()).font(look::title(34.0)).color(pal.text));
                    });
                }
            });
            ui.add_space(4.0);
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
            ui.painter().rect_filled(bar, CornerRadius::same(3), pal.separator);
            if let Some(s) = score {
                let mut done = bar;
                done.set_width(bar.width() * s.points.min(100) as f32 / 100.0);
                ui.painter().rect_filled(done, CornerRadius::same(3), word_colour(pal, s.word));
            }
            let Some(s) = score else { return };
            ui.add_space(6.0);
            if s.lines.is_empty() {
                ui.label(RichText::new(tr!("Nothing is taken off.")).color(pal.secondary));
            }
            for line in &s.lines {
                let (text, points) = split_points(&tr_text(line));
                // 2.30 (issue #13 1bp): the points on the first line of their reason.  Both are
                // laid out from the top of the row (`horizontal_top`); a centred row put the
                // reason half a row lower than its points
                ui.horizontal_top(|ui| {
                    let points_w = 40.0;
                    let text_w = (ui.available_width() - points_w - 6.0).max(60.0);
                    ui.allocate_ui_with_layout(vec2(text_w, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(text_w);
                        ui.add(egui::Label::new(RichText::new(&text).color(pal.text)).wrap());
                    });
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        ui.label(RichText::new(&points).color(pal.secondary).strong());
                    });
                });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_are_taken_from_the_end_of_a_line() {
        assert_eq!(split_points("The equalizer is on (−10)"), ("The equalizer is on".into(), "−10".into()));
        assert_eq!(split_points("イコライザがオンです（−10）"), ("イコライザがオンです".into(), "−10".into()));
        assert_eq!(split_points("VST plugins process the sound (Gain) (−10)"), ("VST plugins process the sound (Gain)".into(), "−10".into()));
        assert_eq!(split_points("The sound is not changed measurably by the equalizer (−0)").1, "−0");
        assert_eq!(split_points("No points (Gain)"), ("No points (Gain)".into(), String::new()));
    }
}
