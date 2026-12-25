//! 2.53: Play On a paired computer, as the user asked on 2026-12-25 ("I want to play songs on my
//! pc via apk"; core `playthere.rs`): this copy's side of it.
//!
//! `playon::Remote` holds either a network player or such a computer (`playon::Target`); this is
//! the thread behind the second.  The queue stays here: the computer gets the song to play and
//! the ones that follow (`Player::update_next()` → `Engine::set_following()`), so they follow
//! each other there as its own songs do, with its own equalizer, DSP chain and ReplayGain, and it
//! plays on while this app sleeps.  Every `POLL` it says which of them plays, and the player here
//! goes along (`Event::Started` for each song it went on to, `Player::followed_there()`).
//!
//! A computer that cannot be reached for a while (a phone changes networks) is asked again for
//! `PATIENCE`, with what it was last asked to do; then, or when something else is played on it,
//! the song goes on here, paused where it was (`Player::play_on_tick()`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use realhires::musiclib::Track;
use realhires::playthere::{Doing, Item, Order, Report, Request, Trouble};
use realhires::remote::{self, Link};
use realhires::{applog, connlib, link, netshare, playthere, upnp};

use crate::audio::Event;
use crate::player::{NowPlaying, Player};
use crate::playon::{base_for, Cmd, State, POLL};

/// How long a computer that does not answer is asked again before the songs play here again.
pub const PATIENCE: Duration = Duration::from_secs(45);
/// The same for one that says that nothing listens there: the app was closed on it.
pub const CLOSED: Duration = Duration::from_secs(4);
/// How long the app there may take to begin with the songs it has accepted.
const BEGIN: Duration = Duration::from_secs(15);
/// How many songs of a session are remembered (those before the one that plays too: Previous
/// can be pressed there).
const REMEMBER: usize = 400;

/// A paired computer the songs can play on.
#[derive(Clone, Debug, PartialEq)]
pub struct Computer {
    pub name: String,
    pub location: String,
    pub udn: String,
    pub token: String,
    /// 2.55: its key when it is reached from any network (`linkctl.rs`), else ""
    pub key: String,
}

impl Computer {
    pub fn of(link: &Link) -> Computer {
        let host = || upnp::split_url(&link.location).map(|(h, _, _)| h).unwrap_or_default();
        Computer {
            name: if link.name.trim().is_empty() { host() } else { netshare::short_name(&link.name).to_string() },
            location: link.location.clone(),
            udn: link.udn.clone(),
            token: link.token.clone(),
            key: link.key.clone(),
        }
    }

    pub fn base(&self) -> String {
        Link { location: self.location.clone(), ..Default::default() }.base()
    }
}

/// `path` as it is sent: a song of the computer's own library by its code, any other by where
/// it can be fetched from (`mine`: the start of the addresses of this copy's media server).
fn item_of(id: u64, path: &str, track: Option<&Track>, media: &netshare::Server, mine: &str, theirs: &(String, u16), door: bool) -> Item {
    let track = track.cloned().unwrap_or_default();
    if upnp::is_network_path(path) {
        // (2.55: the doors of all computers reached from any network are on this device)
        let there = upnp::split_url(path).is_some_and(|(h, port, _)| h == theirs.0 && (!door || port == theirs.1));
        return Item {
            id,
            code: if there { connlib::code_of_url(path).unwrap_or_default() } else { String::new() },
            file: String::new(),
            url: path.to_string(),
            art: upnp::art_of(path).unwrap_or_default(),
            track,
        };
    }
    let (song, cover) = media.offer(path);
    let file = std::path::Path::new(path).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    Item { id, code: String::new(), file, url: format!("{mine}{song}"), art: format!("{mine}{cover}"), track }
}

/// What the computer is still to be told: only the newest of each kind counts.
#[derive(Default)]
struct Pending {
    load: Option<(u64, String, Option<Track>, f64, bool)>,
    next: Option<(u64, Vec<(u64, String, Option<Track>)>)>,
    paused: Option<bool>,
    seek: Option<f64>,
    volume: Option<f64>,
    stop: bool,
}

