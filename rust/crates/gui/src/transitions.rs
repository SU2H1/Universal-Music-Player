//! 2.41: going over from one song to another while both are heard (the engine's side is
//! `audio/transition.rs`).
//!
//! * A transition at a chosen second (`Player::set_transition()`), which an add-on asks for with
//!   its request `transition` (the DJ transition add-on, `crates/addon-dj`).  When the other song
//!   is heard (`Event::Started` with its token, `Player::went_over()`) it becomes the queue's
//!   current song, and the queue goes on after it.  The add-on is told how it goes
//!   (`Addons::tell_transition()`): set, started, cancelled, refused or failed.
//! * The setting Crossfade (`crossfade_s`, `Player::blend()`): the end of every song goes over
//!   into the next one.  Not with bit-perfect playback (a mix is not the file's samples), not
//!   between songs that follow each other on their album, not for audiobooks, and never for more
//!   than half of either song.

use realhires::addons as a;
use realhires::i18n::tr_text;
use realhires::json::Value;
use realhires::musiclib::Track;

use crate::player::{song_of, NowPlaying, Player};

/// The transition set.
#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    /// the tokens of the song it leaves and of the one it goes to
    pub leaving: u64,
    pub token: u64,
    pub path: String,
    /// the add-on that asked for it
    pub addon: String,
}

/// Whether `b` follows `a` on their album.
fn follows_on_album(a: &Track, b: &Track) -> bool {
    let artist = |t: &Track| if t.album_artist.is_empty() { t.artist.clone() } else { t.album_artist.clone() };
    let next = (b.disc.max(1) == a.disc.max(1) && b.track == a.track + 1) || (b.disc.max(1) == a.disc.max(1) + 1 && b.track == 1);
    !a.album.is_empty() && a.album == b.album && a.track > 0 && next && artist(a) == artist(b)
}

impl Player {
    /// The setting Crossfade between the song playing and `next`, the one that follows: over how
    /// many seconds, and how long the song playing is (None: `next` follows gaplessly).
    pub(crate) fn blend(&self, next: &str) -> Option<(f64, f64)> {
        let cfg = &self.scanner.cfg;
        if cfg.crossfade_s <= 0.0 || cfg.bit_perfect {
            return None;
        }
        let (now, next) = (self.lib.track(&self.now.as_ref()?.path)?, self.lib.track(next)?);
        if follows_on_album(now, next) || self.is_audiobook(now) || self.is_audiobook(next) {
            return None;
        }
        let fade = cfg.crossfade_s.min(now.duration / 2.0).min(next.duration / 2.0);
        (fade > 0.0).then_some((fade, now.duration))
    }

    /// Go over from the song playing, at its second `at`, to `path` from its second `from`, over
    /// `fade` seconds.  Err: why not (one of `addons::FIXED_MESSAGES`).
    pub fn set_transition(&mut self, path: &str, at: f64, from: f64, fade: f64, addon: &str) -> Result<(), &'static str> {
        let Some(now) = self.now.clone().filter(|n| n.active) else { return Err(a::NOTHING_PLAYING) };
        if self.engine.remote().is_some() {
            return Err(a::NOT_ON_NETWORK_PLAYER);
        }
        let Some(next) = self.lib.track(path).cloned() else { return Err(a::NOT_IN_LIBRARY) };
        if at <= self.engine.position().unwrap_or(0.0) {
            return Err(a::SECOND_PASSED);
        }
        // the blend ends at the latest with either song
        let mut fade = fade.max(0.0);
        let mut at = at;
        if let Some(length) = self.lib.track(&now.path).map(|t| t.duration).filter(|d| *d > 0.0) {
            at = at.min(length);
            fade = fade.min(length - at);
        }
        let mut from = from.max(0.0);
        if next.duration > 0.0 {
            from = from.min((next.duration - 1.0).max(0.0));
            fade = fade.min(next.duration - from);
        }
        let Some(token) = self.engine.set_transition(path, song_of(Some(&next)), at, from, fade) else { return Err(a::NOTHING_PLAYING) };
        self.transition = Some(Planned { leaving: now.token, token, path: path.to_string(), addon: addon.to_string() });
        Ok(())
    }

    /// Drops the transition set, if any.
    pub fn cancel_transition(&mut self) {
        if let Some(t) = self.transition.take() {
            self.engine.cancel_transition();
            self.update_next();
            self.tell_transition(&t, "cancelled", "");
        }
    }

    /// Every frame: a transition of a song that plays no more is over (another song was chosen,
    /// or the playback stopped).
    pub(crate) fn transition_tick(&mut self) {
        let leaving = self.transition.as_ref().map(|t| t.leaving);
        if self.transition.as_ref().is_some_and(|t| self.addons.list.status(&t.addon) != a::Status::Running) {
            self.cancel_transition(); // the add-on was switched off
        } else if leaving.is_some() && leaving != self.now.as_ref().filter(|n| n.active).map(|n| n.token) {
            let t = self.transition.take().unwrap();
            self.tell_transition(&t, "cancelled", "");
        }
    }

    /// The song with `token` is heard: when it is the transition's, it is the song playing now,
    /// and the queue goes on after it.
    pub(crate) fn went_over(&mut self, token: u64) -> bool {
        let Some(t) = self.transition.take_if(|t| t.token == token) else { return false };
        if let Some(q) = self.queue.as_mut() {
            q.cross_to(&t.path);
            q.played(&t.path);
        }
        self.now = Some(NowPlaying { token, path: t.path.clone(), active: true });
        self.fail_streak = 0;
        self.state.last_path = t.path.clone();
        self.state_dirty = true;
        self.update_next();
        self.tell_transition(&t, "started", "");
        true
    }

    /// The other song could not be played, so the song playing goes on.
    pub(crate) fn transition_failed(&mut self, token: u64, message: String, entry: String) {
        if let Some(t) = self.transition.take_if(|t| t.token == token) {
            self.tell_transition(&t, "failed", &tr_text(&message));
            self.show_note(message, entry);
        }
    }

    fn tell_transition(&self, t: &Planned, state: &str, error: &str) {
        let song = self.lib.track(&t.path).map(a::song_json).unwrap_or_else(|| a::path_json(&t.path));
        self.addons.list.tell_transition(&t.addon, state, song, error);
    }

    /// An add-on's request `transition`: `path`, `at`, `from`, `fade`, and `leaving`, the song it
    /// means to leave (refused when another one plays by now).
    pub(crate) fn addon_transition(&mut self, addon: &str, data: &Value) {
        let number = |key: &str| data.get(key).and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(0.0);
        let text = |key: &str| data.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        let (path, leaving) = (text("path"), text("leaving"));
        let song = self.lib.track(&path).map(a::song_json).unwrap_or_else(|| a::path_json(&path));
        let other = !leaving.is_empty() && self.now.as_ref().is_some_and(|n| n.active && n.path != leaving);
        let said = if other { Err(a::ANOTHER_SONG) } else { self.set_transition(&path, number("at"), number("from"), number("fade"), addon) };
        match said {
            Ok(()) => self.addons.list.tell_transition(addon, "set", song, ""),
            Err(why) => self.addons.list.tell_transition(addon, "refused", song, &tr_text(why)),
        };
    }
}
