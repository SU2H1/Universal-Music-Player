//! Android 1.3.0 (the user's ask of 2026-12-15, "Implement this to default", with a picture of a
//! waveform seek bar, and their choice of the same day, "At the waveform's two ends"): the foot
//! row of the phone's full-screen player. Previous sits at its left end and Next at its right
//! end; between them the song's waveform moves under Play as the song plays, so what has played
//! is dim on the left of Play and what is to come is bright on its right, with the time played
//! and the time left in pills beside Play. A finger dragging the waveform sideways moves in the
//! song (the song goes there when let go), and a tap on it goes to the time under the finger.
//! The whole song is as long as the waveform is wide. Settings → Appearance → Layout → "Full-screen
//! seek bar on a phone" → Thin bar keeps the row of before (core `Layout::thin_seek_bar()`).
//!
//! The song's shape is measured once in the background (core `waveform::shape_of()`, FFmpeg
//! below normal priority) and kept in library.sqlite; until it is known the bars are dots.

use std::collections::HashMap;
use std::sync::{mpsc, Arc};

use egui::{pos2, vec2, CornerRadius, Rect, Sense, Ui};
use realhires::tr;
use realhires::waveform;

use crate::fullscreen::{icon_at, FsHits};
use crate::icons::Icon;
use crate::look::{self, Palette};
use crate::player::{fmt_time, Player};

/// Previous's and Next's buttons at the row's ends.
pub const END_BUTTON: f32 = 44.0;
/// Play in the waveform's middle.
pub const PLAY: f32 = 52.0;
/// A bar's width and the space between two bars.
pub const BAR_W: f32 = 3.0;
pub const BAR_GAP: f32 = 2.6;
/// The time pills: their height, the room around their text, and their space from Play.
const PILL_H: f32 = 24.0;
const PILL_PAD: f32 = 7.0;
const PILL_GAP: f32 = 4.0;
/// The bars fade out over this much at the waveform's two ends.
const EDGE_FADE: f32 = 18.0;
/// Android 1.3.1: the bars' scale is this many times the distance (dB) from the song's loudest
/// bar to the bar a quarter of the way up from its quietest, so that bar stands at three fifths
/// of the height in every song ...
const SPREAD_SCALE: f64 = 2.5;
/// ... but never less than this (a song as loud all through stays even) nor more than the
/// shape's own range (`waveform::RANGE_DB`).
const MIN_SCALE_DB: f64 = 6.0;

/// Android 1.3.1 (the user's question of 2026-12-15, "Why is the sound wave not as dynamic as
/// reference", with the two waveforms side by side): the heights (0..=1) of `count` bars drawn
/// from a song's shape. Until 1.3.0 a bar was the loudest step it covered on the shape's fixed
/// 36 dB scale, and a loud modern master moves only 2 to 5 dB over the song, so every bar stood
/// at about nine tenths of the height. Now a bar is the average power of the steps it covers, and
/// the scale follows the song's own range: the loudest bar is full height, the bar a quarter of
/// the way up from the quietest three fifths (`SPREAD_SCALE`), quieter parts lower in proportion,
/// silence nothing. The shapes kept
/// in library.sqlite are unchanged, so no song is measured again.
pub fn bar_heights(shape: &[u8], count: usize) -> Vec<f32> {
    let n = shape.len();
    if n == 0 || count == 0 {
        return vec![0.0; count];
    }
    // a step's level (dB below the song's loudest step), None for silence
    let db_of = |v: u8| (v > 0).then(|| (v as f64 / 255.0 - 1.0) * waveform::RANGE_DB);
    let bars: Vec<Option<f64>> = (0..count)
        .map(|k| {
            let a = (k * n / count).min(n - 1);
            let b = ((k + 1) * n / count).max(a + 1).min(n);
            let power: f64 = shape[a..b].iter().filter_map(|&v| db_of(v)).map(|db| 10f64.powf(db / 10.0)).sum();
            (power > 0.0).then(|| 10.0 * (power / (b - a) as f64).log10())
        })
        .collect();
    let mut loud: Vec<f64> = bars.iter().flatten().copied().collect();
    if loud.is_empty() {
        return vec![0.0; count];
    }
    loud.sort_by(|a, b| a.total_cmp(b));
    let top = loud[loud.len() - 1];
    let quarter = loud[loud.len() / 4];
    let scale = ((top - quarter) * SPREAD_SCALE).clamp(MIN_SCALE_DB, waveform::RANGE_DB);
    bars.iter().map(|b| b.map_or(0.0, |db| (1.0 + (db - top) / scale).clamp(0.0, 1.0) as f32)).collect()
}

