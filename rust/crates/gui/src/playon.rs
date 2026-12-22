//! Play On (2.13, issue #13 item 10, second batch): the songs play on a network audio player
//! (core `netplay`: a network speaker, an AV receiver, a TV or any DLNA player) instead of
//! this computer.
//!
//! `Remote` is the engine's other output (`audio::Engine::set_remote()`): a thread that gives
//! the player each song as an address on this computer's own small media server
//! (`netshare::Server::media_only()`, which serves only the songs sent, by a code), plays,
//! pauses, seeks and sets its volume, and asks it every `POLL` what it is doing, so the LCD
//! shows its position and the engine's events (`Started`, `Ended`, `Failed`, `OutputError`)
//! come as from the sound device: the queue goes on when a song ends there.  A song of a
//! format the player does not take is turned into FLAC (or WAV, or MP3) with FFmpeg first.
//! The equalizer, the DSP chain, ReplayGain and the add-ons' sound are this computer's, so
//! they are not heard on a network player.
//!
//! The Play On button of the playback bar (and of the full-screen player) lists This Computer
//! and the players found on the network (`Player::play_on_button()`); the choice lasts while
//! the app runs.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use realhires::musiclib::Track;
use realhires::netplay::{self, NetPlayer};
use realhires::{applog, netshare, playerror, tr, upnp};

use crate::audio::Event;
use crate::icons::{self, Icon};
use crate::player::{NowPlaying, Player};
use crate::look::Palette;

/// How often the player is asked what it does.
pub const POLL: Duration = Duration::from_millis(700);
/// A player that did not answer this many times in a row is given up (the app plays here).
pub const MAX_MISSES: u32 = 6;
/// How long a player may take to start a song before it counts as not taken.
pub const START_WAIT: Duration = Duration::from_secs(20);
/// How long a search for players waits for answers.
pub const SEARCH_WAIT: Duration = Duration::from_secs(3);

enum Cmd {
    Load { token: u64, path: String, track: Option<Track>, start: f64, paused: bool },
    Pause,
    Resume,
    Seek(f64),
    Stop,
    Volume(u32),
}

/// What the player is doing, as the engine reads it.
#[derive(Default)]
struct State {
    token: u64,
    path: String,
    /// seconds into the song when `since` was taken (or when it was paused)
    position: f64,
    since: Option<Instant>,
    paused: bool,
    events: Vec<Event>,
    /// why the player was given up ("" while it answers)
    gone: String,
}

/// The engine's network player: see the module.
pub struct Remote {
    pub player: NetPlayer,
    tx: Sender<Cmd>,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
}

impl Remote {
    /// Starts sending songs to `player` (its media server opens on a free port).  `covers`:
    /// the folder of the covers' cache (None: the app's).
    pub fn start(player: NetPlayer, covers: Option<PathBuf>) -> Result<Remote, String> {
        let media = netshare::Server::media_only(covers)?;
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(State::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (p, s, st) = (player.clone(), state.clone(), stop.clone());
        std::thread::Builder::new().name("play-on".into()).spawn(move || worker(p, media, rx, s, st)).map_err(|e| e.to_string())?;
        applog::info("Play On", &format!("Songs play on the network player {:?} ({}).", player.name, player.location));
        Ok(Remote { player, tx, state, stop })
    }

    /// Plays `path` from `start` (paused there when `paused`) as the song of `token`.
    pub fn load(&self, token: u64, path: &str, track: Option<Track>, start: f64, paused: bool) {
        {
            let mut s = self.state.lock().unwrap();
            s.token = token;
            s.path = path.to_string();
            s.position = start;
            s.since = None;
            s.paused = paused;
            s.events.retain(|e| matches!(e, Event::OutputError(_)));
        }
        let _ = self.tx.send(Cmd::Load { token, path: path.to_string(), track, start, paused });
    }

    pub fn pause(&self) {
        let mut s = self.state.lock().unwrap();
        if let Some(t) = s.since.take() {
            s.position += t.elapsed().as_secs_f64();
        }
        s.paused = true;
        let _ = self.tx.send(Cmd::Pause);
    }

    pub fn resume(&self) {
        let mut s = self.state.lock().unwrap();
        s.paused = false;
        let _ = self.tx.send(Cmd::Resume);
    }

    pub fn seek(&self, seconds: f64) {
        let mut s = self.state.lock().unwrap();
        s.position = seconds.max(0.0);
        if s.since.is_some() {
            s.since = Some(Instant::now());
        }
        let _ = self.tx.send(Cmd::Seek(seconds.max(0.0)));
    }

    pub fn stop(&self) {
        let mut s = self.state.lock().unwrap();
        s.token = 0;
        s.path.clear();
        s.since = None;
        let _ = self.tx.send(Cmd::Stop);
    }

    pub fn set_volume(&self, percent: u32) {
        let _ = self.tx.send(Cmd::Volume(percent));
    }

    pub fn is_paused(&self) -> bool {
        self.state.lock().unwrap().paused
    }

    /// The token and path of the song it plays.
    pub fn now(&self) -> Option<(u64, String)> {
        let s = self.state.lock().unwrap();
        (s.token != 0).then(|| (s.token, s.path.clone()))
    }

    /// Seconds into the song it plays.
    pub fn position(&self) -> Option<f64> {
        let s = self.state.lock().unwrap();
        (s.token != 0).then(|| s.position + s.since.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0))
    }

