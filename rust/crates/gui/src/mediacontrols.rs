//! 2.17: what is playing, told to the system's media controls, as the user asked on
//! 2026-12-10 ("current scrobble + what you're proposing": keep the app's own scrobbling and
//! let scrobblers that read the system's media controls, such as Pano Scrobbler, see the
//! player).
//!
//! `MediaControls::attach()` (main.rs, with eframe's window) registers the player with
//! Windows' System Media Transport Controls (the media overlay and the lock screen; the
//! window's HWND is needed), macOS's Now Playing (Control Center, the menu bar and the media
//! keys) or MPRIS on Linux (the desktop's media controls), through the `souvlaki` crate.
//! Every frame (and while the window is hidden) `Player::media_controls_tick()` works out
//! what the system should show (`Shown`: title, artist, album, length, cover, playing or
//! paused, position) and tells it only what changed: the song when it changes, the state
//! when it changes, and the position when it jumps (a seek) and every 5 s while playing,
//! never every frame.  The
//! buttons pressed there (play, pause, next, previous, seeking, the volume) arrive in the
//! system's thread, are only queued there, and are carried out in the tick with the player's
//! own functions.  Any failure leaves the app without the media controls; it is logged once
//! and never shown.  Tests never attach: they read `last` and press buttons with `press()`.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use realhires::musiclib::Track;

use crate::player::Player;

/// Playing, paused or stopped, as the system shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Stopped,
    Paused,
    Playing,
}

/// The song the system shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// seconds (0: not known)
    pub length: f64,
    /// the cover's PNG in the covers folder (None: none, or not made yet)
    pub cover: Option<PathBuf>,
}

/// What the system shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// None while nothing is loaded
    pub song: Option<Song>,
    pub state: State,
    /// seconds into the song
    pub position: f64,
    /// Android 1.3.0, the home-screen widget's Like and Dislike: 1 liked, -1 disliked, 0 neither
    pub opinion: i8,
}

/// What the system's controls asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Stop,
    /// seconds forward (or backward when negative)
    SeekBy(f64),
    /// to this many seconds into the song
    SetPosition(f64),
    SetVolume(f64),
    Raise,
    /// APK 1.1, Android Auto: an item chosen in the car (`androidauto.rs`)
    PlayItem(String),
    /// APK 1.1, Android Auto: a voice command's words
    Search(String),
    /// Android 1.3.0, the home-screen widget: Like or Dislike the song playing (again: take it back)
    Like,
    Dislike,
}

/// How far a seek button of the system moves.
const SEEK_STEP: f64 = 10.0;
/// A position this far from where it should be by now is a seek, which the system is told.
const JUMP: f64 = 1.5;
/// While playing, the position is told again this often (MPRIS answers the position it was
/// told last, and some readers do not move it on by themselves).
const REFRESH: Duration = Duration::from_secs(5);
/// How long after a song starts its cover is looked for (the playback bar makes it).
const COVER_WAIT: Duration = Duration::from_secs(15);
const COVER_EVERY: Duration = Duration::from_millis(500);

/// The connection to the system's media controls.
pub struct MediaControls {
    controls: Option<souvlaki::MediaControls>,
    tx: Sender<Asked>,
    rx: Receiver<Asked>,
    /// what the system was told last, and when (the position moves on from it while playing)
    pub last: Option<(Shown, Instant)>,
    /// how many times the system was told the song, and the state (tests)
    pub told: (usize, usize),
    /// the song whose cover is looked for, since when, and when it was looked for last
    cover_for: Option<(String, Instant, Instant)>,
    cover: Option<PathBuf>,
    /// why the controls are not there (logged once; never shown)
    pub error: String,
}

impl Default for MediaControls {
    fn default() -> MediaControls {
        let (tx, rx) = mpsc::channel();
        MediaControls { controls: None, tx, rx, last: None, told: (0, 0), cover_for: None, cover: None, error: String::new() }
    }
}

