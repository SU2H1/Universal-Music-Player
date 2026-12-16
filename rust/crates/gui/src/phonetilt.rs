//! Android 1.3.0 (the user's ask of 2026-12-15: "Is it possible for a feature where I tilt my
//! phone, the jacket also looks like moving, similar to animated?", then "Yes please" to a tilt
//! with a switch in Settings): the phone's full-screen player moves its cover a little as the
//! phone tilts, as if the picture lay under the glass.
//!
//! The phone's gravity sensor (`Tilt.java`, turned around with the screen) is listened to only
//! while the full-screen player shows with Settings → Appearance → "Move the cover when the phone
//! tilts" on (the default) and the animations on: the player asks for it each frame it is drawn
//! (`Tilts::want()`), and at the frame's end (`Player::tilt_tick()`) the sensor is started or
//! stopped when that changed. Android stops it too while the app is in the background.
//!
//! How far the picture moves follows the change of the phone's angle, not the angle itself: the
//! angle the phone is held at slowly becomes the resting one (`Strength::follow_s`), so the cover
//! sits in its place however the phone is held and moves while it turns, at most `Strength::max`
//! points each way. The picture is drawn that much larger on each side, so no edge shows when it
//! moves.
//!
//! Android 1.4.0 (the user's ask of 2026-12-16, "Make jacket with gyro dynamic or allow user to
//! choose how reactive it is"): both. Settings → Appearance → "How strongly the cover moves"
//! (`tilt_strength`, a phone's setting only) chooses Gentle (1.3.0's movement), Lively (the new
//! default: about twice as far for the same turn, and it stays moved longer) or Strong.

use egui::{vec2, Vec2};

/// How the picture follows the phone: one of `GENTLE`, `LIVELY` and `STRONG`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strength {
    /// how far the picture moves at most, each way, in points
    pub max: f32,
    /// points the picture moves for a change of one g in gravity along the screen (a quarter turn)
    gain: f32,
    /// the time over which the angle the phone is held at becomes the resting one, in seconds
    follow_s: f32,
    /// the time over which the sensor's jitter is smoothed, in seconds
    smooth_s: f32,
}

/// Android 1.3.0's movement: at most 14 points, reached at a turn of about 17°.
pub const GENTLE: Strength = Strength { max: 14.0, gain: 48.0, follow_s: 1.6, smooth_s: 0.09 };
/// The default since Android 1.4.0: at most 26 points, a 5° turn moves it about 9 points (Gentle
/// about 4), and it takes about twice as long to settle back.
pub const LIVELY: Strength = Strength { max: 26.0, gain: 100.0, follow_s: 3.0, smooth_s: 0.06 };
/// The most: at most 40 points, a 5° turn moves it about 15 points.
pub const STRONG: Strength = Strength { max: 40.0, gain: 170.0, follow_s: 4.5, smooth_s: 0.045 };

/// Today's 1.3.0 movement (`GENTLE.max`), kept for the code that names it.
pub const MAX: f32 = GENTLE.max;

/// The strength the setting chooses (`settings::TILT_CHOICES`; anything else is the default).
pub fn strength(cfg: &realhires::settings::Settings) -> Strength {
    match cfg.tilt_strength.as_str() {
        "Gentle" => GENTLE,
        "Strong" => STRONG,
        _ => LIVELY,
    }
}

/// The sensor's state and the picture's shift.
#[derive(Default)]
pub struct Tilts {
    /// the player wants the sensor this frame
    wanted: bool,
    /// the sensor was asked to listen
    pub listening: bool,
    /// the smoothed reading and the resting one (gravity along the screen's x and y, in g)
    smooth: Option<Vec2>,
    rest: Option<Vec2>,
    /// the time of the last reading
    last: f64,
    /// the shift the cover was drawn with last (tests)
    pub shown: Vec2,
    /// a reading given by a test in place of the sensor
    #[cfg(test)]
    pub test_reading: Option<Vec2>,
}

impl Tilts {
    /// The player shows with the setting on: the sensor is wanted this frame.
    pub fn want(&mut self) {
        self.wanted = true;
    }

    /// One reading `g` (gravity along the screen's x to the right and y up, in g) at `t` seconds:
    /// the picture's shift (egui's y grows downwards).
    pub fn step(&mut self, g: Vec2, t: f64, k: Strength) -> Vec2 {
        let dt = if self.last > 0.0 { (t - self.last).clamp(0.0, 0.25) as f32 } else { 0.0 };
        self.last = t;
        let smooth = match self.smooth {
            Some(s) => s + (g - s) * (1.0 - (-dt / k.smooth_s).exp()),
            None => g,
        };
        let rest = match self.rest {
            Some(r) => r + (smooth - r) * (1.0 - (-dt / k.follow_s).exp()),
            None => smooth,
        };
        self.smooth = Some(smooth);
        self.rest = Some(rest);
        // the picture slides downhill, as if it had weight: the right side tipped down turns
        // gravity's up direction towards the screen's left (x falls) and the picture goes right;
        // the top leaning back leaves less of gravity along the screen (y falls) and it goes up
        let d = (rest - smooth) * k.gain;
        vec2(d.x.clamp(-k.max, k.max), (-d.y).clamp(-k.max, k.max))
    }

    /// The sensor stopped: the next reading starts from rest.
    fn reset(&mut self) {
        self.smooth = None;
        self.rest = None;
        self.last = 0.0;
    }