impl Pending {
    fn take_in(&mut self, c: Cmd) {
        match c {
            Cmd::Load { token, path, track, start, paused } => {
                *self = Pending { load: Some((token, path, track, start, paused)), volume: self.volume, ..Default::default() };
            }
            Cmd::Next(after, songs) => self.next = Some((after, songs)),
            Cmd::Pause | Cmd::Resume => {
                let paused = matches!(c, Cmd::Pause);
                match self.load.as_mut() {
                    Some(l) => l.4 = paused,
                    None => self.paused = Some(paused),
                }
            }
            Cmd::Seek(s) => match self.load.as_mut() {
                Some(l) => l.3 = s,
                None => self.seek = Some(s),
            },
            Cmd::Stop => *self = Pending { stop: true, volume: self.volume, ..Default::default() },
            Cmd::VolumeTo(v) => self.volume = Some(v),
            Cmd::Volume(_) => {} // (this copy's own volume is not the computer's)
        }
    }

    fn is_empty(&self) -> bool {
        self.load.is_none() && self.next.is_none() && self.paused.is_none() && self.seek.is_none() && self.volume.is_none() && !self.stop
    }
}

/// The thread's side of the session.
struct Session {
    to: Computer,
    base: String,
    /// the address of the computer
    theirs: (String, u16),
    mine: String,
    media: netshare::Server,
    name: String,
    seq: u64,
    /// the songs the computer has, in order: the one that plays, those before and after it
    list: Vec<(u64, String)>,
    /// a song was sent and is not over
    loaded: bool,
    sent_at: Instant,
    /// the computer's reports name this session
    seen: bool,
    told: String,
}

impl Session {
    fn order(&mut self, order: Order) -> Result<(), Trouble> {
        self.seq += 1;
        remote::play_on(&self.base, &self.to.token, &Request { session: self.name.clone(), seq: self.seq, order })
    }

    fn items(&self, songs: &[(u64, String, Option<Track>)]) -> Vec<Item> {
        songs.iter().map(|(id, path, track)| item_of(*id, path, track.as_ref(), &self.media, &self.mine, &self.theirs, !self.to.key.is_empty())).collect()
    }

    fn index(&self, id: u64) -> Option<usize> {
        self.list.iter().position(|(i, _)| *i == id)
    }

    /// Tells the computer the first thing of `p` it is still to be told.  Err: it could not be
    /// told, so it stays in `p` when the computer is only away.
    fn tell(&mut self, p: &mut Pending) -> Result<(), Trouble> {
        if let Some((token, path, track, at, paused)) = p.load.clone() {
            let mut songs = vec![(token, path, track)];
            let mut following = p.next.is_none();
            if let Some((_, next)) = p.next.as_ref().filter(|(after, _)| *after == token) {
                songs.extend(next.iter().take(playthere::MAX_ITEMS - 1).cloned());
                following = true;
            }
            self.order(Order::Load { items: self.items(&songs), at, paused })?;
            self.list = songs.into_iter().map(|(id, path, _)| (id, path)).collect();
            self.loaded = true;
            self.sent_at = Instant::now();
            p.load = None;
            if following {
                p.next = None;
            }
            return Ok(());
        }
        if p.stop {
            p.stop = false;
            if self.loaded {
                self.loaded = false;
                self.list.clear();
                self.order(Order::Stop)?;
            }
            return Ok(());
        }
        if let Some((after, songs)) = p.next.as_ref() {
            // songs after one that no longer plays: the player here says what follows anew
            let at = self.index(*after).filter(|_| self.loaded);
            let same = at.is_some_and(|i| self.list[i + 1..].iter().map(|s| &s.1).eq(songs.iter().map(|s| &s.1)));
            if let (Some(i), false) = (at, same) {
                let songs: Vec<_> = songs.iter().take(playthere::MAX_ITEMS).cloned().collect();
                self.order(Order::Next { after: *after, items: self.items(&songs) })?;
                self.list.truncate(i + 1);
                self.list.extend(songs.into_iter().map(|(id, path, _)| (id, path)));
                let old = self.list.len().saturating_sub(REMEMBER).min(i);
                self.list.drain(..old);
            }
            p.next = None;
            return Ok(());
        }
        if let Some(s) = p.seek {
            if self.loaded {
                self.order(Order::Seek(s))?;
            }
            p.seek = None;
            return Ok(());
        }
        if let Some(paused) = p.paused {
            if self.loaded {
                self.order(if paused { Order::Pause } else { Order::Resume })?;
            }
            p.paused = None;
            return Ok(());
        }
        if let Some(v) = p.volume {
            self.order(Order::Volume(v))?;
            p.volume = None;
        }
        Ok(())
    }