/// What a button of the system means for the player.
fn asked_of(e: souvlaki::MediaControlEvent) -> Option<Asked> {
    use souvlaki::{MediaControlEvent as E, SeekDirection};
    Some(match e {
        E::Play => Asked::Play,
        E::Pause => Asked::Pause,
        E::Toggle => Asked::Toggle,
        E::Next => Asked::Next,
        E::Previous => Asked::Previous,
        E::Stop => Asked::Stop,
        E::Seek(SeekDirection::Forward) => Asked::SeekBy(SEEK_STEP),
        E::Seek(SeekDirection::Backward) => Asked::SeekBy(-SEEK_STEP),
        E::SeekBy(SeekDirection::Forward, d) => Asked::SeekBy(d.as_secs_f64()),
        E::SeekBy(SeekDirection::Backward, d) => Asked::SeekBy(-d.as_secs_f64()),
        E::SetPosition(p) => Asked::SetPosition(p.0.as_secs_f64()),
        E::SetVolume(v) => Asked::SetVolume(v),
        E::Raise => Asked::Raise,
        _ => return None,
    })
}

/// A cover file as each system takes it: Windows the path after "file://", macOS and Linux
/// a file URL.
fn cover_url(path: &std::path::Path) -> String {
    let p = path.to_string_lossy();
    if cfg!(windows) {
        return format!("file://{p}");
    }
    let mut out = String::from("file://");
    for b in p.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

impl MediaControls {
    /// Registers the player with the system's media controls (on Windows with the window's
    /// handle).  Nothing happens when `REALHIRES_NO_MEDIA_CONTROLS` is set.
    pub fn attach(&mut self, window: &impl winit::raw_window_handle::HasWindowHandle, ctx: &egui::Context) {
        if std::env::var_os("REALHIRES_NO_MEDIA_CONTROLS").is_some_and(|v| !v.is_empty()) {
            return;
        }
        #[cfg(windows)]
        let hwnd = {
            use winit::raw_window_handle::RawWindowHandle;
            match window.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => Some(h.hwnd.get() as *mut std::ffi::c_void),
                _ => {
                    self.error = "no window handle".into();
                    realhires::applog::warning("Media controls", &self.error);
                    return;
                }
            }
        };
        #[cfg(not(windows))]
        let hwnd = {
            let _ = window;
            None
        };
        let config = souvlaki::PlatformConfig { display_name: realhires::APP_NAME, dbus_name: "universal_music_player", hwnd };
        let made = souvlaki::MediaControls::new(config).and_then(|mut c| {
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            c.attach(move |e| {
                if let Some(a) = asked_of(e) {
                    if tx.send(a).is_ok() {
                        ctx.request_repaint();
                    }
                }
            })
            .map(|_| c)
        });
        match made {
            Ok(c) => {
                self.controls = Some(c);
                self.last = None;
                // issue #13 item 9: on Android souvlaki does nothing; the phone's own controls
                // (`androidmedia`) take its place
                #[cfg(target_os = "android")]
                crate::androidmedia::listen(self.tx.clone(), ctx.clone());
                realhires::applog::info("Media controls", "The system's media controls show what plays.");
            }
            Err(e) => {
                self.error = e.to_string();
                realhires::applog::warning("Media controls", &format!("The system's media controls cannot be used: {}", self.error));
            }
        }
    }

    /// Whether the system's media controls are in use.
    #[allow(dead_code)]
    pub fn attached(&self) -> bool {
        self.controls.is_some()
    }

    /// As a button of the system's controls does (tests).
    #[allow(dead_code)]
    pub fn press(&self, a: Asked) {
        let _ = self.tx.send(a);
    }

    /// What was asked since the last call.
    fn take(&self) -> Vec<Asked> {
        self.rx.try_iter().collect()
    }

    /// Tells the system what is shown now, as far as it changed.
    fn show(&mut self, now: Shown) {
        let (song_changed, state_changed) = match &self.last {
            None => (true, true),
            Some((last, at)) => {
                let expected = if last.state == State::Playing { last.position + at.elapsed().as_secs_f64() } else { last.position };
                let jumped = (now.position - expected).abs() > JUMP;
                let due = now.state == State::Playing && at.elapsed() >= REFRESH;
                (last.song != now.song, last.state != now.state || last.opinion != now.opinion || jumped || due)
            }
        };
        if !song_changed && !state_changed {
            return;
        }
        if let Some(c) = self.controls.as_mut() {
            let mut failed = None;
            if song_changed {
                let song = now.song.clone().unwrap_or_default();
                let url = song.cover.as_deref().map(cover_url);
                // empty texts rather than None: Windows keeps a field it is not given
                let meta = souvlaki::MediaMetadata {
                    title: Some(&song.title),
                    album: Some(&song.album),
                    artist: Some(&song.artist),
                    cover_url: url.as_deref(),
                    duration: (song.length > 0.0).then(|| Duration::from_secs_f64(song.length)),
                };
                if let Err(e) = c.set_metadata(meta) {
                    failed = Some(e.to_string());
                }
            }
            let at = Some(souvlaki::MediaPosition(Duration::from_secs_f64(now.position.max(0.0))));
            let playback = match now.state {
                State::Stopped => souvlaki::MediaPlayback::Stopped,
                State::Paused => souvlaki::MediaPlayback::Paused { progress: at },
                State::Playing => souvlaki::MediaPlayback::Playing { progress: at },
            };
            if let Err(e) = c.set_playback(playback) {
                failed = Some(e.to_string());
            }
            if let Some(e) = failed {
                if self.error.is_empty() {
                    realhires::applog::warning("Media controls", &format!("The system's media controls refused an update: {e}"));
                }
                self.error = e;
            }
        }
        #[cfg(target_os = "android")]
        if self.controls.is_some() {
            crate::androidmedia::show(&now);
        }
        if song_changed {
            self.told.0 += 1;
        }
        self.told.1 += 1;
        self.last = Some((now, Instant::now()));
    }
}

