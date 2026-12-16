//! APK 1.1: a phone's animations (the user's report on 1.0 of 2026-12-14: "No animations").
//!
//! A page opened from another one slides in from the right while it fades in, Back slides the
//! page it returns to in from the left, and a tab fades in (`page_shift()`, used by
//! `Player::phone_ui()`). The full-screen player slides up from the foot when it opens and down
//! again when it is left (`player_slide()`, `player_over()`): while it opens it is drawn in an
//! area of its own over the page, moved down by what is left of the slide; while it leaves, its
//! colour and cover (`Ghost`, kept by the players each frame) slide away over the page. The
//! jacket's turn has its own animation (`jacket.rs`), now also over a phone's seamless cover.
//!
//! None of it runs with `$REALHIRES_NO_ANIMATION` set or in the tests, which never depend on
//! catching an animation.

use std::time::Instant;

use egui::{pos2, vec2, Color32, Order, Rect, Ui};

use crate::look::Palette;
use crate::player::Player;

/// How long a page's slide takes.
pub const PAGE_MS: f32 = 220.0;
/// How long the full-screen player takes to slide up or down.
pub const PLAYER_MS: f32 = 260.0;
/// How far a page slides in, as a share of the page's width.
pub const PAGE_SHIFT: f32 = 0.28;

/// True when the phone animates (not in the tests, not with `$REALHIRES_NO_ANIMATION`).
pub fn on() -> bool {
    !cfg!(test) && std::env::var_os(realhires::jacket::NO_ANIMATION_ENV).is_none_or(|v| v.is_empty())
}

/// An ease-out curve: fast at first, settling at the end (`t` from 0 to 1).
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// The full-screen player's colour and cover as last drawn, for its slide down when it is left.
#[derive(Clone, Copy)]
pub struct Ghost {
    pub top: Color32,
    pub bottom: Color32,
    pub cover: Option<egui::TextureId>,
    /// where the cover fades into the colour (`phoneplayer::seamless_rect()`)
    pub fade_end: f32,
}

#[derive(Default)]
pub struct Anim {
    /// the page, the depth of the Back list and whether More was open, as last drawn
    last: Option<(crate::player::Page, usize, bool)>,
    /// a page's slide: when it began and its direction (1 from the right, -1 from the left,
    /// 0 a fade only)
    page: Option<(Instant, f32)>,
    /// whether the full-screen player was open in the last frame
    player_was: bool,
    /// the player's slide: when it began and whether it opens
    player: Option<(Instant, bool)>,
    pub ghost: Option<Ghost>,
    /// APK 1.2: the side the next page comes in from, when a finger swiped to it (1 from the
    /// right, -1 from the left), instead of a tab's fade
    pub next_dir: Option<f32>,
    /// APK 1.2: a finger pulling the full-screen player down (`player_pull()`)
    pull: Pull,
    /// APK 1.2: how far down the player already was when a finger let it go (0 to 1), so its
    /// slide down goes on from there
    leave_from: Option<f32>,
    /// APK 1.2: a finger moving the full-screen player's picture sideways (`cover_slide()`)
    slide: Slide,
    /// Android 1.4.0: a finger swiping up on the picture for the lyrics (`lyrics_swipe()`)
    lift: Lift,
}

/// Android 1.4.0: a finger swiping up on the full-screen player's picture.
#[derive(Clone, Copy, Default, Debug)]
struct Lift {
    /// where the finger came down (while it is down)
    start: Option<egui::Pos2>,
    /// whether the finger goes up (decided once it has moved `phone::DRAG_DECIDE` points), or
    /// the drag was left to what is under it
    up: Option<bool>,
    /// the lyrics were opened by this finger
    done: bool,
}

/// How far up a finger goes on the picture before the lyrics open (points), while it is still
/// down.
pub const LIFT_OPENS: f32 = 36.0;

/// APK 1.2 (issue #96, the user's ask of 2026-12-14: "Are you going to add swiping song
/// animation?"): the full-screen player's picture following a finger sideways.
#[derive(Clone, Copy, Default, Debug)]
struct Slide {
    /// where the finger came down (while it is down)
    start: Option<egui::Pos2>,
    /// whether the finger moves the picture (decided once it has moved `phone::DRAG_DECIDE`
    /// points mostly sideways), or the drag was left to what is under it
    across: Option<bool>,
    /// how far the picture is moved (points; to the left below 0)
    dx: f32,
    /// let go: when, from where, and the song it goes to (1 the next, -1 the previous, 0 none:
    /// it springs back)
    settle: Option<(Instant, f32, i8)>,
}

