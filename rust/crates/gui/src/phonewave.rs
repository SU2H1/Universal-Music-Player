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
        let mut bars = vec![];
        for k in 0..count {
            let x = wave.center().x + ((k as f32 + 0.5) / count as f32 - frac) * w;
            if x < wave.left() - BAR_W || x > wave.right() + BAR_W {
                continue;
            }
            let v = match &shape {
                Some(s) if !s.is_empty() => {
                    let (a, b) = (k * s.len() / count, ((k + 1) * s.len() / count).max(k * s.len() / count + 1).min(s.len()));
                    s[a..b].iter().copied().max().unwrap_or(0) as f32 / 255.0
                }
                _ => 0.0,
            };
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
