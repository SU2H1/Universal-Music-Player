//! The play queue (2.0), the counterpart of `realhires/playqueue.py`: the
//! shuffle modes (off, songs of the list, the whole library, same genre, same
//! artist, same album) and the repeat modes (off, song, album, stop after this
//! song).  The shuffled order comes from SplitMix64 and a Fisher-Yates shuffle,
//! so the same seed gives Python's order; `tests/python_queue.json` holds it.
//! Up Next can be edited (2.3: `move_upcoming()`, `remove_upcoming()`) in its
//! three parts (the songs stepped back over, the queued songs, the rest of the
//! order); removed songs stay out when the order is built again, until the next
//! `start()`.
//!
//! 2.39: the player gives the queue what it knows about the listener (`taste`), and shuffle
//! then draws its order with it (`taste::Weigher::arrange()`) and weighs the songs to come
//! again after each song (`adapt()`); without it (Python's vectors) the order stays the plain
//! one of `shuffled()`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::pyunicode::{casefold, strip};
use crate::samename;

pub const SHUFFLE_MODES: [&str; 6] = ["off", "songs", "library", "genre", "artist", "album"];
pub const REPEAT_MODES: [&str; 4] = ["off", "song", "album", "stop"];

pub fn shuffle_label(mode: &str) -> &'static str {
    match mode {
        "songs" => "Songs in this list",
        "library" => "All songs in the library",
        "genre" => "Same genre",
        "artist" => "Same artist",
        "album" => "Same album",
        _ => "Off",
    }
}

/// 2.6 (1ar): what shuffle can keep to besides its mode: the mood and era (decade) of the
/// song it starts from; every option ticked must hold.  2.6.1 (the user's choice): genre
/// and artist are no options any more, because the shuffle modes "Same genre" and "Same
/// artist" do that (a saved one is dropped by `clean_keep()`).  2.9 (item 11): "nearby",
/// the songs whose genres lie near the starting song's on the Every Noise at Once genre map
/// (`genremap::near()`).
pub const KEEP_OPTIONS: [&str; 3] = ["mood", "era", "nearby"];
/// No repeats within N songs (0: off).
pub const GAP_CHOICES: [usize; 5] = [0, 10, 25, 50, 100];
/// How many songs played are remembered for it.
pub const RECENT_MAX: usize = 500;

pub fn keep_label(option: &str) -> &'static str {
    match option {
        "mood" => "Mood",
        "era" => "Era (decade)",
        "nearby" => "Nearby genres (genre map)",
        _ => "",
    }
}

/// The options as player.json keeps them: known ones, once each, in `KEEP_OPTIONS` order.
pub fn clean_keep<S: AsRef<str>>(given: &[S]) -> Vec<String> {
    KEEP_OPTIONS.iter().filter(|o| given.iter().any(|g| g.as_ref() == **o)).map(|o| o.to_string()).collect()
}

/// One of `GAP_CHOICES` (anything else is off).
pub fn clean_gap(n: i64) -> usize {
    GAP_CHOICES.iter().copied().find(|g| *g as i64 == n).unwrap_or(0)
}

/// The decade of a year tag ("2004" or "2004-05-28" -> 2000), 0 without a year.
pub fn era_of(year: &str) -> i64 {
    let digits: String = strip(year).chars().take(4).collect();
    match digits.parse::<i64>() {
        Ok(y) if digits.len() == 4 && y > 0 => y / 10 * 10,
        _ => 0,
    }
}

pub fn repeat_label(mode: &str) -> &'static str {
    match mode {
        "song" => "Repeat song",
        "album" => "Repeat album",
        "stop" => "Stop after this song",
        _ => "Off",
    }
}

#[derive(Clone, Debug)]
pub struct SplitMix64 {
    pub state: u64,
}

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        SplitMix64 { state: seed }
    }

    pub fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

pub fn shuffled(items: &[String], rng: &mut SplitMix64) -> Vec<String> {
    let mut out = items.to_vec();
    for i in (1..out.len()).rev() {
        let j = rng.below(i + 1);
        out.swap(i, j);
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub genre: String,
    pub disc: i64,
    pub track: i64,
    /// 2.6 (1ar): the year tag, for shuffle's Era option
    pub year: String,
}

impl Song {
    pub fn artist_key(&self) -> String {
        let a = if self.album_artist.is_empty() { &self.artist } else { &self.album_artist };
        casefold(strip(a))
    }

    pub fn album_key(&self) -> String {
        format!("{}\u{0}{}", casefold(strip(&self.album)), self.artist_key())
    }

    pub fn genre_key(&self) -> String {
        casefold(strip(&self.genre))
    }
}

/// Disc, then track number, then title and path (songs without numbers last).
pub fn album_order<'a>(songs: impl IntoIterator<Item = &'a Song>) -> Vec<&'a Song> {
    let mut v: Vec<&Song> = songs.into_iter().collect();
    let n = |x: i64| if x == 0 { 9999 } else { x };
    v.sort_by(|a, b| {
        (n(a.disc), n(a.track), casefold(&a.title), &a.path).cmp(&(n(b.disc), n(b.track), casefold(&b.title), &b.path))
    });
    v
}

/// "3/12" -> 3; anything unreadable -> 0.
pub fn number(value: &str) -> i64 {
    let text = strip(strip(value).split('/').next().unwrap_or(""));
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        text.parse().unwrap_or(0)
    } else {
        0
    }
}

#[derive(Clone, Debug)]
pub struct PlayQueue {
    pub library: Vec<Song>,
    by_path: HashMap<String, usize>,
    pub context: Vec<String>,
    pub shuffle: String,
    pub repeat: String,
    rng: SplitMix64,
    pub order: Vec<String>,
    pub pos: usize,
    /// left out whenever the order is shuffled (unless chosen)
    pub disliked: HashSet<String>,
    /// songs the user queued with Play Next / Add to Queue: they play before `order` goes on
    /// (each once, whatever the modes), and `up_next()` lists them first
    pub queued: Vec<String>,
    /// the furthest position played: after Previous, Next walks back up to it first
    pub top: usize,
    /// positions in `order` that hold queued songs: repeat album ignores them (a queued song
    /// from another album is an interruption, and the album being repeated goes on after it)
    pub inserted: HashSet<usize>,
    /// songs taken out of Up Next by the user: left out whenever the order is built again,
    /// until the next `start()`
    pub removed: HashSet<String>,
    /// 2.6 (1ar): what shuffle keeps to (`KEEP_OPTIONS`), no repeats within `gap` songs, the
    /// songs' moods as the player shows them (2.6.1, 1bd: several a song), and the songs
    /// played last (newest last; the player carries them over to the next queue)
    pub keep: Vec<String>,
    pub gap: usize,
    pub moods: HashMap<String, Vec<String>>,
    pub recent: Vec<String>,
    /// 2.23 (issue #13 item 25): one of the starting song's moods picked in the shuffle menu
    /// (when it has two or more): shuffle then keeps to songs of that mood only, whether or
    /// not the Mood option is ticked; the queue's own, so a new list played starts without it
    pub mood_only: Option<String>,
    /// 2.39: what the player knows about the listener, for the order shuffle draws; None: every
    /// song the same
    pub taste: Option<Arc<crate::taste::Weigher>>,
    /// 2.39: the known genres (`musiclib::known_genres()`), so Same genre finds the songs that
    /// share one of the song's genres; None: the whole genre fields must be equal
    pub known_genres: Option<Arc<HashSet<String>>>,
    /// The songs marked instrumental while the setting Leave out instrumental songs is on (issue
    /// #13 item 35), else none: shuffle and Repeat album pass over them (`passed_over()`), but not
    /// over a song the user chose or queued.
    left_out: Arc<HashSet<String>>,
    /// the luck of the order shuffled last (`taste::Weigher::arrange()`)
    draw: u64,
    /// the user moved a song in Up Next: the order is theirs now, and `adapt()` leaves it alone
    arranged: bool,
}