/// How far a picture let go of goes on to the next song's, as a share of its width (less
/// with a flick).
pub const SLIDE_PAST: f32 = 0.35;

/// APK 1.2: a finger pulling the full-screen player down by its cover.
#[derive(Clone, Copy, Default, Debug)]
struct Pull {
    /// where the finger came down (while it is down)
    start: Option<egui::Pos2>,
    /// whether the finger pulls the player down (decided once it has moved
    /// `phone::DRAG_DECIDE` points), or the drag was left to what is under it
    down: Option<bool>,
    /// how far down the player is pulled, in points
    dy: f32,
    /// the player going back up after a pull that was not enough: when that began, from where
    settle: Option<(Instant, f32)>,
    /// Android 1.4.0: where the finger was last seen moving (egui's time, y) and how fast it went
    /// down (points a second), kept while it moves: Android lifts a finger and loses the pointer
    /// in one frame, and egui knows no speed when frames come slower than 20 a second
    last: Option<(f64, f32)>,
    speed: f32,
}

/// Android 1.4.0: how close above or below the seek bar (or the waveform) a finger takes the bar
/// instead of pulling the player down.
const SEEK_MARGIN: f32 = 10.0;

impl Player {
    /// The page's sideways shift (points) and its opacity in this frame, starting a slide when
    /// the page changed since the last frame.
    pub(crate) fn page_shift(&mut self, ctx: &egui::Context, width: f32) -> (f32, f32) {
        let now = (self.page.clone(), self.back.len(), self.phone.more);
        let anim = &mut self.phone.anim;
        let swiped = anim.next_dir.take();
        if let Some(last) = &anim.last {
            if *last != now && on() {
                let dir = if let Some(d) = swiped {
                    d
                } else if now.1 > last.1 {
                    1.0
                } else if now.1 < last.1 {
                    -1.0
                } else {
                    0.0
                };
                anim.page = Some((Instant::now(), dir));
            }
        }
        anim.last = Some(now);
        let Some((since, dir)) = anim.page else { return (0.0, 1.0) };
        let t = since.elapsed().as_secs_f32() * 1000.0 / PAGE_MS;
        if t >= 1.0 {
            anim.page = None;
            return (0.0, 1.0);
        }
        ctx.request_repaint();
        let e = ease_out(t);
        (dir * (1.0 - e) * width * PAGE_SHIFT, 0.25 + 0.75 * e)
    }

    /// How much of the full-screen player is still hidden below the foot (0 to 1) while it
    /// slides up or down, starting a slide when it opened or was left since the last frame;
    /// None when it does not move.
    pub(crate) fn player_slide(&mut self, ctx: &egui::Context) -> Option<f32> {
        let open = self.full_screen.is_some();
        let anim = &mut self.phone.anim;
        if open != anim.player_was {
            anim.player_was = open;
            // (leaving needs the colour and the cover it was drawn with)
            anim.player = (on() && (open || anim.ghost.is_some())).then(|| (Instant::now(), open));
            // (a player a finger pulled down goes on down from where it was let go)
            if let (Some(from), Some((since, false))) = (anim.leave_from.take(), anim.player.as_mut()) {
                let t = 1.0 - (1.0 - from.clamp(0.0, 1.0)).cbrt();
                *since -= std::time::Duration::from_secs_f32(t * PLAYER_MS / 1000.0);
            }
            anim.leave_from = None;
        }
        let (since, opens) = anim.player?;
        if opens != open {
            anim.player = None;
            return None;
        }
        let t = since.elapsed().as_secs_f32() * 1000.0 / PLAYER_MS;
        if t >= 1.0 {
            anim.player = None;
            return None;
        }
        ctx.request_repaint();
        let e = ease_out(t);
        Some(if opens { 1.0 - e } else { e })
    }

