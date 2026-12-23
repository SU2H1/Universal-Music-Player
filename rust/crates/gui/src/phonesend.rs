//! 2.43: songs, playlists, lyrics files, likes and dislikes copied to a phone (the user's ask of
//! 2026-12-22: "seamless file transfer via app to apk (as an example, what songs are not
//! transferred, only transfer songs that aren't there, transfer playlist etc)").  The phone's
//! side is `phonereceive.rs`; comparing, sending and the rules are `realhires::transfer`.
//!
//! * The Network page lists the phones that receive songs under Phones (`phones_list()`): those
//!   its search found, also as the router of this computer's network (the phone's hotspot or USB
//!   tethering), and those paired before.
//! * A phone's page (`phone_page()`, key [`phone_key`]) pairs with the code the phone shows, then
//!   asks what it has and compares it with the library in a thread ([`plan`]): the songs that are
//!   not there, by album, and the playlists, each with a tick box.  Everything is ticked when it
//!   fits on the phone, else nothing.
//! * 2.45 (the user's ask of 2026-12-23, "Make it work via just normal usb connection instead of
//!   using network stuff"): a phone in its USB mode "File transfer" is found when it is plugged in
//!   (`phones_watch()`), is listed first, needs no pairing and has a row at the foot of the sidebar
//!   until its page was opened.  Its location is [`usb_location`]; what is behind it is
//!   `realhires::phoneusb`.
//! * Copy to Phone sends them in a thread (`phone_send()`), one transfer at a time; it goes on
//!   while other pages are used, with a row at the foot of the sidebar (`jobs.rs`).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, CornerRadius, Rect, RichText, Sense, Ui};
use realhires::fix::fmt_bytes;
use realhires::i18n::tr_text;
use realhires::musiclib::Track;
use realhires::phoneusb::{self, cable, Plugged};
use realhires::remote::{self, Link};
use realhires::transfer::{self, Inventory, Order, Step, Summary};
use realhires::{n_, tr, upnp};

use crate::icons::{self, Icon};
use crate::jobs::{Job, JobKind};
use crate::library_pages::back_link;
use crate::look::{self, Palette};
use crate::pages::{elided, pill};
use crate::player::{count, plural, Page, Player};

/// The start of a Network page key that is a phone.
pub const PHONE_PREFIX: &str = "phone\u{1f}";
/// The room left on the phone after everything is copied (`transfer` refuses a song sooner).
const KEEP_FREE: u64 = 200 * 1024 * 1024;
/// How often a shown page looks whether the library, playlists or marks changed.
const CHECK: Duration = Duration::from_secs(1);
const ROW: f32 = 34.0;

/// The Network page key of the phone whose description is at `location`.
pub fn phone_key(location: &str) -> String {
    format!("{PHONE_PREFIX}{location}")
}

/// Only addresses on the local network and phones on a USB cable.
pub fn is_phone_key(key: &str) -> Option<&str> {
    key.strip_prefix(PHONE_PREFIX).filter(|l| upnp::is_local_url(l) || usb_of(l).is_some())
}

const USB: &str = "usb:";
/// How often a phone that is locked, or whose app has not made its list yet, is asked again while
/// its page shows.
const ASK_AGAIN: Duration = Duration::from_secs(4);
/// Without an answer for this long the page says that it may take a while (Windows' driver stops
/// for minutes when files changed on the phone).
const SLOW: Duration = Duration::from_secs(20);

/// The location of a phone on a USB cable.
pub fn usb_location(key: &str) -> String {
    format!("{USB}{key}")
}

/// The phone's key when `location` is one on a USB cable.
pub fn usb_of(location: &str) -> Option<&str> {
    location.strip_prefix(USB).filter(|k| !k.is_empty())
}

/// How a phone is reached.
enum Way {
    /// its address and the token of the pairing
    Net(String, String),
    /// its key, and this computer's name
    Usb(String, String),
}

impl Way {
    fn inventory(&self) -> Result<Inventory, String> {
        match self {
            Way::Net(base, token) => transfer::inventory(base, token),
            Way::Usb(key, _) => cable::inventory(key),
        }
    }

    fn send(&self, order: &Order, stop: &AtomicBool, report: &mut (dyn FnMut(Step) + Send)) -> (Summary, Result<(), String>) {
        match self {
            Way::Net(base, token) => transfer::send(base, token, order, stop, report),
            Way::Usb(key, name) => cable::send(key, name, order, stop, report),
        }
    }
}

fn number(n: usize) -> String {
    realhires::stats::thousands(n as i64)
}

fn size(t: &Track) -> u64 {
    t.size.max(0) as u64
}

// --------------------------------------------------------------- what to copy ---

/// Songs of one album that are not on the phone.
#[derive(Clone, Debug, PartialEq)]
pub struct AlbumRow {
    pub title: String,
    pub artist: String,
    pub songs: Vec<Track>,
    pub bytes: u64,
    /// title, artist and song titles in lower case, for the search
    text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListRow {
    pub id: String,
    pub name: String,
    /// its songs that are in the library here
    pub songs: Vec<String>,
    /// those that are not on the phone at all
    pub missing: Vec<String>,
    /// whether the phone has a playlist of this name, and how many songs that would gain
    pub there: bool,
    pub gains: usize,
    /// a month's For You playlist, which the phone's app makes of its own songs: not ticked
    /// until the user does
    pub mix: bool,
}

/// This computer's library beside a phone's.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// the songs compared, and how many of them are on the phone
    pub mine: usize,
    pub there: HashMap<String, String>,
    pub albums: Vec<AlbumRow>,
    /// the missing songs' sizes, by path
    pub missing: HashMap<String, u64>,
    pub lists: Vec<ListRow>,
    /// songs whose like or dislike the phone would gain, on the phone or not
    pub likes: Vec<String>,
    pub dislikes: Vec<String>,
    /// songs on the phone whose lyrics file here is missing there
    pub lyrics: usize,
}