impl PlayQueue {
    pub fn new(library: Vec<Song>, context: Vec<String>, shuffle: &str, repeat: &str, seed: u64) -> PlayQueue {
        let by_path = library.iter().enumerate().map(|(i, s)| (s.path.clone(), i)).collect();
        PlayQueue {
            library,
            by_path,
            context,
            shuffle: if SHUFFLE_MODES.contains(&shuffle) { shuffle } else { "off" }.to_string(),
            repeat: if REPEAT_MODES.contains(&repeat) { repeat } else { "off" }.to_string(),
            rng: SplitMix64::new(seed),
            order: vec![],
            pos: 0,
            disliked: HashSet::new(),
            queued: vec![],
            top: 0,
            inserted: HashSet::new(),
            removed: HashSet::new(),
            keep: vec![],
            gap: 0,
            moods: HashMap::new(),
            recent: vec![],
            mood_only: None,
            taste: None,
            known_genres: None,
            left_out: Arc::default(),
            draw: 0,
            arranged: false,
        }
    }

    /// 2.39: the song a shuffle of `list` starts with: a disliked song, or one played within the
    /// last `gap` songs, only when there is no other.
    pub fn pick_first(&mut self, list: &[String]) -> Option<String> {
        let recent = self.recently();
        let out = self.passed_over(list);
        let fits: [&dyn Fn(&&String) -> bool; 4] = [
            &|p| !out.contains(*p) && !self.disliked.contains(*p) && !recent.contains(*p),
            &|p| !out.contains(*p) && !self.disliked.contains(*p),
            &|p| !out.contains(*p),
            &|_| true,
        ];
        let pool: Vec<&String> = fits.iter().map(|f| list.iter().filter(f).collect::<Vec<_>>()).find(|v| !v.is_empty())?;
        let seed = self.rng.clone().next();
        self.rng.next();
        match &self.taste {
            Some(t) => t.first(pool, seed),
            None => Some(pool[(seed % pool.len() as u64) as usize].clone()),
        }
    }

    /// The songs shuffle and Repeat album pass over in `list` (item 35): none when it holds
    /// nothing else, so the Instrumental playlist and an instrumental album still play.
    fn passed_over(&self, list: &[String]) -> Arc<HashSet<String>> {
        if list.iter().all(|p| self.left_out.contains(p)) {
            return Arc::default();
        }
        self.left_out.clone()
    }

    /// The songs marked instrumental, or none while the setting is off (item 35).  The songs
    /// to come follow at once: those marked leave, the rest keep their order; only when the
    /// setting is turned off is the order drawn again, so they can come back (not when the user
    /// has arranged Up Next).
    pub fn set_left_out(&mut self, songs: Arc<HashSet<String>>) {
        if *songs == *self.left_out {
            return;
        }
        let off = songs.is_empty();
        self.left_out = songs;
        if self.shuffle == "off" && self.repeat != "album" {
            return;
        }
        if off {
            if !self.arranged {
                self.rebuild();
            }
            return;
        }
        let Some(cur) = self.current().map(str::to_string) else { return };
        let out = self.passed_over(&self.pool(&cur));
        for i in (self.top.max(self.pos) + 1..self.order.len()).rev() {
            // (never a song the user queued)
            if out.contains(&self.order[i]) && !self.inserted.contains(&i) {
                self.pop_order(i);
            }
        }
    }

    /// The songs played within the last `gap` ones (No repeats within N songs).
    fn recently(&self) -> HashSet<String> {
        self.recent.iter().rev().take(self.gap).cloned().collect()
    }

    /// 2.39: the listener reacted to a song (heard it, skipped it, liked or disliked one):
    /// the songs still to come are weighed again with `taste`.  Only the shuffled order
    /// changes: songs queued by the user stay where they are, and so does everything once the
    /// user has moved a song in Up Next.  False when nothing is to be done.
    pub fn adapt(&mut self, taste: Arc<crate::taste::Weigher>) -> bool {
        self.taste = Some(taste);
        if self.arranged || self.repeat == "album" || matches!(self.shuffle.as_str(), "off" | "album") {
            return false;
        }
        let from = self.top.max(self.pos) + 1;
        if from >= self.order.len() {
            return false;
        }
        let rest: Vec<String> = self.order.split_off(from).into_iter().filter(|p| !self.disliked.contains(p)).collect();
        let rest = self.drawn(rest);
        self.order.extend(rest);
        true
    }

    /// `rest` in the order of this draw, the songs played within the last `gap` songs at the
    /// end (2.6, 1ar), so they come again only when nothing else is left.
    fn drawn(&self, rest: Vec<String>) -> Vec<String> {
        let Some(taste) = &self.taste else { return rest };
        let recent = self.recently();
        let (late, early): (Vec<String>, Vec<String>) = rest.into_iter().partition(|p| recent.contains(p));
        let mut out: Vec<String> = self.recent.iter().rev().take(crate::taste::SPREAD).rev().cloned().collect();
        if let Some(cur) = self.current().filter(|c| out.last().map(String::as_str) != Some(*c)) {
            out.push(cur.to_string());
        }
        let before = out.len();
        for part in [early, late] {
            let part = taste.arrange(part, &out, self.draw);
            out.extend(part);
        }
        out.split_off(before)
    }

    /// 2.6 (1ar): shuffle's options changed: the songs to come follow them.
    pub fn set_keep(&mut self, keep: &[String], gap: usize) {
        self.keep = clean_keep(keep);
        self.gap = gap.min(RECENT_MAX);
        if self.shuffle != "off" {
            self.rebuild();
        }
    }

    /// 2.23 (item 25): keep to one mood (None: as the Mood option says); the songs to come
    /// follow at once.
    pub fn set_mood_only(&mut self, mood: Option<String>) {
        self.mood_only = mood.filter(|m| !m.is_empty());
        if self.shuffle != "off" {
            self.rebuild();
        }
    }

    /// A song started playing: remembered for No repeats within N songs.
    pub fn played(&mut self, path: &str) {
        if self.recent.last().map(String::as_str) != Some(path) {
            self.recent.push(path.to_string());
        }
        if self.recent.len() > RECENT_MAX {
            let cut = self.recent.len() - RECENT_MAX;
            self.recent.drain(..cut);
        }
    }