    pub fn take_events(&self) -> Vec<Event> {
        std::mem::take(&mut self.state.lock().unwrap().events)
    }

    /// Why it was given up (None while it answers).
    pub fn gone(&self) -> Option<String> {
        let s = self.state.lock().unwrap();
        (!s.gone.is_empty()).then(|| s.gone.clone())
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        // the thread stops the player and ends; it is not waited for (a player that does
        // not answer would hold the window for seconds)
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.tx.send(Cmd::Stop);
    }
}

/// The base address of `media` as the player reaches it.
fn base_towards(player: &NetPlayer, media: &netshare::Server) -> String {
    let ip = upnp::split_url(&player.transport)
        .and_then(|(h, p, _)| format!("{}:{p}", if h.contains(':') { format!("[{h}]") } else { h }).parse::<SocketAddr>().ok())
        .and_then(netshare::local_ip_towards)
        .unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));
    match ip {
        std::net::IpAddr::V6(v6) => format!("http://[{v6}]:{}", media.port),
        std::net::IpAddr::V4(v4) => format!("http://{v4}:{}", media.port),
    }
}

/// The folder songs turned into another format for a player are kept in (cleared at start).
fn converted_dir() -> PathBuf {
    std::env::temp_dir().join("realhires-play-on")
}

/// `path` as the player takes it: the address it is fetched from and the DIDL-Lite that
/// describes it.  A song of this computer is offered on `media` (turned into another format
/// first when the player does not take its own); a song of another computer is sent as its
/// own address.
fn prepare(path: &str, track: Option<&Track>, player_sink: &[String], media: &netshare::Server, base: &str, converted: &mut HashMap<String, String>) -> Result<(String, String), String> {
    let mut t = track.cloned().unwrap_or_else(|| Track { path: path.to_string(), ..Default::default() });
    if t.title.is_empty() {
        t.title = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    }
    let hash = netshare::song_hash(path);
    let mut entry = netshare::track_entry(&t, &hash, "0", base);
    if upnp::is_network_path(path) {
        entry.url = path.to_string();
        entry.art = upnp::art_of(path).unwrap_or_default();
        let ext = path.rsplit('.').next().unwrap_or("");
        let mime = upnp::mime_of(ext);
        entry.mime = if mime.is_empty() { "audio/mpeg".into() } else { mime.into() };
    } else {
        let mut file = path.to_string();
        if !netplay::accepts(player_sink, &entry.mime) {
            let (ext, mime) = netplay::conversion_for(player_sink).ok_or_else(|| "The network player takes none of the formats a song can be turned into.".to_string())?;
            let out = match converted.get(path) {
                Some(o) if std::path::Path::new(o).exists() => o.clone(),
                _ => {
                    let dir = converted_dir();
                    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                    let out = dir.join(format!("{hash}.{ext}")).to_string_lossy().into_owned();
                    let status = realhires::probe::command(&realhires::probe::tool("ffmpeg"))
                        .args(netplay::convert_args(path, &out, ext))
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::piped())
                        .output()
                        .map_err(|e| format!("FFmpeg could not be started ({e})."))?;
                    if !status.status.success() {
                        return Err(format!("FFmpeg could not turn the song into {ext}: {}", String::from_utf8_lossy(&status.stderr).trim()));
                    }
                    converted.insert(path.to_string(), out.clone());
                    out
                }
            };
            entry.mime = mime.to_string();
            entry.size = std::fs::metadata(&out).map(|m| m.len() as i64).unwrap_or(0);
            file = out;
        }
        let (media_path, cover) = media.offer(&file);
        entry.url = format!("{base}{media_path}");
        // the cover of the song itself (a converted file keeps its tags, not always its picture)
        let (_, own_cover) = media.offer(path);
        entry.art = format!("{base}{}", if file == path { cover } else { own_cover });
    }
    Ok((entry.url.clone(), upnp::didl(&[upnp::didl_item(&entry)])))
}