/// Compares the library with what the phone has (in a thread: it reads folders for lyrics).
pub fn plan(tracks: &[Track], playlists: &[(String, String, Vec<String>)], liked: &[String], disliked: &[String], phone: &Inventory) -> Plan {
    let mine: Vec<Track> = tracks.iter().filter(|t| !upnp::is_network_path(&t.path)).cloned().collect();
    let there = transfer::compare(&mine, &phone.songs);
    let mut albums: Vec<AlbumRow> = vec![];
    let mut index: HashMap<(String, String), usize> = HashMap::new();
    let mut missing = HashMap::new();
    for t in mine.iter().filter(|t| !there.contains_key(&t.path)) {
        missing.insert(t.path.clone(), size(t));
        let artist = if t.album_artist.trim().is_empty() { &t.artist } else { &t.album_artist };
        // (songs without an album are together, whoever sings them)
        let key = if t.album.trim().is_empty() { (String::new(), String::new()) } else { (t.album.to_lowercase(), artist.to_lowercase()) };
        let i = *index.entry(key).or_insert_with(|| {
            let artist = if t.album.trim().is_empty() { String::new() } else { artist.clone() };
            albums.push(AlbumRow { title: t.album.clone(), artist, songs: vec![], bytes: 0, text: String::new() });
            albums.len() - 1
        });
        albums[i].bytes += size(t);
        albums[i].songs.push(t.clone());
    }
    for a in &mut albums {
        a.songs.sort_by_cached_key(|t| (t.disc, t.track, t.title.to_lowercase(), t.path.clone()));
        a.text = format!("{}\n{}", a.title, a.artist).to_lowercase();
        for t in &a.songs {
            a.text.push('\n');
            a.text.push_str(&format!("{}\n{}", t.title, t.artist).to_lowercase());
        }
    }
    albums.sort_by_cached_key(|a| (a.title.trim().is_empty(), a.artist.to_lowercase(), a.title.to_lowercase()));
    let known: HashSet<&str> = mine.iter().map(|t| t.path.as_str()).collect();
    let lists = playlists
        .iter()
        .map(|(id, name, songs)| {
            let songs: Vec<String> = songs.iter().filter(|p| known.contains(p.as_str())).cloned().collect();
            let has: Option<HashSet<&String>> = phone.playlists.iter().find(|(n, _)| transfer::same_name(n, name)).map(|(_, c)| c.iter().collect());
            let gains = songs.iter().filter(|p| !there.get(*p).is_some_and(|c| has.as_ref().is_some_and(|h| h.contains(c)))).count();
            ListRow {
                id: id.clone(),
                name: name.clone(),
                missing: songs.iter().filter(|p| missing.contains_key(*p)).cloned().collect(),
                there: has.is_some(),
                gains,
                songs,
                mix: crate::foryou::is_monthly_name(name),
            }
        })
        .filter(|l| !l.songs.is_empty())
        .collect();
    let marked: HashSet<&String> = phone.liked.iter().chain(&phone.disliked).collect();
    let new = |list: &[String]| -> Vec<String> {
        list.iter().filter(|p| known.contains(p.as_str()) && !there.get(*p).is_some_and(|c| marked.contains(c))).cloned().collect()
    };
    let no_lyrics: HashSet<&String> = phone.songs.iter().filter(|h| !h.lyrics).map(|h| &h.code).collect();
    let lyrics = there
        .iter()
        .filter(|(p, c)| no_lyrics.contains(c) && {
            let (lrc, txt) = realhires::lyrics::existing_lyrics(p);
            lrc.is_some() || txt.is_some()
        })
        .count();
    Plan { mine: mine.len(), albums, missing, lists, likes: new(liked), dislikes: new(disliked), lyrics, there }
}

/// What the ticks add up to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    pub songs: usize,
    pub bytes: u64,
    pub lists: usize,
    pub likes: usize,
    pub dislikes: usize,
}

/// One row of the songs' list.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Album(usize),
    Song(usize, usize),
}

/// The page of one phone.
#[derive(Default)]
pub struct PhoneView {
    /// what the phone has, and the plan made of it
    pub inv: Option<Arc<Inventory>>,
    pub plan: Option<Arc<Plan>>,
    /// the library, playlists and marks the plan was made of
    planned: u64,
    checked: Option<Instant>,
    /// a thread asks or compares now
    pub working: bool,
    asked: bool,
    /// when the thread began, or its last answer came
    since: Option<Instant>,
    pub error: String,
    /// the playlists show instead of the songs
    pub lists: bool,
    pub query: String,
    /// the songs and playlists ticked
    pub picked: HashSet<String>,
    pub picked_lists: HashSet<String>,
    /// the songs and playlists that had their tick box already
    known: HashSet<String>,
    /// whether new ones are ticked (everything fitted when the page was first shown)
    all: Option<bool>,
    open: HashSet<(String, String)>,
    /// counts every change of the ticks, the plan, the search and the opened albums
    version: u64,
    totals: Option<(u64, Totals)>,
    rows: Option<(u64, Arc<Vec<Row>>)>,
}

impl PhoneView {
    fn planned(&mut self, plan: Plan) {
        let free = self.inv.as_ref().and_then(|i| i.free);
        let total: u64 = plan.missing.values().sum();
        let all = *self.all.get_or_insert(free.is_none_or(|f| total + KEEP_FREE <= f));
        self.picked.retain(|p| plan.missing.contains_key(p));
        for p in plan.missing.keys() {
            if self.known.insert(p.clone()) && all {
                self.picked.insert(p.clone());
            }
        }
        for l in &plan.lists {
            if self.known.insert(format!("list\u{1f}{}", l.id)) && all && !l.mix {
                self.picked_lists.insert(l.id.clone());
            }
        }
        // (a playlist that is on the phone already has nothing to tick)
        self.picked_lists.retain(|id| plan.lists.iter().any(|l| l.id == *id && l.gains > 0));
        self.plan = Some(Arc::new(plan));
        self.version += 1;
    }

    /// The missing songs that go: those ticked and those of the playlists ticked.
    fn going(&self, plan: &Plan) -> HashSet<String> {
        let lists = plan.lists.iter().filter(|l| self.picked_lists.contains(&l.id)).flat_map(|l| l.missing.iter());
        self.picked.iter().chain(lists).cloned().collect()
    }

    pub fn totals(&mut self) -> Totals {
        if let Some((v, t)) = self.totals {
            if v == self.version {
                return t;
            }
        }
        let Some(plan) = self.plan.clone() else { return Totals::default() };
        let going = self.going(&plan);
        let marks = |list: &[String]| list.iter().filter(|p| plan.there.contains_key(*p) || going.contains(*p)).count();
        let t = Totals {
            songs: going.len(),
            bytes: going.iter().filter_map(|p| plan.missing.get(p)).sum(),
            lists: self.picked_lists.len(),
            likes: marks(&plan.likes),
            dislikes: marks(&plan.dislikes),
        };
        self.totals = Some((self.version, t));
        t
    }

    fn rows(&mut self) -> Arc<Vec<Row>> {
        if let Some((v, r)) = &self.rows {
            if *v == self.version {
                return r.clone();
            }
        }
        let mut rows = vec![];
        if let Some(plan) = &self.plan {
            let words: Vec<String> = self.query.to_lowercase().split_whitespace().map(str::to_string).collect();
            for (i, a) in plan.albums.iter().enumerate().filter(|(_, a)| words.iter().all(|w| a.text.contains(w.as_str()))) {
                rows.push(Row::Album(i));
                if self.open.contains(&(a.title.clone(), a.artist.clone())) {
                    rows.extend((0..a.songs.len()).map(|s| Row::Song(i, s)));
                }
            }
        }
        let rows = Arc::new(rows);
        self.rows = Some((self.version, rows.clone()));
        rows
    }