    /// The pool kept to the options ticked (2.6, 1ar): the songs that share every one of
    /// them with the song the order starts from (2.6.1, 1bd: a mood: any of its moods; 2.9,
    /// item 11: nearby genres: a genre within `genremap::NEAR_PX` of one of its genres on the
    /// map); an option the song itself has nothing for (no mood yet, no year, a genre off the
    /// map) keeps nothing out.
    fn kept(&self, path: &str, pool: Vec<String>) -> Vec<String> {
        if self.keep.is_empty() && self.mood_only.is_none() {
            return pool;
        }
        let Some(cur) = self.song(path) else { return pool };
        let mood: &[String] = self.moods.get(path).map(Vec::as_slice).unwrap_or(&[]);
        let era = era_of(&cur.year);
        // the genre fields of the pool that lie near the song's (each field placed once)
        let places = if self.keep.iter().any(|k| k == "nearby") { crate::genremap::places(&cur.genre) } else { vec![] };
        let mut near: HashMap<&str, bool> = HashMap::new();
        if !places.is_empty() {
            for p in &pool {
                if let Some(s) = self.song(p) {
                    near.entry(s.genre.as_str()).or_insert_with(|| crate::genremap::near(&places, &crate::genremap::places(&s.genre)));
                }
            }
        }
        let holds = |p: &str| -> bool {
            let Some(s) = self.song(p) else { return false };
            // 2.23 (item 25): the one mood picked, whatever the Mood option says
            if let Some(m) = &self.mood_only {
                if !self.moods.get(p).is_some_and(|x| x.contains(m)) {
                    return false;
                }
            }
            self.keep.iter().all(|k| match k.as_str() {
                "mood" => mood.is_empty() || self.moods.get(p).is_some_and(|m| m.iter().any(|x| mood.contains(x))),
                "era" => era == 0 || era_of(&s.year) == era,
                "nearby" => places.is_empty() || near.get(s.genre.as_str()).copied().unwrap_or(false),
                _ => true,
            })
        };
        pool.into_iter().filter(|p| p == path || holds(p)).collect()
    }

    /// The library was read again: the queue goes on with the songs as they are now.
    pub fn set_library(&mut self, library: Vec<Song>) {
        self.by_path = library.iter().enumerate().map(|(i, s)| (s.path.clone(), i)).collect();
        self.library = library;
    }

    fn song(&self, path: &str) -> Option<&Song> {
        self.by_path.get(path).map(|i| &self.library[*i])
    }

    pub fn start(&mut self, path: &str) -> String {
        self.removed.clear();
        self.order = vec![path.to_string()]; // (the current song, for `drawn()`)
        self.pos = 0;
        let up = self.upcoming(path);
        self.order = std::iter::once(path.to_string()).chain(up).collect();
        self.pos = 0;
        self.top = 0;
        self.inserted.clear();
        path.to_string()
    }

    pub fn current(&self) -> Option<&str> {
        self.order.get(self.pos).map(String::as_str)
    }

    /// A song's file was renamed (2.5, Tag Tools; Python `rename_path`): the queue goes on
    /// with it under its new path, wherever it stands.  False when the queue does not
    /// know the song.
    pub fn rename_path(&mut self, old: &str, new: &str) -> bool {
        if old == new || self.by_path.contains_key(new) {
            return false;
        }
        let Some(i) = self.by_path.remove(old) else { return false };
        self.library[i].path = new.to_string();
        self.by_path.insert(new.to_string(), i);
        for list in [&mut self.context, &mut self.order, &mut self.queued] {
            for p in list.iter_mut().filter(|p| *p == old) {
                *p = new.to_string();
            }
        }
        for group in [&mut self.disliked, &mut self.removed] {
            if group.remove(old) {
                group.insert(new.to_string());
            }
        }
        true
    }

    /// Songs were deleted or removed from the library (2.6, 1ab; Python `PlayQueue.forget`):
    /// they leave the queue everywhere (the library it draws from, the list, the order
    /// before and after the current song, the queued songs), except the song playing, which
    /// stays the current one until the player moves on (`next()`; call it again then).
    /// Returns how many places held them.
    pub fn forget(&mut self, paths: &[String]) -> usize {
        let gone: HashSet<&str> = paths.iter().map(String::as_str).collect();
        if gone.is_empty() {
            return 0;
        }
        let cur = self.current().map(str::to_string);
        let mut n = 0;
        let before = self.library.len();
        let library: Vec<Song> = std::mem::take(&mut self.library)
            .into_iter()
            .filter(|s| !gone.contains(s.path.as_str()) || cur.as_deref() == Some(s.path.as_str()))
            .collect();
        n += before - library.len();
        self.set_library(library);
        let before = self.context.len();
        self.context.retain(|p| !gone.contains(p.as_str()));
        n += before - self.context.len();
        let before = self.queued.len();
        self.queued.retain(|p| !gone.contains(p.as_str()));
        n += before - self.queued.len();
        let mut i = self.order.len();
        while i > 0 {
            i -= 1;
            if gone.contains(self.order[i].as_str()) && i != self.pos {
                self.pop_order(i);
                if i < self.pos {
                    self.pos -= 1;
                }
                if i <= self.top {
                    self.top = self.top.saturating_sub(1);
                }
                n += 1;
            }
        }
        self.top = self.top.max(self.pos);
        self.disliked.retain(|p| !gone.contains(p.as_str()));
        self.removed.retain(|p| !gone.contains(p.as_str()));
        n
    }

    fn album_paths(&self, key: &str) -> Vec<String> {
        album_order(self.library.iter().filter(|s| s.album_key() == key)).into_iter().map(|s| s.path.clone()).collect()
    }

    fn pool(&self, path: &str) -> Vec<String> {
        let cur = self.song(path);
        let mut mode = self.shuffle.as_str();
        if self.repeat == "album" && !matches!(mode, "off" | "songs" | "album") {
            mode = "album";
        }
        if mode == "off" || mode == "songs" {
            if let (true, Some(c)) = (self.repeat == "album", cur) {
                return self.album_paths(&c.album_key());
            }
            return self.context.clone();
        }
        let Some(cur) = cur else {
            return self.library.iter().map(|s| s.path.clone()).collect();
        };
        if mode == "library" {
            return self.library.iter().map(|s| s.path.clone()).collect();
        }
        let key = |s: &Song| match mode {
            "genre" => s.genre_key(),
            // 2.61: of two artists with the same name the one of the song playing
            "artist" => samename::name_key(&samename::page_name(&s.artist_key(), || s.album_key())),
            _ => s.album_key(),
        };
        if let ("genre", Some(known)) = (mode, &self.known_genres) {
            // 2.39: any of the song's genres ("Rock; Pop" and "Rock" share one)
            let of = |s: &Song| -> Vec<String> {
                crate::musiclib::split_genres(&s.genre, known).iter().map(|g| crate::musiclib::genre_key(g)).collect()
            };
            let want = of(cur);
            let mut shares: HashMap<&str, bool> = HashMap::new();
            return self
                .library
                .iter()
                .filter(|s| {
                    *shares.entry(s.genre.as_str()).or_insert_with(|| {
                        let g = of(s);
                        g.iter().any(|x| want.contains(x)) || (g.is_empty() && want.is_empty())
                    })
                })
                .map(|s| s.path.clone())
                .collect();
        }
        let want = key(cur);
        if mode == "album" {
            return self.album_paths(&want);
        }
        self.library.iter().filter(|s| key(s) == want).map(|s| s.path.clone()).collect()
    }

