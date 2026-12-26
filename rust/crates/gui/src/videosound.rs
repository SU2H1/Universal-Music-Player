//! What is heard while a song's music video is shown (2.57, the user's ask of 2026-12-26): "the
//! actual song file plays while the music video is muted as default but you could play the music
//! video with sound but the song will be muted.  If the Music Video is shorter than the song, it
//! auto repeats."
//!
//! The song is the clock, heard or not: the video plays, pauses, moves and repeats with it.  Its
//! page is told about once a second what the song does (`webview::Follow`, `videofollow.js`);
//! a video file's picture is the one of the song's second (`videofile.rs`).
//!
//! While the video is heard (`VideoWindow::sound`) the song goes on in silence and leaves the sound
//! device to it (`Engine::set_silent()`: bit-perfect playback has the device for itself, so a video
//! had no sound, the user's report of 2026-12-25).  A page plays on the computer's default output;
//! a file's own sound is played by an engine of the player's (`Voice`), so on the songs' output.
//! A song that plays on another device (Play On) cannot be silent, so it is paused (`apart`).
//! When the song ends before the video that is heard, the next song waits for the video's end.

use std::time::{Duration, Instant};

use realhires::bitperfect::Song;
use realhires::tr;

use crate::audio::{Engine, Event};
use crate::player::{engine_gain, Player};
use crate::videowin::{Heard, VideoWindow, Where};
use crate::webview::{Follow, Said};

/// A page whose sound began while the song still had the device for itself plays into nothing;
/// Chromium asks for a device again once the page was silent for about 5 seconds.
const HUSH: Duration = Duration::from_secs(6);

/// The sound of a video file, while it is heard.
pub struct Voice {
    engine: Engine,
    /// when the sound was moved to the song's place last
    moved: Instant,
}

impl Voice {
    pub fn position(&self) -> Option<f64> {
        self.engine.position()
    }
}

impl VideoWindow {
    /// The button that changes what is heard.
    pub(crate) fn switch_text(&self) -> &'static str {
        if self.sound {
            tr!("Hear the Song")
        } else {
            tr!("Hear the Video")
        }
    }
}

impl Player {
    /// Hear the Video, Hear the Song.
    pub fn switch_video_sound(&mut self) {
        let on = self.video_win.as_ref().is_some_and(|w| !w.sound);
        self.hear_video(on);
    }

    /// The video is heard and the song is not (`on`), or the other way round.
    pub fn hear_video(&mut self, on: bool) {
        let Some(w) = self.video_win.as_mut().filter(|w| w.sound != on) else { return };
        w.sound = on;
        if !on && w.over.is_some() {
            return self.video_over(); // (the song has ended: the next one)
        }
        if on && self.state.muted {
            self.toggle_mute();
        }
        self.video_tick(&self.ctx.clone());
        self.update_next();
        self.ctx.request_repaint();
    }

    /// A song that plays on another device is paused while its video is heard: whether the video
    /// plays by itself then.
    pub(crate) fn video_apart(&self) -> Option<bool> {
        self.video_win.as_ref().filter(|w| w.apart).map(|w| w.going)
    }

    /// Play and Pause then; false when it is the song's turn.
    pub(crate) fn video_apart_toggled(&mut self) -> bool {
        let Some(w) = self.video_win.as_mut().filter(|w| w.apart) else { return false };
        w.going = !w.going;
        self.ctx.request_repaint();
        true
    }

    /// Whether the next song waits for the end of the video that is heard.
    pub(crate) fn video_holds(&self) -> bool {
        self.video_win.as_ref().is_some_and(|w| w.sound && !w.apart && !w.unseen())
    }

    /// The song has ended, and its video, which is heard, goes on to its own end.
    pub(crate) fn video_goes_on(&mut self) {
        let at = self.engine.position().unwrap_or(0.0);
        if let Some(w) = self.video_win.as_mut() {
            w.over = Some(at);
        }
        self.ctx.request_repaint();
    }

    /// That end: the next song.
    fn video_over(&mut self) {
        if self.video_win.as_mut().and_then(|w| w.over.take()).is_none() {
            return;
        }
        match self.queue.as_mut().and_then(|q| q.next(true)) {
            Some(p) => self.play_path(&p),
            None => {
                self.stop_at_end();
                self.close_video();
            }
        }
    }

