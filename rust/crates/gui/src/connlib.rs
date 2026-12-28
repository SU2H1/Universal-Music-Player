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
//! * 2.53 (the user's words of 2026-12-25, "I just want to connect it via smartphone not needing
//!   to open up other apps"): the connection is made again by itself.  The choice is kept as soon
//!   as it is made; while the PC cannot be reached it is tried again (`pause_after()`), at once
//!   when the app is shown again, until it answers or another library is chosen.  A connection
//!   the user did not just ask for never stops the music: its library waits in `ConnLib::ready`
//!   until nothing plays, or Open Now.  It hangs on the pairing (`Link`), so any address that
//!   reaches the PC works.
//! * The PC: `library_offer()` is what its paired server offers while the library is shared,
//!   and `apply_library_changes()` saves the Mac's changes as its own.
//! * 2.58: the moods are the PC's while its library is in use, and what is changed in them is
//!   saved there; and the lists can be those of any of the PC's profiles
//!   (`choose_connected_profile()`), whichever is in use there.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Frame, Margin, RichText, Ui};
use realhires::connlib::{self, Change, Data, Marks, Snapshot};
use realhires::moods::Mood;
use realhires::musiclib::{Library, Track};
use realhires::profiles::{self, Profile};
use realhires::remote::{self, Offer};
use realhires::stats::Play;
use realhires::{netshare, tr, upnp};

use crate::connidle::Left;
use crate::look::Palette;
use crate::player::{LibView, Page, Player};

/// How often the other computer is asked whether its library changed.
pub const POLL: Duration = Duration::from_secs(5);
/// ...and while the app is hidden (2.53: a phone in a pocket).
const POLL_HIDDEN: Duration = Duration::from_secs(30);
/// How long after a failed send the changes are sent again.
const RETRY: Duration = Duration::from_secs(10);
/// 2.58: how long after a change of the moods that computer is asked for them.
const MOODS_BACK: Duration = Duration::from_millis(1500);
/// 2.58: how often that computer is asked for the profile it was asked to make, and how long.
const MADE_SOON: Duration = Duration::from_millis(700);
const MADE_LATE: Duration = Duration::from_secs(20);
/// 2.58: the version from which on a computer tells its moods.
pub(crate) const MOODS_SINCE: &str = "2.58.0";
/// 2.59.1: ... and the songs marked instrumental.
pub(crate) const MARKS_SINCE: &str = "2.59.1";
/// 2.53: how long the music must have stopped before a library that connected by itself opens.
const QUIET: Duration = Duration::from_secs(60);

/// 2.53: how long after the failed attempt number `tries` (from 0) a computer that did not answer
/// is asked again: soon at first (the network of a phone just switched on), then less often. One
/// that answered and refused (its library is not shared now) is asked less often from the start.
fn pause_after(tries: u32, error: &str) -> Duration {
    Duration::from_secs(match tries {
        _ if !remote::unreachable(error) && error != connlib::OPENING => 30,
        0..=11 => 5,
        12..=23 => 15,
        _ => 30,
    })
}

/// 2.53: whether asking again can help: not when the pairing was removed there, or its answer is
/// of a version this one cannot read.
fn worth_asking_again(error: &str) -> bool {
    error != remote::NOT_PAIRED && error != connlib::BAD_LIBRARY
}

enum Job {
    /// (its number, the generation known, whose lists)
    Fetch(u64, Option<u64>, String),
    /// (whose lists they change, the changes)
    Send(String, Vec<Change>),
}

enum Msg {
    Fetched { location: String, seq: u64, result: Result<Option<Snapshot>, String> },
    Sent { location: String, result: Result<(), String>, whose: String, changes: Vec<Change> },
}

/// 2.59.1: whether the other computer tells its songs' instrumental marks (`connlib::Marks`).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Told {
    /// not at all: it has an older version
    No,
    /// it is still reading them
    Reading,
    Yes,
}

impl Told {
    fn of(marks: &Marks) -> Told {
        match marks {
            Marks::Untold => Told::No,
            Marks::Reading => Told::Reading,
            Marks::Songs(_) => Told::Yes,
        }
    }
}

/// The library of another computer in use.
pub struct Connected {
    /// the other player's description address (its pairing's key)
    pub location: String,
    /// 2.55: its key when it is reached from any network (`linkctl.rs`), else ""
    pub key: String,
    pub name: String,
    /// "http://host:port/media/": the start of its songs' addresses
    pub(crate) prefix: String,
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
    /// changes that could not be sent, sent again after `RETRY`, and whose lists they change
    unsent: Vec<(String, Vec<Change>)>,
    retry_at: Option<Instant>,
    /// why the other computer did not answer ("" while it answers)
    pub error: String,
    /// 2.53: the answers missed in a row: one alone is not shown (a phone's Wi-Fi waking up)
    misses: u32,
    /// 2.58: the profiles of that computer (none: they are off there), the one whose lists these
    /// are, and the one asked for ("": the one in use there)
    pub profiles: Vec<Profile>,
    pub profile: String,
    wanted: String,
    /// 2.58: that computer tells its moods and takes changes of them, and makes new profiles
    /// (from version 2.58.0 on)
    pub tells_moods: bool,
    /// 2.58: the name of the profile it was asked to make, until its library tells it
    making: Option<(String, Instant)>,
    /// 2.58: the choices for the songs' moods that are in the moods it told
    moods_with: BTreeMap<String, Vec<String>>,
    /// 2.59: that computer tells its audiobooks and takes changes of them
    pub tells_audiobooks: bool,
    /// 2.59.1: ... and which of its songs are marked instrumental
    pub(crate) marks: Told,
    /// Android 1.12: what this phone has pinned to Home of its own songs, back on Disconnect
    own_home: remote::Home,
}