    fn upcoming(&mut self, path: &str) -> Vec<String> {
        let pool = self.pool(path);
        if self.shuffle == "off" {
            let from = pool.iter().position(|p| p == path).map_or(0, |i| i + 1);
            // (item 35: a list played in its order is played whole; Repeat album is not)
            let out = if self.repeat == "album" { self.passed_over(&pool) } else { Arc::default() };
            return pool[from..].iter().filter(|p| !self.removed.contains(*p) && !out.contains(*p)).cloned().collect();
        }
        let out = self.passed_over(&pool); // item 35
        let pool = self.kept(path, pool); // 2.6 (1ar)
        let rest: Vec<String> = pool
            .into_iter()
            .filter(|p| p != path && !self.disliked.contains(p) && !self.removed.contains(p) && !out.contains(p))
            .collect();
        self.arranged = false;
        if self.taste.is_some() {
            self.draw = self.rng.next();
            return self.drawn(rest);
        }
        let order = shuffled(&rest, &mut self.rng);
        if self.gap == 0 {
            return order;
        }
        // 2.6 (1ar): the songs played within the last `gap` songs go to the end, so they come
        // again only when nothing else is left
        let recent: HashSet<&String> = self.recent.iter().rev().take(self.gap).collect();
        let (late, mut early): (Vec<String>, Vec<String>) = order.into_iter().partition(|p| recent.contains(p));
        early.extend(late);
        early
    }

    pub fn set_shuffle(&mut self, mode: &str) {
        self.shuffle = if SHUFFLE_MODES.contains(&mode) { mode } else { "off" }.to_string();
        if self.shuffle == "off" {
            self.mood_only = None; // 2.23 (item 25): a shuffle's own choice
        }
        self.rebuild();
    }

    pub fn set_repeat(&mut self, mode: &str) {
        self.repeat = if REPEAT_MODES.contains(&mode) { mode } else { "off" }.to_string();
        if self.repeat == "album" {
            self.rebuild();
        }
    }

    fn rebuild(&mut self) {
        if let Some(cur) = self.current().map(str::to_string) {
            let up = self.upcoming(&cur);
            self.order.truncate(self.pos + 1);
            self.order.extend(up);
            self.top = self.pos;
            let pos = self.pos;
            self.inserted.retain(|i| *i <= pos); // the songs after it are new
        }
    }

    /// The song to play next (`auto`: the current one ended by itself); None = stop.
    pub fn next(&mut self, auto: bool) -> Option<String> {
        let cur = self.current()?.to_string();
        if auto && self.repeat == "song" {
            return Some(cur);
        }
        if auto && self.repeat == "stop" {
            self.repeat = "off".into();
            return None;
        }
        if !self.queued.is_empty() && self.pos >= self.top {
            let nxt = self.queued.remove(0);
            self.insert_order(self.pos + 1, nxt.clone(), true);
            self.pos += 1;
            self.top = self.pos;
            return Some(nxt);
        }
        if self.pos + 1 < self.order.len() {
            let nxt = self.order[self.pos + 1].clone();
            if self.repeat == "album" && !self.inserted.contains(&(self.pos + 1)) {
                let base = self.album_song();
                if let (Some(a), Some(b)) = (self.song(&base), self.song(&nxt)) {
                    if a.album_key() != b.album_key() {
                        return self.restart_album(&base);
                    }
                }
            }
            self.pos += 1;
            self.top = self.top.max(self.pos);
            return Some(nxt);
        }
        if self.repeat == "album" {
            let base = self.album_song();
            return self.restart_album(&base);
        }
        None
    }

    /// The song whose album repeat album keeps to: the current one, or when that was queued,
    /// the last one played before it that was not.
    fn album_song(&self) -> String {
        let mut i = self.pos;
        while i > 0 && self.inserted.contains(&i) {
            i -= 1;
        }
        self.order[i].clone()
    }

    fn restart_album(&mut self, cur: &str) -> Option<String> {
        let key = self.song(cur)?.album_key();
        let album = self.album_paths(&key);
        let out = self.passed_over(&album); // item 35
        let mut tracks: Vec<String> =
            album.into_iter().filter(|p| (p == cur || !self.removed.contains(p)) && !out.contains(p)).collect();
        if tracks.is_empty() {
            tracks.push(cur.to_string()); // (the album's other songs were taken out of Up Next)
        }
        if self.shuffle != "off" {
            tracks = shuffled(&tracks, &mut self.rng);
            // 2.39: the song that just ended is not the first one again
            if self.taste.is_some() && tracks.len() > 1 && tracks[0] == cur {
                let j = 1 + self.rng.below(tracks.len() - 1);
                tracks.swap(0, j);
            }
        }
        self.order.truncate(self.pos + 1);
        self.order.extend(tracks);
        let pos = self.pos;
        self.inserted.retain(|i| *i <= pos);
        self.pos += 1;
        self.top = self.pos;
        self.order.get(self.pos).cloned()
    }

    pub fn previous(&mut self) -> Option<String> {
        if self.pos > 0 {
            self.pos -= 1;
            return Some(self.order[self.pos].clone());
        }
        None
    }

    /// The song before the current one, which `previous()` goes back to (None at the start).
    pub fn previous_song(&self) -> Option<&str> {
        self.pos.checked_sub(1).and_then(|i| self.order.get(i)).map(|s| s.as_str())
    }

    /// The songs to come: the queued ones first, then the rest of the order.
    pub fn up_next(&self, count: usize) -> Vec<String> {
        let top = self.top.max(self.pos);
        let back = self.order.get(self.pos + 1..top + 1).unwrap_or(&[]);
        back.iter().chain(&self.queued).chain(self.order.iter().skip(top + 1)).take(count).cloned().collect()
    }

    /// Play Next: these songs come right after the current one, before songs queued earlier.
    pub fn play_next(&mut self, paths: &[String]) {
        self.queued.splice(0..0, paths.iter().cloned());
    }

    /// 2.42: the song playing went over to `path` (a transition): it becomes the current song.  When
    /// it is not the one that follows anyway, it comes in between as a queued one does, and the
    /// queue goes on after it.
    pub fn cross_to(&mut self, path: &str) {
        if self.current().is_none() {
            return;
        }
        let top = self.top.max(self.pos);
        if self.pos == top && self.queued.first().is_some_and(|q| q == path) {
            self.queued.remove(0);
            self.insert_order(self.pos + 1, path.to_string(), true);
        } else if (self.pos < top || self.queued.is_empty()) && self.order.get(self.pos + 1).is_some_and(|p| p == path) {
            self.pos += 1;
            self.top = top.max(self.pos);
            return;
        } else {
            self.insert_order(self.pos + 1, path.to_string(), true);
        }
        self.pos += 1;
        self.top = top + 1;
    }

    /// Add to Queue: these songs come after the songs queued earlier, then the list goes on.
    pub fn add_to_queue(&mut self, paths: &[String]) {
        self.queued.extend(paths.iter().cloned());
    }