    /// Ticks or unticks every song the search shows (all of them without one).
    pub fn pick_shown(&mut self, on: bool) {
        let Some(plan) = self.plan.clone() else { return };
        if self.lists {
            self.picked_lists.clear();
            if on {
                self.picked_lists.extend(plan.lists.iter().filter(|l| l.gains > 0).map(|l| l.id.clone()));
            }
        } else {
            for r in self.rows().iter() {
                if let Row::Album(i) = r {
                    self.pick(plan.albums[*i].songs.iter().map(|t| &t.path), on);
                }
            }
        }
        self.version += 1;
    }

    fn pick<'a>(&mut self, songs: impl Iterator<Item = &'a String>, on: bool) {
        for p in songs {
            if on {
                self.picked.insert(p.clone());
            } else {
                self.picked.remove(p);
            }
        }
        self.version += 1;
    }
}

// -------------------------------------------------------------------- sending ---

/// How far the transfer is, written by its thread.
#[derive(Clone, Debug, Default)]
pub struct Live {
    pub song: usize,
    pub title: String,
    pub bytes: u64,
    /// the songs are done, the rest follows
    pub rest: bool,
    /// when the phone last took something
    pub moved: Option<Instant>,
}

pub struct Sending {
    pub location: String,
    pub name: String,
    pub songs: usize,
    pub bytes: u64,
    pub started: Instant,
    pub live: Arc<Mutex<Live>>,
    stop: Arc<AtomicBool>,
    /// how it ended
    pub ended: Option<(Summary, Result<(), String>)>,
    /// the titles of the songs that failed are looked up here
    titles: HashMap<String, String>,
}

impl Drop for Sending {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Sending {
    fn now(&self) -> Live {
        self.live.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn running(&self) -> bool {
        self.ended.is_none()
    }

    fn fraction(&self, l: &Live) -> f32 {
        if l.rest || self.bytes == 0 {
            1.0
        } else {
            (l.bytes as f64 / self.bytes as f64).min(1.0) as f32
        }
    }

    /// "about 3 min", once enough was sent to tell.
    fn left(&self, l: &Live) -> Option<String> {
        let s = self.started.elapsed().as_secs_f64();
        (s >= 3.0 && l.bytes > 0 && !l.rest).then(|| tr_text(&realhires::eta::fmt_about(self.bytes.saturating_sub(l.bytes) as f64 * s / l.bytes as f64)))
    }
}

enum Msg {
    Asked(String, u64, Result<(Arc<Inventory>, Plan), String>),
    Planned(String, u64, Plan),
    /// the phones on a USB cable now
    Plugged(Vec<Plugged>),
    Ended(Summary, Result<(), String>),
}

pub struct Phones {
    pub views: HashMap<String, PhoneView>,
    pub sending: Option<Sending>,
    /// the phones on a USB cable now, and those of them whose row in the sidebar is hidden
    pub plugged: Vec<Plugged>,
    seen: HashSet<String>,
    /// the names of phones whose USB name says nothing, as their app gives them
    names: HashMap<String, String>,
    watching: bool,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
}

impl Default for Phones {
    fn default() -> Phones {
        let (tx, rx) = mpsc::channel();
        Phones {
            views: HashMap::new(),
            sending: None,
            plugged: vec![],
            seen: HashSet::new(),
            names: HashMap::new(),
            watching: false,
            tx,
            rx,
        }
    }
}

impl Phones {
    /// The phone at `location` is asked again what it has when its page shows.
    pub fn forget_answer(&mut self, location: &str) {
        if let Some(v) = self.views.get_mut(location) {
            (v.asked, v.inv, v.plan) = (false, None, None);
            v.error.clear();
        }
    }

    /// The phones on a USB cable changed.
    pub fn set_plugged(&mut self, now: Vec<Plugged>) {
        let new: Vec<Plugged> = now.iter().filter(|p| !self.plugged.contains(p)).cloned().collect();
        for p in &new {
            self.forget_answer(&usb_location(&p.key)); // (what it has may have changed)
        }
        self.seen.retain(|k| now.iter().any(|p| p.key == *k));
        self.plugged = now;
    }

    pub fn is_plugged(&self, key: &str) -> bool {
        self.plugged.iter().any(|p| p.key == key)
    }

    /// The name of the phone on a USB cable.
    pub fn usb_name(&self, key: &str) -> String {
        let given = self.names.get(key).cloned();
        given.or_else(|| self.plugged.iter().find(|p| p.key == key).map(|p| p.name.clone())).unwrap_or_else(|| tr!("Phone").to_string())
    }

    pub fn running(&self) -> bool {
        self.sending.as_ref().is_some_and(Sending::running)
    }

    /// A song's file has a new name: its tick stays.
    pub fn rename(&mut self, old: &str, new: &str) {
        for v in self.views.values_mut() {
            if v.known.remove(old) {
                v.known.insert(new.to_string());
            }
            if v.picked.remove(old) {
                v.picked.insert(new.to_string());
            }
        }
    }

    /// These songs left the library.
    pub fn forget(&mut self, gone: &HashSet<&str>) {
        for v in self.views.values_mut() {
            v.known.retain(|p| !gone.contains(p.as_str()));
            v.picked.retain(|p| !gone.contains(p.as_str()));
        }
    }
}

impl Player {
    fn phone_signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.lib.gen, self.likes_gen).hash(&mut h);
        for p in &self.state.playlists {
            (&p.id, &p.name, &p.songs).hash(&mut h);
        }
        h.finish()
    }

    /// Looks for phones on a USB cable from now on (once, in a thread; not on a phone, and in the
    /// tests only when they say what is there).
    fn phones_watch(&mut self) {
        if self.phones.watching || cfg!(test) || cfg!(target_os = "android") {
            return;
        }
        self.phones.watching = true;
        let (tx, ctx) = (self.phones.tx.clone(), self.ctx.clone());
        let _ = std::thread::Builder::new().name("phones-usb".into()).spawn(move || {
            cable::watch(|now| {
                let there = tx.send(Msg::Plugged(now)).is_ok();
                ctx.request_repaint();
                there
            })
        });
    }

    fn phone_way(&mut self, location: &str) -> Option<Way> {
        if let Some(key) = usb_of(location) {
            return Some(Way::Usb(key.to_string(), self.share_name()));
        }
        let link = self.remote_link(location)?;
        Some(Way::Net(Link { location: location.to_string(), ..Default::default() }.base(), link.token.clone()))
    }