    /// What the computer says it does, into `state`.  Err: the songs play here again, why.
    fn hear(&mut self, r: Report, state: &Mutex<State>, touched: u64) -> Result<(), String> {
        let mut s = state.lock().unwrap();
        if s.touched != touched {
            return Ok(()); // the user did something meanwhile: the next answer knows it
        }
        s.volume = Some((r.volume, r.volume_fixed));
        if !self.loaded {
            return Ok(());
        }
        if r.session != self.name {
            if self.seen || self.sent_at.elapsed() > BEGIN {
                return Err(format!("Something else is played on the computer {} now, so the songs play here again.", self.to.name));
            }
            return Ok(());
        }
        self.seen = true;
        if r.seq < self.seq {
            return Ok(());
        }
        let Some(now) = self.index(r.id) else { return Ok(()) };
        if s.token != r.id {
            let before = self.index(s.token);
            // every song it went over to since, so the player here goes along
            let from = before.filter(|b| *b < now).map(|b| b + 1).unwrap_or(now);
            for (id, path) in self.list[from..=now].iter() {
                s.events.push(Event::Started { token: *id, path: path.clone() });
            }
            s.token = r.id;
            s.path = self.list[now].1.clone();
        }
        let (token, path) = self.list[now].clone();
        let trouble = if r.trouble.is_empty() { String::new() } else { format!("{} {}", r.id, r.trouble) };
        let new_trouble = !trouble.is_empty() && trouble != self.told;
        self.told = trouble;
        match r.doing {
            Doing::Playing => {
                s.position = r.position;
                s.since = Some(Instant::now());
                s.paused = false;
            }
            Doing::Paused => {
                s.position = r.position;
                s.since = None;
                s.paused = true;
            }
            Doing::Ended => {
                self.loaded = false;
                s.since = None;
                s.events.push(if r.trouble.is_empty() {
                    Event::Ended { token, path, chained: false, end: Default::default() }
                } else {
                    Event::Failed { token, path, message: r.trouble, entry: String::new() }
                });
                return Ok(());
            }
            Doing::Nothing => {}
        }
        if new_trouble {
            // it goes on with the next song by itself
            s.notes.push(r.trouble);
        }
        Ok(())
    }
}

/// This device's songs, lent to the computers it is linked with for as long as this lives.
struct Lent;

impl Lent {
    fn new(port: u16) -> Lent {
        link::lend(port);
        Lent
    }
}

impl Drop for Lent {
    fn drop(&mut self) {
        link::lend(0);
    }
}