fn worker(player: NetPlayer, media: netshare::Server, rx: Receiver<Cmd>, state: Arc<Mutex<State>>, stop: Arc<AtomicBool>) {
    let _ = std::fs::remove_dir_all(converted_dir());
    let sink = player.sink();
    let base = base_towards(&player, &media);
    let mut converted: HashMap<String, String> = HashMap::new();
    // the song loaded (token, path, length), when, whether it was heard playing
    let mut loaded: Option<(u64, String, f64)> = None;
    let mut loaded_at = Instant::now();
    let mut started = false;
    // stopped by the player itself before its end: Resume loads it again where it was
    let mut stopped_early = false;
    let mut misses = 0u32;
    let mut next_poll = Instant::now();
    // the sentence the LCD shows (translated by its pattern); the device's words go to the log
    let give_up = |sentence: String, why: String| {
        let mut s = state.lock().unwrap();
        applog::warning("Play On", &format!("{sentence}\n{why}"));
        s.gone = sentence.clone();
        s.events.push(Event::OutputError(sentence));
    };
    let fail = |token: u64, path: &str, why: &str| {
        applog::warning("Play On", &format!("{path}: {}\n{why}", playerror::PLAYER_SENTENCE));
        let mut s = state.lock().unwrap();
        if s.token == token {
            s.events.push(Event::Failed { token, path: path.to_string(), message: playerror::PLAYER_SENTENCE.into(), entry: String::new() });
        }
    };
    loop {
        if stop.load(Ordering::SeqCst) {
            let _ = player.stop();
            return;
        }
        let cmd = match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(c) => Some(c),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                let _ = player.stop();
                return;
            }
        };
        // a burst of commands: only the last load and the last volume count
        let mut cmds: Vec<Cmd> = cmd.into_iter().collect();
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        if let Some(last_load) = cmds.iter().rposition(|c| matches!(c, Cmd::Load { .. })) {
            cmds.drain(..last_load);
        }
        let last_volume = cmds.iter().rposition(|c| matches!(c, Cmd::Volume(_)));
        for (i, c) in cmds.into_iter().enumerate() {
            match c {
                Cmd::Load { token, path, track, start, paused } => {
                    let length = track.as_ref().map(|t| t.duration).unwrap_or(0.0);
                    match prepare(&path, track.as_ref(), &sink, &media, &base, &mut converted) {
                        Err(why) => fail(token, &path, &why),
                        Ok((url, meta)) => {
                            let r = player.load(&url, &meta).and_then(|_| player.play()).and_then(|_| if start > 1.0 { player.seek(start) } else { Ok(()) }).and_then(|_| if paused { player.pause() } else { Ok(()) });
                            match r {
                                Err(why) => fail(token, &path, &why),
                                Ok(()) => {
                                    loaded = Some((token, path, length));
                                    loaded_at = Instant::now();
                                    started = false;
                                    stopped_early = false;
                                    next_poll = Instant::now() + Duration::from_millis(300);
                                }
                            }
                        }
                    }
                }
                Cmd::Pause => {
                    let _ = player.pause();
                }
                Cmd::Resume => {
                    if stopped_early {
                        // the player stopped by itself: give it the song again where it was
                        let (token, path, pos) = {
                            let s = state.lock().unwrap();
                            (s.token, s.path.clone(), s.position)
                        };
                        if token != 0 {
                            stopped_early = false;
                            let r = prepare(&path, None, &sink, &media, &base, &mut converted).and_then(|(url, meta)| player.load(&url, &meta)).and_then(|_| player.play()).and_then(|_| player.seek(pos));
                            if let Err(why) = r {
                                fail(token, &path, &why);
                            }
                        }
                    } else {
                        let _ = player.play();
                    }
                }
                Cmd::Seek(s) => {
                    let _ = player.seek(s);
                }
                Cmd::Stop => {
                    loaded = None;
                    let _ = player.stop();
                }
                Cmd::Volume(v) => {
                    if Some(i) == last_volume {
                        let _ = player.set_volume(v);
                    }
                }
            }
        }
        let Some((token, path, length)) = loaded.clone() else { continue };
        if Instant::now() < next_poll {
            continue;
        }
        next_poll = Instant::now() + POLL;
        match player.status() {
            Err(why) => {
                misses += 1;
                if misses >= MAX_MISSES {
                    give_up(format!("The network player {} no longer answers, so the music stopped.", player.name), why);
                    return;
                }
            }
            Ok(st) => {
                misses = 0;
                let mut s = state.lock().unwrap();
                if s.token != token {
                    continue;
                }
                let duration = if st.duration > 0.0 { st.duration } else { length };
                if st.playing() {
                    if !started {
                        started = true;
                        s.events.push(Event::Started { token, path: path.clone() });
                    }
                    s.position = st.position;
                    s.since = Some(Instant::now());
                    s.paused = false;
                } else if st.paused() {
                    started = true;
                    s.position = st.position;
                    s.since = None;
                    s.paused = true;
                } else if st.stopped() && started && !stopped_early {
                    let heard = s.position + s.since.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
                    s.since = None;
                    if duration <= 0.0 || heard >= duration - 3.0 {
                        // the song ended there: the queue goes on
                        s.events.push(Event::Ended { token, path: path.clone(), chained: false, end: Default::default() });
                        loaded = None;
                    } else {
                        // stopped on the player itself: paused here, where it was
                        s.position = heard;
                        s.paused = true;
                        stopped_early = true;
                    }
                } else if !started && loaded_at.elapsed() > START_WAIT {
                    drop(s);
                    fail(token, &path, "It did not start playing the song.");
                    loaded = None;
                }
            }
        }
    }
}

