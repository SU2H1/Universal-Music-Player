//! Music on the local network (2.13, issue #13 item 10), the third batch: a paired remote
//! between copies of this app, as foobar2000 lets a copy be controlled from elsewhere.
//!
//! * The controlled player: while Settings → Network → Let paired computers control this
//!   player (`remote_control`) is on, `remote_tick()` runs `remote::Server` with a
//!   `remote::Hub`, gives the hub the library's songs (made in a thread after the library
//!   changed) and twice a second what is playing, and carries out the commands it received.
//!   Settings → Network shows the pairing code (Pair a Computer…) and the paired computers,
//!   each with Remove; the pairings are kept in player.json as `remote_paired` (only the
//!   tokens' SHA-256).
//! * The controlling copy: the Network page lists the players found (searched with the
//!   libraries, `remote::find_players`) and those paired before (`PlayerState::remote_links`);
//!   a player's page (`remote_key()`) pairs with the code it shows, then shows what it plays
//!   with Previous / Play / Pause / Next, the position and the volume, its Up Next (play one
//!   now, remove one), and a search of its library (Play, Play Next, Add to Queue).  Every
//!   request runs in one worker thread per player, in order; its state is asked for every
//!   second while the page is shown.

use std::collections::HashMap;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use realhires::remote::{self, Command, Found, Hub, Link, Player as RemotePlayer, Status};
use realhires::{netshare, tr, upnp};

use crate::icons::Icon;
use crate::look::{self, Palette};
use crate::player::{Page, Player};

/// 2.29: the texts of the phone's page (`remote::PAGE_TEXTS` and the server's sentences),
/// each with what the app shows for it.
pub fn page_texts() -> Vec<(String, String)> {
    remote::PAGE_TEXTS.iter().chain(remote::SENTENCES.iter()).map(|t| (t.to_string(), realhires::i18n::tr_text(t))).collect()
}

/// The start of a Network page key that is a player to control.
pub const REMOTE_PREFIX: &str = "remote\u{1f}";
/// How often a shown player is asked what it plays.
pub(crate) const POLL: Duration = Duration::from_millis(1000);
/// How often the controlled player tells the hub what it plays.
const PUBLISH: Duration = Duration::from_millis(500);
/// At most this many players are kept.
pub(crate) const MAX_LINKS: usize = 20;

/// The Network page key of the player whose description is at `location`.
pub fn remote_key(location: &str) -> String {
    format!("{REMOTE_PREFIX}{location}")
}

pub(crate) enum Job {
    Pair(String, String, String),
    Status(String),
    Command(String, Command),
    Search(String, String),
    Cover(String, String),
}

enum Msg {
    Started(Result<remote::Server, String>),
    Built(u64, remote::Songs),
    Paired(String, Result<(String, String, String), String>),
    Status(String, Result<Status, String>),
    Done(String, Result<(), String>),
    Found(String, Result<Found, String>),
    Cover(String, String, Option<egui::ColorImage>),
}

/// The page of one player to control.
pub struct View {
    /// what it plays, and when that was heard
    pub status: Option<(Status, Instant)>,
    /// why the last request failed (empty: it answered)
    pub error: String,
    /// it said this computer is not paired (any more)
    pub not_paired: bool,
    pub code: String,
    pub pair_error: String,
    pub pairing: bool,
    pub query: String,
    pub found: Option<Result<Found, String>>,
    pub searching: bool,
    /// the cover of the song it plays: (code, picture)
    pub cover: Option<(String, Option<egui::TextureHandle>)>,
    pub(crate) asking: bool,
    pub(crate) asked: Option<Instant>,
    /// the position while the slider is dragged
    pub(crate) seeking: Option<f64>,
    pub(crate) jobs: mpsc::Sender<Job>,
}

pub struct RemoteCtl {
    // ---- the controlled player
    pub hub: Option<Arc<Hub>>,
    pub server: Option<remote::Server>,
    /// why the server could not start
    pub error: String,
    starting: bool,
    pub(crate) songs_gen: Option<u64>,
    building: Option<u64>,
    pub(crate) next_check: Instant,
    next_publish: Instant,
    /// the last news of pairing for Settings → Network ("… is paired.")
    pub notice: String,
    /// 2.55: the code or that news is new, and the page scrolls to it: on a phone it can stand
    /// below what shows
    reveal: Option<Instant>,
    /// the tests: the server's ports
    pub config: Option<remote::Config>,
    /// 2.29: the language the phone's page was last given its texts in
    page_language: &'static str,
    /// 2.29: the phone's address as Settings → Network showed it last (for the tests)
    pub phone_address: Option<String>,
    // ---- the controlling copy
    /// the players found at the last search of the Network page
    pub players: Vec<RemotePlayer>,
    pub views: HashMap<String, View>,
    my_id: Option<String>,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
}