/// The songs' shapes asked for (None: it could not be measured), and the waveform's drag.
#[derive(Default)]
pub struct Waves {
    shapes: HashMap<String, Option<Arc<Vec<u8>>>>,
    running: Option<String>,
    wanted: Option<String>,
    answers: Option<(mpsc::Sender<(String, Result<Vec<u8>, String>)>, mpsc::Receiver<(String, Result<Vec<u8>, String>)>)>,
    /// while a finger drags the waveform: the song's position when it started, where the finger
    /// went down, and how far it has gone
    drag: Option<(f64, f32, f32)>,
    /// the bars' heights for the shape and the number of bars drawn last (`bar_heights()`,
    /// worked out again only when either changes)
    heights: Option<(Arc<Vec<u8>>, usize, Vec<f32>)>,
    /// (tests) the parts drawn last
    pub hits: WaveHits,
}

/// Where the row drew its parts last (tests).
#[derive(Default, Clone, Debug)]
#[allow(dead_code)] // (read by the tests)
pub struct WaveHits {
    pub wave: Option<Rect>,
    pub played: Option<Rect>,
    pub left: Option<Rect>,
    /// the bars drawn: where, and whether they have played
    pub bars: Vec<(Rect, bool)>,
    /// the time the pills showed
    pub shown: f64,
}

impl Waves {
    /// A song's path changed (Tag Tools renamed it): its shape goes with it.
    pub fn rename(&mut self, old: &str, new: &str) {
        if let Some(s) = self.shapes.remove(old) {
            self.shapes.insert(new.to_string(), s);
        }
    }

    /// Songs left the library.
    pub fn forget(&mut self, gone: &std::collections::HashSet<&str>) {
        self.shapes.retain(|p, _| !gone.contains(p.as_str()));
    }

    #[cfg(test)]
    pub fn known(&self, path: &str) -> Option<Option<Arc<Vec<u8>>>> {
        self.shapes.get(path).cloned()
    }
}

impl Player {
    /// The song's shape; asked for the first time, it is measured in the background (one song at
    /// a time, the last one asked for next).
    pub(crate) fn wave_shape(&mut self, ctx: &egui::Context, path: &str) -> Option<Arc<Vec<u8>>> {
        let w = &mut self.phone.wave;
        let (tx, rx) = w.answers.get_or_insert_with(mpsc::channel);
        while let Ok((p, shape)) = rx.try_recv() {
            if let Err(why) = &shape {
                realhires::applog::warning("waveform", &format!("The waveform of {p} could not be measured: {why}"));
            }
            w.shapes.insert(p.clone(), shape.ok().map(Arc::new));
            if w.running.as_deref() == Some(p.as_str()) {
                w.running = None;
            }
        }
        if let Some(s) = w.shapes.get(path) {
            return s.clone();
        }
        match &w.running {
            Some(r) if r == path => {}
            Some(_) => w.wanted = Some(path.to_string()),
            None => {
                let (tx, p, ctx) = (tx.clone(), path.to_string(), ctx.clone());
                w.running = Some(p.clone());
                w.wanted = None;
                let started = std::thread::Builder::new().name("waveform".into()).spawn(move || {
                    realhires::background_thread();
                    let store = waveform::WaveStore::open(None).ok();
                    let shape = waveform::shape_of(store.as_ref(), &p);
                    let _ = tx.send((p, shape));
                    ctx.request_repaint();
                });
                if started.is_err() {
                    w.running = None;
                    w.shapes.insert(path.to_string(), None);
                }
            }
        }
        // (the song asked for while another was measured goes next)
        if w.running.is_none() {
            if let Some(next) = w.wanted.take().filter(|n| n != path) {
                let _ = self.wave_shape(ctx, &next);
            }
        }
        None
    }