    /// The reading now: the test's, else the phone's sensor (None until it has one).
    fn reading(&self) -> Option<Vec2> {
        #[cfg(test)]
        if self.test_reading.is_some() {
            return self.test_reading;
        }
        #[cfg(target_os = "android")]
        return crate::android::tilt_now();
        #[allow(unreachable_code)]
        None
    }

    /// The picture's shift this frame at strength `k` (zero without a reading); asks for the
    /// next frame while the sensor listens, so the picture keeps following.
    pub fn shift(&mut self, ctx: &egui::Context, k: Strength) -> Vec2 {
        let Some(g) = self.reading() else { return Vec2::ZERO };
        let t = ctx.input(|i| i.time);
        let s = self.step(g, t, k);
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
        s
    }

    /// The frame's end: the sensor starts or stops when what the player wanted changed.
    pub fn frame_end(&mut self) {
        let wanted = std::mem::take(&mut self.wanted);
        if wanted == self.listening {
            return;
        }
        self.listening = wanted;
        if !wanted {
            self.reset();
        }
        #[cfg(target_os = "android")]
        crate::android::tilt_listen(wanted);
    }
}

/// Whether the cover follows the phone's tilt: the setting, and the animations on (or a test's
/// reading given).
pub fn on(p: &crate::player::Player) -> bool {
    #[cfg(test)]
    if p.phone.tilt.test_reading.is_some() {
        return p.scanner.cfg.tilt_cover;
    }
    p.scanner.cfg.tilt_cover && crate::phoneanim::on()
}

impl crate::player::Player {
    /// Each frame's end: the motion sensor listens only while the full-screen player wants it.
    pub(crate) fn tilt_tick(&mut self) {
        self.phone.tilt.frame_end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_follows_a_turn_and_settles_back() {
        let mut t = Tilts::default();
        let upright = vec2(0.0, 1.0);
        assert_eq!(t.step(upright, 1.0, GENTLE), Vec2::ZERO, "held still: in its place");
        for k in 1..30 {
            assert_eq!(t.step(upright, 1.0 + k as f64 / 30.0, GENTLE), Vec2::ZERO);
        }
        // the right side tips down (gravity's up turns towards the screen's left): the picture
        // slides right, within MAX
        let tipped = vec2(-0.25, 0.97);
        let mut s = Vec2::ZERO;
        for k in 0..6 {
            s = t.step(tipped, 2.0 + k as f64 / 30.0, GENTLE);
        }
        assert!(s.x > 4.0 && s.x <= MAX, "{s:?}");
        // the top leans back (less of gravity along y): the picture slides up
        let mut t2 = Tilts::default();
        t2.step(upright, 1.0, GENTLE);
        let mut s2 = Vec2::ZERO;
        for k in 0..6 {
            s2 = t2.step(vec2(0.0, 0.8), 1.0 + (k + 1) as f64 / 30.0, GENTLE);
        }
        assert!(s2.y < -3.0 && s2.x.abs() < 0.01, "{s2:?}");
        // a big turn stops at MAX
        let s3 = (0..10).map(|k| t2.step(vec2(1.0, -1.0), 2.0 + k as f64 / 30.0, GENTLE)).last().unwrap();
        assert!(s3.x.abs() <= MAX && s3.y.abs() <= MAX && (s3.x.abs() == MAX || s3.y.abs() == MAX), "{s3:?}");
        // held at the new angle, it goes back to its place
        let mut last = Vec2::ZERO;
        for k in 0..300 {
            last = t.step(tipped, 3.0 + k as f64 / 30.0, GENTLE);
        }
        assert!(last.length() < 0.5, "settled back: {last:?}");
    }

    /// Android 1.4.0: the same turn moves the picture further the stronger the setting, each
    /// within its own `max`, and the default is Lively.
    #[test]
    fn the_strengths_move_further_in_order_140() {
        let turn = |k: Strength| {
            let mut t = Tilts::default();
            t.step(vec2(0.0, 1.0), 1.0, k);
            // (a turn of about 5°, held for a fifth of a second)
            (1..=6).map(|i| t.step(vec2(-0.087, 0.996), 1.0 + i as f64 / 30.0, k)).last().unwrap().x
        };
        let (g, l, s) = (turn(GENTLE), turn(LIVELY), turn(STRONG));
        assert!(g > 2.0 && l > g * 1.7 && s > l * 1.4, "{g} {l} {s}");
        assert!(g <= GENTLE.max && l <= LIVELY.max && s <= STRONG.max);
        let mut cfg = realhires::settings::Settings::default();
        assert_eq!(strength(&cfg), LIVELY, "Lively by default");
        cfg.tilt_strength = "Gentle".into();
        assert_eq!(strength(&cfg), GENTLE);
        cfg.tilt_strength = "Strong".into();
        assert_eq!(strength(&cfg), STRONG);
        assert_eq!(realhires::settings::TILT_CHOICES, ["Gentle", "Lively", "Strong"]);
    }

    #[test]
    fn the_sensor_listens_only_while_wanted() {
        let mut t = Tilts::default();
        t.frame_end();
        assert!(!t.listening);
        t.want();
        t.frame_end();
        assert!(t.listening, "wanted: listening");
        t.step(vec2(0.0, 1.0), 1.0, GENTLE);
        t.want();
        t.frame_end();
        assert!(t.listening && t.smooth.is_some());
        t.frame_end();
        assert!(!t.listening && t.smooth.is_none(), "not wanted in a frame: stopped, and starts from rest again");
    }
}