/// The Play On menu's state in the player: the players found and the search.
#[derive(Default)]
pub struct PlayOn {
    pub players: Vec<NetPlayer>,
    pub searching: bool,
    pub searched: bool,
    rx: Option<Receiver<Vec<NetPlayer>>>,
    /// where searches go (None: the whole local network; the tests' fake player)
    pub target: Option<SocketAddr>,
    /// the covers' cache the media server uses (None: the app's; the tests')
    pub covers: Option<PathBuf>,
    /// the Play On button, for the tests
    pub button: Option<egui::Rect>,
}

impl Player {
    /// Looks for the network players (in a thread; `play_on_tick()` takes the answer).
    pub fn find_players(&mut self) {
        if self.play_on.searching {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let target = self.play_on.target;
        std::thread::spawn(move || {
            let _ = tx.send(netplay::find_players(SEARCH_WAIT, target).unwrap_or_default());
        });
        self.play_on.rx = Some(rx);
        self.play_on.searching = true;
    }

    /// Each frame (and while the window is hidden): the search's answer, and a player that
    /// was given up.
    pub fn play_on_tick(&mut self) {
        if let Some(found) = self.play_on.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.play_on.players = found;
            self.play_on.searching = false;
            self.play_on.searched = true;
            self.play_on.rx = None;
        }
        if let Some(gone) = self.engine.remote().and_then(|r| r.gone()) {
            // its OutputError has told the user; the songs play here again.  2.30: a player
            // given up after this frame took the engine's events still holds its OutputError,
            // which would go with it unread: it is shown here (a macOS CI run saw no sentence)
            let unread = self.engine.remote().map(|r| r.take_events()).unwrap_or_default();
            if unread.iter().any(|e| matches!(e, Event::OutputError(_))) {
                self.message = Some((gone, None));
                self.message_entry.clear();
                self.stop_at_end();
            }
            self.engine.set_remote(None);
        }
    }