    /// The song begins again or was moved: its video is no longer past the song's end.
    pub(crate) fn video_song_goes_on(&mut self) {
        if let Some(w) = self.video_win.as_mut() {
            w.over = None;
        }
    }

    /// Before the video goes: the song is heard again.
    pub(crate) fn give_song_its_sound(&mut self) {
        let Some(w) = self.video_win.as_mut() else { return };
        // (the video may have just been switched off: the song is still silent then)
        let silent = w.sound || w.apart || self.engine.is_silent();
        (w.sound, w.voice) = (false, None);
        if silent {
            self.share_sound();
            self.update_next();
        }
    }

    /// Who has the sound: the song's engine is silent while the video is heard, and a song on
    /// another device paused.  Returns whether the song just gave up a device that it had for
    /// itself.
    fn share_sound(&mut self) -> bool {
        let elsewhere = self.engine.remote().is_some();
        let playing = self.is_playing();
        let Some(w) = self.video_win.as_mut() else { return false };
        let heard = w.sound && !w.unseen();
        if heard && elsewhere && !w.apart {
            (w.apart, w.going) = (true, playing);
            self.engine.pause();
        } else if w.apart && !(heard && elsewhere) {
            w.apart = false;
            if w.going && elsewhere {
                self.engine.resume();
            }
        }
        self.engine.set_silent(heard && !elsewhere) && heard
    }

    /// What the song does, for the video.
    fn video_song(&self, w: &VideoWindow) -> Follow {
        let its = self.now.as_ref().is_some_and(|n| n.path == w.path);
        Follow {
            at: w.over.or(self.engine.position().filter(|_| its)).unwrap_or(0.0),
            playing: self.is_playing() && !w.unseen(),
            start: w.start(),
            follow: its && !w.apart,
            sound: w.sound && w.hush.is_none() && !w.unseen(),
            volume: engine_gain(&self.state, self.scanner.cfg.bit_perfect),
            over: w.over.is_some(),
        }
    }

    /// The video follows the song, and what the user did on its page is done: after each frame, and
    /// while the window is hidden.
    pub(crate) fn video_tick(&mut self, ctx: &egui::Context) {
        self.video_heard(ctx);
        let now = self.now.as_ref().map(|n| n.path.as_str());
        // (another song has the cover's place now; a search goes on)
        if self.video_win.as_ref().is_some_and(|w| now != Some(w.path.as_str()) && (w.sound || w.chosen())) {
            self.close_video();
        }
        let Some(w) = self.video_win.as_mut() else { return };
        let now = Instant::now();
        w.hush = w.hush.filter(|t| *t > now);
        if let Some(t) = w.hush {
            ctx.request_repaint_after(t - now);
        }
        // the one that is to be silent is told first, so that the other finds the device free
        let heard = w.sound && !w.unseen();
        if heard {
            self.share_sound();
        }
        self.tell_video(ctx);
        if !heard {
            self.share_sound();
        }
    }