impl Connected {
    /// 2.53: the other computer did not answer.
    fn missed(&mut self, error: String) {
        if self.misses == 0 {
            realhires::applog::warning("Network", &format!("The library of {}: {error}", self.name));
        }
        self.misses += 1;
        if self.misses > 1 || !(remote::unreachable(&error) || error == connlib::OPENING) {
            self.error = error;
        }
    }

    fn answered(&mut self) {
        self.misses = 0;
        self.error.clear();
    }

    /// Changes made here wait to be sent again.
    pub(crate) fn has_unsent(&self) -> bool {
        !self.unsent.is_empty()
    }

    fn fetch(&mut self, since: Option<u64>) {
        self.fetching = true;
        self.seq += 1;
        let _ = self.jobs.send(Job::Fetch(self.seq, since, self.wanted.clone()));
    }

    /// Sends changes of the lists that are shown.
    fn send(&mut self, changes: Vec<Change>) {
        self.send_to(self.profile.clone(), changes);
    }

    fn send_to(&mut self, whose: String, changes: Vec<Change>) {
        self.seq += 1;
        self.last_send = self.seq;
        let _ = self.jobs.send(Job::Send(whose, changes));
    }

    /// 2.58: the profile of that computer whose lists are used here (None: it has none).
    pub fn profile(&self) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == self.profile)
    }

    /// 2.58: whose lists the snapshot has.  A profile that is not there any more is not asked for
    /// again.
    fn take_profiles(&mut self, profiles: Vec<Profile>, profile: String) {
        if !profiles.iter().any(|p| p.id == self.wanted) {
            self.wanted.clear();
        }
        (self.profiles, self.profile) = (profiles, profile);
    }
}

