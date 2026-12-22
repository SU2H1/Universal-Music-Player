//! 2.16: the connected library in the player (core `connlib.rs`), as the user asked on
//! 2026-12-09: on the computer without the songs (the Mac), "when you click the tabs or
//! anything inside the app ... I should have entire access like I would in the windows pc",
//! "so seamless usage and add button to disconnect", and on the card "Only the PC's library".
//!
//! * The Mac: a paired player's page on the Network page has **Use This Library**
//!   (`connect_library()`).  A worker thread fetches the PC's [`Snapshot`]; `enter_connected()`
//!   then shows its songs on every page (`LibView` of the songs' addresses on the PC), puts the
//!   PC's likes, dislikes and playlists in the state in place of the Mac's own (kept in
//!   `Connected::own` and always written to player.json in their place, `save_state()`), and
//!   the PC's play history in a mirror database (`Player::history`), so Your Stats, Most
//!   Played, Recently Played and For You are the PC's.  After each change `connlib_sent()`
//!   sends `diff()` of the shared data, and every play heard here goes to the PC too
//!   (`connected_play()`).  The PC is asked every `POLL` whether its library changed.  A bar
//!   above every page names the PC and has **Disconnect** (`connected_bar()`), which puts the
//!   Mac's own library back (`disconnect_library()`).  The choice is kept in player.json
//!   (`connected_library`) and made again at the next start.
//! * The PC: `library_offer()` is what its paired server offers while the library is shared,
//!   and `apply_library_changes()` saves the Mac's changes as its own.

use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use egui::{Frame, Margin, RichText, Ui};
use realhires::connlib::{self, Change, Data, Snapshot};
use realhires::musiclib::{Library, Track};
use realhires::remote::{self, Offer};
use realhires::stats::Play;
use realhires::{tr, upnp};

use crate::look::Palette;
use crate::player::{LibView, Page, Player};

/// How often the other computer is asked whether its library changed.
pub const POLL: Duration = Duration::from_secs(5);
/// How long after a failed send the changes are sent again.
const RETRY: Duration = Duration::from_secs(10);

enum Job {
    Fetch(u64, Option<u64>),
    Send(Vec<Change>),
}

enum Msg {
    Fetched { location: String, seq: u64, result: Result<Option<Snapshot>, String> },
    Sent { location: String, result: Result<(), String>, changes: Vec<Change> },
}

/// The library of another computer in use.
pub struct Connected {
    /// the other player's description address (its pairing's key)
    pub location: String,
    pub name: String,
    /// "http://host:port/media/": the start of its songs' addresses
    prefix: String,
    host: String,
    generation: u64,
    /// this computer's own likes, dislikes and playlists, back on Disconnect
    own: Data,
    /// this computer's own play history, back on Disconnect
    own_history: Option<Library>,
    /// the shared data as the other computer has it (what changes are found against)
    synced: Data,
    /// the mirror of the other computer's play history
    mirror: PathBuf,
    jobs: Sender<Job>,
    seq: u64,
    /// the job number of the last send (an answer to an older fetch is out of date)
    last_send: u64,
    fetching: bool,
    next_poll: Instant,
    /// changes that could not be sent, sent again after `RETRY`
    unsent: Vec<Change>,
    retry_at: Option<Instant>,
    /// why the other computer did not answer ("" while it answers)
    pub error: String,
}

pub struct ConnLib {
    pub connected: Option<Connected>,
    /// the player being connected to, and its worker
    connecting: Option<(String, Sender<Job>)>,
    /// why the last connection failed
    pub error: String,
    /// the connection kept in player.json was tried at this start
    started: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

impl Default for ConnLib {
    fn default() -> ConnLib {
        let (tx, rx) = mpsc::channel();
        ConnLib { connected: None, connecting: None, error: String::new(), started: false, tx, rx }
    }
}

impl ConnLib {
    /// Whether `path` is a song of the library in use from another computer.
    pub fn owns(&self, path: &str) -> bool {
        self.connected.as_ref().is_some_and(|c| path.starts_with(&c.prefix))
    }

    pub fn is_connected(&self) -> bool {
        self.connected.is_some()
    }