    /// Up Next: play the song at `index` of `up_next()` now.  The songs listed before it are
    /// skipped (queued ones are dropped); the list goes on after it.
    pub fn jump(&mut self, index: usize) -> Option<String> {
        let top = self.top.max(self.pos);
        let (back, n) = (top - self.pos, self.queued.len());
        if index < back {
            self.pos += index + 1; // a song stepped back over: the queue stays
            return Some(self.order[self.pos].clone());
        }
        if index < back + n {
            let k = index - back;
            let song = self.queued[k].clone();
            self.queued.drain(..=k);
            self.insert_order(top + 1, song.clone(), true);
            self.pos = top + 1;
            self.top = self.pos;
            return Some(song);
        }
        let i = top + 1 + index - back - n;
        if i >= self.order.len() {
            return None;
        }
        self.queued.clear();
        self.pos = i;
        self.top = i;
        Some(self.order[i].clone())
    }

    /// Put `path` at `order[i]`; `inserted` keeps pointing at the same songs (`mark`: this
    /// one counts as queued, an interruption for repeat album).
    fn insert_order(&mut self, i: usize, path: String, mark: bool) {
        self.inserted = self.inserted.iter().map(|p| if *p >= i { p + 1 } else { *p }).collect();
        self.order.insert(i, path);
        if mark {
            self.inserted.insert(i);
        }
    }

    /// Take `order[i]` out: its path, and whether it counted as queued.
    fn pop_order(&mut self, i: usize) -> (String, bool) {
        let mark = self.inserted.contains(&i);
        self.inserted = self.inserted.iter().filter(|p| **p != i).map(|p| if *p > i { p - 1 } else { *p }).collect();
        (self.order.remove(i), mark)
    }

    /// Take Up Next's song number `index` out of its part: (path, whether it counted as
    /// queued, whether it came from the list), or None when `index` is outside.
    fn take_upcoming(&mut self, index: usize) -> Option<(String, bool, bool)> {
        self.top = self.top.max(self.pos);
        let (back, n) = (self.top - self.pos, self.queued.len());
        self.current()?;
        if index < back {
            // a song stepped back over with Previous
            let (path, mark) = self.pop_order(self.pos + 1 + index);
            self.top -= 1;
            return Some((path, mark, true));
        }
        if index < back + n {
            return Some((self.queued.remove(index - back), true, false));
        }
        let i = self.top + 1 + index - back - n;
        if i >= self.order.len() {
            return None;
        }
        let (path, mark) = self.pop_order(i);
        Some((path, mark, true))
    }

    /// How many songs Up Next holds in all (`up_next()` shows the first ones).
    pub fn upcoming_count(&self) -> usize {
        let top = self.top.max(self.pos);
        (top - self.pos) + self.queued.len() + self.order.len().saturating_sub(top + 1)
    }

    /// Move Up Next's song number `src` (0 = the next song) to place `dst` (counted in the
    /// list after the move), into the part of the song it is now placed before (at the very
    /// end: the rest of the order).  So a song moved before the queued songs becomes queued,
    /// and a queued song moved among the list's songs becomes part of the order (still an
    /// interruption for repeat album).  False when either is outside Up Next or they are equal.
    pub fn move_upcoming(&mut self, src: usize, dst: usize) -> bool {
        let total = self.upcoming_count();
        if src >= total || dst >= total || src == dst {
            return false;
        }
        let Some((path, mark, _)) = self.take_upcoming(src) else { return false };
        let (back, n) = (self.top - self.pos, self.queued.len());
        if dst < back {
            self.insert_order(self.pos + 1 + dst, path, mark);
            self.top += 1;
        } else if dst < back + n {
            self.queued.insert(dst - back, path);
        } else {
            self.insert_order(self.top + 1 + dst - back - n, path, mark);
        }
        self.arranged = true;
        true
    }

    /// Take Up Next's song number `index` out of the queue and return its path (None when
    /// outside).  A song of the list (stepped back over, or still to come) stays out when the
    /// order is built again, unless it is the song playing.
    pub fn remove_upcoming(&mut self, index: usize) -> Option<String> {
        let (path, _, from_list) = self.take_upcoming(index)?;
        if from_list && self.current() != Some(path.as_str()) {
            self.removed.insert(path.clone());
        }
        Some(path)
    }