impl Player {
    /// The cover file of the song at `path` (the playback bar's size), once the covers folder
    /// has it; looked for while the song is new, every `COVER_EVERY` for `COVER_WAIT`.
    fn media_cover(&mut self, path: &str) -> Option<PathBuf> {
        let now = Instant::now();
        let fresh = self.media.cover_for.as_ref().is_none_or(|(p, _, _)| p != path);
        if fresh {
            self.media.cover_for = Some((path.to_string(), now, now - COVER_EVERY));
            self.media.cover = None;
        }
        let (_, since, looked) = self.media.cover_for.clone().unwrap();
        if self.media.cover.is_none() && now.duration_since(since) <= COVER_WAIT && now.duration_since(looked) >= COVER_EVERY {
            if let Some((_, _, l)) = self.media.cover_for.as_mut() {
                *l = now;
            }
            let paths: Vec<String> = self.lib.album_of(path).map(|a| a.tracks.iter().map(|t| t.path.clone()).collect()).unwrap_or_else(|| vec![path.to_string()]);
            let paths: Vec<String> = paths.into_iter().take(4).collect();
            let file = realhires::covers::cache_file(&paths, self.covers.grid_px());
            // an empty file is the "no cover" mark
            if std::fs::metadata(&file).is_ok_and(|m| m.len() > 0) {
                self.media.cover = Some(file);
            }
        }
        self.media.cover.clone()
    }