    /// Asks the phone what it has (`ask`) or compares again with what it said last.
    fn phone_compare(&mut self, location: &str, ask: bool) {
        let Some(way) = self.phone_way(location) else { return };
        let sig = self.phone_signature();
        let v = self.phones.views.entry(location.to_string()).or_default();
        if v.working {
            return;
        }
        let known = v.inv.clone().filter(|_| !ask);
        v.working = true;
        v.asked = true;
        v.since = Some(Instant::now());
        let tracks = self.lib.tracks.clone();
        let playlists: Vec<(String, String, Vec<String>)> = self.state.playlists.iter().map(|p| (p.id.clone(), p.name.clone(), p.songs.clone())).collect();
        let (liked, disliked) = (self.state.liked.clone(), self.state.disliked.clone());
        let (tx, ctx, loc) = (self.phones.tx.clone(), self.ctx.clone(), location.to_string());
        let _ = std::thread::Builder::new().name("phone-compare".into()).spawn(move || {
            let msg = match known {
                Some(inv) => Msg::Planned(loc, sig, plan(&tracks, &playlists, &liked, &disliked, &inv)),
                None => Msg::Asked(
                    loc,
                    sig,
                    way.inventory().map(|inv| {
                        let p = plan(&tracks, &playlists, &liked, &disliked, &inv);
                        (Arc::new(inv), p)
                    }),
                ),
            };
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
    }

    /// Every frame: the answers of the phones' threads.
    pub fn phones_tick(&mut self) {
        self.phones_watch();
        while let Ok(msg) = self.phones.rx.try_recv() {
            match msg {
                Msg::Plugged(now) => self.phones.set_plugged(now),
                Msg::Asked(location, sig, result) => {
                    let v = self.phones.views.entry(location.clone()).or_default();
                    v.working = false;
                    v.since = Some(Instant::now());
                    match result {
                        Ok((inv, plan)) => {
                            v.error.clear();
                            v.inv = Some(inv.clone());
                            v.planned = sig;
                            v.planned(plan);
                            if let Some(key) = usb_of(&location) {
                                // (some makers call every phone "Android" there)
                                let own = inv.name.trim_end_matches(&format!(" ({})", realhires::APP_NAME));
                                let says_nothing = self.phones.plugged.iter().any(|p| p.key == key && p.name.to_lowercase().contains("android"));
                                if says_nothing && !own.is_empty() {
                                    self.phones.names.insert(key.to_string(), own.to_string());
                                }
                            }
                            // the name it has now, and that it is a phone
                            if let Some(l) = self.state.remote_links.iter_mut().find(|l| l.location == location) {
                                if !l.phone || (!inv.name.is_empty() && l.name != inv.name) {
                                    l.phone = true;
                                    l.name = if inv.name.is_empty() { l.name.clone() } else { inv.name.clone() };
                                    self.state_dirty = true;
                                }
                            }
                        }
                        Err(e) if e == remote::NOT_PAIRED => self.remote_failed(&location, e),
                        Err(e) => v.error = e,
                    }
                }
                Msg::Planned(location, sig, plan) => {
                    let v = self.phones.views.entry(location).or_default();
                    v.working = false;
                    v.planned = sig;
                    if v.inv.is_some() {
                        v.planned(plan);
                    }
                }
                Msg::Ended(summary, result) => {
                    let Some(s) = self.phones.sending.as_mut() else { continue };
                    let how = match &result {
                        Ok(()) => String::new(),
                        Err(e) => format!(" It ended early: {e}"),
                    };
                    realhires::applog::info(
                        "Transfer",
                        &format!(
                            "{} songs, {} lyrics files and {} playlists were copied to {}; {} songs failed.{how}",
                            summary.songs,
                            summary.lyrics,
                            summary.playlists,
                            s.name,
                            summary.failed.len()
                        ),
                    );
                    s.ended = Some((summary, result));
                    let location = s.location.clone();
                    self.phone_compare(&location, true);
                }
            }
        }
    }

    /// Copies what is ticked on the page of the phone at `location`.
    pub fn phone_send(&mut self, location: &str) {
        if self.phones.running() {
            return;
        }
        let Some(way) = self.phone_way(location) else { return };
        let name = self.remote_name(location);
        let Some(v) = self.phones.views.get(location) else { return };
        let (Some(plan), Some(inv)) = (v.plan.clone(), v.inv.clone()) else { return };
        let going = v.going(&plan);
        let songs: Vec<Track> = plan.albums.iter().flat_map(|a| a.songs.iter()).filter(|t| going.contains(&t.path)).cloned().collect();
        let on_phone = |p: &&String| plan.there.contains_key(*p) || going.contains(*p);
        let order = Order {
            playlists: plan
                .lists
                .iter()
                .filter(|l| v.picked_lists.contains(&l.id))
                .map(|l| (l.name.clone(), l.songs.iter().filter(on_phone).cloned().collect()))
                .collect(),
            liked: plan.likes.iter().filter(on_phone).cloned().collect(),
            disliked: plan.dislikes.iter().filter(on_phone).cloned().collect(),
            there: plan.there.clone(),
            no_lyrics: inv.songs.iter().filter(|h| !h.lyrics).map(|h| h.code.clone()).collect(),
            folders: self.scanner.cfg.library_folders.iter().map(|f| realhires::paths::abspath(f)).collect(),
            songs,
        };
        let live = Arc::new(Mutex::new(Live::default()));
        let stop = Arc::new(AtomicBool::new(false));
        self.phones.sending = Some(Sending {
            location: location.to_string(),
            name,
            songs: order.songs.len(),
            bytes: order.songs.iter().map(size).sum(),
            started: Instant::now(),
            live: live.clone(),
            stop: stop.clone(),
            ended: None,
            titles: order.songs.iter().map(|t| (t.path.clone(), shown_title(t))).collect(),
        });
        let (tx, ctx) = (self.phones.tx.clone(), self.ctx.clone());
        let _ = std::thread::Builder::new().name("phone-send".into()).spawn(move || {
            let titles: Vec<String> = order.songs.iter().map(shown_title).collect();
            let mut drawn = Instant::now();
            let (summary, result) = way.send(&order, &stop, &mut |step| {
                let mut l = live.lock().unwrap_or_else(|e| e.into_inner());
                l.moved = Some(Instant::now());
                match step {
                    Step::Song(i) => (l.song, l.title) = (i + 1, titles[i].clone()),
                    Step::Bytes(n) => l.bytes = n,
                    Step::Rest => l.rest = true,
                    Step::Sent(..) | Step::Failed(..) => {}
                }
                drop(l);
                if drawn.elapsed() >= Duration::from_millis(200) {
                    drawn = Instant::now();
                    ctx.request_repaint();
                }
            });
            let _ = tx.send(Msg::Ended(summary, result));
            ctx.request_repaint();
        });
    }

    pub fn phone_stop(&mut self) {
        if let Some(s) = &self.phones.sending {
            s.stop.store(true, Ordering::Relaxed);
        }
    }

    /// The transfer's row at the foot of the sidebar.
    pub fn phone_job(&self) -> Option<Job> {
        let s = self.phones.sending.as_ref()?;
        // (its own page says it already)
        if matches!(&self.page, Page::Network(k) if is_phone_key(k) == Some(s.location.as_str())) {
            return None;
        }
        Some(match &s.ended {
            None => {
                let l = s.now();
                let text = tr!("Copying to {name}: song {i} of {n}", name = s.name, i = number(l.song), n = number(s.songs)).to_string();
                Job { kind: JobKind::Transfer, text, fraction: Some(s.fraction(&l)), stop: !s.stop.load(Ordering::Relaxed) }
            }
            Some((sum, result)) => {
                let songs = copied_text(sum.songs, &s.name);
                let text = if result.is_ok() && sum.failed.is_empty() { songs } else { format!("{songs} {}", tr!("Not everything arrived.")) };
                Job { kind: JobKind::Transfer, text, fraction: None, stop: true }
            }
        })
    }

    /// 2.45: the row of a phone that was just plugged in, until its page was opened or × clicked.
    pub fn plugged_job(&self) -> Option<Job> {
        let p = self.phones.plugged.iter().find(|p| !self.phones.seen.contains(&p.key))?;
        let text = tr!("Copy songs to {name}", name = self.phones.usb_name(&p.key)).to_string();
        Some(Job { kind: JobKind::Phone, text, fraction: None, stop: true })
    }

    /// A click on that row (`open`), or its ×.
    pub fn plugged_seen(&mut self, open: bool) {
        let Some(key) = self.phones.plugged.iter().map(|p| p.key.clone()).find(|k| !self.phones.seen.contains(k)) else { return };
        if open {
            self.go(Page::Network(phone_key(&usb_location(&key))));
        }
        self.phones.seen.insert(key);
    }

    /// × on the transfer's row: the transfer stops, or its news goes.
    pub fn phone_job_stop(&mut self) {
        if self.phones.running() {
            self.phone_stop();
        } else {
            self.phones.sending = None;
        }
    }

    // ------------------------------------------------------------- the pages ---

    /// The Network page's list of phones (not on a phone itself).
    pub fn phones_list(&mut self, ui: &mut Ui, pal: &Palette) {
        let mut look = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Phones")).font(look::title(17.0)).color(pal.text));
            ui.add_space(8.0);
            look = ui.add_enabled(!self.net.searching, egui::Button::new(tr!("Look for Phones"))).clicked();
        });
        ui.add_space(6.0);
        if look {
            self.net_search();
        }
        // (location, name, paired, answered)
        let mut rows: Vec<(String, String, bool, bool)> =
            self.phones.plugged.iter().map(|p| (usb_location(&p.key), self.phones.usb_name(&p.key), true, true)).collect();
        for p in self.remote.players.iter().filter(|p| p.receives) {
            let paired = self.state.remote_links.iter().any(|l| l.location == p.location || (!p.udn.is_empty() && l.udn == p.udn));
            rows.push((p.location.clone(), p.name.clone(), paired, true));
        }
        for l in self.state.remote_links.iter().filter(|l| l.phone) {
            let found = self.remote.players.iter().any(|p| p.receives && (p.location == l.location || (!l.udn.is_empty() && p.udn == l.udn)));
            if !found {
                rows.push((l.location.clone(), l.name.clone(), true, false));
            }
        }
        if !rows.iter().any(|r| r.3) {
            let text = if self.net.searching {
                tr!("Looking for phones…")
            } else {
                tr!("To copy songs, playlists, likes and dislikes to your Android phone, connect it with a USB cable, tap the USB notification on the phone and choose File transfer. Universal Music Player 1.7 or later must be on the phone and must have been opened once.")
            };
            ui.label(RichText::new(text).color(pal.secondary));
            if !self.net.searching {
                ui.add_space(4.0);
                ui.label(RichText::new(tr!("Without a cable: on the phone, open Network and turn on Receive songs over Wi-Fi, then choose Look for Phones here. Both need the same Wi-Fi network, or the phone's hotspot.")).color(pal.secondary));
            }
            ui.add_space(6.0);
        }
        let mut open = None;
        let w = ui.available_width().min(720.0);
        for (i, (location, name, paired, answered)) in rows.iter().enumerate() {
            let host = upnp::split_url(location).map(|(h, _, _)| h).unwrap_or_default();
            let (rect, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                ui.painter().rect_filled(rect, CornerRadius::same(6), pal.row_hover);
            } else if i % 2 == 1 {
                ui.painter().rect_filled(rect, CornerRadius::same(6), pal.zebra);
            }
            let p = ui.painter_at(rect);
            icons::paint(&p, Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(22.0, 22.0)), Icon::Phone, pal.accent);
            let shown = if name.is_empty() { host.clone() } else { name.clone() };
            p.text(pos2(rect.left() + 42.0, rect.top() + 13.0), Align2::LEFT_CENTER, &shown, look::text(13.5), pal.text);
            if usb_of(location).is_some() {
                p.text(pos2(rect.left() + 42.0, rect.top() + 31.0), Align2::LEFT_CENTER, tr!("Connected by USB"), look::text(11.5), pal.secondary);
                if resp.clicked() {
                    open = Some(location.clone());
                }
                continue;
            }
            let what = match (paired, answered) {
                (true, true) => tr!("Paired"),
                (true, false) => tr!("Paired, not receiving songs now"),
                _ => tr!("Not paired yet"),
            };
            p.text(pos2(rect.left() + 42.0, rect.top() + 31.0), Align2::LEFT_CENTER, format!("{what} · {host}"), look::text(11.5), pal.secondary);
            if resp.clicked() {
                open = Some(location.clone());
            }
        }
        if let Some(loc) = open {
            self.go(Page::Network(phone_key(&loc)));
        }
    }

    /// The page of the phone at `location`.
    pub fn phone_page(&mut self, ui: &mut Ui, pal: &Palette, location: &str) {
        let name = self.remote_name(location);
        let back = ui.horizontal(|ui| back_link(ui, pal, tr!("Network")).clicked()).inner;
        if back {
            self.go(Page::Network(String::new()));
            return;
        }
        ui.label(RichText::new(&name).font(look::title(28.0)).color(pal.text));
        ui.add_space(6.0);
        let usb = usb_of(location).map(str::to_string);
        if let Some(key) = &usb {
            self.phones.seen.insert(key.clone());
        } else if self.remote_link(location).is_none() {
            self.phone_pairing(ui, pal, location, &name);
            return;
        }
        if self.connlib.is_connected() {
            ui.label(RichText::new(tr!("Another computer's library is in use here. Disconnect it first: only songs on this computer can be copied to the phone.")).color(pal.secondary));
            return;
        }
        // this phone's transfer, running or just ended
        if self.phones.sending.as_ref().is_some_and(|s| s.location == location) {
            self.phone_progress(ui, pal);
            return;
        }
        if usb.as_ref().is_some_and(|k| !self.phones.is_plugged(k)) {
            // (the watcher says when it is back)
            ui.label(RichText::new(tr_text(phoneusb::NOT_CONNECTED)).color(pal.accent));
            ui.label(RichText::new(tr!("Connect the phone with its USB cable, tap the USB notification on it and choose File transfer.")).color(pal.secondary));
            return;
        }
        // asked when the page opens, compared again when something changed here
        let sig = self.phone_signature_now(location);
        let v = self.phones.views.entry(location.to_string()).or_default();
        if !v.asked {
            self.phone_compare(location, true);
        } else if v.error.is_empty() && v.inv.is_some() && sig.is_some_and(|s| s != v.planned) && self.lib_progress.is_none() {
            self.phone_compare(location, false);
        }
        ui.ctx().request_repaint_after(CHECK);
        let v = &self.phones.views[location];
        let slow = usb.is_some() && v.working && v.since.is_some_and(|t| t.elapsed() >= SLOW);
        if usb.is_some() && !v.error.is_empty() {
            let waits = [phoneusb::LOCKED, phoneusb::NO_LIST, phoneusb::NO_MUSIC_FOLDER].contains(&v.error.as_str());
            let again = waits && !v.working && v.since.is_none_or(|t| t.elapsed() >= ASK_AGAIN);
            let e = tr_text(&v.error);
            ui.label(RichText::new(e).color(pal.accent));
            ui.add_space(6.0);
            let clicked = ui.add_enabled(!v.working || waits, egui::Button::new(tr!("Try Again"))).clicked();
            if again || clicked {
                self.phone_compare(location, true);
            }
            return;
        }
        if !v.error.is_empty() {
            let e = tr_text(&v.error);
            ui.label(RichText::new(tr!("{name} does not answer. Is the app open there, on the same network?", name = name)).color(pal.accent));
            ui.label(RichText::new(e).color(pal.secondary));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(tr!("Try Again")).clicked() {
                    self.phones.forget_answer(location); // (asked again in the next frame)
                }
                if ui.button(tr!("Forget This Phone")).clicked() {
                    self.phones.views.remove(location);
                    self.remote_forget(location);
                    self.go(Page::Network(String::new()));
                }
            });
            return;
        }
        let (Some(plan), Some(inv)) = (v.plan.clone(), v.inv.clone()) else {
            ui.label(RichText::new(tr!("Asking {name} which songs it has…", name = name)).color(pal.secondary));
            if slow {
                slow_note(ui, pal);
            }
            return;
        };
        self.phone_choice(ui, pal, location, &plan, &inv);
    }

    /// `phone_signature()`, at most once per `CHECK` (it reads every playlist).
    fn phone_signature_now(&mut self, location: &str) -> Option<u64> {
        let v = self.phones.views.entry(location.to_string()).or_default();
        if v.checked.is_some_and(|t| t.elapsed() < CHECK) {
            return None;
        }
        v.checked = Some(Instant::now());
        Some(self.phone_signature())
    }

    fn phone_pairing(&mut self, ui: &mut Ui, pal: &Palette, location: &str, name: &str) {
        let v = self.remote_view(location);
        let (not_paired, pairing) = (v.not_paired, v.pairing);
        if not_paired {
            ui.label(RichText::new(tr!("{name} no longer accepts this computer. Pair them again.", name = name)).color(pal.accent));
            ui.add_space(4.0);
        }
        ui.label(
            RichText::new(tr!(
                "Pair this computer with {name} once: on the phone, open Network, choose Pair a Computer… and type here the code that appears.",
                name = name
            ))
            .color(pal.secondary),
        );
        ui.add_space(8.0);
        let mut pair = false;
        let v = self.remote_view(location);
        ui.horizontal(|ui| {
            let edit = ui.add(egui::TextEdit::singleline(&mut v.code).hint_text("123456").desired_width(120.0));
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let label = if pairing { tr!("Pairing…") } else { tr!("Pair") };
            pair = (ui.add_enabled(!pairing, egui::Button::new(label)).clicked() || enter) && !pairing;
        });
        if !v.pair_error.is_empty() {
            ui.label(RichText::new(v.pair_error.clone()).color(pal.accent));
        }
        if pair {
            self.remote_pair(location);
        }
    }

    /// The songs that are not there and the playlists, with their tick boxes.
    fn phone_choice(&mut self, ui: &mut Ui, pal: &Palette, location: &str, plan: &Arc<Plan>, inv: &Inventory) {
        let missing: u64 = plan.missing.values().sum();
        let mut line = if plan.missing.is_empty() {
            tr!("All {n} songs of your library are on the phone.", n = number(plan.mine)).to_string()
        } else {
            tr!(
                "{there} of your {all} songs are on the phone. {n} are not ({size}).",
                there = number(plan.there.len()),
                all = number(plan.mine),
                n = number(plan.missing.len()),
                size = fmt_bytes(missing as f64)
            )
            .to_string()
        };
        if let Some(f) = inv.free {
            line.push(' ');
            line.push_str(&tr!("The phone has {size} free.", size = fmt_bytes(f as f64)));
        }
        ui.label(RichText::new(line).color(pal.text));
        ui.label(
            RichText::new(tr!("Lyrics files beside the songs go along, and so do your likes and dislikes; a song you marked on the phone keeps its mark. Nothing on the phone is deleted."))
                .color(pal.secondary)
                .small(),
        );
        ui.add_space(8.0);
        let mut again = false;
        let v = self.phones.views.get_mut(location).unwrap();
        ui.horizontal(|ui| {
            for (lists, text) in [
                (false, tr!("Songs ({n})", n = number(plan.missing.len()))),
                (true, tr!("Playlists ({n})", n = number(plan.lists.len()))),
            ] {
                if ui.selectable_label(v.lists == lists, text).clicked() {
                    v.lists = lists;
                }
            }
            ui.add_space(10.0);
            if ui.button(tr!("Select All")).clicked() {
                v.pick_shown(true);
            }
            if ui.button(tr!("Select None")).clicked() {
                v.pick_shown(false);
            }
            again = ui.add_enabled(!v.working, egui::Button::new(if v.working { tr!("Looking…") } else { tr!("Look Again") })).clicked();
            if !v.lists {
                let search = egui::TextEdit::singleline(&mut v.query).hint_text(tr!("Songs, albums, artists")).desired_width(ui.available_width().min(220.0));
                if ui.add(search).changed() {
                    v.version += 1;
                }
            }
        });
        ui.add_space(6.0);
        // ---- the list, above the foot with the button
        let foot = 58.0;
        let height = (ui.available_height() - foot).max(ROW * 2.0);
        if v.lists {
            playlist_rows(ui, pal, v, plan, height);
        } else {
            song_rows(ui, pal, v, plan, height);
        }
        // ---- the foot
        let t = v.totals();
        let fits = inv.free.is_none_or(|f| t.bytes == 0 || t.bytes + KEEP_FREE <= f);
        let some = t != Totals::default() || plan.lyrics > 0;
        let mut send = false;
        ui.separator();
        ui.horizontal(|ui| {
            let busy = self.phones.running();
            ui.add_enabled_ui(some && fits && !busy, |ui| send = pill(ui, pal, Icon::Phone, tr!("Copy to Phone")).clicked());
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.add_space(6.0);
                let mut parts = vec![format!("{} ({})", plural(t.songs, "song"), fmt_bytes(t.bytes as f64))];
                if t.lists > 0 {
                    parts.push(count(t.lists, n_!("1 playlist"), n_!("{n} playlists")));
                }
                if t.likes > 0 {
                    parts.push(count(t.likes, n_!("1 like"), n_!("{n} likes")));
                }
                if t.dislikes > 0 {
                    parts.push(count(t.dislikes, n_!("1 dislike"), n_!("{n} dislikes")));
                }
                if plan.lyrics > 0 {
                    parts.push(count(plan.lyrics, n_!("the lyrics of 1 song that is there"), n_!("the lyrics of {n} songs that are there")));
                }
                ui.label(RichText::new(parts.join(" · ")).color(pal.text));
                let note = if !fits {
                    Some(tr!("There is not enough room on the phone. Select fewer songs."))
                } else if busy {
                    Some(tr!("Songs are being copied to another phone now."))
                } else {
                    None
                };
                if let Some(n) = note {
                    ui.label(RichText::new(n).color(pal.accent).small());
                }
            });
        });
        if again {
            self.phone_compare(location, true);
        }
        if send {
            self.phone_send(location);
        }
    }

    /// The transfer that runs, or how it ended.
    fn phone_progress(&mut self, ui: &mut Ui, pal: &Palette) {
        let Some(s) = self.phones.sending.as_ref() else { return };
        let (mut stop, mut done) = (false, false);
        match &s.ended {
            None => {
                let l = s.now();
                let stopping = s.stop.load(Ordering::Relaxed);
                let head = if stopping {
                    tr!("Stopping…").to_string()
                } else if l.rest || s.songs == 0 {
                    tr!("Copying the playlists, lyrics, likes and dislikes…").to_string()
                } else {
                    tr!("Copying song {i} of {n}", i = number(l.song.max(1)), n = number(s.songs)).to_string()
                };
                ui.label(RichText::new(head).font(look::title(17.0)).color(pal.text));
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(&l.title).color(pal.secondary)).truncate());
                ui.add_space(6.0);
                ui.add(egui::ProgressBar::new(s.fraction(&l)).desired_width(ui.available_width().min(560.0)).desired_height(8.0));
                ui.add_space(4.0);
                let mut line = tr!("{done} of {all}", done = fmt_bytes(l.bytes as f64), all = fmt_bytes(s.bytes as f64)).to_string();
                if let Some(left) = s.left(&l) {
                    line = format!("{line} · {}", tr!("{time} left", time = left));
                }
                ui.label(RichText::new(line).color(pal.secondary));
                ui.add_space(4.0);
                ui.label(RichText::new(tr!("You can go on using the app. Keep the phone connected.")).color(pal.secondary));
                if usb_of(&s.location).is_some() && l.moved.unwrap_or(s.started).elapsed() >= SLOW {
                    slow_note(ui, pal);
                }
                ui.add_space(10.0);
                stop = ui.add_enabled(!stopping, egui::Button::new(tr!("Stop"))).on_hover_text(tr!("The songs copied so far stay on the phone")).clicked();
                ui.ctx().request_repaint_after(Duration::from_millis(250));
            }
            Some((sum, result)) => {
                ui.label(RichText::new(copied_text(sum.songs, &s.name)).font(look::title(17.0)).color(pal.text));
                ui.add_space(4.0);
                let mut parts = vec![];
                if sum.lyrics > 0 {
                    parts.push(count(sum.lyrics, n_!("1 lyrics file"), n_!("{n} lyrics files")));
                }
                if sum.playlists > 0 {
                    parts.push(count(sum.playlists, n_!("1 playlist"), n_!("{n} playlists")));
                }
                if sum.likes > 0 {
                    parts.push(count(sum.likes, n_!("1 like"), n_!("{n} likes")));
                }
                if sum.dislikes > 0 {
                    parts.push(count(sum.dislikes, n_!("1 dislike"), n_!("{n} dislikes")));
                }
                if !parts.is_empty() {
                    ui.label(RichText::new(parts.join(" · ")).color(pal.secondary));
                }
                if usb_of(&s.location).is_some() && (sum.songs > 0 || !parts.is_empty()) {
                    ui.label(RichText::new(tr!("Now open Universal Music Player on the phone: it adds them to its library by itself.")).color(pal.text));
                }
                if let Err(e) = result {
                    let e = if e == transfer::STOPPED {
                        tr!("You stopped it. Copy again to go on where it stopped.").to_string()
                    } else {
                        format!("{} {}", tr_text(e), tr!("Copy again to go on where it stopped."))
                    };
                    ui.label(RichText::new(e).color(pal.accent));
                }
                if !sum.failed.is_empty() {
                    ui.add_space(6.0);
                    ui.label(RichText::new(count(sum.failed.len(), n_!("1 song was not copied:"), n_!("{n} songs were not copied:"))).color(pal.accent));
                    let height = (ui.available_height() - 44.0).max(60.0);
                    egui::ScrollArea::vertical().id_salt("phone-failed").max_height(height).auto_shrink([false, true]).show_rows(ui, 18.0, sum.failed.len(), |ui, range| {
                        for (path, why) in &sum.failed[range] {
                            let title = s.titles.get(path).cloned().unwrap_or_else(|| realhires::paths::file_name(path));
                            ui.add(egui::Label::new(RichText::new(format!("{title}: {}", tr_text(why))).color(pal.secondary)).truncate());
                        }
                    });
                }
                ui.add_space(10.0);
                done = ui.button(tr!("Done")).clicked();
            }
        }
        if stop {
            self.phone_stop();
        }
        if done {
            self.phones.sending = None;
        }
    }
}