    /// Up Next's Clear (2.6, 1h): take every song out of Up Next, as `remove_upcoming()` does
    /// one at a time (the songs added with Play Next and Add to Queue, the songs stepped back
    /// over and the rest of the list); the song playing stays.  Returns how many were taken out.
    pub fn clear_upcoming(&mut self) -> usize {
        let mut gone = 0;
        // every step takes a song out, so this ends; the bound is only a guard
        for _ in 0..=self.order.len() + self.queued.len() {
            if self.upcoming_count() == 0 || self.remove_upcoming(0).is_none() {
                break;
            }
            gone += 1;
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::{self, Value};

    #[test]
    fn same_orders_as_python() {
        let data = json::parse(include_str!("../tests/python_queue.json")).unwrap();
        let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let songs: Vec<Song> = data
            .get("songs")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|v| Song {
                path: s(v, "path"),
                title: s(v, "title"),
                artist: s(v, "artist"),
                album: s(v, "album"),
                album_artist: s(v, "album_artist"),
                genre: s(v, "genre"),
                disc: v.get("disc").unwrap().as_i64().unwrap(),
                track: v.get("track").unwrap().as_i64().unwrap(),
                year: String::new(),
            })
            .collect();
        let strs = |v: &Value| -> Vec<Option<String>> {
            v.as_array().unwrap().iter().map(|x| x.as_str().map(str::to_string)).collect()
        };
        let context: Vec<String> = strs(data.get("context").unwrap()).into_iter().flatten().collect();
        let start = s(&data, "start");
        let ops: Vec<String> = strs(data.get("ops").unwrap()).into_iter().flatten().collect();
        for run in data.get("runs").unwrap().as_array().unwrap() {
            let seed = run.get("seed").unwrap().as_i64().unwrap() as u64;
            let mut q = PlayQueue::new(songs.clone(), context.clone(), &s(run, "shuffle"), &s(run, "repeat"), seed);
            if let Some(d) = run.get("disliked") {
                q.disliked = strs(d).into_iter().flatten().collect();
            }
            let mut steps = vec![Some(q.start(&start))];
            for op in &ops {
                steps.push(match op.as_str() {
                    "auto" => q.next(true),
                    "next" => q.next(false),
                    "prev" => q.previous(),
                    o if o.starts_with("set_shuffle:") => {
                        q.set_shuffle(&o[12..]);
                        q.current().map(str::to_string)
                    }
                    o => {
                        q.set_repeat(&o[11..]);
                        q.current().map(str::to_string)
                    }
                });
            }
            assert_eq!(steps, strs(run.get("steps").unwrap()), "{run:?}");
            let up: Vec<String> = strs(run.get("up_next").unwrap()).into_iter().flatten().collect();
            assert_eq!(q.up_next(30), up);
        }
        // the user's queue: Play Next / Add to Queue / Up Next jumps
        let everything: Vec<String> = songs.iter().map(|s| s.path.clone()).collect();
        let user_ops: Vec<String> = strs(data.get("user_ops").unwrap()).into_iter().flatten().collect();
        for run in data.get("user_runs").unwrap().as_array().unwrap() {
            let seed = run.get("seed").unwrap().as_i64().unwrap() as u64;
            let mut q = PlayQueue::new(songs.clone(), context.clone(), &s(run, "shuffle"), &s(run, "repeat"), seed);
            let mut got: Vec<Value> = vec![Value::Str(q.start(&start))];
            let opt = |v: Option<String>| v.map(Value::Str).unwrap_or(Value::Null);
            for op in &user_ops {
                let (name, arg) = op.split_once(':').unwrap_or((op.as_str(), ""));
                let picked: Vec<String> = if matches!(name, "play_next" | "add") {
                    arg.split(',').map(|i| everything[i.parse::<usize>().unwrap()].clone()).collect()
                } else {
                    vec![]
                };
                let step = match name {
                    "auto" => q.next(true),
                    "next" => q.next(false),
                    "prev" => q.previous(),
                    "play_next" => {
                        q.play_next(&picked);
                        q.current().map(str::to_string)
                    }
                    "add" => {
                        q.add_to_queue(&picked);
                        q.current().map(str::to_string)
                    }
                    "jump" => q.jump(arg.parse().unwrap()),
                    _ => {
                        q.set_shuffle(arg);
                        q.current().map(str::to_string)
                    }
                };
                got.push(opt(step));
                got.push(Value::Array(q.up_next(6).into_iter().map(Value::Str).collect()));
            }
            let want = run.get("steps").unwrap().as_array().unwrap();
            assert_eq!(got.len(), want.len());
            for (i, (g, w)) in got.iter().zip(want).enumerate() {
                assert_eq!(format!("{g:?}"), format!("{w:?}"), "{} {} step {i}", s(run, "shuffle"), s(run, "repeat"));
            }
        }
        // Up Next edited by the user (2.3): moves and removals in its three parts
        let edit_ops: Vec<String> = strs(data.get("edit_ops").unwrap()).into_iter().flatten().collect();
        let runs = data.get("edit_runs").unwrap().as_array().unwrap();
        assert!(runs.len() >= 16);
        for run in runs {
            let seed = run.get("seed").unwrap().as_i64().unwrap() as u64;
            let what = format!("{} {} {seed}", s(run, "shuffle"), s(run, "repeat"));
            let mut q = PlayQueue::new(songs.clone(), context.clone(), &s(run, "shuffle"), &s(run, "repeat"), seed);
            q.disliked = strs(run.get("disliked").unwrap()).into_iter().flatten().collect();
            q.start(&s(run, "start"));
            let steps = run.get("steps").unwrap().as_array().unwrap();
            assert_eq!(steps.len(), edit_ops.len());
            for (k, (op, want)) in edit_ops.iter().zip(steps).enumerate() {
                let (name, arg) = op.split_once(':').unwrap_or((op.as_str(), ""));
                let result: Value = match name {
                    "move" => {
                        let (a, b) = arg.split_once(':').unwrap();
                        Value::Bool(q.move_upcoming(a.parse().unwrap(), b.parse().unwrap()))
                    }
                    other => {
                        let got = match other {
                            "remove" => q.remove_upcoming(arg.parse().unwrap()),
                            "auto" => q.next(true),
                            "next" => q.next(false),
                            "prev" => q.previous(),
                            "jump" => q.jump(arg.parse().unwrap()),
                            "play_next" | "add" => {
                                let picked: Vec<String> =
                                    arg.split(',').map(|i| everything[i.parse::<usize>().unwrap()].clone()).collect();
                                if other == "play_next" {
                                    q.play_next(&picked);
                                } else {
                                    q.add_to_queue(&picked);
                                }
                                q.current().map(str::to_string)
                            }
                            "set_shuffle" => {
                                q.set_shuffle(arg);
                                q.current().map(str::to_string)
                            }
                            _ => {
                                q.set_repeat(arg);
                                q.current().map(str::to_string)
                            }
                        };
                        got.map(Value::Str).unwrap_or(Value::Null)
                    }
                };
                let at = format!("{what} step {k} {op}");
                assert_eq!(format!("{result:?}"), format!("{:?}", want.get("result").unwrap()), "{at}");
                assert_eq!(q.current().map(str::to_string), want.get("current").unwrap().as_str().map(str::to_string), "{at}");
                let up: Vec<String> = strs(want.get("up_next").unwrap()).into_iter().flatten().collect();
                assert_eq!(q.up_next(30), up, "{at}");
                let queued: Vec<String> = strs(want.get("queued").unwrap()).into_iter().flatten().collect();
                assert_eq!(q.queued, queued, "{at}");
                assert_eq!(q.pos as i64, want.get("pos").unwrap().as_i64().unwrap(), "{at}");
                assert_eq!(q.top as i64, want.get("top").unwrap().as_i64().unwrap(), "{at}");
                let mut inserted: Vec<i64> = q.inserted.iter().map(|i| *i as i64).collect();
                inserted.sort_unstable();
                let want_ins: Vec<i64> =
                    want.get("inserted").unwrap().as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect();
                assert_eq!(inserted, want_ins, "{at}");
                assert_eq!(q.upcoming_count() as i64, want.get("count").unwrap().as_i64().unwrap(), "{at}");
            }
            let mut removed: Vec<String> = q.removed.iter().cloned().collect();
            removed.sort();
            let want: Vec<String> = strs(run.get("removed").unwrap()).into_iter().flatten().collect();
            assert_eq!(removed, want, "{what}");
        }
        let mut rng = SplitMix64::new(2024);
        for want in strs(data.get("splitmix_2024").unwrap()) {
            assert_eq!(rng.next().to_string(), want.unwrap());
        }
        let items: Vec<String> = (0..12).map(|i| i.to_string()).collect();
        let want: Vec<String> = strs(data.get("shuffled_9").unwrap()).into_iter().flatten().collect();
        assert_eq!(shuffled(&items, &mut SplitMix64::new(9)), want);
        assert_eq!((number("3/12"), number(" 07 "), number("x"), number("")), (3, 7, 0, 0));
    }

    #[test]
    fn a_transition_241_makes_its_song_the_current_one_and_the_queue_goes_on() {
        let songs: Vec<Song> = (1..=6)
            .map(|n| Song {
                path: format!("/m/{n}.flac"),
                title: format!("Song {n}"),
                artist: "A".into(),
                album: "X".into(),
                album_artist: String::new(),
                genre: String::new(),
                disc: 1,
                track: n,
                year: String::new(),
            })
            .collect();
        let p: Vec<String> = songs.iter().map(|s| s.path.clone()).collect();
        let mut q = PlayQueue::new(songs, p.clone(), "off", "off", 1);
        q.start(&p[0]);
        // a song from further down the list: it comes in between, the list goes on
        q.cross_to(&p[4]);
        assert_eq!((q.current(), q.up_next(1).first().map(String::as_str)), (Some(p[4].as_str()), Some(p[1].as_str())));
        // the one that follows anyway is just the next one
        q.cross_to(&p[1]);
        assert_eq!((q.current(), q.up_next(1).first().map(String::as_str)), (Some(p[1].as_str()), Some(p[2].as_str())));
        // one that waits in the queue is taken from it; another goes ahead of those waiting
        q.add_to_queue(&[p[5].clone(), p[3].clone()]);
        q.cross_to(&p[5]);
        assert_eq!((q.current(), q.up_next(1).first().map(String::as_str)), (Some(p[5].as_str()), Some(p[3].as_str())));
        q.cross_to(&p[0]);
        assert_eq!((q.current(), q.up_next(1).first().map(String::as_str)), (Some(p[0].as_str()), Some(p[3].as_str())));
        // Previous goes back over what was heard
        assert_eq!(q.previous().as_deref(), Some(p[5].as_str()));
    }

    #[test]
    fn clear_26_empties_up_next_and_keeps_the_song_playing() {
        let songs: Vec<Song> = (1..=6)
            .map(|n| Song {
                path: format!("/m/{n}.flac"),
                title: format!("Song {n}"),
                artist: "A".into(),
                album: "X".into(),
                album_artist: String::new(),
                genre: String::new(),
                disc: 1,
                track: n,
                year: String::new(),
            })
            .collect();
        let paths: Vec<String> = songs.iter().map(|s| s.path.clone()).collect();
        let mut q = PlayQueue::new(songs, paths.clone(), "off", "off", 1);
        q.start(&paths[1]);
        q.next(false);
        q.previous(); // song 3 stepped back over
        q.play_next(&[paths[5].clone()]);
        q.add_to_queue(&[paths[0].clone()]);
        assert_eq!(q.upcoming_count(), 6);
        assert_eq!(q.clear_upcoming(), 6);
        assert_eq!(q.upcoming_count(), 0);
        assert!(q.up_next(50).is_empty());
        assert_eq!(q.current(), Some(paths[1].as_str()));
        // nothing comes after it, and nothing to clear any more
        assert_eq!(q.next(true), None);
        assert_eq!(q.clear_upcoming(), 0);
        // something new played: the list is whole again
        q.start(&paths[0]);
        assert_eq!(q.upcoming_count(), 5);
    }

    #[test]
    fn shuffle_223_keeps_to_one_of_the_starting_songs_moods() {
        // 2.23 (issue #13 item 25): song 0 is Happy and Sad; 1-3 Happy, 4-6 Sad, 7 both, 8 none
        let songs: Vec<Song> = (0..9)
            .map(|n| Song { path: format!("/m/{n}.flac"), title: format!("Song {n}"), genre: "Pop".into(), disc: 1, track: 1, ..Default::default() })
            .collect();
        let paths: Vec<String> = songs.iter().map(|s| s.path.clone()).collect();
        let mut q = PlayQueue::new(songs, paths.clone(), "library", "off", 3);
        let mood = |n: usize| -> Vec<String> {
            match n {
                0 | 7 => vec!["Happy".into(), "Sad".into()],
                1..=3 => vec!["Happy".into()],
                4..=6 => vec!["Sad".into()],
                _ => vec![],
            }
        };
        q.moods = paths.iter().enumerate().filter(|(n, _)| *n != 8).map(|(n, p)| (p.clone(), mood(n))).collect();
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        q.start(&paths[0]);
        assert_eq!(q.up_next(20).len(), 8, "nothing picked: the whole library");
        // the Mood option keeps to any of its moods (as before): everything with a mood
        q.set_keep(&["mood".to_string()], 0);
        assert_eq!(q.up_next(20).len(), 7);
        // Sad picked: Sad songs only, with or without the Mood option
        q.set_mood_only(Some("Sad".into()));
        assert_eq!(sorted(q.up_next(20)), ["/m/4.flac", "/m/5.flac", "/m/6.flac", "/m/7.flac"]);
        q.set_keep(&[], 0);
        assert_eq!(sorted(q.up_next(20)), ["/m/4.flac", "/m/5.flac", "/m/6.flac", "/m/7.flac"], "without the Mood option too");
        q.set_mood_only(Some("Happy".into()));
        assert_eq!(sorted(q.up_next(20)), ["/m/1.flac", "/m/2.flac", "/m/3.flac", "/m/7.flac"]);
        // it holds for the next songs: the order goes on in that mood
        let next = q.next(true).unwrap();
        assert!(["/m/1.flac", "/m/2.flac", "/m/3.flac", "/m/7.flac"].contains(&next.as_str()));
        assert!(q.up_next(20).iter().all(|p| ["/m/1.flac", "/m/2.flac", "/m/3.flac", "/m/7.flac"].contains(&p.as_str())));
        // none again: as the Mood option says
        q.set_mood_only(None);
        assert_eq!(q.up_next(20).len(), 8);
        // shuffle off forgets it
        q.set_mood_only(Some("Sad".into()));
        q.set_shuffle("off");
        assert_eq!(q.mood_only, None);
        q.set_shuffle("library");
        assert_eq!(q.up_next(20).len(), 8);
    }

    /// Issue #13 item 35: the songs marked instrumental stay out of shuffle and Repeat album.
    #[test]
    fn shuffle_35_and_repeat_album_leave_out_instrumental_songs() {
        let song = |n: usize, album: &str| Song {
            path: format!("{n}"),
            title: format!("{n}"),
            artist: "A".into(),
            album: album.into(),
            track: n as i64 + 1,
            ..Default::default()
        };
        // songs 0 to 5 are one album, 6 and 7 another with nothing but instrumental songs
        let library: Vec<Song> = (0..8).map(|n| song(n, if n < 6 { "One" } else { "Two" })).collect();
        let paths = |v: &[usize]| v.iter().map(|n| n.to_string()).collect::<Vec<String>>();
        let marked: Arc<HashSet<String>> = Arc::new(paths(&[1, 4, 6, 7]).into_iter().collect());
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        let queue = |shuffle: &str, repeat: &str, list: &[usize]| {
            let mut q = PlayQueue::new(library.clone(), paths(list), shuffle, repeat, 7);
            q.set_left_out(marked.clone());
            q
        };
        for mode in ["songs", "library", "artist"] {
            let mut q = queue(mode, "off", &[0, 1, 2, 3, 4, 5, 6, 7]);
            q.start("0");
            assert_eq!(sorted(q.up_next(99)), paths(&[2, 3, 5]), "{mode}");
            // a song chosen or queued plays all the same
            q.start("4");
            assert_eq!(q.current(), Some("4"));
            assert_eq!(sorted(q.up_next(99)), paths(&[0, 2, 3, 5]), "{mode}");
        }
        let mut q = queue("songs", "off", &[0, 1, 2, 3, 4, 5, 6, 7]);
        for _ in 0..50 {
            let first = q.pick_first(&paths(&[0, 1, 2, 3, 4, 5, 6, 7])).unwrap();
            assert!(!marked.contains(&first), "started with {first}");
        }
        // a list with nothing else plays as it is
        let mut q = queue("songs", "off", &[1, 4, 6, 7]);
        assert!(q.pick_first(&paths(&[1, 4, 6, 7])).is_some());
        q.start("1");
        assert_eq!(sorted(q.up_next(99)), paths(&[4, 6, 7]));
        // a list in its order is played whole; Repeat album is not, in no round
        let mut q = queue("off", "off", &[0, 1, 2, 3, 4, 5]);
        q.start("0");
        assert_eq!(q.up_next(99), paths(&[1, 2, 3, 4, 5]));
        q.set_repeat("album");
        assert_eq!(q.up_next(99), paths(&[2, 3, 5]));
        let heard: Vec<String> = (0..7).map(|_| q.next(true).unwrap()).collect();
        assert_eq!(heard, paths(&[2, 3, 5, 0, 2, 3, 5]));
        let mut q = queue("off", "album", &[6, 7]);
        q.start("6");
        let heard: Vec<String> = (0..3).map(|_| q.next(true).unwrap()).collect();
        assert_eq!(heard, paths(&[7, 6, 7]), "an instrumental album still repeats");

        // turned on and off while playing: the marked songs leave and the rest keep their
        // order, the song queued stays, and they come back
        let mut q = PlayQueue::new(library.clone(), paths(&[0, 1, 2, 3, 4, 5]), "songs", "off", 7);
        q.start("0");
        let before = q.up_next(99);
        assert_eq!(before.len(), 5);
        q.play_next(&["7".to_string()]);
        q.set_left_out(marked.clone());
        let mut want: Vec<String> = before.iter().filter(|p| !marked.contains(*p)).cloned().collect();
        want.insert(0, "7".into());
        assert_eq!(q.up_next(99), want);
        q.set_left_out(Arc::default());
        assert_eq!(sorted(q.up_next(99)), paths(&[1, 2, 3, 4, 5, 7]));
    }

    #[test]
    fn shuffle_26_keeps_to_mood_and_era_and_spaces_repeats() {
        // 2.6 (1ar): ten songs; the first is Sad, Rock, by A, from 1994
        let songs: Vec<Song> = (0..10)
            .map(|n| Song {
                path: format!("/m/{n}.flac"),
                title: format!("Song {n}"),
                artist: if n % 2 == 0 { "A" } else { "B" }.into(),
                album: format!("X{n}"),
                album_artist: String::new(),
                genre: if n < 6 { "Rock" } else { "Jazz" }.into(),
                disc: 1,
                track: 1,
                year: if n < 4 { "1994".into() } else if n < 8 { "2001-05-02".into() } else { String::new() },
            })
            .collect();
        let paths: Vec<String> = songs.iter().map(|s| s.path.clone()).collect();
        let mut q = PlayQueue::new(songs, paths.clone(), "library", "off", 7);
        q.moods = paths.iter().enumerate().map(|(i, p)| (p.clone(), vec![if i % 3 == 0 { "Sad" } else { "Happy" }.to_string()])).collect();
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        q.start(&paths[0]);
        assert_eq!(q.up_next(20).len(), 9, "no option: the whole library");
        // Mood: the other Sad songs (3, 6, 9)
        q.set_keep(&["mood".to_string()], 0);
        assert_eq!(sorted(q.up_next(20)), ["/m/3.flac", "/m/6.flac", "/m/9.flac"]);
        // 2.6.1 (1bd): a song in several moods shares any of them
        q.moods.insert(paths[1].clone(), vec!["Happy".into(), "Sad".into()]);
        q.set_keep(&["mood".to_string()], 0);
        assert_eq!(sorted(q.up_next(20)), ["/m/1.flac", "/m/3.flac", "/m/6.flac", "/m/9.flac"]);
        q.moods.insert(paths[1].clone(), vec!["Happy".into()]);
        q.set_keep(&["mood".to_string()], 0);
        // Mood and Era: both must hold (3 is Sad and from the 1990s); 2.6.1: genre and
        // artist are no options any more (the shuffle modes do that), so they are dropped
        q.set_keep(&["era".to_string(), "genre".to_string(), "mood".to_string(), "artist".to_string(), "nonsense".to_string()], 0);
        assert_eq!(q.keep, ["mood", "era"]);
        assert_eq!(q.up_next(20), ["/m/3.flac"]);
        // Era: from the 1990s (1, 2, 3)
        q.set_keep(&["era".to_string()], 0);
        assert_eq!(sorted(q.up_next(20)), ["/m/1.flac", "/m/2.flac", "/m/3.flac"]);
        // a song without a year keeps nothing out by era
        q.start(&paths[8]);
        q.set_keep(&["era".to_string()], 0);
        assert_eq!(q.up_next(20).len(), 9);
        // shuffle off: the options wait
        q.set_shuffle("off");
        q.start(&paths[0]);
        q.set_keep(&["mood".to_string()], 0);
        assert_eq!(q.up_next(20).len(), 9, "the list in order");
        // no repeats within 3 songs: the songs played last come at the end
        q.set_shuffle("library");
        q.set_keep(&[], 3);
        for p in ["/m/5.flac", "/m/6.flac", "/m/7.flac"] {
            q.played(p);
        }
        q.start(&paths[0]);
        let next = q.up_next(20);
        assert_eq!(sorted(next[6..].to_vec()), ["/m/5.flac", "/m/6.flac", "/m/7.flac"], "{next:?}");
        // the choices as player.json keeps them
        assert_eq!((clean_gap(25), clean_gap(7), clean_gap(-1)), (25, 0, 0));
        assert_eq!((era_of("1994"), era_of("2001-05-02"), era_of(""), era_of("94")), (1990, 2000, 0, 0));
        assert_eq!(keep_label("era"), "Era (decade)");
    }

    #[test]
    fn shuffle_29_keeps_to_nearby_genres_on_the_map() {
        // 2.9 (item 11): jazz, its neighbours bebop and cool jazz, far techno, a genre off the
        // map and a song without a genre
        let genres = ["Jazz", "Bebop", "Cool Jazz", "Techno", "Techno", "Qwertyuiop", "", "Jazz; Techno"];
        let songs: Vec<Song> = genres
            .iter()
            .enumerate()
            .map(|(n, g)| Song { path: format!("/m/{n}.flac"), title: format!("Song {n}"), genre: g.to_string(), disc: 1, track: 1, ..Default::default() })
            .collect();
        let paths: Vec<String> = songs.iter().map(|s| s.path.clone()).collect();
        let mut q = PlayQueue::new(songs, paths.clone(), "library", "off", 7);
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        q.start(&paths[0]);
        q.set_keep(&["nearby".to_string()], 0);
        assert_eq!(q.keep, ["nearby"]);
        // the neighbours of jazz, and the song that is jazz as well as techno
        assert_eq!(sorted(q.up_next(20)), ["/m/1.flac", "/m/2.flac", "/m/7.flac"]);
        // from techno: the other techno song and the jazz-and-techno one
        q.start(&paths[3]);
        q.set_keep(&["nearby".to_string()], 0);
        assert_eq!(sorted(q.up_next(20)), ["/m/4.flac", "/m/7.flac"]);
        // a song off the map or without a genre keeps nothing out
        for i in [5, 6] {
            q.start(&paths[i]);
            q.set_keep(&["nearby".to_string()], 0);
            assert_eq!(q.up_next(20).len(), 7, "{}", genres[i]);
        }
        // kept in player.json, in the options' order
        assert_eq!(clean_keep(&["nearby", "mood", "nearby"]), ["mood", "nearby"]);
        assert_eq!(keep_label("nearby"), "Nearby genres (genre map)");
    }
}