    /// What the system's media controls should show now.
    pub(crate) fn media_shown(&mut self) -> Shown {
        let Some((path, active)) = self.now.as_ref().map(|n| (n.path.clone(), n.active)) else {
            return Shown::default();
        };
        let track = self.lib.track(&path).cloned().unwrap_or_else(|| Track { path: path.clone(), ..Default::default() });
        let cover = self.media_cover(&path);
        let song = Song {
            title: track.display_title(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            length: track.duration.max(0.0),
            cover,
        };
        let state = if !active {
            State::Stopped
        } else if self.engine.is_paused() {
            State::Paused
        } else {
            State::Playing
        };
        let position = if active { self.engine.position().unwrap_or(0.0) } else { 0.0 };
        let opinion = if self.state.is_liked(&path) {
            1
        } else if self.state.is_disliked(&path) {
            -1
        } else {
            0
        };
        Shown { song: Some(song), state, position, opinion }
    }

    /// Each frame (and while the window is hidden): the buttons pressed in the system's
    /// controls, then what it shows.
    pub(crate) fn media_controls_tick(&mut self) {
        for a in self.media.take() {
            let has = self.now.is_some();
            match a {
                Asked::Play if !self.is_playing() => self.toggle_play(),
                Asked::Pause | Asked::Stop if self.is_playing() => self.toggle_play(),
                Asked::Toggle => self.toggle_play(),
                Asked::Next if has => self.next(),
                Asked::Previous if has => self.previous(),
                Asked::SeekBy(d) if has => {
                    let at = self.engine.position().unwrap_or(0.0) + d;
                    let len = self.now.as_ref().and_then(|n| self.lib.track(&n.path)).map(|t| t.duration).unwrap_or(0.0);
                    let at = if len > 0.0 { at.min(len - 0.5) } else { at };
                    self.seek(at.max(0.0));
                }
                Asked::SetPosition(s) if has => self.seek(s.max(0.0)),
                Asked::SetVolume(v) => self.set_volume(v.clamp(0.0, 1.0)),
                Asked::Raise => {
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                Asked::PlayItem(id) => {
                    self.auto_play(&id);
                }
                Asked::Search(words) => {
                    self.auto_search(&words);
                }
                Asked::Like | Asked::Dislike if has => {
                    let path = self.now.as_ref().map(|n| n.path.clone()).unwrap_or_default();
                    if a == Asked::Like {
                        self.toggle_like(&path);
                    } else {
                        self.toggle_dislike(&path);
                    }
                }
                _ => {}
            }
        }
        // APK 1.1: the library for Android Auto follows the app's
        if cfg!(target_os = "android") {
            self.auto_tick();
        }
        let shown = self.media_shown();
        self.media.show(shown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_files_as_each_system_takes_them_217() {
        if cfg!(windows) {
            assert_eq!(cover_url(std::path::Path::new("C:\\Users\\me\\covers\\ab.png")), "file://C:\\Users\\me\\covers\\ab.png");
        } else {
            assert_eq!(cover_url(std::path::Path::new("/home/me/My Covers/ab.png")), "file:///home/me/My%20Covers/ab.png");
            assert_eq!(cover_url(std::path::Path::new("/Users/me/音楽/a.png")), "file:///Users/me/%E9%9F%B3%E6%A5%BD/a.png");
        }
    }

    #[test]
    fn the_system_is_told_only_what_changed_217() {
        let mut m = MediaControls::default();
        let song = Song { title: "One".into(), artist: "Desk Band".into(), album: "Desk Album".into(), length: 200.0, cover: None };
        let shown = |state, position| Shown { song: Some(song.clone()), state, position, opinion: 0 };
        m.show(Shown::default());
        assert_eq!(m.told, (1, 1), "nothing plays");
        m.show(shown(State::Playing, 0.0));
        assert_eq!(m.told, (2, 2), "the song and its state");
        m.show(shown(State::Playing, 0.2));
        assert_eq!(m.told, (2, 2), "the position moves on by itself while playing");
        m.show(shown(State::Playing, 80.0));
        assert_eq!(m.told, (2, 3), "a seek");
        m.show(shown(State::Paused, 80.0));
        assert_eq!(m.told, (2, 4), "paused");
        m.show(shown(State::Paused, 80.0));
        assert_eq!(m.told, (2, 4));
        let mut two = song.clone();
        two.title = "Two".into();
        m.show(Shown { song: Some(two), state: State::Playing, position: 0.0, opinion: 0 });
        assert_eq!(m.told, (3, 5), "the next song");
        assert!(asked_of(souvlaki::MediaControlEvent::Quit).is_none(), "the system cannot quit the app");
        assert_eq!(asked_of(souvlaki::MediaControlEvent::Seek(souvlaki::SeekDirection::Backward)), Some(Asked::SeekBy(-SEEK_STEP)));
    }
}