    /// The player being connected to.
    pub fn connecting(&self) -> Option<&str> {
        self.connecting.as_ref().map(|(l, _)| l.as_str())
    }
}

static MIRRORS: AtomicU64 = AtomicU64::new(0);

/// A new file for the mirror of the other computer's play history.
fn mirror_path() -> PathBuf {
    std::env::temp_dir().join(format!("ump-connected-{}-{}.sqlite", std::process::id(), MIRRORS.fetch_add(1, Ordering::Relaxed)))
}

fn worker(base: String, token: String, location: String, jobs: Receiver<Job>, tx: Sender<Msg>, ctx: egui::Context) {
    while let Ok(job) = jobs.recv() {
        let msg = match job {
            Job::Fetch(seq, since) => Msg::Fetched { location: location.clone(), seq, result: remote::library(&base, &token, since) },
            Job::Send(changes) => Msg::Sent { location: location.clone(), result: remote::send_changes(&base, &token, &changes), changes },
        };
        if tx.send(msg).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

/// The mirror of a play history: a new database holding `plays`.
fn new_mirror(plays: &[Play]) -> (PathBuf, Option<Library>) {
    let path = mirror_path();
    let _ = std::fs::remove_file(&path);
    let lib = Library::open(Some(&path)).ok();
    if let Some(l) = &lib {
        l.add_plays(plays);
    }
    (path, lib)
}

impl Player {
    /// Whether `path` is a song of another computer that this library does not hold (it is
    /// played, never changed); the songs of a connected library are this library's now.
    pub fn foreign(&self, path: &str) -> bool {
        upnp::is_network_path(path) && !self.connlib.owns(path)
    }

    /// Uses the library of the paired player at `location` instead of this computer's own.
    pub fn connect_library(&mut self, location: &str) {
        if self.connlib.connected.as_ref().is_some_and(|c| c.location == location) {
            return;
        }
        let Some(link) = self.remote_link(location).cloned() else {
            self.connlib.error = tr!("Pair this computer with it first.").to_string();
            return;
        };
        let (jobs_tx, jobs_rx) = mpsc::channel();
        let (tx, ctx, loc) = (self.connlib.tx.clone(), self.ctx.clone(), location.to_string());
        let (base, token) = (link.base(), link.token.clone());
        if std::thread::Builder::new().name("connected-library".into()).spawn(move || worker(base, token, loc, jobs_rx, tx, ctx)).is_err() {
            return;
        }
        let _ = jobs_tx.send(Job::Fetch(0, None));
        self.connlib.connecting = Some((location.to_string(), jobs_tx));
        self.connlib.error.clear();
    }

    /// Each frame (and while the window is hidden): the answers of the other computer, the
    /// changes to send, and whether its library changed.
    pub fn connlib_tick(&mut self) {
        if !self.connlib.started {
            self.connlib.started = true;
            let kept = self.state.connected_library.clone();
            if !kept.is_empty() {
                if self.remote_link(&kept).is_some() {
                    self.connect_library(&kept);
                } else {
                    self.state.connected_library.clear(); // the pairing was removed
                    self.state_dirty = true;
                }
            }
        }
        while let Ok(msg) = self.connlib.rx.try_recv() {
            match msg {
                Msg::Fetched { location, seq, result } => self.connlib_fetched(location, seq, result),
                Msg::Sent { location, result, changes } => {
                    let Some(c) = self.connlib.connected.as_mut().filter(|c| c.location == location) else { continue };
                    match result {
                        Ok(()) => {
                            if c.unsent.is_empty() {
                                c.error.clear();
                            }
                        }
                        Err(e) => {
                            c.error = e;
                            let mut again = changes;
                            again.append(&mut c.unsent);
                            c.unsent = again;
                            c.retry_at = Some(Instant::now() + RETRY);
                        }
                    }
                }
            }
        }
        let Some(c) = self.connlib.connected.as_mut() else { return };
        if c.retry_at.is_some_and(|t| Instant::now() >= t) {
            c.retry_at = None;
            let changes = std::mem::take(&mut c.unsent);
            c.seq += 1;
            c.last_send = c.seq;
            let _ = c.jobs.send(Job::Send(changes));
        }
        if !c.fetching && Instant::now() >= c.next_poll {
            c.fetching = true;
            c.seq += 1;
            let _ = c.jobs.send(Job::Fetch(c.seq, Some(c.generation)));
        }
        let wait = c.next_poll.saturating_duration_since(Instant::now()).max(Duration::from_millis(200));
        self.ctx.request_repaint_after(wait);
    }

    fn connlib_fetched(&mut self, location: String, seq: u64, result: Result<Option<Snapshot>, String>) {
        if self.connlib.connecting.as_ref().is_some_and(|(l, _)| *l == location) {
            let (_, jobs) = self.connlib.connecting.take().unwrap();
            match result {
                Ok(Some(snap)) => self.enter_connected(location, snap, jobs),
                Ok(None) => self.connlib.error = connlib::BAD_LIBRARY.to_string(),
                Err(e) => self.connlib.error = e,
            }
            return;
        }
        let Some(c) = self.connlib.connected.as_mut().filter(|c| c.location == location) else { return };
        c.fetching = false;
        c.next_poll = Instant::now() + POLL;
        match result {
            Err(e) => c.error = e,
            Ok(None) => {
                if c.unsent.is_empty() {
                    c.error.clear();
                }
            }
            // a change sent after this was asked for is not in it: the next answer has it
            Ok(Some(_)) if seq < c.last_send => {}
            Ok(Some(snap)) => {
                if c.unsent.is_empty() {
                    c.error.clear();
                }
                self.refresh_connected(snap);
            }
        }
    }

    /// The songs of the other computer on every page.
    fn show_connected_tracks(&mut self, tracks: Vec<Track>) {
        for t in &tracks {
            if let Some(code) = connlib::code_of_url(&t.path) {
                if let Some((start, _)) = t.path.split_once("/media/") {
                    upnp::remember_art(&t.path, &format!("{start}/cover/{code}.png"));
                }
            }
        }
        self.lib = LibView::new(tracks).keeping(&mut self.lib).hiding(&self.state.hidden_albums);
        self.covers.library_changed(&self.lib.albums);
        self.covers.prefetch(&self.lib.albums);
        if let Some(q) = self.queue.as_mut() {
            q.set_library(self.lib.songs.clone());
        }
    }

    /// Nothing of the library left behind plays on (its songs are not in the next one); the
    /// play of the song heard until now is kept first.
    fn leave_playing(&mut self) {
        self.flush_listening();
        self.engine.stop();
        self.now = None;
        self.queue = None;
        self.update_next();
    }

    fn enter_connected(&mut self, location: String, snap: Snapshot, jobs: Sender<Job>) {
        let host = upnp::split_url(&location).map(|(h, _, _)| h).unwrap_or_default();
        let local = snap.for_host(&host);
        let name = if snap.name.trim().is_empty() { self.remote_name(&location) } else { snap.name.clone() };
        let prefix = connlib::media_url(&host, snap.media_port, "", "").trim_end_matches('.').to_string();
        self.leave_playing();
        // a reading of this computer's folders that runs now is not shown
        self.lib_stop.store(true, Ordering::Relaxed);
        self.lib_again = false;
        let own = Data::of(&self.state);
        let (mirror, history) = new_mirror(&local.plays);
        let own_history = std::mem::replace(&mut self.history, history);
        local.data.put_into(&mut self.state);
        self.state.connected_library = location.clone();
        self.show_connected_tracks(local.tracks);
        self.history_gen += 1;
        self.likes_gen += 1;
        realhires::applog::info("Network", &format!("Using the library of {name} ({} songs).", self.lib.tracks.len()));
        self.connlib.connected = Some(Connected {
            location,
            name,
            prefix,
            host,
            generation: local.generation,
            own,
            own_history,
            synced: local.data,
            mirror,
            jobs,
            seq: 0,
            last_send: 0,
            fetching: false,
            next_poll: Instant::now() + POLL,
            unsent: vec![],
            retry_at: None,
            error: String::new(),
        });
        self.save_state();
        self.go(Page::Library);
    }

    /// A newer snapshot of the library in use.
    fn refresh_connected(&mut self, snap: Snapshot) {
        let Some(c) = self.connlib.connected.as_ref() else { return };
        let local = snap.for_host(&c.host);
        let songs_changed = {
            let mut now: Vec<&str> = self.lib.tracks.iter().map(|t| t.path.as_str()).collect();
            let mut new: Vec<&str> = local.tracks.iter().map(|t| t.path.as_str()).collect();
            now.sort_unstable();
            new.sort_unstable();
            now != new || self.lib.tracks.len() != local.tracks.len()
        };
        let tags_changed = songs_changed || {
            let by_path: std::collections::HashMap<&str, &Track> = self.lib.tracks.iter().map(|t| (t.path.as_str(), t)).collect();
            local.tracks.iter().any(|t| by_path.get(t.path.as_str()).is_none_or(|o| *o != t))
        };
        if tags_changed {
            self.show_connected_tracks(local.tracks);
        }
        local.data.put_into(&mut self.state);
        let (mirror, history) = new_mirror(&local.plays);
        let old = std::mem::replace(&mut self.history, history);
        drop(old);
        let c = self.connlib.connected.as_mut().unwrap();
        let _ = std::fs::remove_file(std::mem::replace(&mut c.mirror, mirror));
        c.synced = local.data;
        c.generation = local.generation;
        self.history_gen += 1;
        self.likes_gen += 1;
        self.state_dirty = true;
    }

    /// Back to this computer's own library.
    pub fn disconnect_library(&mut self) {
        self.connlib.connecting = None;
        self.connlib.error.clear();
        // the play of the song heard until now goes to the other computer first
        self.leave_playing();
        self.state.connected_library.clear();
        let Some(c) = self.connlib.connected.take() else {
            self.state_dirty = true;
            return;
        };
        if !c.unsent.is_empty() {
            // the last changes, if the other computer answers now
            let _ = c.jobs.send(Job::Send(c.unsent.clone()));
        }
        c.own.put_into(&mut self.state);
        let mirror_lib = std::mem::replace(&mut self.history, c.own_history);
        drop(mirror_lib);
        let _ = std::fs::remove_file(&c.mirror);
        let tracks = Library::open(None).map(|l| l.tracks()).unwrap_or_default();
        self.lib = LibView::new(tracks).keeping(&mut self.lib).hiding(&self.state.hidden_albums);
        self.covers.library_changed(&self.lib.albums);
        self.covers.prefetch(&self.lib.albums);
        self.history_gen += 1;
        self.likes_gen += 1;
        realhires::applog::info("Network", &format!("Back to this computer's library from {}'s.", c.name));
        self.save_state();
        self.update_library();
        self.go(Page::Library);
    }

    /// After `save_state()`: the changes of the shared data, to the other computer.
    pub(crate) fn connlib_changed(&mut self) {
        let now = Data::of(&self.state);
        let Some(c) = self.connlib.connected.as_mut() else { return };
        if now == c.synced {
            return;
        }
        let changes = connlib::diff(&c.synced, &now);
        c.synced = now;
        if changes.is_empty() {
            return;
        }
        c.seq += 1;
        c.last_send = c.seq;
        let _ = c.jobs.send(Job::Send(changes));
    }

    /// A play heard here of a song of the connected library (already in the mirror).
    pub(crate) fn connected_play(&mut self, track: &Track, started: f64, seconds: f64) {
        if !self.connlib.owns(&track.path) {
            return;
        }
        let play = play_of(track, started, seconds, self.play_place());
        let Some(c) = self.connlib.connected.as_mut() else { return };
        if let Some(change) = connlib::plays_change(&[play]) {
            c.seq += 1;
            c.last_send = c.seq;
            let _ = c.jobs.send(Job::Send(vec![change]));
        }
    }

    /// What player.json keeps: this computer's own likes, dislikes and playlists while
    /// another computer's library is in use.
    pub(crate) fn state_to_save(&self) -> std::borrow::Cow<'_, realhires::playerstate::PlayerState> {
        match &self.connlib.connected {
            Some(c) => {
                let mut s = self.state.clone();
                c.own.put_into(&mut s);
                std::borrow::Cow::Owned(s)
            }
            None => std::borrow::Cow::Borrowed(&self.state),
        }
    }

    // ------------------------------------------------- the computer with the songs ---

    /// What the paired server offers of this library: while it is shared (and this computer
    /// uses its own library).
    pub(crate) fn library_offer(&self) -> Option<Offer> {
        if !self.scanner.cfg.share_library || self.connlib.connected.is_some() {
            return None;
        }
        let server = self.net.server.as_ref().filter(|s| !s.is_media_only())?;
        let data = Data::of(&self.state);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.lib.gen.hash(&mut h);
        self.remote.songs_gen.hash(&mut h);
        self.history_gen.hash(&mut h);
        data.liked.hash(&mut h);
        data.disliked.hash(&mut h);
        for p in &data.playlists {
            (&p.id, &p.name, &p.songs, p.created.to_bits()).hash(&mut h);
        }
        // below 2^53, so JSON readers of every kind keep it exactly
        Some(Offer { generation: h.finish() & ((1 << 53) - 1), media_port: server.port, data, history: self.history.as_ref().map(|l| l.path.clone()) })
    }

    /// Changes another computer made to this library (likes, dislikes, playlists, plays).
    pub(crate) fn apply_library_changes(&mut self, changes: &[Change]) {
        if self.connlib.connected.is_some() {
            return;
        }
        let Some(songs) = self.remote.hub.as_ref().map(|h| h.songs()) else { return };
        let path_of = |code: &str| songs.path_of(code).map(str::to_string);
        let applied = connlib::apply(changes, &mut self.state, &path_of);
        if !applied.plays.is_empty() {
            if let Some(h) = &self.history {
                h.add_plays(&applied.plays);
            }
            self.history_gen += 1;
        }
        if applied.changed {
            self.likes_gen += 1;
            self.save_state();
        }
    }

    /// While another computer's library is in use, its songs' tags, lyrics, covers and files
    /// are changed only on that computer: says so instead (true), or false.
    pub(crate) fn files_elsewhere(&mut self) -> bool {
        let Some(c) = &self.connlib.connected else { return false };
        let text = tr!("The songs' tags, lyrics, covers and files are changed on {name} itself.", name = c.name).to_string();
        self.show_note(text, String::new()); // 2.38.1: it was a message with a time, which skipped the song playing
        true
    }

    /// The note of a menu whose other entries change files, while another computer's library
    /// is in use (true: the menu ends here).
    pub(crate) fn menu_elsewhere(&self, ui: &mut Ui) -> bool {
        let Some(c) = &self.connlib.connected else { return false };
        crate::popmenu::sep(ui);
        let text = tr!("The songs' tags, lyrics, covers and files are changed on {name} itself.", name = c.name);
        if crate::phone::is_phone(ui.ctx()) {
            crate::popmenu::note(ui, &text); // (in a phone's pop-out, APK 1.2)
        } else {
            ui.label(RichText::new(text).weak());
        }
        true
    }

    // ------------------------------------------------------------------ the bar ---

    /// The bar above every page, in every layout, while another computer's library is in use
    /// (or being connected to, or could not be): its name and Disconnect.
    pub fn connected_bar(&mut self, ui: &mut Ui, pal: &Palette) {
        let (text, error, connected) = if let Some(c) = &self.connlib.connected {
            (tr!("Using the library of {name}.", name = c.name).to_string(), c.error.clone(), true)
        } else if let Some(loc) = self.connlib.connecting().map(str::to_string) {
            (tr!("Connecting to the library of {name}…", name = self.remote_name(&loc)).to_string(), String::new(), false)
        } else if !self.connlib.error.is_empty() {
            let name = if self.state.connected_library.is_empty() { String::new() } else { self.remote_name(&self.state.connected_library) };
            let text = if name.is_empty() { tr!("The other computer's library could not be used.").to_string() } else { tr!("The library of {name} could not be used.", name = name).to_string() };
            (text, self.connlib.error.clone(), false)
        } else {
            return;
        };
        let mut act = None;
        ui.horizontal_wrapped(|ui| {
            crate::icons::paint(ui.painter(), egui::Rect::from_center_size(ui.cursor().min + egui::vec2(9.0, 10.0), egui::vec2(16.0, 16.0)), crate::icons::Icon::Speaker, pal.accent);
            ui.add_space(22.0);
            ui.label(RichText::new(text).color(pal.text).strong());
            if !error.is_empty() {
                ui.label(RichText::new(realhires::i18n::tr_text(&error)).color(pal.accent));
            }
            if connected {
                if ui.button(tr!("Disconnect")).clicked() {
                    act = Some(0);
                }
            } else if self.connlib.connecting().is_some() {
                if ui.button(tr!("Cancel")).clicked() {
                    act = Some(0);
                }
            } else {
                if !self.state.connected_library.is_empty() && ui.button(tr!("Try Again")).clicked() {
                    act = Some(1);
                }
                if ui.button(tr!("Use This Computer's Library")).clicked() {
                    act = Some(0);
                }
            }
        });
        match act {
            Some(0) => self.disconnect_library(),
            Some(1) => {
                let loc = self.state.connected_library.clone();
                self.connect_library(&loc);
            }
            _ => {}
        }
    }

    /// Whether the bar above the pages is shown.
    pub fn connected_bar_shown(&self) -> bool {
        self.connlib.connected.is_some() || self.connlib.connecting().is_some() || !self.connlib.error.is_empty()
    }

    /// The bar's panel (called by `ui()` before the page).
    pub(crate) fn connected_panel(&mut self, ui: &mut Ui, pal: &Palette) {
        if !self.connected_bar_shown() {
            return;
        }
        egui::Panel::top("player-connected")
            .resizable(false)
            .frame(Frame::new().fill(pal.sidebar).inner_margin(Margin { left: 28, right: 20, top: 8, bottom: 8 }))
            .show(ui, |ui| self.connected_bar(ui, pal));
    }

    /// The top of a shared library's page on the Network page (`location`: its media server):
    /// Use This Library when this computer is paired with the player on the same computer,
    /// else how to pair.
    pub(crate) fn shared_library_use(&mut self, ui: &mut Ui, pal: &Palette, location: &str) {
        let host = upnp::split_url(location).map(|(h, _, _)| h).unwrap_or_default();
        if host.is_empty() {
            return;
        }
        let same = |l: &str| upnp::split_url(l).is_some_and(|(h, _, _)| h == host);
        let link = self.state.remote_links.iter().find(|l| same(&l.location)).map(|l| l.location.clone());
        match link {
            Some(player) => self.connect_button(ui, pal, &player),
            None => {
                let player = self.remote.players.iter().find(|p| same(&p.location)).map(|p| p.location.clone());
                ui.label(
                    RichText::new(tr!(
                        "To use this library as this computer's own, with its playlists and likes, pair this computer with it: choose it under Players to control on the Network page."
                    ))
                    .color(pal.secondary),
                );
                if let Some(player) = player {
                    if ui.button(tr!("Pair With It…")).clicked() {
                        self.go(Page::Network(crate::remotectl::remote_key(&player)));
                    }
                }
                ui.add_space(10.0);
            }
        }
    }

    /// The Network page's button for the paired player at `location`.
    pub fn connect_button(&mut self, ui: &mut Ui, pal: &Palette, location: &str) {
        let using = self.connlib.connected.as_ref().is_some_and(|c| c.location == location);
        let busy = self.connlib.connecting() == Some(location);
        ui.horizontal(|ui| {
            if using {
                ui.label(RichText::new(tr!("This computer uses this library now.")).color(pal.secondary));
                if ui.button(tr!("Disconnect")).clicked() {
                    self.disconnect_library();
                }
            } else if busy {
                ui.label(RichText::new(tr!("Connecting…")).color(pal.secondary));
            } else if crate::style::primary_button(ui, tr!("Use This Library"), true).clicked() {
                self.connect_library(location);
            }
        });
        if !using && !busy {
            ui.label(
                RichText::new(tr!("Shows its songs, playlists and likes on every page here, as on that computer; what you change is saved there. Disconnect brings this computer's library back."))
                    .color(pal.secondary)
                    .small(),
            );
        }
        ui.add_space(14.0);
    }
}

/// A play of `track` as the history keeps it.
fn play_of(track: &Track, started: f64, seconds: f64, place: Option<&realhires::places::Place>) -> Play {
    Play {
        path: track.path.clone(),
        started,
        seconds,
        duration: track.duration,
        title: track.display_title(),
        artist: track.artist.clone(),
        album: track.album.clone(),
        album_artist: track.album_artist.clone(),
        genre: track.genre.clone(),
        year: track.year.clone(),
        composer: track.composer.clone(),
        place: place.cloned(),
    }
}