impl Default for RemoteCtl {
    fn default() -> RemoteCtl {
        let (tx, rx) = mpsc::channel();
        RemoteCtl {
            hub: None,
            server: None,
            error: String::new(),
            starting: false,
            page_language: "",
            phone_address: None,
            songs_gen: None,
            building: None,
            next_check: Instant::now(),
            next_publish: Instant::now(),
            notice: String::new(),
            reveal: None,
            config: None,
            players: vec![],
            views: HashMap::new(),
            my_id: None,
            tx,
            rx,
        }
    }
}

/// "1:05" for 65 seconds.
pub(crate) fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn decode(png: &[u8]) -> Option<egui::ColorImage> {
    let rgba = image::load_from_memory(png).ok()?.to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

fn worker(base: String, location: String, jobs: mpsc::Receiver<Job>, tx: mpsc::Sender<Msg>, ctx: egui::Context) {
    while let Ok(job) = jobs.recv() {
        let msg = match job {
            Job::Pair(code, name, id) => Msg::Paired(location.clone(), remote::pair(&base, &code, &name, &id)),
            Job::Status(token) => Msg::Status(location.clone(), remote::status(&base, &token)),
            Job::Command(token, c) => Msg::Done(location.clone(), remote::command(&base, &token, &c)),
            Job::Search(token, q) => Msg::Found(location.clone(), remote::search(&base, &token, &q)),
            Job::Cover(token, code) => {
                let png = remote::cover(&base, &token, &code).unwrap_or_default();
                Msg::Cover(location.clone(), code, decode(&png))
            }
        };
        if tx.send(msg).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

impl Player {
    /// This copy's id when it pairs with a player (the same at every start).
    pub(crate) fn remote_id(&mut self) -> String {
        self.remote
            .my_id
            .get_or_insert_with(|| {
                realhires::netshare::udn_for(&format!("remote-controller|{}|{}", realhires::netshare::computer_name(), realhires::store::data_dir().display()))
            })
            .clone()
    }

    /// The pairing with the player at `location` (or of the same device).
    pub fn remote_link(&self, location: &str) -> Option<&Link> {
        let udn = self.remote.players.iter().find(|p| p.location == location).map(|p| p.udn.clone()).unwrap_or_default();
        self.state.remote_links.iter().find(|l| l.location == location || (!udn.is_empty() && l.udn == udn))
    }

    /// 2.53: the paired player answered at `location`: its pairing keeps that address from now on
    /// (it was found again with another one).
    pub(crate) fn link_moved(&mut self, location: &str) {
        // (2.55: the door of a computer reached from any network stays where it is, `linkctl.rs`)
        let Some(old) = self.remote_link(location).filter(|l| l.key.is_empty()).map(|l| l.location.clone()).filter(|l| l != location) else { return };
        if let Some(l) = self.state.remote_links.iter_mut().find(|l| l.location == old) {
            l.location = location.to_string();
            self.state_dirty = true;
        }
        if self.state.connected_library == old {
            self.state.connected_library = location.to_string();
        }
    }

    /// The name of the player at `location`, for its page's title.
    pub fn remote_name(&self, location: &str) -> String {
        if let Some(key) = crate::phonesend::usb_of(location) {
            return self.phones.usb_name(key); // 2.45: a phone on a USB cable
        }
        if let Some(p) = self.remote.players.iter().find(|p| p.location == location) {
            if !p.name.is_empty() {
                return p.name.clone();
            }
        }
        if let Some(l) = self.remote_link(location) {
            if !l.name.is_empty() {
                return l.name.clone();
            }
        }
        upnp::split_url(location).map(|(h, _, _)| h).unwrap_or_default()
    }

    pub(crate) fn remote_view(&mut self, location: &str) -> &mut View {
        if !self.remote.views.contains_key(location) {
            let (jobs, rx) = mpsc::channel();
            let base = Link { location: location.to_string(), ..Default::default() }.base();
            let (loc, tx, ctx) = (location.to_string(), self.remote.tx.clone(), self.ctx.clone());
            let _ = std::thread::Builder::new().name("remote-player".into()).spawn(move || worker(base, loc, rx, tx, ctx));
            self.remote.views.insert(
                location.to_string(),
                View {
                    status: None,
                    error: String::new(),
                    not_paired: false,
                    code: String::new(),
                    pair_error: String::new(),
                    pairing: false,
                    query: String::new(),
                    found: None,
                    searching: false,
                    cover: None,
                    asking: false,
                    asked: None,
                    seeking: None,
                    jobs,
                },
            );
        }
        self.remote.views.get_mut(location).unwrap()
    }

    /// Asks the player at `location` to do `c` (then what it plays now).
    pub fn remote_send(&mut self, location: &str, c: Command) {
        let Some(token) = self.remote_link(location).map(|l| l.token.clone()) else { return };
        let v = self.remote_view(location);
        // what the page shows changes at once; the next answer says what really happened
        if let Some((s, _)) = v.status.as_mut() {
            match &c {
                Command::PlayPause if s.song.is_some() => s.playing = !s.playing,
                Command::Volume(x) => s.volume = *x,
                Command::Seek(x) => s.position = *x,
                _ => {}
            }
        }
        let _ = v.jobs.send(Job::Command(token.clone(), c));
        let _ = v.jobs.send(Job::Status(token));
        v.asking = true;
        v.asked = Some(Instant::now());
    }

    /// Sends the code typed on the player's page.
    pub fn remote_pair(&mut self, location: &str) {
        let name = self.share_name();
        let id = self.remote_id();
        let v = self.remote_view(location);
        let code: String = v.code.chars().filter(|c| c.is_ascii_digit()).collect();
        if code.len() != 6 {
            v.pair_error = tr!("Type the six digits the other player shows.").to_string();
            return;
        }
        v.pair_error.clear();
        v.pairing = true;
        let _ = v.jobs.send(Job::Pair(code, name, id));
    }

    pub fn remote_search(&mut self, location: &str) {
        let Some(token) = self.remote_link(location).map(|l| l.token.clone()) else { return };
        let v = self.remote_view(location);
        let q = v.query.trim().to_string();
        if q.is_empty() {
            v.found = None;
            return;
        }
        v.searching = true;
        let _ = v.jobs.send(Job::Search(token, q));
    }

    /// Forgets the pairing with the player at `location` on this computer.
    pub fn remote_forget(&mut self, location: &str) {
        if self.connlib.connected.as_ref().is_some_and(|c| c.location == location) || self.state.connected_library == location {
            self.disconnect_library(); // 2.16: its library is no longer used here either
        }
        let (udn, key) = self.remote_link(location).map(|l| (l.udn.clone(), l.key.clone())).unwrap_or_default();
        self.link.leave(&key);
        self.state.remote_links.retain(|l| l.location != location && (udn.is_empty() || l.udn != udn));
        self.remote.views.remove(location);
        self.save_state();
    }

    /// Removes the pairing with a device here: it is let in no more.
    pub(crate) fn remote_unpair(&mut self, id: &str) {
        self.state.remote_paired.retain(|p| p.id != id);
        if let Some(h) = &self.remote.hub {
            h.forget(id);
        }
        self.link_check_now();
        self.save_state();
    }

    /// The hub of this copy, made when it is first needed.
    pub(crate) fn remote_hub(&mut self) -> Arc<Hub> {
        if let Some(h) = &self.remote.hub {
            return h.clone();
        }
        let h = Hub::new(&self.share_name(), self.state.remote_paired.clone());
        let ctx = self.ctx.clone();
        h.set_waker(move || ctx.request_repaint());
        self.remote.hub = Some(h.clone());
        self.remote.page_language = ""; // (its page gets the texts at the next tick)
        h
    }

    /// Every frame (also while the window is hidden): the answers of the players and of
    /// the server's threads, the commands received, and what this player plays.
    pub fn remote_tick(&mut self) {
        while let Ok(msg) = self.remote.rx.try_recv() {
            self.remote_message(msg);
        }
        // 2.29: the phone's page speaks the app's language
        let lang = realhires::i18n::language();
        if let Some(h) = self.remote.hub.as_ref().filter(|_| self.remote.page_language != lang) {
            h.set_page_texts(lang, page_texts());
            self.remote.page_language = lang;
        }
        let commands = self.remote.hub.as_ref().map(|h| h.take_commands()).unwrap_or_default();
        for c in commands {
            self.remote_command(c);
        }
        self.play_here_tick(); // 2.53: the songs of a paired phone that plays them here
        // 2.16: changes a connected computer made to this library
        let changes = self.remote.hub.as_ref().map(|h| h.take_changes()).unwrap_or_default();
        if !changes.is_empty() {
            self.apply_library_changes(&changes);
        }
        self.phones_tick(); // 2.43: the phones songs are copied to
        self.tray_tick(); // Android 1.7: the same over a USB cable
        self.receive_tick(); // 2.43: songs, playlists, likes and dislikes from a computer
        let events = self.remote.hub.as_ref().map(|h| h.take_events()).unwrap_or_default();
        for e in events {
            self.remote.reveal = Some(Instant::now());
            match e {
                remote::Event::Paired(p) => {
                    self.remote.notice = if self.scanner.cfg.remote_control {
                        tr!("{name} is paired and can control this player now.", name = p.name).to_string()
                    } else if self.scanner.cfg.receive_songs && !self.scanner.cfg.share_library {
                        // 2.43: a phone that only receives songs
                        tr!("{name} is paired and can copy songs to this phone now.", name = p.name).to_string()
                    } else {
                        // 2.16: paired while only the library is shared
                        tr!("{name} is paired and can use this library now.", name = p.name).to_string()
                    };
                    if let Some(h) = &self.remote.hub {
                        self.state.remote_paired = h.paired();
                    }
                    if !p.key.is_empty() {
                        self.remote.notice.clear();
                        self.link_admitted(&p.name); // 2.55: from any network
                    }
                    self.save_state();
                }
                remote::Event::CodeDropped => {
                    self.remote.notice = tr!("The code was typed wrong five times, so it no longer works. Choose Pair a Computer… for a new one.").to_string();
                }
            }
        }
        if let (Some(h), true) = (&self.remote.hub, self.remote.server.is_some()) {
            if Instant::now() >= self.remote.next_publish {
                self.remote.next_publish = Instant::now() + PUBLISH;
                let status = self.remote_status();
                h.set_status(status);
            }
        }
        if Instant::now() < self.remote.next_check {
            return;
        }
        self.remote.next_check = Instant::now() + Duration::from_secs(2);
        // 2.16: the server also runs while the library is shared, for the connected library
        if !self.remote_serves() {
            self.remote.error.clear();
            if let Some(s) = self.remote.server.take() {
                let _ = std::thread::Builder::new().name("remote-stop".into()).spawn(move || s.stop());
            }
            if let Some(h) = &self.remote.hub {
                h.cancel_code();
                h.inbox().set(None);
            }
            self.receiving.closed();
            return;
        }
        let name = self.share_name();
        let hub = self.remote_hub();
        if hub.name() != name {
            hub.set_name(&name);
        }
        hub.set_control(self.scanner.cfg.remote_control);
        // 2.55: a library that is not shared is used only by the devices paired by a code
        hub.set_linked_only(!self.scanner.cfg.share_library);
        let offer = self.library_offer();
        hub.set_opening(offer.is_none() && self.offers_library() && self.net.share_error.is_empty());
        if hub.offer() != offer {
            hub.set_offer(offer);
        }
        self.receive_open(&hub); // 2.43
        // the library's songs, made again in a thread when it changed
        let gen = self.lib.gen;
        if self.remote.songs_gen != Some(gen) && self.remote.building != Some(gen) && self.lib_progress.is_none() {
            self.remote.building = Some(gen);
            let tracks = self.lib.tracks.clone();
            let (tx, ctx) = (self.remote.tx.clone(), self.ctx.clone());
            let _ = std::thread::Builder::new().name("remote-songs".into()).spawn(move || {
                let _ = tx.send(Msg::Built(gen, remote::Songs::new(&tracks)));
                ctx.request_repaint();
            });
        }
        let private = !self.remote_shown();
        if let Some(s) = self.remote.server.take_if(|s| s.is_private() != private) {
            let _ = std::thread::Builder::new().name("remote-stop".into()).spawn(move || s.stop());
        }
        if self.remote.server.is_none() && !self.remote.starting && self.remote.error.is_empty() {
            self.remote.starting = true;
            let cfg = self.remote.config.clone().unwrap_or_default();
            let (tx, ctx) = (self.remote.tx.clone(), self.ctx.clone());
            let _ = std::thread::Builder::new().name("remote-start".into()).spawn(move || {
                let started = if private { remote::Server::start_private(cfg, hub) } else { remote::Server::start(cfg, hub) };
                let _ = tx.send(Msg::Started(started));
                ctx.request_repaint();
            });
        }
    }

    fn remote_message(&mut self, msg: Msg) {
        match msg {
            Msg::Started(result) => {
                self.remote.starting = false;
                match result {
                    Ok(server) if self.remote_serves() && server.is_private() != self.remote_shown() => {
                        realhires::applog::info("Remote", &format!("Paired computers can control this player (port {}).", server.port));
                        self.remote.server = Some(server);
                        self.remote.error.clear();
                    }
                    Ok(server) => {
                        let _ = std::thread::Builder::new().name("remote-stop".into()).spawn(move || server.stop());
                    }
                    Err(e) => {
                        realhires::applog::warning("Remote", &e);
                        self.remote.error = e;
                    }
                }
            }
            Msg::Built(gen, songs) => {
                self.remote.building = None;
                if let Some(h) = &self.remote.hub {
                    h.set_songs(songs);
                    self.remote.songs_gen = Some(gen);
                }
            }
            Msg::Paired(location, result) => {
                let found_name = self.remote_name(&location);
                let v = self.remote_view(&location);
                v.pairing = false;
                match result {
                    Ok((token, name, udn)) => {
                        v.code.clear();
                        v.not_paired = false;
                        v.error.clear();
                        v.asked = None;
                        let name = if name.is_empty() { found_name } else { name };
                        self.state.remote_links.retain(|l| l.location != location && (udn.is_empty() || l.udn != udn));
                        // 2.43: a phone (it receives songs) is asked what it has right away
                        let phone = self.remote.players.iter().any(|p| p.location == location && p.receives);
                        self.phones.forget_answer(&location);
                        self.state.remote_links.insert(0, Link { name, location, udn, token, phone, key: String::new() });
                        self.state.remote_links.truncate(MAX_LINKS);
                        self.save_state();
                    }
                    Err(e) => v.pair_error = realhires::i18n::tr_text(&e),
                }
            }
            Msg::Status(location, result) => {
                let v = self.remote_view(&location);
                v.asking = false;
                match result {
                    Ok(s) => {
                        v.error.clear();
                        v.not_paired = false;
                        let code = s.song.as_ref().map(|x| x.code.clone()).unwrap_or_default();
                        let new_cover = v.cover.as_ref().map(|(c, _)| c != &code).unwrap_or(true);
                        v.status = Some((s.clone(), Instant::now()));
                        if new_cover {
                            v.cover = Some((code.clone(), None));
                            if !code.is_empty() {
                                if let Some(token) = self.remote_link(&location).map(|l| l.token.clone()) {
                                    let _ = self.remote_view(&location).jobs.send(Job::Cover(token, code));
                                }
                            }
                        }
                        self.link_moved(&location);
                        // the name it has now
                        if let Some(l) = self.state.remote_links.iter_mut().find(|l| l.location == location) {
                            if !s.name.is_empty() && l.name != s.name {
                                l.name = s.name.clone();
                                self.state_dirty = true;
                            }
                        }
                    }
                    Err(e) => self.remote_failed(&location, e),
                }
            }
            Msg::Done(location, result) => {
                if let Err(e) = result {
                    self.remote_failed(&location, e);
                }
            }
            Msg::Found(location, result) => {
                let not_paired = matches!(&result, Err(e) if e == remote::NOT_PAIRED);
                let v = self.remote_view(&location);
                v.searching = false;
                v.found = Some(result);
                if not_paired {
                    self.remote_failed(&location, remote::NOT_PAIRED.to_string());
                }
            }
            Msg::Cover(location, code, picture) => {
                let ctx = self.ctx.clone();
                let v = self.remote_view(&location);
                if v.cover.as_ref().is_some_and(|(c, _)| *c == code) {
                    let tex = picture.map(|p| ctx.load_texture(format!("remote-cover-{code}"), p, egui::TextureOptions::LINEAR));
                    v.cover = Some((code, tex));
                }
            }
        }
    }

    pub(crate) fn remote_failed(&mut self, location: &str, e: String) {
        if e == remote::NOT_PAIRED {
            // the pairing was removed there: pair again
            if self.remote_link(location).is_some_and(|l| !l.key.is_empty()) {
                // 2.55: by a new code, on the Network page
                let name = netshare::short_name(&self.remote_name(location)).to_string();
                self.remote_forget(location);
                self.link.adding = true;
                self.link.error = tr!("{name} no longer accepts this device. Pair them again.", name = name).to_string();
                if matches!(&self.page, Page::Network(k) if *k == remote_key(location)) {
                    self.go(Page::Network(String::new()));
                }
                return;
            }
            self.state.remote_links.retain(|l| l.location != location);
            self.save_state();
            let v = self.remote_view(location);
            v.not_paired = true;
            v.status = None;
            return;
        }
        let name = self.remote_name(location);
        let v = self.remote_view(location);
        if v.error != e {
            let _ = realhires::applog::warning("Network", &format!("{name}: {e}")); // (2.53: the page says what to check)
        }
        v.error = e;
    }

    /// What this player plays, for the hub.
    fn remote_status(&self) -> Status {
        let now = self.now.as_ref().filter(|n| n.active);
        let song = now.map(|n| match self.lib.track(&n.path) {
            Some(t) => remote::Song::of(t),
            None => remote::Song { code: realhires::netshare::song_hash(&n.path), ..Default::default() },
        });
        let (up_next, count) = match &self.queue {
            Some(q) if now.is_some() => {
                let list = q.up_next(remote::MAX_UP_NEXT);
                let songs = list
                    .iter()
                    .map(|p| match self.lib.track(p) {
                        Some(t) => remote::Song::of(t),
                        None => remote::Song { code: realhires::netshare::song_hash(p), ..Default::default() },
                    })
                    .collect();
                (songs, q.upcoming_count())
            }
            _ => (vec![], 0),
        };
        Status {
            name: String::new(),
            playing: self.is_playing(),
            position: if now.is_some() { self.engine.position().unwrap_or(0.0) } else { 0.0 },
            song,
            volume: self.state.volume,
            volume_fixed: self.scanner.cfg.bit_perfect,
            up_next,
            up_next_count: count,
        }
    }

    /// Carries out a command another computer sent.
    fn remote_command(&mut self, c: Command) {
        let paths = self.remote.hub.as_ref().map(|h| h.paths_of(c.codes())).unwrap_or_default();
        let active = self.now.as_ref().is_some_and(|n| n.active);
        match c {
            Command::PlayPause => {
                if self.now.is_some() {
                    self.toggle_play();
                }
            }
            Command::Next if active => self.next(),
            Command::Previous if active => self.previous(),
            Command::Seek(s) if self.now.is_some() => self.seek(s),
            Command::Volume(v) => self.set_volume(v),
            Command::Jump(i) if active => self.jump_up_next(i),
            Command::Remove(i) => self.remove_from_up_next(i),
            Command::Play { codes, start, name } => {
                let first = self.remote.hub.as_ref().and_then(|h| h.paths_of(&codes[start.min(codes.len() - 1)..][..1]).into_iter().next());
                let name = if name.trim().is_empty() { "Queue".to_string() } else { name };
                self.play_list(paths, first.as_deref(), &name);
            }
            Command::PlayNext(_) => self.queue_songs(&paths, true),
            Command::AddToQueue(_) => self.queue_songs(&paths, false),
            _ => {}
        }
        self.remote.next_publish = Instant::now(); // tell the other computer at once
    }

    /// The sentence about being controlled, for Settings → Network.
    /// 2.16: whether the paired server runs (to be controlled, or for the connected library).
    pub fn remote_serves(&self) -> bool {
        self.remote_shown() || self.linked()
    }

    /// 2.55: whether the local network sees the paired server; for devices paired by a code alone
    /// it answers only what comes in through their connection.
    fn remote_shown(&self) -> bool {
        self.scanner.cfg.remote_control || self.shares_library() || self.scanner.cfg.receive_songs
    }

    /// 2.16: whether paired computers may use this library as their own.
    pub(crate) fn offers_library(&self) -> bool {
        (self.scanner.cfg.share_library || self.linked()) && self.connlib.connected.is_none()
    }

    /// ...those on the local network too.
    fn shares_library(&self) -> bool {
        self.scanner.cfg.share_library && self.connlib.connected.is_none()
    }

    /// 2.43: another address was typed or a phone's Receive songs turned on: `remote_tick()`
    /// starts or stops the server at the next frame.
    pub fn remote_check_now(&mut self) {
        self.remote.next_check = Instant::now();
    }

    pub fn remote_state_text(&self) -> String {
        if !self.scanner.cfg.remote_control {
            let mut text = tr!("Other computers cannot control this player.").to_string();
            if self.shares_library() {
                text.push(' ');
                text.push_str(tr!("Computers paired here can use this library as their own: on them, choose Use This Library on the Network page."));
            }
            return text;
        }
        if !self.remote.error.is_empty() {
            return realhires::i18n::tr_text(&self.remote.error);
        }
        match &self.remote.server {
            None => tr!("Getting ready to be controlled…").to_string(),
            Some(s) => tr!(
                "Paired computers can control this player. On another computer with this app, open Network: this player is listed under Players to control, or add it there by this computer's address, {address}.",
                address = s.address()
            )
            .to_string(),
        }
    }

    /// Settings → Network: being controlled, the pairing code and the paired computers.
    pub fn remote_settings(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.add_space(12.0);
        ui.label(RichText::new(tr!("Control from another computer")).font(look::title(15.0)).color(pal.text));
        ui.add_space(4.0);
        ui.label(RichText::new(self.remote_state_text()).color(pal.secondary));
        // 2.29 (issue #13 item 26): a phone's browser is a remote too, at this address
        if let Some(address) = self.remote.server.as_ref().filter(|_| self.scanner.cfg.remote_control).map(|s| s.page_address()) {
            ui.add_space(6.0);
            ui.label(
                RichText::new(tr!(
                    "From a phone on the same network: open this address in its browser, choose Pair a Computer… here and type the code on the phone."
                ))
                .color(pal.secondary),
            );
            ui.horizontal(|ui| {
                ui.label(RichText::new(address.as_str()).font(look::title(16.0)).color(pal.accent));
                if ui.small_button(tr!("Copy")).on_hover_text(tr!("Copies the address")).clicked() {
                    ui.ctx().copy_text(address.clone());
                }
            });
            self.remote.phone_address = Some(address);
        } else {
            self.remote.phone_address = None;
        }
        self.pairing_part(ui, pal);
    }

    /// The pairing code (Pair a Computer…), the last news of pairing and the paired computers,
    /// for Settings → Network and (2.43) a phone's Network page.
    pub fn pairing_part(&mut self, ui: &mut Ui, pal: &Palette) {
        let hub = self.remote.hub.clone().filter(|_| self.remote.server.as_ref().is_some_and(|s| !s.is_private()));
        // (news from while another page was open does not move this one)
        let reveal = self.remote.reveal.take().is_some_and(|t| t.elapsed() < Duration::from_secs(5));
        let top = ui.cursor().min;
        if let Some(h) = &hub {
            ui.add_space(6.0);
            match h.code() {
                Some((code, left)) => {
                    let shown = format!("{} {}", &code[..3], &code[3..]);
                    ui.label(RichText::new(shown).font(look::title(30.0)).color(pal.accent));
                    let minutes = left.as_secs().div_ceil(60).max(1);
                    // 2.43: a phone that only receives songs is listed under Phones
                    let only_receives = self.scanner.cfg.receive_songs && !self.scanner.cfg.remote_control && !self.shares_library();
                    let how = if only_receives {
                        tr!(
                            "On the computer, open Network, choose “{name}” under Phones, and type this code. It works for {minutes} more minutes, once.",
                            name = h.name(),
                            minutes = minutes
                        )
                    } else {
                        tr!(
                            "On the other computer or phone, open Network, choose “{name}” and type this code. It works for {minutes} more minutes, once.",
                            name = h.name(),
                            minutes = minutes
                        )
                    };
                    ui.label(RichText::new(how).color(pal.secondary));
                    if ui.button(tr!("Cancel")).clicked() {
                        h.cancel_code();
                    }
                    ui.ctx().request_repaint_after(Duration::from_secs(1));
                }
                None => {
                    if ui.button(tr!("Pair a Computer…")).clicked() {
                        h.new_code();
                        self.remote.notice.clear();
                        self.remote.reveal = Some(Instant::now());
                    }
                }
            }
        }
        if !self.remote.notice.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(self.remote.notice.clone()).color(pal.accent));
        }
        if reveal {
            ui.scroll_to_rect(egui::Rect::from_min_max(top, egui::pos2(ui.max_rect().right(), ui.min_rect().bottom())), None);
        }
        // (2.55: those paired by a code stand with it, `link_part()`)
        if self.state.remote_paired.iter().any(|p| p.key.is_empty()) {
            ui.add_space(8.0);
            ui.label(RichText::new(tr!("Paired computers")).strong().color(pal.text));
            let mut remove = None;
            for p in self.state.remote_paired.iter().filter(|p| p.key.is_empty()) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr!("{name} · paired on {date}", name = p.name, date = p.since)).color(pal.text));
                    if ui.small_button(tr!("Remove")).clicked() {
                        remove = Some(p.id.clone());
                    }
                });
            }
            if let Some(id) = remove {
                self.remote_unpair(&id);
            }
        }
    }

    /// The Network page's list of the players to control (found, or paired before). On a phone
    /// (2.53) only those to pair with: the paired ones stand above it (`phone_libraries()`).
    pub fn remote_players_list(&mut self, ui: &mut Ui, pal: &Palette) {
        let phone = crate::phone::is_phone(ui.ctx());
        let own = self.remote.server.as_ref().map(|s| s.udn().to_string()).unwrap_or_default();
        let mut rows: Vec<(String, String, bool)> = vec![];
        for p in &self.remote.players {
            // (2.43: a phone that only receives songs is under Phones, `phonesend.rs`)
            if (!own.is_empty() && p.udn == own) || !p.plays {
                continue;
            }
            let link = self.state.remote_links.iter().find(|l| l.location == p.location || (!p.udn.is_empty() && l.udn == p.udn));
            // (2.55: one reached from any network is asked at its door)
            let at = link.filter(|l| !l.key.is_empty()).map_or(&p.location, |l| &l.location);
            rows.push((at.clone(), p.name.clone(), link.is_some()));
        }
        for l in &self.state.remote_links {
            let found = self.remote.players.iter().any(|p| p.location == l.location || (!l.udn.is_empty() && p.udn == l.udn));
            if !found && !l.phone && !rows.iter().any(|(loc, _, _)| *loc == l.location) {
                rows.push((l.location.clone(), l.name.clone(), true));
            }
        }
        if phone {
            let any = rows.iter().any(|(_, _, paired)| *paired);
            rows.retain(|(_, _, paired)| !*paired);
            if rows.is_empty() && any {
                return;
            }
        }
        ui.add_space(16.0);
        let title = if phone { tr!("Computers to pair with") } else { tr!("Players to control") };
        ui.label(RichText::new(title).font(look::title(17.0)).color(pal.text));
        ui.add_space(6.0);
        if rows.is_empty() && phone {
            let text = if self.net.searching { tr!("Looking for computers…") } else { tr!("No computer was found. Add it by its address, which its Settings → Network shows.") };
            ui.label(RichText::new(text).color(pal.secondary));
            return;
        }
        if rows.is_empty() {
            ui.label(
                RichText::new(tr!(
                    "No player to control was found. On the other computer, turn on Settings → Network → Share my library on the local network (to use its library here) or Let paired computers control this player."
                ))
                .color(pal.secondary),
            );
            return;
        }
        let mut open = None;
        let w = ui.available_width().min(720.0);
        for (i, (location, name, paired)) in rows.iter().enumerate() {
            let host = upnp::split_url(location).map(|(h, _, _)| h).unwrap_or_default();
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 44.0), egui::Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                ui.painter().rect_filled(rect, egui::CornerRadius::same(6), pal.row_hover);
            } else if i % 2 == 1 {
                ui.painter().rect_filled(rect, egui::CornerRadius::same(6), pal.zebra);
            }
            let p = ui.painter_at(rect);
            crate::icons::paint(&p, egui::Rect::from_center_size(egui::pos2(rect.left() + 20.0, rect.center().y), egui::vec2(20.0, 20.0)), if phone { Icon::Computer } else { Icon::Speaker }, pal.accent);
            let shown = if name.is_empty() { host.clone() } else { name.clone() };
            let shown = if phone { netshare::short_name(&shown).to_string() } else { shown };
            p.text(egui::pos2(rect.left() + 42.0, rect.top() + 13.0), egui::Align2::LEFT_CENTER, &shown, look::text(13.5), pal.text);
            let what = if *paired { tr!("Paired") } else { tr!("Not paired yet") };
            // (2.55: no address for one that is reached from any network)
            let linked = self.state.remote_links.iter().any(|l| !l.key.is_empty() && l.location == *location);
            let under = if linked { what.to_string() } else { format!("{what} · {host}") };
            p.text(egui::pos2(rect.left() + 42.0, rect.top() + 31.0), egui::Align2::LEFT_CENTER, under, look::text(11.5), pal.secondary);
            if resp.clicked() {
                open = Some(location.clone());
            }
        }
        if let Some(loc) = open {
            self.go(Page::Network(remote_key(&loc)));
        }
    }
}

/// The remote's pages and lists keep only addresses on the local network.
pub fn is_remote_key(key: &str) -> Option<&str> {
    key.strip_prefix(REMOTE_PREFIX).filter(|l| upnp::is_local_url(l))
}