    /// The name of the player the songs play on (None: this computer).
    pub fn playing_on(&self) -> Option<String> {
        self.engine.remote().map(|r| r.player.name.clone())
    }

    /// Plays on `player` (None: this computer) from where the song is.
    pub fn set_play_on(&mut self, player: Option<NetPlayer>) {
        if player.as_ref().map(|p| &p.udn) == self.engine.remote().map(|r| &r.player.udn) && player.as_ref().map(|p| &p.location) == self.engine.remote().map(|r| &r.player.location) {
            return;
        }
        let at = self.engine.position().unwrap_or(0.0);
        let paused = self.engine.is_paused();
        let playing = self.now.clone();
        self.engine.stop();
        match player {
            Some(p) => match Remote::start(p, self.play_on.covers.clone()) {
                Ok(r) => self.engine.set_remote(Some(r)),
                Err(why) => {
                    self.message = Some((why, None));
                    self.engine.set_remote(None);
                }
            },
            None => self.engine.set_remote(None),
        }
        self.engine.set_gain(crate::player::engine_gain(&self.state, self.scanner.cfg.bit_perfect));
        if let Some(n) = playing.filter(|n| n.active) {
            let track = self.lib.track(&n.path).cloned();
            self.engine.tell_track(track.clone());
            let song = crate::player::song_of(track.as_ref());
            let token = if paused { self.engine.cue(&n.path, at, song) } else { self.engine.play(&n.path, at, song) };
            self.now = Some(NowPlaying { token, path: n.path, active: true });
            self.update_next();
        }
    }

    /// The Play On button (`size` pixels) and its menu: This Computer and the network players.
    pub fn play_on_button(&mut self, ui: &mut Ui, pal: &Palette, size: f32) {
        let on = self.playing_on();
        let tip = match &on {
            Some(name) => tr!("Playing on {player}", player = name).to_string(),
            None => tr!("Play On").to_string(),
        };
        let r = icons::button(ui, Icon::PlayOn, size, on.is_some(), true, &tip);
        self.play_on.button = Some(r.rect);
        if r.clicked() && !self.play_on.searched {
            self.find_players();
        }
        // (2.15: the menu stays open when Look Again is pressed, so the players it finds are seen;
        // a click on a player or This Computer closes it, as does a click elsewhere)
        // (on a phone the rows of its other menus, APK 1.2; "This Phone" there)
        let popup = egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        crate::popmenu::show(&r, popup, |ui| {
            use crate::popmenu::{choice, heading, item, note};
            let phone = crate::phone::is_phone(ui.ctx());
            if !phone {
                ui.set_min_width(260.0);
            }
            heading(ui, tr!("Play On"));
            let current = self.engine.remote().map(|r| r.player.location.clone());
            let here = if phone { tr!("This Phone") } else { tr!("This Computer") };
            if choice(ui, Icon::Speaker, here, current.is_none(), true) {
                self.set_play_on(None);
                ui.close();
            }
            let players = self.play_on.players.clone();
            for p in players {
                let label = if p.model.is_empty() || p.model == p.name { p.name.clone() } else { format!("{} · {}", p.name, p.model) };
                if choice(ui, Icon::PlayOn, &label, current.as_deref() == Some(p.location.as_str()), true) {
                    self.set_play_on(Some(p));
                    ui.close();
                }
            }
            if self.play_on.searching {
                note(ui, tr!("Looking for network players…"));
            } else if self.play_on.searched && self.play_on.players.is_empty() {
                note(ui, tr!("No network players were found."));
            }
            if item(ui, Icon::Refresh, tr!("Look Again"), !self.play_on.searching) {
                self.find_players();
            }
            let why = tr!("On a network player the equalizer, the DSP chain and ReplayGain are not applied, and songs do not follow each other gaplessly.");
            if phone {
                note(ui, why);
            } else {
                ui.add_space(4.0);
                ui.label(RichText::new(why).small().color(pal.secondary));
            }
        });
    }
}