    fn tell_video(&mut self, ctx: &egui::Context) {
        let Some(song) = self.video_win.as_ref().map(|w| self.video_song(w)) else { return };
        let Some(w) = self.video_win.as_mut() else { return };
        if w.told.is_none_or(|(before, when)| song.news(&before, when.elapsed())) {
            w.told = Some((song, Instant::now()));
            #[cfg(any(windows, target_os = "macos"))]
            if let Some(v) = &w.view {
                v.follow(&song);
            }
        }
        if song.playing {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        if w.file.is_some() {
            self.speak(ctx, song);
        }
    }

    /// A video file's own sound goes with the song while it is heard (`song.sound`).
    fn speak(&mut self, ctx: &egui::Context, song: Follow) {
        let cfg = &self.scanner.cfg;
        let Some(w) = self.video_win.as_mut() else { return };
        if !song.sound {
            w.voice = None;
            return;
        }
        let Some(length) = w.file.as_ref().and_then(|f| f.length()).filter(|l| *l > 0.0) else { return };
        let place = song.at % length;
        let voice = w.voice.get_or_insert_with(|| {
            let mut engine = Engine::new();
            engine.set_resampling(&cfg.resampler_quality, &cfg.resample_to);
            engine.set_output_format(&cfg.output_format);
            engine.set_dither(&cfg.dither);
            engine.set_bit_perfect(cfg.bit_perfect);
            engine.set_device(&cfg.output_device);
            let waker = ctx.clone();
            engine.set_waker(std::sync::Arc::new(move || waker.request_repaint()));
            engine.play(&w.url, place, Song::default());
            Voice { engine, moved: Instant::now() }
        });
        let e = &mut voice.engine;
        e.set_bit_perfect(cfg.bit_perfect);
        e.set_device(&cfg.output_device);
        e.set_gain(song.volume);
        e.poll();
        let mut ended = false;
        for event in e.take_events() {
            match event {
                Event::Ended { .. } => ended = true,
                Event::Failed { entry, .. } => {
                    realhires::applog::warning("playback", &format!("The sound of the video file {} could not be played.\n{entry}", w.url));
                    self.hear_video(false);
                    self.show_note(tr!("This video file has no sound.").to_string(), String::new());
                    return;
                }
                _ => {}
            }
        }
        if song.over {
            if ended {
                self.video_over();
            }
            return;
        }
        // (a moment before the video's end is near its beginning)
        let off = (e.position().unwrap_or(0.0) - place).rem_euclid(length);
        let off = off.min(length - off);
        if ended || (song.follow && off > 0.7 && voice.moved.elapsed() > Duration::from_secs(1)) {
            // (the sound may end a moment before the song is at the video's beginning again)
            e.play(&w.url, if ended && place > length / 2.0 { 0.0 } else { place }, Song::default());
            voice.moved = Instant::now();
        }
        if song.playing == e.is_paused() {
            if song.playing {
                e.resume();
            } else {
                e.pause();
            }
        }
    }

    /// What the page said, and the thread that asks for the default output.
    fn video_heard(&mut self, ctx: &egui::Context) {
        while let Some(w) = self.video_win.as_mut() {
            let Ok(heard) = w.heard.try_recv() else { return };
            ctx.request_repaint();
            let staged = self.addons.stage.is_some();
            let said = match heard {
                Heard::Said(said) => said,
                Heard::Output(name) => {
                    w.output = Some(name);
                    continue;
                }
            };
            match said {
                Said::Refused(why) if w.place != Where::Window && !w.refused => {
                    realhires::applog::info("browser", &format!("YouTube's player does not play {} here (its error {why}), so YouTube's own page is shown.", w.url));
                    w.refused = true;
                    w.show_again(self.engine.position().unwrap_or(0.0));
                }
                Said::Refused(_) => {}
                Said::Full(full) => {
                    if w.full != full {
                        w.full = full;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(full || self.full_screen.is_some()));
                    }
                }
                // (an add-on's stage keeps it silent)
                Said::Sound(true) if staged => w.told = None,
                // the page's own sound button
                Said::Sound(true) if !w.sound => {
                    w.sound = true;
                    if self.share_sound() {
                        // the page found no device: it begins again, and has its sound a little later
                        let at = self.engine.position().unwrap_or(0.0);
                        if let Some(w) = self.video_win.as_mut() {
                            w.hush = Some(Instant::now() + HUSH);
                            w.show_again(at);
                        }
                    }
                    if self.state.muted {
                        self.toggle_mute();
                    }
                    self.update_next();
                }
                Said::Sound(false) if w.sound && w.hush.is_none() => {
                    w.sound = false;
                    if w.over.is_some() {
                        self.video_over();
                    } else {
                        self.update_next();
                    }
                }
                Said::Sound(_) => {}
                // its Play and Pause, while it is heard (else the song goes on beside it)
                Said::Plays(plays) => {
                    if w.sound && self.is_playing() != plays {
                        self.toggle_play();
                    }
                }
                Said::Over => self.video_over(),
                Said::Shown => w.runs = true,
                // (the keyboard is the stage's)
                Said::Focus if staged => w.give_back_keyboard(),
                Said::Focus => {}
            }
        }
    }
}