pub struct ConnLib {
    pub connected: Option<Connected>,
    /// the player being connected to, and its worker
    connecting: Option<(String, Sender<Job>)>,
    /// why the last connection failed
    pub error: String,
    /// the connection kept in player.json was tried at this start
    started: bool,
    /// 2.53: how often the connection failed in a row, and when it is made again (None: not by
    /// itself)
    tries: u32,
    pub(crate) retry_at: Option<Instant>,
    /// 2.53: the user chose this library just now, so it opens at once
    asked: bool,
    /// 2.53: a library that connected by itself while a song plays: it opens when nothing plays
    ready: Option<(String, Snapshot, Sender<Job>)>,
    /// 2.53: a song has played since the app started, and since when none plays
    heard: bool,
    quiet: Option<Instant>,
    /// 2.53: the window was hidden at the last tick
    pub(crate) hidden: bool,
    /// 2.55.1: the lyrics of its songs
    pub(crate) lyrics: crate::connlyrics::ConnLyrics,
    /// 2.58: Who's Listening? with the profiles of the other computer is open
    pub picker: bool,
    /// 2.58: the button that opens it, and its profiles, as drawn last (tests)
    pub profile_button: Option<egui::Rect>,
    pub tiles: Vec<(String, egui::Rect)>,
    /// 2.59: the song whose Properties are open (`connsong.rs`)
    pub(crate) song: Option<String>,
    /// Android 1.13: left by itself while no song plays (`connidle.rs`)
    pub(crate) rest: crate::connidle::Rest,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

impl Default for ConnLib {
    fn default() -> ConnLib {
        let (tx, rx) = mpsc::channel();
        ConnLib {
            connected: None,
            connecting: None,
            error: String::new(),
            started: false,
            tries: 0,
            retry_at: None,
            asked: false,
            ready: None,
            heard: false,
            quiet: None,
            hidden: false,
            lyrics: Default::default(),
            picker: false,
            song: None,
            rest: Default::default(),
            profile_button: None,
            tiles: vec![],
            tx,
            rx,
        }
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

    /// How often the connection failed in a row (the tests).
    #[cfg(test)]
    pub fn tries(&self) -> u32 {
        self.tries
    }

    /// 2.53: the player whose library waits for the music to stop.
    pub fn ready_at(&self) -> Option<&str> {
        self.ready.as_ref().map(|(l, _, _)| l.as_str())
    }

    /// 2.53: the connection failed and is made again by itself.
    pub fn waiting(&self) -> bool {
        self.connected.is_none() && self.retry_at.is_some()
    }
}

static MIRRORS: AtomicU64 = AtomicU64::new(0);

/// A new file for the mirror of the other computer's play history.
fn mirror_path() -> PathBuf {
    std::env::temp_dir().join(format!("ump-connected-{}-{}.sqlite", std::process::id(), MIRRORS.fetch_add(1, Ordering::Relaxed)))
}

/// `door`: the port its songs come through too, when it is reached from any network (2.55).
fn worker(base: String, token: String, door: Option<u16>, location: String, jobs: Receiver<Job>, tx: Sender<Msg>, ctx: egui::Context) {
    let mut known = None; // 2.58: what it sent before is not sent again
    while let Ok(job) = jobs.recv() {
        let msg = match job {
            Job::Fetch(seq, since, whose) => {
                let mut result = remote::library_again(&base, &token, since, &whose, &mut known);
                if let (Ok(Some(snap)), Some(port)) = (&mut result, door) {
                    snap.media_port = port;
                }
                Msg::Fetched { location: location.clone(), seq, result }
            }
            Job::Send(whose, changes) => Msg::Sent { location: location.clone(), result: remote::send_changes(&base, &token, &changes, &whose), whose, changes },
        };
        if tx.send(msg).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

/// The start of the addresses of the songs of the computer `host`.
fn prefix_of(host: &str, media_port: u16) -> String {
    connlib::media_url(host, media_port, "", "").trim_end_matches('.').to_string()
}

/// 2.53: whether `page` shows something of the library in use that another library has not (an
/// album, a playlist, a folder…), so it cannot stay when the library changes; and the Network
/// page, where the library was chosen.
fn shows_a_library(page: &Page) -> bool {
    // (2.60: the remote of an add-on stays, whichever library is in use)
    if matches!(page, Page::Network(k) if crate::addonremote::is_addon_key(k).is_some()) {
        return false;
    }
    matches!(
        page,
        Page::Album(_)
            | Page::Group(..)
            | Page::Playlist(_)
            | Page::Folders(Some(_))
            | Page::Mix(_)
            | Page::Mood(..)
            | Page::GenrePlays(_)
            | Page::Place(_)
            | Page::NowPlaying
            | Page::Network(_)
    )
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

    /// Uses the library of the paired player at `location` instead of this computer's own. The
    /// choice is kept (2.53), so it is made again by itself while that computer does not answer.
    pub fn connect_library(&mut self, location: &str) {
        let location = &self.link_home(location);
        if self.connlib.connected.as_ref().is_some_and(|c| c.location == *location) {
            return;
        }
        if let Some((at, snap, jobs)) = self.connlib.ready.take() {
            if at == *location {
                self.enter_connected(at, snap, jobs);
                return;
            }
        }
        self.connlib.tries = 0;
        self.connlib.error.clear();
        if !self.start_connecting(location) {
            return;
        }
        self.connlib.asked = true;
        // (a library in use is left only once the other one has answered)
        if self.connlib.connected.is_none() && self.state.connected_library != *location {
            self.state.connected_library = location.to_string();
            self.state_dirty = true;
        }
    }

    /// Asks the paired player at `location` for its library, in a thread of its own.
    pub(crate) fn start_connecting(&mut self, location: &str) -> bool {
        self.connlib.retry_at = None;
        self.connlib.rest.over();
        let Some(link) = self.remote_link(location).cloned() else {
            self.connlib.error = tr!("Pair this computer with it first.").to_string();
            return false;
        };
        let (jobs_tx, jobs_rx) = mpsc::channel();
        let (tx, ctx, loc) = (self.connlib.tx.clone(), self.ctx.clone(), location.to_string());
        self.link.done_with(&link.key, false);
        // (`location` may be a newer address of the paired player than the pairing's)
        let (base, token) = (remote::Link { location: location.to_string(), ..Default::default() }.base(), link.token);
        let door = upnp::split_url(location).map(|(_, port, _)| port).filter(|_| !link.key.is_empty());
        if std::thread::Builder::new().name("connected-library".into()).spawn(move || worker(base, token, door, loc, jobs_rx, tx, ctx)).is_err() {
            return false;
        }
        let _ = jobs_tx.send(Job::Fetch(0, None, link.profile));
        self.connlib.connecting = Some((location.to_string(), jobs_tx));
        true
    }

    /// 2.53: the connection could not be made: it is tried again after a while.
    fn connecting_failed(&mut self, location: &str, error: String) {
        if self.connlib.error != error {
            // (once per reason: it may be tried for hours)
            realhires::applog::warning("Network", &format!("The library of {} could not be used: {error}", self.remote_name(location)));
        }
        self.connlib.asked = false;
        self.connlib.rest.give_up();
        let kept = self.connlib.connected.is_none() && self.state.connected_library == location;
        if kept && worth_asking_again(&error) {
            self.connlib.retry_at = Some(Instant::now() + pause_after(self.connlib.tries, &error));
            self.connlib.tries = self.connlib.tries.saturating_add(1);
        }
        self.connlib.error = error;
    }

    /// 2.53: a song plays, or did until a moment ago: a library that connected by itself waits.
    fn music_on(&mut self) -> bool {
        if self.is_playing() {
            self.connlib.heard = true;
            self.connlib.quiet = None;
            return true;
        }
        let since = *self.connlib.quiet.get_or_insert_with(Instant::now);
        self.connlib.heard && self.now.is_some() && since.elapsed() < QUIET
    }

    /// 2.53: each tick: the app shown again asks at once, a failed connection is made again when
    /// its time has come (not while the app is hidden), and a library that waited opens.
    fn connlib_again(&mut self) {
        let hidden = self.ctx.input(|i| i.viewport().visible()) == Some(false);
        let shown_again = std::mem::replace(&mut self.connlib.hidden, hidden) && !hidden;
        let playing = self.music_on();
        if shown_again {
            if let Some(c) = self.connlib.connected.as_mut() {
                c.next_poll = Instant::now();
            }
            if self.connlib.retry_at.is_some() {
                self.connlib.tries = 0;
                self.connlib.retry_at = Some(Instant::now());
            }
            let c = &self.connlib;
            if c.connected.is_none() && c.connecting.is_none() && c.ready.is_none() && c.retry_at.is_none() {
                self.connect_opened_again(); // Android 1.13: left by itself; 1.14: as chosen in the settings
            }
        }
        self.rest_tick(shown_again);
        if let Some(at) = self.connlib.retry_at.filter(|_| !hidden && self.connlib.connecting.is_none()) {
            let kept = self.state.connected_library.clone();
            if kept.is_empty() || self.connlib.connected.is_some() {
                self.connlib.retry_at = None;
            } else if Instant::now() >= at {
                self.start_connecting(&kept);
            } else {
                self.ctx.request_repaint_after(at - Instant::now());
            }
        }
        if !playing {
            if let Some((location, snap, jobs)) = self.connlib.ready.take() {
                self.enter_connected(location, snap, jobs);
            }
        } else if self.connlib.ready.is_some() {
            self.ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    /// Each frame (and while the window is hidden): the answers of the other computer, the
    /// changes to send, and whether its library changed.
    pub fn connlib_tick(&mut self) {
        if !self.connlib.started {
            self.connlib.started = true;
            self.connect_at_start();
        }
        while let Ok(msg) = self.connlib.rx.try_recv() {
            match msg {
                Msg::Fetched { location, seq, result } => self.connlib_fetched(location, seq, result),
                Msg::Sent { location, result, whose, changes } => {
                    let Some(c) = self.connlib.connected.as_mut().filter(|c| c.location == location) else { continue };
                    match result {
                        Ok(()) => {
                            if c.unsent.is_empty() {
                                c.answered();
                            }
                        }
                        Err(e) => {
                            c.missed(e);
                            c.unsent.push((whose, changes)); // (they are tried one after the other)
                            c.retry_at = Some(Instant::now() + RETRY);
                        }
                    }
                }
            }
        }
        self.connlib_again();
        self.connected_profile_made();
        self.connected_lyrics_tick();
        // 2.55: a phone put away without music leaves the computer it reaches from any network alone,
        // and the connection ends by itself
        let resting = self.connlib.hidden && !self.is_playing();
        let Some(c) = self.connlib.connected.as_mut() else { return };
        if c.retry_at.is_some_and(|t| Instant::now() >= t) {
            c.retry_at = None;
            for (whose, changes) in std::mem::take(&mut c.unsent) {
                c.send_to(whose, changes);
            }
        }
        if resting && !c.key.is_empty() {
            if let Some(t) = c.retry_at {
                self.ctx.request_repaint_after(t.saturating_duration_since(Instant::now()));
            }
            return;
        }
        if !c.fetching && Instant::now() >= c.next_poll {
            c.fetch(Some(c.generation));
        }
        let wait = c.next_poll.saturating_duration_since(Instant::now()).max(Duration::from_millis(200));
        self.ctx.request_repaint_after(wait);
    }

    fn connlib_fetched(&mut self, location: String, seq: u64, result: Result<Option<Snapshot>, String>) {
        if self.connlib.connecting.as_ref().is_some_and(|(l, _)| *l == location) {
            let (_, jobs) = self.connlib.connecting.take().unwrap();
            match result {
                Ok(Some(snap)) => {
                    self.connlib.error.clear();
                    self.connlib.tries = 0;
                    if self.connlib.asked || !self.music_on() {
                        self.enter_connected(location, snap, jobs);
                    } else {
                        self.connlib.ready = Some((location, snap, jobs)); // 2.53: not over the music
                    }
                }
                Ok(None) => self.connecting_failed(&location, connlib::BAD_LIBRARY.to_string()),
                Err(e) => self.connecting_failed(&location, e),
            }
            return;
        }
        let Some(c) = self.connlib.connected.as_mut().filter(|c| c.location == location) else { return };
        c.fetching = false;
        c.next_poll = Instant::now() + if self.connlib.hidden { POLL_HIDDEN } else { POLL };
        match result {
            Err(e) => c.missed(e),
            Ok(None) => {
                if c.unsent.is_empty() {
                    c.answered();
                }
            }
            // a change sent after this was asked for is not in it: the next answer has it
            Ok(Some(_)) if seq < c.last_send => {}
            Ok(Some(snap)) => {
                if c.unsent.is_empty() {
                    c.answered();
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
    pub(crate) fn leave_playing(&mut self) {
        self.flush_listening();
        self.engine.stop();
        self.now = None;
        self.queue = None;
        self.update_next();
    }

    fn enter_connected(&mut self, location: String, snap: Snapshot, jobs: Sender<Job>) {
        self.keep_connected_home(); // (of the library in use until now, before its address changes)
        self.link_moved(&location);
        let host = upnp::split_url(&location).map(|(h, _, _)| h).unwrap_or_default();
        let local = snap.for_host(&host);
        let name = if snap.name.trim().is_empty() { self.remote_name(&location) } else { snap.name.clone() };
        let prefix = prefix_of(&host, snap.media_port);
        let link = self.remote_link(&location).cloned().unwrap_or_default();
        let (key, wanted) = (link.key, link.profile);
        self.leave_playing();
        // 2.53: from one computer's library to another's: this computer's own lists first
        if let Some(c) = self.connlib.connected.take() {
            self.put_own_back(c);
        }
        self.connlib.ready = None;
        self.connlib.retry_at = None;
        // a reading of this computer's folders that runs now is not shown
        self.lib_stop.store(true, Ordering::Relaxed);
        self.lib_again = false;
        let own = Data::of(&self.state);
        let (mirror, history) = new_mirror(&local.plays);
        let own_history = std::mem::replace(&mut self.history, history);
        local.data.put_into(&mut self.state);
        let own_home = remote::Home::of(&self.state);
        link.home.put_into(&mut self.state);
        self.state.connected_library = location.clone();
        for l in &mut self.state.remote_links {
            l.last = l.location == location; // Android 1.14
        }
        self.show_connected_tracks(local.tracks);
        self.connected_home_follows();
        self.autolists.forget_connected(); // 2.59.1
        self.autolists.take_connected(&local.instrumental);
        self.autolists.gen += 1;
        self.history_gen += 1;
        self.likes_gen += 1;
        realhires::applog::info("Network", &format!("Using the library of {name} ({} songs).", self.lib.tracks.len()));
        let mut connected = Connected {
            location,
            key,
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
            misses: 0,
            profiles: vec![],
            profile: String::new(),
            wanted,
            tells_moods: local.moods.is_some(),
            moods_with: self.state.song_moods.clone(),
            making: None,
            tells_audiobooks: local.tells_audiobooks,
            marks: Told::of(&local.instrumental),
            own_home,
        };
        connected.take_profiles(snap.profiles, snap.profile);
        // 2.58: the first time, whose library it is on this device
        let ask = self.connlib.asked && connected.profiles.len() > 1 && connected.wanted.is_empty();
        self.connlib.connected = Some(connected);
        self.connlib.picker = ask;
        self.show_connected_moods(local.moods.unwrap_or_default());
        self.back_to_paused(); // Android 1.13
        self.save_state();
        // 2.53: a connection made by itself leaves the page that is shown, unless it shows
        // something of the library left behind
        let asked = std::mem::take(&mut self.connlib.asked);
        if asked || shows_a_library(&self.page) {
            self.phone.drawer = false;
            self.phone.more = false;
            self.go(Page::Library);
        }
    }

    /// A newer snapshot of the library in use.
    fn refresh_connected(&mut self, snap: Snapshot) {
        let Some(c) = self.connlib.connected.as_mut() else { return };
        // 2.53: the app there was started again and its songs have another port
        c.prefix = prefix_of(&c.host, snap.media_port);
        let local = snap.for_host(&c.host);
        let another = c.profile != snap.profile;
        c.take_profiles(snap.profiles, snap.profile);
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
            self.connected_home_follows();
        }
        if self.state.audiobooks != local.data.audiobooks {
            self.autolists.gen += 1; // (the lists without them are made again)
        }
        let own_moods = std::mem::take(&mut self.state.own_moods);
        local.data.put_into(&mut self.state);
        let (mirror, history) = new_mirror(&local.plays);
        let old = std::mem::replace(&mut self.history, history);
        drop(old);
        let c = self.connlib.connected.as_mut().unwrap();
        let updated = std::mem::replace(&mut c.tells_moods, local.moods.is_some()) != local.moods.is_some();
        c.tells_audiobooks = local.tells_audiobooks;
        c.marks = Told::of(&local.instrumental);
        self.autolists.take_connected(&local.instrumental);
        c.moods_with = local.data.song_moods.clone();
        let moods = local.moods.unwrap_or_default(); // (none any more: an older version was started there)
        if updated || own_moods != local.data.own_moods || moods != *self.moods.map {
            self.show_connected_moods(moods);
        } else {
            // (what is shown already, but `moods_with` counts on it: the choices are in it now)
            self.moods.analysed = Arc::new(moods);
        }
        let c = self.connlib.connected.as_mut().unwrap();
        let _ = std::fs::remove_file(std::mem::replace(&mut c.mirror, mirror));
        c.synced = local.data;
        c.generation = local.generation;
        self.history_gen += 1;
        self.likes_gen += 1;
        self.state_dirty = true;
        // 2.58: a playlist or mood of the other profile is not there any more
        let gone = match &self.page {
            Page::Playlist(id) => self.state.playlist(id).is_none(),
            Page::Mood("mood", m) => !self.mood_choices().contains(m),
            _ => false,
        };
        if another && gone {
            self.go(Page::Library);
        }
    }

    /// 2.58: the moods of the other computer's songs, as they are shown there (none when it does
    /// not tell them), in place of what this computer's analysis found in its own.
    fn show_connected_moods(&mut self, moods: HashMap<String, Mood>) {
        self.leave_moods();
        self.moods.analysed = Arc::new(moods);
        self.moods_changed();
    }

    /// 2.58: the moods as they are shown while another computer's library is in use: as that
    /// computer shows them, and the choices made here since it told them.
    pub(crate) fn connected_moods(&self) -> Option<Arc<HashMap<String, Mood>>> {
        let c = self.connlib.connected.as_ref()?;
        let mut shown = self.moods.analysed.clone();
        for (path, choices) in self.state.song_moods.iter().filter(|(p, now)| c.moods_with.get(*p) != Some(now)) {
            let (path, choices) = (path.clone(), choices.clone());
            let alone = shown.get(&path).map(|m| (path.clone(), m.clone())).into_iter().collect();
            let one = realhires::moods::with_choices(&alone, &[(path, choices)].into(), &self.state.own_moods);
            Arc::make_mut(&mut shown).extend(one);
        }
        Some(shown)
    }

    /// 2.58: whether the moods cannot be changed here, because the computer whose library is in
    /// use has an older version; says so.
    pub(crate) fn moods_elsewhere(&mut self) -> bool {
        let Some(c) = self.connlib.connected.as_ref().filter(|c| !c.tells_moods) else { return false };
        let text = tr!("The moods of {name}'s songs can be changed here once it has version {version} or newer.", name = netshare::short_name(&c.name), version = MOODS_SINCE);
        self.show_note(text.to_string(), String::new());
        true
    }

    /// 2.58: what a new pairing with the paired computer at `location` or with this `udn` keeps:
    /// the profile chosen for it, and Home's pins of its library.
    pub(crate) fn kept_of(&self, location: &str, udn: &str) -> (String, remote::Home) {
        let link = self.state.remote_links.iter().find(|l| l.location == location || (!udn.is_empty() && l.udn == udn));
        link.map(|l| (l.profile.clone(), l.home.clone())).unwrap_or_default()
    }

    /// 2.58: shows the lists of the profile `id` of the other computer, now and whenever its
    /// library is used on this device.
    pub fn choose_connected_profile(&mut self, id: &str) {
        self.connlib.picker = false;
        let Some(c) = self.connlib.connected.as_mut() else { return };
        c.wanted = id.to_string();
        if c.profile != id {
            c.fetch(None);
        }
        let location = c.location.clone();
        if let Some(l) = self.state.remote_links.iter_mut().find(|l| l.location == location) {
            l.profile = id.to_string();
        }
        self.state_dirty = true;
    }

    /// 2.58: Who's Listening? was closed without a choice: the lists shown now stay this device's,
    /// whoever uses that computer later.
    pub(crate) fn keep_connected_profile(&mut self) {
        let now = self.connlib.connected.as_ref().map(|c| c.profile.clone()).unwrap_or_default();
        self.choose_connected_profile(&now);
    }

    /// 2.58: whether the computer whose library is in use can be asked for another profile.
    pub(crate) fn can_add_connected_profile(&self) -> bool {
        self.connlib.connected.as_ref().is_some_and(|c| c.tells_moods && c.profiles.len() < profiles::MAX_PROFILES)
    }

    /// 2.58: a new profile on the computer whose library is in use; it is this device's as soon
    /// as that computer tells it (`connected_profile_made()`).
    pub fn new_connected_profile(&mut self, name: &str) -> Result<(), String> {
        let Some(c) = self.connlib.connected.as_mut() else { return Ok(()) };
        let there = profiles::Profiles { profiles: c.profiles.clone(), ..Default::default() };
        let name = there.check_name(name, "").map_err(crate::profilewin::problem_text)?;
        c.making = Some((name.clone(), Instant::now()));
        c.send(vec![Change::NewProfile { name }]);
        c.next_poll = Instant::now() + MADE_SOON;
        Ok(())
    }

    /// 2.58: the profile that computer was asked to make is there: it is this device's now. Says so
    /// when it does not come.
    fn connected_profile_made(&mut self) {
        let Some(c) = self.connlib.connected.as_mut() else { return };
        let Some((name, since)) = &c.making else { return };
        let same = |p: &&Profile| realhires::pyunicode::casefold(&p.name) == realhires::pyunicode::casefold(name);
        if let Some(id) = c.profiles.iter().find(same).map(|p| p.id.clone()) {
            c.making = None;
            self.choose_connected_profile(&id);
        } else if since.elapsed() > MADE_LATE {
            let text = tr!("{name} did not make the profile “{profile}”. Try again when it can be reached.", name = netshare::short_name(&c.name), profile = name).to_string();
            c.making = None;
            self.show_note(text, String::new());
        } else {
            c.next_poll = c.next_poll.min(Instant::now() + MADE_SOON);
        }
    }

    /// Back to this computer's own library.
    pub fn disconnect_library(&mut self) {
        self.forget_paused();
        self.leave_connected(false);
    }

    /// (`by_itself`: Android 1.13, `connidle.rs`)
    pub(crate) fn leave_connected(&mut self, by_itself: bool) {
        // 2.55.1 (the user's ask of 2026-12-26, "VPN auto disconnects when disconnecting from
        // windows library"): the connection made for it ends too, unless songs play there (Play On)
        let key = self.remote_link(&self.state.connected_library).map(|l| l.key.clone()).unwrap_or_default();
        self.leave_library(by_itself);
        // (nor while songs are downloaded from there: it ends after the last one)
        if !self.engine.on_computer() && !self.downloads_from(&key) {
            self.link.done_with(&key, true);
        }
    }

    fn leave_library(&mut self, by_itself: bool) {
        self.connlib.connecting = None;
        self.connlib.error.clear();
        self.connlib.retry_at = None;
        self.connlib.ready = None;
        self.connlib.asked = false;
        self.connlib.tries = 0;
        self.connlib.rest.over();
        self.connlib.rest.give_up();
        self.state.connected_library.clear();
        if self.connlib.connected.is_none() {
            self.state_dirty = true; // (this computer's library was never left: its music goes on)
            return;
        }
        // the play of the song heard until now goes to the other computer first
        self.leave_playing();
        self.keep_connected_home();
        let Some(c) = self.connlib.connected.take() else { return };
        realhires::applog::info("Network", &format!("Back to this computer's library from {}'s.", c.name));
        self.put_own_back(c);
        let tracks = Library::open(None).map(|l| l.tracks()).unwrap_or_default();
        let tracks = self.with_wiki_genres(tracks);
        self.lib = LibView::new(tracks).keeping(&mut self.lib).hiding(&self.state.hidden_albums);
        self.covers.library_changed(&self.lib.albums);
        self.covers.prefetch(&self.lib.albums);
        self.history_gen += 1;
        self.likes_gen += 1;
        self.save_state();
        self.update_library();
        let stays = by_itself && (!shows_a_library(&self.page) || matches!(&self.page, Page::Network(_)));
        if !stays {
            self.go(Page::Library);
        }
    }

    /// This computer's own likes, dislikes, playlists and play history, in place of those of the
    /// library left.
    fn put_own_back(&mut self, c: Connected) {
        for (whose, changes) in &c.unsent {
            // the last changes, if the other computer answers now
            let _ = c.jobs.send(Job::Send(whose.clone(), changes.clone()));
        }
        self.connlib.picker = false;
        self.connlib.song = None;
        c.own.put_into(&mut self.state);
        c.own_home.put_into(&mut self.state);
        self.autolists.gen += 1;
        self.load_moods(); // 2.58
        self.moods_changed();
        let mirror_lib = std::mem::replace(&mut self.history, c.own_history);
        drop(mirror_lib);
        let _ = std::fs::remove_file(&c.mirror);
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
        if changes.iter().any(|c| matches!(c, Change::OwnMood { .. } | Change::DeleteOwnMood { .. } | Change::SongMoods { .. })) {
            // 2.58: what the analysis there makes of it is worth seeing soon
            c.next_poll = c.next_poll.min(Instant::now() + MOODS_BACK);
        }
        c.send(changes);
    }

    /// A play heard here of a song of the connected library (already in the mirror).
    pub(crate) fn connected_play(&mut self, track: &Track, started: f64, seconds: f64) {
        if !self.connlib.owns(&track.path) {
            return;
        }
        let play = play_of(track, started, seconds, self.play_place());
        let Some(c) = self.connlib.connected.as_mut() else { return };
        if let Some(change) = connlib::plays_change(&[play]) {
            c.send(vec![change]);
        }
    }

    /// What player.json keeps: this computer's own likes, dislikes and playlists while
    /// another computer's library is in use (and Home's pins of that library with its pairing).
    pub(crate) fn state_to_save(&self) -> std::borrow::Cow<'_, realhires::playerstate::PlayerState> {
        match &self.connlib.connected {
            Some(c) => {
                let mut s = self.state.clone();
                let home = remote::Home::of(&s).by_code();
                if let Some(l) = s.remote_links.iter_mut().find(|l| l.location == c.location) {
                    l.home = home;
                }
                c.own.put_into(&mut s);
                c.own_home.put_into(&mut s);
                std::borrow::Cow::Owned(s)
            }
            None => std::borrow::Cow::Borrowed(&self.state),
        }
    }

    // ------------------------------------------------- the computer with the songs ---

    /// What the paired server offers of this library: while it is shared (and this computer
    /// uses its own library).
    pub(crate) fn library_offer(&self) -> Option<Offer> {
        if !self.offers_library() {
            return None;
        }
        let server = self.net.server.as_ref().filter(|s| !s.is_media_only())?;
        let data = Data::of(&self.state);
        let (list, in_use) = (&self.profiles.list, self.profile_in_use());
        let (profiles, profile) = if list.enabled { (list.profiles.clone(), in_use) } else { (vec![], String::new()) };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        server.port.hash(&mut h); // 2.53: the songs' addresses hold it
        self.lib.gen.hash(&mut h);
        self.remote.songs_gen.hash(&mut h);
        self.moods_key().hash(&mut h); // 2.58 (while songs are analysed, once it is done)
        let instrumental = self.instrumental_told(); // 2.59.1
        (instrumental.is_some(), self.autolists.gen).hash(&mut h);
        for p in &profiles {
            (&p.id, &p.name, &p.colour, &p.picture).hash(&mut h);
        }
        let songs_generation = remote::generation(h.clone());
        self.history_gen.hash(&mut h);
        profile.hash(&mut h);
        data.hash_into(&mut h);
        Some(Offer {
            generation: remote::generation(h),
            media_port: server.port,
            data,
            history: self.history.as_ref().map(|l| l.path.clone()),
            moods: Some([self.moods.map.clone(), self.moods.analysed.clone()]),
            instrumental,
            profiles,
            profile,
            songs_generation,
        })
    }

    /// Changes another computer made to this library (likes, dislikes, playlists, moods, plays);
    /// 2.58: to the lists of the profile `whose` ("": of the one in use).
    pub(crate) fn apply_library_changes(&mut self, whose: &str, changes: &[Change]) {
        if self.connlib.connected.is_some() {
            return;
        }
        for c in changes {
            if let Change::NewProfile { name } = c {
                self.add_profile_from_afar(name);
            }
        }
        let Some(songs) = self.remote.hub.as_ref().map(|h| h.songs()) else { return };
        let path_of = |code: &str| songs.path_of(code).map(str::to_string);
        let (mut here, mut its) = (changes.to_vec(), vec![]);
        if !whose.is_empty() && whose != self.profile_in_use() {
            // (2.59: a song is an audiobook for every profile, which the one in use keeps)
            (here, its) = here.into_iter().partition(|c| matches!(c, Change::Audiobook { .. }));
        }
        if !its.is_empty() {
            self.apply_to_profile(whose, &its, &path_of);
        }
        let applied = connlib::apply(&here, &mut self.state, &path_of);
        if !applied.plays.is_empty() {
            if let Some(h) = &self.history {
                h.add_plays(&applied.plays);
            }
            self.history_gen += 1;
        }
        if applied.audiobooks {
            self.autolists.gen += 1;
        }
        if applied.changed {
            self.likes_gen += 1;
            self.save_state();
        }
        if applied.moods {
            for (old, new) in &applied.renamed_moods {
                self.mood_renamed(old, new);
            }
            for name in &applied.deleted_moods {
                self.mood_deleted(name);
            }
            self.moods_changed();
        }
    }

    /// 2.58: a paired device made a profile here. Profiles are turned on for the first one: what
    /// this computer has becomes its user's own profile, and stays in use.
    fn add_profile_from_afar(&mut self, name: &str) {
        self.set_profiles_on(true);
        if let Err(e) = self.add_profile(name) {
            realhires::applog::warning("Profiles", &format!("A paired device asked for a new profile: {e}"));
        }
    }

    /// 2.58: ... of a profile that is not in use on this computer now.
    fn apply_to_profile(&mut self, whose: &str, changes: &[Change], path_of: &dyn Fn(&str) -> Option<String>) {
        if self.profiles.list.get(whose).is_none() {
            realhires::applog::warning("Network", "A paired device changed the lists of a profile that is not there any more; nothing was changed.");
            return;
        }
        let mut plays = vec![];
        let changed = profiles::change_state(whose, |state| {
            let applied = connlib::apply(changes, state, path_of);
            plays = applied.plays;
            applied.changed
        });
        if let Err(e) = changed {
            realhires::applog::warning("Network", &format!("What a paired device changed in another profile's lists could not be saved: {e}"));
        }
        if let Some(h) = self.history.as_ref().filter(|_| !plays.is_empty()) {
            h.add_plays_of(&profiles::plays_key(whose), &plays);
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
        // (2.55.1: not as the first thing of a menu)
        if ui.min_rect().height() > 1.0 {
            crate::popmenu::sep(ui);
        }
        let text = tr!("Tags, lyrics and covers are edited on {name}.", name = realhires::netshare::short_name(&c.name));
        if crate::phone::is_phone(ui.ctx()) {
            crate::popmenu::note(ui, &text); // (in a phone's pop-out, APK 1.2)
        } else {
            ui.label(RichText::new(text).weak());
        }
        true
    }

    // ------------------------------------------------------------------ the bar ---

    /// The bar above every page, in every layout, while another computer's library is in use
    /// (or being connected to, or could not be): its name, Disconnect, and what to check while it
    /// cannot be reached. A phone has a line of its own (`phone_connected_bar()`).
    pub fn connected_bar(&mut self, ui: &mut Ui, pal: &Palette) {
        enum Act {
            Leave,
            Connect(String),
            Pair(String),
        }
        let c = &self.connlib;
        let at = match (&c.connected, c.ready_at(), c.connecting()) {
            (Some(u), _, _) => u.location.clone(),
            (None, Some(l), _) | (None, None, Some(l)) => l.to_string(),
            _ => self.state.connected_library.clone(),
        };
        let name = match &c.connected {
            Some(u) => u.name.clone(),
            None if at.is_empty() => String::new(),
            None => self.remote_name(&at),
        };
        let trying = c.waiting() || (c.connecting().is_some() && c.connected.is_none() && !c.error.is_empty());
        let mut error = String::new();
        let mut buttons: Vec<(&str, Act)> = vec![];
        let mut who = String::new();
        let own = tr!("Use This Computer's Library");
        let text = if let Some(u) = &c.connected {
            if !u.error.is_empty() {
                error = self.connected_error(&u.name, &u.error, true);
            } else {
                error = realhires::i18n::tr_text(self.link_trouble()); // 2.55: no song gets through
            }
            if let Some(p) = u.profile() {
                who = tr!("Profile: {name}…", name = p.name).to_string();
            } else if self.can_add_connected_profile() {
                who = tr!("Add Profile").to_string();
            }
            buttons.push((tr!("Disconnect"), Act::Leave));
            tr!("Using the library of {name}.", name = name).to_string()
        } else if c.ready_at().is_some() {
            buttons.push((tr!("Open Now"), Act::Connect(at)));
            buttons.push((own, Act::Leave));
            tr!("The library of {name} is ready. It opens when the music stops.", name = name).to_string()
        } else if trying {
            error = self.connected_error(&name, &c.error, true);
            if c.connecting().is_none() {
                buttons.push((tr!("Try Now"), Act::Connect(at)));
            }
            buttons.push((own, Act::Leave));
            tr!("The library of {name} cannot be used yet.", name = name).to_string()
        } else if c.connecting().is_some() {
            buttons.push((tr!("Cancel"), Act::Leave));
            tr!("Connecting to the library of {name}…", name = name).to_string()
        } else if !c.error.is_empty() {
            error = self.connected_error(&name, &c.error, false);
            if c.error == remote::NOT_PAIRED && !at.is_empty() {
                buttons.push((tr!("Pair Again…"), Act::Pair(at)));
            } else if !at.is_empty() {
                buttons.push((tr!("Try Again"), Act::Connect(at)));
            }
            buttons.push((own, Act::Leave));
            if name.is_empty() {
                tr!("The other computer's library could not be used.").to_string()
            } else {
                tr!("The library of {name} could not be used.", name = name).to_string()
            }
        } else if let Some(why) = c.rest.left {
            buttons.push((tr!("Connect"), Act::Connect(at)));
            // Android 1.13 (a tablet)
            match why {
                Left::Start => tr!("Not connected to {name}.", name = name).to_string(),
                Left::Idle(_) => format!("{} {}", tr!("Disconnected from {name}.", name = name), why.text()),
            }
        } else {
            return;
        };
        let mut act = None;
        ui.horizontal_wrapped(|ui| {
            crate::icons::paint(ui.painter(), egui::Rect::from_center_size(ui.cursor().min + egui::vec2(9.0, 10.0), egui::vec2(16.0, 16.0)), crate::icons::Icon::Computer, pal.accent);
            ui.add_space(22.0);
            ui.label(RichText::new(text).color(pal.text).strong());
            if !error.is_empty() {
                ui.label(RichText::new(error).color(pal.accent));
            }
            if !who.is_empty() {
                let r = ui.button(who).on_hover_text(tr!("Whose likes, playlists, moods and history are used."));
                self.connlib.profile_button = Some(r.rect);
                if r.clicked() {
                    self.connlib.picker = true; // 2.58
                }
            }
            for (label, what) in buttons {
                if ui.button(label).clicked() {
                    act = Some(what);
                }
            }
        });
        match act {
            Some(Act::Leave) => self.disconnect_library(),
            Some(Act::Connect(at)) => self.connect_library(&at),
            Some(Act::Pair(at)) => self.pair_again(&at),
            None => {}
        }
    }

    /// 2.53: why the other computer's library cannot be used now, and that the app keeps trying.
    fn connected_error(&self, name: &str, error: &str, trying: bool) -> String {
        let mut text = self.reach_error(name, error);
        if trying {
            text.push(' ');
            text.push_str(tr!("The app keeps trying."));
        }
        text
    }

    /// Whether the bar above the pages is shown.
    pub fn connected_bar_shown(&self) -> bool {
        let c = &self.connlib;
        c.connected.is_some() || c.connecting().is_some() || c.ready.is_some() || c.waiting() || !c.error.is_empty() || c.rest.left.is_some()
    }

    /// The bar's panel (called by `ui()` before the page).
    pub(crate) fn connected_panel(&mut self, ui: &mut Ui, pal: &Palette) {
        if !self.connected_bar_shown() {
            return;
        }
        if crate::phone::is_phone(ui.ctx()) {
            return self.phone_connected_bar(ui, pal);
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
        // (2.55: one paired by a code is known by the player found at the same address)
        let found = self.remote.players.iter().find(|p| same(&p.location)).map(|p| p.udn.clone()).filter(|u| !u.is_empty());
        let link = self.state.remote_links.iter().find(|l| (l.key.is_empty() && same(&l.location)) || found.as_ref() == Some(&l.udn)).map(|l| l.location.clone());
        match link {
            Some(player) => self.connect_button(ui, pal, &player),
            None => {
                let player = self.remote.players.iter().find(|p| same(&p.location)).map(|p| p.location.clone());
                ui.label(
                    RichText::new(tr!(
                        "To use this library as this computer's own, with its playlists and likes, pair this computer with it: choose it under Your devices on the Network page."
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
        let phone = crate::phone::is_phone(ui.ctx());
        ui.horizontal(|ui| {
            if using {
                let text = if phone { tr!("This phone uses this library now.") } else { tr!("This computer uses this library now.") };
                ui.label(RichText::new(text).color(pal.secondary));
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
            let text = if phone {
                tr!("Shows its songs, playlists and likes on every page here, as on that computer; what you change is saved there. Disconnect brings this phone's library back.")
            } else {
                tr!("Shows its songs, playlists and likes on every page here, as on that computer; what you change is saved there. Disconnect brings this computer's library back.")
            };
            ui.label(RichText::new(text).color(pal.secondary).small());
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