    /// The row: Previous, the waveform with Play and the two times, Next (`row` is the whole
    /// row; `now`: the song playing, its length and whether the engine holds it).
    pub(crate) fn phone_wave_row(&mut self, ui: &mut Ui, pal: &Palette, row: Rect, now: Option<(&str, f64, bool)>, hits: &mut FsHits) {
        let cy = row.center().y;
        let prev = Rect::from_center_size(pos2(row.left() + END_BUTTON / 2.0, cy), egui::Vec2::splat(END_BUTTON));
        let next = Rect::from_center_size(pos2(row.right() - END_BUTTON / 2.0, cy), egui::Vec2::splat(END_BUTTON));
        let has = now.is_some();
        if icon_at(ui, prev, Icon::Previous, false, has, tr!("Previous"), "fs-wave-previous").clicked() {
            self.previous();
        }
        if icon_at(ui, next, Icon::Next, false, has, tr!("Next"), "fs-wave-next").clicked() {
            self.next();
        }
        hits.buttons.push(("previous", prev));
        hits.buttons.push(("next", next));
        let wave = Rect::from_min_max(pos2(prev.right() + 4.0, row.top()), pos2(next.left() - 4.0, row.bottom()));
        let play = Rect::from_center_size(wave.center(), egui::Vec2::splat(PLAY));
        hits.seek = Some(wave);
        hits.buttons.push(("play", play));
        let (dur, pos) = match now {
            Some((_, d, active)) => (d.max(0.0), if active { self.engine.position().unwrap_or(0.0).max(0.0) } else { 0.0 }),
            None => (0.0, 0.0),
        };
        // the finger first: the waveform follows it, the song goes there when it is let go
        let resp = ui.interact(wave, ui.scope_id().with("fs-wave"), Sense::click_and_drag());
        self.phone.no_swipe.push(wave);
        let w = wave.width().max(1.0);
        let mut shown = pos;
        if dur > 0.0 {
            if resp.drag_started() {
                let from = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()).map(|p| p.x).unwrap_or(wave.center().x);
                self.phone.wave.drag = Some((pos, from, 0.0));
            }
            if let Some((start, from, dx)) = self.phone.wave.drag.as_mut() {
                if let Some(at) = resp.interact_pointer_pos() {
                    *dx = at.x - *from;
                }
                shown = (*start - (*dx / w) as f64 * dur).clamp(0.0, dur);
                if resp.drag_stopped() || !resp.dragged() {
                    self.phone.wave.drag = None;
                    self.seek(shown);
                } else {
                    ui.ctx().request_repaint();
                }
            } else if resp.clicked() {
                // (not on the pills: a tap beside Play that missed it)
                let last = &self.phone.wave.hits;
                let pills: Vec<Rect> = [last.played, last.left].into_iter().flatten().collect();
                if let Some(at) = resp.interact_pointer_pos().filter(|p| !pills.iter().any(|r| r.expand(PILL_GAP).contains(*p))) {
                    shown = (pos + ((at.x - wave.center().x) / w) as f64 * dur).clamp(0.0, dur);
                    self.seek(shown);
                }
            }
        }
        // the bars: the whole song as wide as the waveform, the time shown under Play
        let shape = now.and_then(|(p, _, _)| self.wave_shape(ui.ctx(), p));
        let count = ((w + BAR_GAP) / (BAR_W + BAR_GAP)).floor().max(1.0) as usize;
        let frac = if dur > 0.0 { (shown / dur) as f32 } else { 0.0 };
        let painter = ui.painter().with_clip_rect(wave);
        let (dim, bright) = (pal.text.gamma_multiply(0.32), pal.text.gamma_multiply(0.88));
        let tallest = wave.height();
        let heights = match &shape {
            Some(s) if !s.is_empty() => {
                let memo = &mut self.phone.wave.heights;
                if !memo.as_ref().is_some_and(|(m, c, _)| Arc::ptr_eq(m, s) && *c == count) {
                    *memo = Some((s.clone(), count, bar_heights(s, count)));
                }
                memo.as_ref().map(|(_, _, h)| h.clone()).unwrap_or_default()
            }
            _ => vec![],
        };
        let mut bars = vec![];
        for k in 0..count {
            let x = wave.center().x + ((k as f32 + 0.5) / count as f32 - frac) * w;
            if x < wave.left() - BAR_W || x > wave.right() + BAR_W {
                continue;
            }
            let v = heights.get(k).copied().unwrap_or(0.0);
            let h = (v * tallest).max(BAR_W);
            let r = Rect::from_center_size(pos2(x, cy), vec2(BAR_W, h));
            let played = (k as f32 + 0.5) / (count as f32) < frac;
            let edge = ((x - wave.left()).min(wave.right() - x) / EDGE_FADE).clamp(0.0, 1.0);
            let colour = if played { dim } else { bright };
            painter.rect_filled(r, CornerRadius::same((BAR_W / 2.0) as u8), colour.gamma_multiply(edge));
            bars.push((r, played));
        }
        // Play, and the time played and the time left beside it
        let (ink, on) = (pal.text, pal.bg);
        ui.painter().circle_filled(play.center(), PLAY / 2.0, ink);
        let glyph = if self.is_playing() { Icon::Pause } else { Icon::Play };
        crate::icons::paint(ui.painter(), Rect::from_center_size(play.center(), egui::Vec2::splat(PLAY * 0.46)), glyph, on);
        let tip = if self.is_playing() { tr!("Pause") } else { tr!("Play") };
        if ui.interact(play, ui.scope_id().with("fs-wave-play"), Sense::click()).on_hover_text(tip).clicked() {
            self.toggle_play();
        }
        let font = look::text(13.0);
        let pill = |ui: &Ui, text: String, right_edge: Option<f32>, left_edge: Option<f32>| -> Rect {
            let g = ui.painter().layout_no_wrap(text, font.clone(), on);
            let size = vec2(g.size().x + 2.0 * PILL_PAD, PILL_H);
            let r = match (right_edge, left_edge) {
                (Some(x), _) => Rect::from_min_size(pos2(x - size.x, cy - PILL_H / 2.0), size),
                (_, Some(x)) => Rect::from_min_size(pos2(x, cy - PILL_H / 2.0), size),
                _ => Rect::NOTHING,
            };
            ui.painter().rect_filled(r, CornerRadius::same((PILL_H / 2.0) as u8), ink);
            ui.painter().galley(pos2(r.center().x - g.size().x / 2.0, r.center().y - g.size().y / 2.0), g, on);
            r
        };
        let played_pill = pill(ui, fmt_time(shown), Some(play.left() - PILL_GAP), None);
        let left_pill = pill(ui, format!("-{}", fmt_time((dur - shown).max(0.0))), None, Some(play.right() + PILL_GAP));
        hits.transport = Some(row);
        self.phone.wave.hits = WaveHits { wave: Some(wave), played: Some(played_pill), left: Some(left_pill), bars, shown };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shape step for a level `db` below the song's loudest step.
    fn step(db: f64) -> u8 {
        ((1.0 + db / waveform::RANGE_DB) * 255.0).round() as u8
    }