fn slow_note(ui: &mut Ui, pal: &Palette) {
    ui.label(RichText::new(tr!("The phone has not answered for a while. This can take a few minutes after files changed on it; keep it connected and unlocked.")).color(pal.secondary));
}

fn copied_text(n: usize, name: &str) -> String {
    let songs = count(n, n_!("1 song was copied to {name}."), n_!("{n} songs were copied to {name}."));
    songs.replace("{name}", name)
}

fn shown_title(t: &Track) -> String {
    let title = if t.title.trim().is_empty() { realhires::paths::file_name(&t.path) } else { t.title.clone() };
    if t.artist.trim().is_empty() {
        title
    } else {
        format!("{title} — {}", t.artist)
    }
}

/// A tick box at the left of `rect`: Some(its new state) when it, or the row, was clicked.
/// `on` None: some of the album's songs are ticked.
fn tick(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug, on: Option<bool>, enabled: bool) -> Option<bool> {
    let mut now = on.unwrap_or(false);
    let area = Rect::from_min_size(rect.min, vec2(28.0, rect.height()));
    let r = ui
        .scope_builder(egui::UiBuilder::new().max_rect(area).id_salt(id).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            ui.add_enabled(enabled, egui::Checkbox::without_text(&mut now).indeterminate(on.is_none()))
        })
        .inner;
    r.changed().then(|| on != Some(true))
}

