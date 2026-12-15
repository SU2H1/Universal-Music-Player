//! APK 1.2 (the user's ask of 2026-12-14 on the phone's full-screen player: "the name should be
//! scrolling like moving right to left"): a line too long for its room moves from right to left
//! instead of ending in "…". It rests at its start for a moment, slides left until its end has
//! passed, and its start comes in again behind a gap, over and over. Its links (the artists, the
//! album) still take taps where they are drawn.
//!
//! With the phone's animations off (the tests, `$REALHIRES_NO_ANIMATION`) the line is cut short
//! with "…" as before.

use std::sync::Arc;

use egui::{pos2, vec2, Color32, Galley, Id, Pos2, Rect, Sense, Ui};

use crate::pages::Link;

/// How fast the line moves, in points a second.
pub const SPEED: f32 = 30.0;
/// How long it rests at its start, in seconds.
pub const PAUSE_S: f64 = 2.5;
/// The gap between its end and its start coming in again, in points.
pub const GAP: f32 = 44.0;

/// How far left a line `total` points wide has moved `t` seconds after it was first shown.
pub fn offset(total: f32, t: f64) -> f32 {
    let run = (total + GAP) as f64 / SPEED as f64;
    let p = t.max(0.0) % (PAUSE_S + run);
    if p < PAUSE_S {
        0.0
    } else {
        ((p - PAUSE_S) * SPEED as f64) as f32
    }
}

/// The text pieces of a line, some of them links.
pub type Pieces = Vec<(Arc<Galley>, Option<Link>)>;

/// Draws `full` as one line from `at` (its left end, its middle height) in `room` points, in
/// `color`. When it is wider than `room` it moves (see the module) on a phone that animates;
/// otherwise `short()` gives the pieces cut to fit. Returns where it shows (for the hits), the
/// links' places and the link tapped.
pub fn line(ui: &Ui, full: Pieces, short: impl FnOnce() -> Pieces, at: Pos2, room: f32, color: Color32, id: Id) -> (Rect, Vec<(Rect, Link)>, Option<Link>) {
    let total: f32 = full.iter().map(|(g, _)| g.size().x).sum();
    let height = full.iter().map(|(g, _)| g.size().y).fold(0.0, f32::max);
    let moving = total > room + 0.5 && crate::phoneanim::on();
    let pieces = if total <= room + 0.5 || moving { full } else { short() };
    let shown_w: f32 = pieces.iter().map(|(g, _)| g.size().x).sum();
    let area = Rect::from_min_size(pos2(at.x, at.y - height / 2.0), vec2(if moving { room } else { shown_w }, height));
    let mut shift = 0.0;
    if moving {
        // the time it was first shown, kept while the line stays the same
        let text: String = pieces.iter().map(|(g, _)| g.text()).collect();
        let key = egui::util::hash(&text);
        let now = ui.input(|i| i.time);
        let started = match ui.data(|d| d.get_temp::<(u64, f64)>(id)) {
            Some((k, t)) if k == key => t,
            _ => {
                ui.data_mut(|d| d.insert_temp(id, (key, now)));
                now
            }
        };
        shift = offset(total, now - started);
        // (smooth enough at 30 frames a second, and half the battery of 60)
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
    let painter = ui.painter().with_clip_rect(area.expand2(vec2(0.0, 2.0)).intersect(ui.clip_rect()));
    let mut rects = vec![];
    let mut clicked = None;
    // the line, and behind its gap the line again while it moves
    let copies = if moving { 2 } else { 1 };
    for copy in 0..copies {
        let mut x = at.x - shift + copy as f32 * (total + GAP);
        for (i, (g, link)) in pieces.iter().enumerate() {
            let r = Rect::from_min_size(pos2(x, at.y - g.size().y / 2.0), g.size());
            x += g.size().x;
            let seen = r.intersect(area);
            if seen.width() <= 0.0 {
                continue;
            }
            painter.galley(r.min, g.clone(), color);
            let Some(link) = link else { continue };
            let resp = ui.interact(seen, id.with((copy, i)), Sense::click());
            if resp.hovered() {
                crate::pages::link_hover(ui, &painter, seen, color);
            }
            if resp.clicked() {
                clicked = Some(link.clone());
            }
            rects.push((seen, link.clone()));
        }
    }
    (area, rects, clicked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_rests_then_moves_left_and_comes_round_again() {
        assert_eq!(offset(300.0, 0.0), 0.0);
        assert_eq!(offset(300.0, PAUSE_S - 0.1), 0.0, "it rests at its start first");
        assert!((offset(300.0, PAUSE_S + 1.0) - SPEED).abs() < 0.01, "then moves {SPEED} points a second");
        let run = (300.0 + GAP) as f64 / SPEED as f64;
        assert!(offset(300.0, PAUSE_S + run - 0.01) > 300.0, "until its end and the gap have passed");
        assert_eq!(offset(300.0, PAUSE_S + run + 0.5), 0.0, "and rests again with its start back in place");
    }
}