    /// How far down (points) a finger pulls the full-screen player in this frame (the user's
    /// report of 2026-12-14: swiping "feels sluggish/laggy aka not responsive"): a drag down
    /// that starts on the player moves it along with the finger, over the page. Let go a fifth
    /// of the screen down, or thrown down (`phone::FLICK` / 2), and the player is left (the
    /// user's ask of 2026-12-13, "swipe down is close"), sliding on down from there; otherwise
    /// it goes back up. Android 1.4.0 (the user's report of 2026-12-16, "When I try to pull down
    /// when full screen, its not as responsive"): the finger may start anywhere on the player
    /// but the seek bar (it took only the square of the cover, which 1.3.1 made smaller), a
    /// drag counts as a pull whenever it goes more down than sideways (no longer only straight
    /// down: a thumb pulls on a slant), and the finger's speed is measured here, so a quick
    /// short pull leaves the player also when egui knows no speed in the frame the finger lifts.
    /// Not on the back of the jacket (its songs scroll), over the lyrics or Up Next, a menu or
    /// Playback info, held sideways, or in the Mainstream layout's own player.
    pub(crate) fn player_pull(&mut self, ctx: &egui::Context) -> f32 {
        use crate::phone::{DRAG_DECIDE, FLICK, SWIPE};
        let screen = ctx.viewport_rect();
        let (origin, at, down, vel, time) =
            ctx.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.pointer.primary_down(), i.pointer.velocity(), i.time));
        // the player showing its picture (not the lyrics or Up Next), and where its seek bar is
        let shown = self.full_screen.as_ref().filter(|f| !f.lyrics && !f.up_next && f.hits.cover.is_some()).map(|f| f.hits.seek);
        let upright = screen.width() <= screen.height() * 1.15;
        let mut pl = self.phone.anim.pull;
        if down {
            if let (Some(o), Some(p)) = (origin, at) {
                if pl.start.is_none() {
                    let ours = upright
                        && !self.np_songs
                        && !self.main_phone()
                        && self.info.is_none()
                        && !egui::Popup::is_any_open(ctx)
                        && shown.is_some_and(|seek| !seek.is_some_and(|s| s.expand2(vec2(0.0, SEEK_MARGIN)).contains(o)))
                        && ctx.layer_id_at(o).is_none_or(|l| l == egui::LayerId::background());
                    pl.start = Some(o);
                    pl.down = (!ours).then_some(false);
                    pl.settle = None;
                    pl.last = None;
                    pl.speed = 0.0;
                }
                let moved = p - o;
                if pl.down.is_none() && moved.length() > DRAG_DECIDE {
                    // (more down than sideways: what the picture's own slide leaves, as it takes
                    // a finger going 1.5 times as far sideways as up or down, `cover_slide()`)
                    let pulls = moved.y > 0.0 && moved.y * 1.5 >= moved.x.abs();
                    pl.down = Some(pulls);
                    // (a button or a moving name under the finger lets go of it)
                    if pulls {
                        ctx.set_dragged_id(egui::Id::NULL.with("phone-player-pull"));
                    }
                }
                if pl.down == Some(true) {
                    pl.dy = (moved.y - DRAG_DECIDE).max(0.0);
                    match pl.last {
                        Some((t0, y0)) if p.y != y0 && time > t0 => {
                            let v = (p.y - y0) / (time - t0) as f32;
                            pl.speed = if pl.speed == 0.0 { v } else { 0.5 * (v + pl.speed) };
                            pl.last = Some((time, p.y));
                        }
                        // (held still: no speed)
                        Some((t0, _)) if time - t0 > 0.1 => pl.speed = 0.0,
                        Some(_) => {}
                        None => pl.last = Some((time, p.y)),
                    }
                    ctx.request_repaint();
                }
            }
        } else if pl.start.take().is_some() && pl.down.take() == Some(true) {
            let held = pl.last.is_some_and(|(t, _)| time - t > 0.15);
            let speed = if held { 0.0 } else { vel.y.max(pl.speed) };
            pl.last = None;
            pl.speed = 0.0;
            let far = pl.dy >= (screen.height() * 0.2).max(2.0 * SWIPE);
            let thrown = speed > FLICK * 0.5 && pl.dy > SWIPE * 0.5;
            if far || thrown {
                let from = pl.dy / screen.height().max(1.0);
                pl.dy = 0.0;
                self.phone.anim.pull = pl;
                self.leave_full_screen();
                self.phone.anim.leave_from = Some(from);
                return 0.0;
            }
            if on() && pl.dy > 0.0 {
                pl.settle = Some((Instant::now(), pl.dy));
            }
            pl.dy = 0.0;
        }
        let mut dy = pl.dy;
        if let Some((since, from)) = pl.settle {
            let t = since.elapsed().as_secs_f32() * 1000.0 / crate::phone::SETTLE_MS;
            if t >= 1.0 {
                pl.settle = None;
            } else {
                ctx.request_repaint();
                dy = from * (1.0 - ease_out(t));
            }
        }
        self.phone.anim.pull = pl;
        dy
    }

    /// APK 1.2: the full-screen player's picture (`cover`, where it takes the finger) moved
    /// sideways by a finger: how far it is moved now (points; `width` is the way to the
    /// neighbour's place) and the song to go to in this frame (1 the next, -1 the previous).
    /// Let go `SLIDE_PAST` of the way across, or thrown, it slides out while the neighbour's
    /// picture slides in, and the song changes when it is in place; otherwise it springs back.
    /// `prev` is false at the start of the list: the picture then only gives a little, and let
    /// go far enough it starts the song again, as Previous does. Without animations the song
    /// changes when the finger is lifted. Not over a menu or a window, nor while `enabled` is
    /// false (the lyrics, Up Next, a turning jacket).
    pub(crate) fn cover_slide(&mut self, ctx: &egui::Context, cover: Rect, width: f32, enabled: bool, prev: bool) -> (f32, Option<i8>) {
        use crate::phone::{DRAG_DECIDE, FLICK, SETTLE_MS, SWIPE};
        let (origin, at, down, vel) = ctx.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.pointer.primary_down(), i.pointer.velocity()));
        let mut sl = self.phone.anim.slide;
        let mut change = None;
        let room = |dx: f32| if dx > 0.0 { prev } else { true };
        if down {
            if let (Some(o), Some(p)) = (origin, at) {
                if sl.start.is_none() {
                    // (a picture still sliding out: its song comes now)
                    if let Some((_, _, way)) = sl.settle.take() {
                        if way != 0 {
                            change = Some(way);
                        }
                    }
                    let ours = enabled
                        && self.info.is_none()
                        && !egui::Popup::is_any_open(ctx)
                        && cover.contains(o)
                        && ctx.layer_id_at(o).is_none_or(|l| l == egui::LayerId::background());
                    sl.start = Some(o);
                    sl.across = (!ours).then_some(false);
                    sl.settle = None;
                }
                let moved = p - o;
                if sl.across.is_none() && moved.length() > DRAG_DECIDE {
                    let across = moved.x.abs() > 1.5 * moved.y.abs();
                    sl.across = Some(across);
                    // (the back's list of songs lets go of the finger)
                    if across {
                        ctx.set_dragged_id(egui::Id::NULL.with("phone-cover-slide"));
                    }
                }
                if sl.across == Some(true) {
                    let x = moved.x - DRAG_DECIDE * moved.x.signum();
                    sl.dx = if room(x) { x } else { x * 0.25 };
                    ctx.request_repaint();
                }
            }
        } else if sl.start.take().is_some() && sl.across.take() == Some(true) {
            let thrown = vel.x.abs() > FLICK * 0.5 && vel.x.signum() == sl.dx.signum() && sl.dx.abs() > SWIPE * 0.5;
            let far = sl.dx.abs() >= (width * SLIDE_PAST).max(SWIPE);
            let way: i8 = if sl.dx < 0.0 { 1 } else { -1 };
            if (far || thrown) && room(sl.dx) {
                if on() {
                    sl.settle = Some((Instant::now(), sl.dx, way));
                } else {
                    change = Some(way);
                    sl.dx = 0.0;
                }
            } else {
                // (at the start of the list, as far as Previous goes: the song starts again)
                if (far || thrown) && way == -1 {
                    change = Some(-1);
                }
                if on() && sl.dx != 0.0 {
                    sl.settle = Some((Instant::now(), sl.dx, 0));
                }
                sl.dx = 0.0;
            }
        }
        let mut dx = sl.dx;
        if let Some((since, from, way)) = sl.settle {
            let t = since.elapsed().as_secs_f32() * 1000.0 / SETTLE_MS;
            // out to the neighbour's place, or back into place
            let to = -(way as f32) * width;
            if t >= 1.0 {
                sl.settle = None;
                sl.dx = 0.0;
                dx = 0.0;
                if way != 0 {
                    change = Some(way);
                }
            } else {
                ctx.request_repaint();
                dx = from + (to - from) * ease_out(t);
                sl.dx = 0.0;
            }
        }
        self.phone.anim.slide = sl;
        (dx, change)
    }

    /// Whether a finger swiping up on the full-screen player's picture (`stage`: the space the
    /// picture has, above the song's name) opens the lyrics in this frame (Android 1.4.0, the
    /// user's report of 2026-12-16 that the swipe up for the lyrics was as unresponsive as the
    /// pull down): as soon as the finger has gone `LIFT_OPENS` points up, more up than sideways,
    /// without waiting for it to lift. Before, only a finger that started on the square of the
    /// cover and was lifted after 60 points nearly straight up opened them. Not while `enabled`
    /// is false (the back of the jacket, a song without lyrics), over a menu or Playback info,
    /// or when the picture's own slide took the finger sideways.
    pub(crate) fn lyrics_swipe(&mut self, ctx: &egui::Context, stage: Rect, enabled: bool) -> bool {
        use crate::phone::DRAG_DECIDE;
        let (origin, at, down) = ctx.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.pointer.primary_down()));
        let mut lf = self.phone.anim.lift;
        let mut open = false;
        if down {
            if let (Some(o), Some(p)) = (origin, at) {
                if lf.start.is_none() {
                    let ours = enabled
                        && self.info.is_none()
                        && !egui::Popup::is_any_open(ctx)
                        && stage.contains(o)
                        && ctx.layer_id_at(o).is_none_or(|l| l == egui::LayerId::background());
                    lf.start = Some(o);
                    lf.up = (!ours).then_some(false);
                    lf.done = false;
                }
                let moved = p - o;
                if lf.up.is_none() && moved.length() > DRAG_DECIDE {
                    // (what the picture's slide leaves: it takes a finger going 1.5 times as far
                    // sideways as up or down, `cover_slide()`)
                    lf.up = Some(moved.y < 0.0 && -moved.y * 1.5 >= moved.x.abs() && self.phone.anim.slide.across != Some(true));
                }
                if lf.up == Some(true) && !lf.done && -moved.y >= LIFT_OPENS {
                    lf.done = true;
                    open = true;
                }
            }
        } else {
            lf = Lift::default();
        }
        self.phone.anim.lift = lf;
        open
    }

    /// Tests: how far a finger pulls the full-screen player down now (points).
    #[cfg(test)]
    pub fn pulled(&self) -> f32 {
        self.phone.anim.pull.dy
    }

    /// The full-screen player over the page while it slides: itself while it opens (it takes
    /// no taps until it is up), its colour and cover while it leaves.
    pub(crate) fn player_over(&mut self, ctx: &egui::Context, pal: &Palette, hidden: f32) {
        let screen = ctx.viewport_rect();
        let safe = ctx.content_rect();
        let dy = hidden * screen.height();
        let opening = self.full_screen.is_some();
        let ghost = self.phone.anim.ghost;
        let shown = egui::Area::new(egui::Id::new("phone-player-slide"))
            .order(Order::Middle)
            .fixed_pos(screen.min)
            .constrain(false)
            .interactable(false)
            .show(ctx, |ui| {
                let p = crate::phone::painter_in(ui, screen);
                if opening {
                    p.rect_filled(screen, 0.0, self.full_screen_background(pal));
                    ui.scope_builder(egui::UiBuilder::new().max_rect(safe).id_salt("phone-player-slide-body"), |ui| {
                        ui.set_clip_rect(screen);
                        self.full_screen_ui(ui, pal);
                    });
                } else if let Some(g) = ghost {
                    paint_ghost(ui, &p, screen, &g);
                }
            });
        ctx.set_transform_layer(shown.response.layer_id, egui::emath::TSTransform::from_translation(vec2(0.0, dy)));
    }
}

/// The leaving player's colour and cover over the whole screen.
fn paint_ghost(ui: &Ui, p: &egui::Painter, screen: Rect, g: &Ghost) {
    crate::phoneplayer::gradient(p, screen, &[(0.0, g.top), (1.0, g.bottom)]);
    if let Some(tex) = g.cover {
        let rect = crate::phoneplayer::seamless_rect(screen, g.fade_end);
        let shape = egui::epaint::RectShape::filled(rect, egui::CornerRadius::ZERO, Color32::WHITE)
            .with_texture(tex, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
        p.add(shape);
        crate::phoneplayer::cover_fade(p, rect, g.top);
    }
    let _ = ui;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_starts_fast_and_settles() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert_eq!(ease_out(2.0), 1.0);
        assert!(ease_out(0.25) > 0.5, "most of the way after a quarter of the time");
        assert!(ease_out(0.5) < ease_out(0.6));
        // the tests themselves never animate
        assert!(!on());
    }
}