    /// Android 1.3.1: a loud master that moves only a few dB over the song (verses 4 dB below
    /// the choruses, a quieter bridge) gets bars of clearly different heights, not all about nine
    /// tenths as in 1.3.0; a short loud moment does not lift its whole bar to the top.
    #[test]
    fn a_loud_master_gets_varied_bars_131() {
        let mut shape = vec![];
        for part in [-4.0, 0.0, -4.0, 0.0, -9.0, 0.0] {
            shape.extend(std::iter::repeat(step(part)).take(40));
        }
        let h = bar_heights(&shape, 60);
        assert_eq!(h.len(), 60);
        let (chorus, verse, bridge) = (h[15], h[5], h[45]);
        assert!((chorus - 1.0).abs() < 0.01, "the choruses at full height: {h:?}");
        assert!(verse < 0.65 && verse > 0.4, "the verses clearly lower: {verse}");
        assert!(bridge < verse, "the bridge lower still: {bridge} {verse}");
        // 1.3.0's bars stood at 0.89, 1.0, 0.75 for the same song
        assert!(chorus - verse > 0.3);
        // a quarter-second spike in a verse's bar
        let mut spiked = shape.clone();
        spiked[1] = step(0.0);
        let s = bar_heights(&spiked, 60);
        assert!(s[0] < 0.95, "one loud step does not make its bar full height: {}", s[0]);
    }

    /// A song as loud all through stays even, a dynamic one keeps its range, silence is nothing.
    #[test]
    fn even_dynamic_and_silent_songs_131() {
        let even: Vec<u8> = (0..240).map(|i| step(-((i % 3) as f64) * 0.3)).collect();
        assert!(bar_heights(&even, 60).iter().all(|&h| h > 0.85), "an even song stays even");
        let mut dynamic: Vec<u8> = (0..240).map(|i| step(-30.0 * (1.0 - i as f64 / 239.0))).collect();
        dynamic[..20].iter_mut().for_each(|v| *v = 0);
        let h = bar_heights(&dynamic, 60);
        assert!(h[..5].iter().all(|&v| v == 0.0), "silence: {:?}", &h[..5]);
        assert!(h[59] > 0.99 && h[30] > 0.2 && h[30] < 0.8, "a crescendo rises across the bars: {h:?}");
        assert!(h.windows(2).skip(5).all(|w| w[1] >= w[0]));
        assert_eq!(bar_heights(&[], 10), vec![0.0; 10]);
        assert_eq!(bar_heights(&[0; 240], 4), vec![0.0; 4]);
    }
}