fn row_back(ui: &Ui, pal: &Palette, rect: Rect, i: usize) {
    if ui.rect_contains_pointer(rect) {
        ui.painter().rect_filled(rect, CornerRadius::same(6), pal.row_hover);
    } else if i % 2 == 1 {
        ui.painter().rect_filled(rect, CornerRadius::same(6), pal.zebra);
    }
}

fn song_rows(ui: &mut Ui, pal: &Palette, v: &mut PhoneView, plan: &Plan, height: f32) {
    let rows = v.rows();
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().id_salt("phone-songs").max_height(height).min_scrolled_height(height).auto_shrink([false, false]).show_rows(ui, ROW, rows.len(), |ui, range| {
        for i in range {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
            row_back(ui, pal, rect, i);
            let right = rect.right() - 8.0;
            match rows[i] {
                Row::Album(a) => {
                    let album = &plan.albums[a];
                    let key = (album.title.clone(), album.artist.clone());
                    let open = v.open.contains(&key);
                    let n = album.songs.iter().filter(|t| v.picked.contains(&t.path)).count();
                    let on = if n == 0 { Some(false) } else if n == album.songs.len() { Some(true) } else { None };
                    if let Some(on) = tick(ui, rect.with_min_x(rect.left() + 6.0), ("phone-album", &key), on, true) {
                        v.pick(album.songs.iter().map(|t| &t.path), on);
                    } else if resp.clicked() {
                        if !v.open.remove(&key) {
                            v.open.insert(key);
                        }
                        v.version += 1;
                    }
                    icons::paint(
                        ui.painter(),
                        Rect::from_center_size(pos2(rect.left() + 44.0, rect.center().y), vec2(14.0, 14.0)),
                        if open { Icon::ChevronUp } else { Icon::ChevronDown },
                        pal.secondary,
                    );
                    let what = format!("{} · {}", plural(album.songs.len(), "song"), fmt_bytes(album.bytes as f64));
                    let end = ui.painter().text(pos2(right, rect.center().y), Align2::RIGHT_CENTER, what, look::text(12.0), pal.secondary);
                    let title = if album.title.trim().is_empty() { tr!("Songs without an album").to_string() } else { album.title.clone() };
                    let shown = if album.artist.is_empty() { title } else { format!("{title} — {}", album.artist) };
                    let g = elided(ui, &shown, look::title(13.0), pal.text, end.left() - rect.left() - 74.0);
                    ui.painter().galley(pos2(rect.left() + 60.0, rect.center().y - g.size().y / 2.0), g, pal.text);
                }
                Row::Song(a, s) => {
                    let t = &plan.albums[a].songs[s];
                    let on = v.picked.contains(&t.path);
                    let changed = tick(ui, rect.with_min_x(rect.left() + 34.0), ("phone-song", &t.path), Some(on), true);
                    if changed.is_some() || resp.clicked() {
                        v.pick(std::iter::once(&t.path), !on);
                    }
                    let end = ui.painter().text(pos2(right, rect.center().y), Align2::RIGHT_CENTER, fmt_bytes(t.size as f64), look::text(12.0), pal.secondary);
                    let g = elided(ui, &shown_title(t), look::text(13.0), pal.text, end.left() - rect.left() - 80.0);
                    ui.painter().galley(pos2(rect.left() + 66.0, rect.center().y - g.size().y / 2.0), g, pal.text);
                }
            }
        }
    });
}