pub(crate) fn worker(to: Computer, media: netshare::Server, rx: Receiver<Cmd>, state: Arc<Mutex<State>>, stop: Arc<AtomicBool>) {
    let base = to.base();
    let theirs = upnp::split_url(&base).map(|(h, port, _)| (h, port)).unwrap_or_default();
    // 2.55: it fetches this device's songs through its own connection
    let linked = !to.key.is_empty();
    let _lent = linked.then(|| Lent::new(media.port));
    let mut me = Session {
        mine: base_for(&base, &media),
        base,
        theirs,
        media,
        name: remote::new_session(),
        seq: 0,
        list: vec![],
        loaded: false,
        sent_at: Instant::now(),
        seen: false,
        told: String::new(),
        to,
    };
    let mut pending = Pending::default();
    let mut next_poll = Instant::now();
    // since when it cannot be reached
    let mut away: Option<Instant> = None;
    let give_up = |sentence: String, why: &str| {
        applog::warning("Play On", &format!("{sentence}\n{why}"));
        state.lock().unwrap().gone = sentence;
    };
    loop {
        let mut over = stop.load(Ordering::SeqCst);
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(c) => pending.take_in(c),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => over = true,
        }
        while let Ok(c) = rx.try_recv() {
            pending.take_in(c);
        }
        if over {
            // once: a computer that does not answer now plays the songs it has
            let _ = me.tell(&mut Pending { stop: true, ..Default::default() });
            return;
        }
        let due = Instant::now() >= next_poll;
        // while it is away it is asked again only when a question is due
        if away.is_some() && !due {
            continue;
        }
        let mut result = Ok(());
        while result.is_ok() && !pending.is_empty() {
            let load = pending.load.as_ref().map(|l| (l.0, l.1.clone()));
            result = me.tell(&mut pending);
            if let (Err(Trouble::Refused(why)), Some((token, path))) = (&result, load) {
                pending.load = None;
                pending.next = None;
                if why == remote::NO_SUCH_SONG {
                    // only this song: the queue goes on
                    applog::warning("Play On", &format!("{path}: {why}"));
                    let mut s = state.lock().unwrap();
                    if s.token == token {
                        s.events.push(Event::Failed { token, path, message: why.clone(), entry: String::new() });
                    }
                    result = Ok(());
                }
            }
        }
        if result.is_ok() && due {
            let touched = state.lock().unwrap().touched;
            match remote::play_on_report(&me.base, &me.to.token) {
                Ok(r) => {
                    if let Err(why) = me.hear(r, &state, touched) {
                        return give_up(why, "");
                    }
                }
                Err(e) => result = Err(e),
            }
        }
        if due || result.is_err() {
            next_poll = Instant::now() + POLL;
        }
        match result {
            Ok(()) => away = None,
            // not paired any more, not controlled, or an older version: it says why
            Err(Trouble::Refused(why)) => return give_up(why.clone(), &why),
            Err(Trouble::Away(why, closed)) => {
                let since = *away.get_or_insert_with(Instant::now);
                if since.elapsed() > if closed { CLOSED } else { PATIENCE } {
                    return give_up(format!("The computer {} no longer answers, so the songs play here again.", me.to.name), &why);
                }
            }
        }
    }
}

impl Player {
    /// The paired computers the songs can play on (not the phones, which are only sent songs).
    pub fn computers(&self) -> Vec<Computer> {
        self.state.remote_links.iter().filter(|l| !l.phone).map(Computer::of).collect()
    }

    /// The songs that follow the one playing, for a computer they play on: as the queue here
    /// would play them, repeat and shuffle included.
    pub(crate) fn following(&self) -> Vec<(String, Option<Track>)> {
        let Some(q) = self.queue.as_ref() else { return vec![] };
        let mut ahead = q.clone();
        (0..playthere::FOLLOWING).map_while(|_| ahead.next(true)).map(|p| (p.clone(), self.lib.track(&p).cloned())).collect()
    }

    /// The computer the songs play on went over to another one of them: the queue here goes
    /// along (its next song, the one before when Previous was pressed there, or another).
    pub(crate) fn followed_there(&mut self, token: u64, path: String) {
        if let Some(q) = self.queue.as_mut() {
            let mut ahead = q.clone();
            if ahead.next(true).as_deref() == Some(path.as_str()) {
                *q = ahead;
            } else if q.previous_song() == Some(path.as_str()) {
                q.previous();
            } else {
                q.cross_to(&path);
            }
        }
        self.now = Some(NowPlaying { token, path: path.clone(), active: true });
        self.fail_streak = 0;
        if !upnp::is_network_path(&path) {
            self.state.last_path = path;
            self.state_dirty = true;
        }
        self.update_next();
    }
}