fn playlist_rows(ui: &mut Ui, pal: &Palette, v: &mut PhoneView, plan: &Plan, height: f32) {
    if plan.lists.is_empty() {
        ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
            ui.set_min_height(height);
            ui.label(RichText::new(tr!("You have no playlists with songs yet.")).color(pal.secondary));
        });
        return;
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().id_salt("phone-lists").max_height(height).min_scrolled_height(height).auto_shrink([false, false]).show_rows(ui, ROW, plan.lists.len(), |ui, range| {
        for i in range {
            let l = &plan.lists[i];
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
            row_back(ui, pal, rect, i);
            let on = v.picked_lists.contains(&l.id);
            let can = l.gains > 0;
            let changed = tick(ui, rect.with_min_x(rect.left() + 6.0), ("phone-list", &l.id), Some(on), can);
            if can && (changed.is_some() || resp.clicked()) {
                if !v.picked_lists.remove(&l.id) {
                    v.picked_lists.insert(l.id.clone());
                }
                v.version += 1;
            }
            let mut what = if !can {
                tr!("On the phone").to_string()
            } else if l.there {
                count(l.gains, n_!("On the phone, gains 1 song"), n_!("On the phone, gains {n} songs"))
            } else {
                tr!("New on the phone, {songs}", songs = plural(l.songs.len(), "song")).to_string()
            };
            if !l.missing.is_empty() {
                let bytes: u64 = l.missing.iter().filter_map(|p| plan.missing.get(p)).sum();
                what = format!("{what} · {}", tr!("{size} to copy", size = fmt_bytes(bytes as f64)));
            }
            let end = ui.painter().text(pos2(rect.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, what, look::text(12.0), pal.secondary);
            let color = if can { pal.text } else { pal.secondary };
            let g = elided(ui, &l.name, look::title(13.0), color, end.left() - rect.left() - 50.0);
            ui.painter().galley(pos2(rect.left() + 38.0, rect.center().y - g.size().y / 2.0), g, color);
        }
    });
}
