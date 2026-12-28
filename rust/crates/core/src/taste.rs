//! How likely a song is to come up next while shuffling (2.39, the user's ask of 2026-12-22:
//! "make it like YouTube Music's algorithm").  What Google has published about it is that it
//! ranks songs by what the listener did before (plays, likes, skips) and reads that in the
//! context of what they are doing now.  Its other half, what millions of other people play, is
//! not there on a local library; the listener's own history takes its place.
//!
//! A song's weight (`Weigher::weight()`) is 2 to the power of
//! - `TASTE` × what the user thinks of it (`recommend::taste_scores()` / `TASTE_FULL`, -1..1):
//!   its likes, plays and skips, and those of songs like it,
//! - `SESSION` × how well it fits this sitting (`Session`, -1..1): songs heard to the end or
//!   liked pull songs like them nearer (the same artist, artists the user plays together with
//!   it, genres near its on the genre map, its mood, tempo, decade and album), skipped songs
//!   push songs like them away; the newest count most,
//! - minus `FRESH` × how recently it was played (1 now, half after `FRESH_DAYS` days).
//!
//! `arrange()` then draws an order in which a song with twice the weight is twice as likely to
//! come first (its place is -ln(u) / weight, u its luck in this shuffle), so every song still
//! has its chance and still comes once, and `spread()` keeps the songs of an artist, and an
//! artist's songs of one album, apart.  A song's luck stays the same while an order lasts, so
//! weighing the songs again after each song moves only the songs whose weight changed.
//!
//! The strengths were measured with simulated listeners of hidden tastes and changing moods whose
//! tags only hint at them (1,000 songs, 60 days of history, then 30 sittings of 25 songs):
//! with them about 36 % of the songs were skipped, with half of them 40 %, with a plain shuffle
//! 44 %; a third more skipped 34 % but brought the same songs back more often.

use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use crate::learn::Strengths;
use crate::moods::Mood;
use crate::musiclib::{artist_pieces, genre_key, split_genres, Track};
use crate::playqueue::{era_of, SplitMix64};
use crate::pyunicode::casefold;
use crate::recommend::{album_key, artist_key, heard};
use crate::stats::{counted, Play};

pub const TASTE: f64 = 3.0;
/// the points of `taste_scores()` that count in full
pub const TASTE_FULL: f64 = 4.0;
pub const SESSION: f64 = 6.0;
pub const FRESH: f64 = 3.0;
pub const FRESH_DAYS: f64 = 2.0;

/// a pause longer than this starts a new sitting
pub const SITTING_GAP: f64 = 30.0 * 60.0;
/// the songs of a sitting that count, and how much less each older one does
pub const SITTING_SONGS: usize = 20;
pub const SITTING_DECAY: f64 = 0.92;
/// what the song the user starts a shuffle from says about what they want to hear
pub const CHOSEN: f64 = 0.5;

const W_ARTIST: f64 = 0.3;
const W_GENRE: f64 = 0.3;
const W_MOOD: f64 = 0.15;
const W_TEMPO: f64 = 0.1;
const W_ERA: f64 = 0.1;
const W_ALBUM: f64 = 0.05;
/// how many parts `Session::parts()` has
pub const SESSION_PARTS: usize = 6;

/// two songs of an artist have up to this many others between them
pub const SPREAD: usize = 6;

/// How the user took one play, -1 (skipped at once) to 1 (heard to the end and liked).
pub fn reaction(p: &Play, liked: bool, disliked: bool) -> f64 {
    if disliked {
        return -1.0;
    }
    let part = heard(p.seconds, p.duration);
    let r = if part < 0.5 {
        let r = 2.0 * part - 1.0;
        // left after half a minute or more: it was given a chance, and says half as much
        if counted(p) {
            r / 2.0
        } else {
            r
        }
    } else {
        1.2 * (part - 0.5)
    };
    (r + if liked { 0.4 } else { 0.0 }).clamp(-1.0, 1.0)
}

/// The plays of the sitting going on at `now`, oldest first (the end of `plays`, which are
/// oldest first, up to the last long pause).
pub fn sitting(plays: &[Play], now: f64) -> &[Play] {
    let mut from = plays.len();
    let mut next = now;
    while from > 0 && plays.len() - from < SITTING_SONGS {
        let p = &plays[from - 1];
        if next - (p.started + p.seconds.max(0.0)) > SITTING_GAP {
            break;
        }
        next = p.started;
        from -= 1;
    }
    &plays[from..]
}

/// What a song is made of, every name as a number.
#[derive(Clone, Debug, Default)]
pub(crate) struct Trait {
    /// its first artist, then the featured ones
    pub(crate) artists: Vec<u32>,
    pub(crate) album: Option<u32>,
    pub(crate) genres: Arc<Vec<u32>>,
    pub(crate) moods: Vec<u32>,
    pub(crate) tempo: Option<u32>,
    pub(crate) era: Option<u32>,
}

/// What the songs of a library are made of, worked out once per library and moods.
#[derive(Debug, Default)]
pub struct Traits {
    index: HashMap<String, usize>,
    songs: Vec<Trait>,
    names: HashMap<(u8, String), u32>,
    /// the genres near each genre (by its number) on the genre map, itself among them: 0..1
    near: HashMap<u32, Vec<(u32, f64)>>,
}

impl Traits {
    pub fn new(tracks: &[Track], moods: &HashMap<String, Mood>, known_genres: &HashSet<String>) -> Traits {
        let mut t = Traits::default();
        let mut fields: HashMap<std::borrow::Cow<str>, Arc<Vec<u32>>> = HashMap::new();
        let mut places: Vec<(u32, Vec<(i64, i64)>)> = vec![];
        for s in tracks {
            let mut artists: Vec<u32> = vec![];
            let first = artist_key(s);
            if !first.is_empty() {
                artists.push(t.id(0, first));
            }
            for a in crate::samename::page_names(artist_pieces(&s.artist), s) {
                let i = t.id(0, casefold(&a));
                if !artists.contains(&i) {
                    artists.push(i);
                }
            }
            let field = s.genre_field();
            let genres = match fields.get(&field) {
                Some(g) => g.clone(),
                None => {
                    let mut ids = vec![];
                    for g in split_genres(&field, known_genres) {
                        let i = t.id(1, genre_key(&g));
                        if t.near.insert(i, vec![]).is_none() {
                            places.push((i, crate::genremap::places_with(&g, known_genres)));
                        }
                        ids.push(i);
                    }
                    let ids = Arc::new(ids);
                    fields.insert(field, ids.clone());
                    ids
                }
            };
            let some = |t: &mut Traits, kind: u8, name: String| (!name.is_empty()).then(|| t.id(kind, name));
            let album = some(&mut t, 2, album_key(s));
            let mood = moods.get(&s.path);
            let song = Trait {
                artists,
                album,
                genres,
                moods: mood.map(|m| m.moods().map(|x| t.id(3, x.to_string())).collect()).unwrap_or_default(),
                tempo: mood.and_then(|m| some(&mut t, 4, m.tempo.clone())),
                era: match era_of(&s.year) {
                    0 => None,
                    y => some(&mut t, 5, y.to_string()),
                },
            };
            t.index.insert(s.path.clone(), t.songs.len());
            t.songs.push(song);
        }
        for (i, a) in &places {
            let row = places
                .iter()
                .filter_map(|(j, b)| {
                    let w = if i == j {
                        1000
                    } else {
                        a.iter().flat_map(|p| b.iter().map(|q| crate::genremap::nearness(crate::genremap::distance(*p, *q)))).max().unwrap_or(0)
                    };
                    (w > 0).then_some((*j, w as f64 / 1000.0))
                })
                .collect();
            t.near.insert(*i, row);
        }
        t
    }

    fn id(&mut self, kind: u8, name: String) -> u32 {
        let n = self.names.len() as u32;
        *self.names.entry((kind, name)).or_insert(n)
    }

    pub(crate) fn of(&self, path: &str) -> Option<&Trait> {
        self.index.get(path).map(|i| &self.songs[*i])
    }

    /// The genres near a genre on the map, itself among them, each with how near (0..1).
    pub(crate) fn near(&self, genre: u32) -> &[(u32, f64)] {
        self.near.get(&genre).map_or(&[], Vec::as_slice)
    }
}

/// The artists the user plays in the same sittings, from the whole history: what "people who
/// play this also play" is for one listener.  For each artist the others with how strongly they
/// belong together (0..1).
#[derive(Debug, Default)]
pub struct Together(HashMap<u32, Vec<(u32, f64)>>);

/// songs this many places apart in a sitting count as played together
const TOGETHER_REACH: usize = 3;
/// ... and an artist keeps this many of its nearest
const TOGETHER_MAX: usize = 12;

impl Together {
    pub fn new(traits: &Traits, plays: &[Play]) -> Together {
        let mut count: HashMap<u32, f64> = HashMap::new();
        let mut pairs: HashMap<(u32, u32), f64> = HashMap::new();
        let mut last: VecDeque<u32> = VecDeque::new();
        let mut end = f64::NEG_INFINITY;
        for p in plays.iter().filter(|p| counted(p)) {
            let Some(a) = traits.of(&p.path).and_then(|t| t.artists.first().copied()) else { continue };
            if p.started - end > SITTING_GAP {
                last.clear();
            }
            end = p.started + p.seconds;
            *count.entry(a).or_insert(0.0) += 1.0;
            for b in &last {
                if *b != a {
                    *pairs.entry((a.min(*b), a.max(*b))).or_insert(0.0) += 1.0;
                }
            }
            last.push_back(a);
            if last.len() > TOGETHER_REACH {
                last.pop_front();
            }
        }
        let mut out: HashMap<u32, Vec<(u32, f64)>> = HashMap::new();
        for ((a, b), n) in pairs {
            // the more often each is played, the more often they meet by chance; a pair met
            // once or twice says little
            let w = n / ((count[&a] * count[&b]).sqrt() * TOGETHER_REACH as f64 + 3.0);
            out.entry(a).or_default().push((b, w));
            out.entry(b).or_default().push((a, w));
        }
        for v in out.values_mut() {
            v.sort_by(|x, y| y.1.total_cmp(&x.1).then(x.0.cmp(&y.0)));
            v.truncate(TOGETHER_MAX);
        }
        Together(out)
    }
}

/// Σ reaction × weight and Σ weight of the songs heard that share something.
#[derive(Clone, Copy, Debug, Default)]
struct Heard(f64, f64);

impl Heard {
    fn get(&self) -> f64 {
        self.0 / (self.1 + 1.0)
    }
}

/// What this sitting says about the songs that would fit now.
#[derive(Debug, Default)]
pub struct Session {
    seen: HashMap<u32, Heard>,
}

impl Session {
    /// From the songs heard in this sitting, oldest first, each with how the user took it
    /// (`reaction()`).
    pub fn new(traits: &Traits, together: &Together, heard: &[(String, f64)]) -> Session {
        let mut s = Session::default();
        let mut weight = 1.0;
        for (path, r) in heard.iter().rev().take(SITTING_SONGS) {
            if let Some(t) = traits.of(path) {
                s.add(traits, together, t, *r, weight);
            }
            weight *= SITTING_DECAY;
        }
        s
    }

    fn add(&mut self, traits: &Traits, together: &Together, t: &Trait, r: f64, weight: f64) {
        let mut put = |id: u32, r: f64, w: f64| {
            let h = self.seen.entry(id).or_default();
            h.0 += r * w;
            h.1 += w;
        };
        for (n, a) in t.artists.iter().enumerate() {
            put(*a, r, if n == 0 { weight } else { weight / 2.0 });
        }
        // only what was enjoyed leads on to the artists it is played with
        if let (true, Some(others)) = (r > 0.0, t.artists.first().and_then(|a| together.0.get(a))) {
            for (b, w) in others {
                put(*b, r, weight * w);
            }
        }
        let share = 1.0 / t.genres.len().max(1) as f64;
        for g in t.genres.iter() {
            for (near, w) in traits.near.get(g).into_iter().flatten() {
                put(*near, r, weight * w * share);
            }
        }
        for id in t.moods.iter().chain(&t.album).chain(&t.tempo).chain(&t.era) {
            put(*id, r, weight);
        }
    }

    /// How well a song fits by its artist, genres, moods, tempo, decade and album; together
    /// -1..1 (0: nothing to go by).
    pub(crate) fn parts(&self, t: &Trait) -> [f64; SESSION_PARTS] {
        if self.seen.is_empty() {
            return [0.0; SESSION_PARTS];
        }
        let of = |id: &u32| self.seen.get(id).map_or(0.0, Heard::get);
        let one = |id: &Option<u32>| id.as_ref().map_or(0.0, of);
        let mean = |ids: &[u32]| ids.iter().map(of).sum::<f64>() / ids.len().max(1) as f64;
        [
            W_ARTIST * t.artists.first().map_or(0.0, of),
            W_GENRE * mean(&t.genres),
            W_MOOD * mean(&t.moods),
            W_TEMPO * one(&t.tempo),
            W_ERA * one(&t.era),
            W_ALBUM * one(&t.album),
        ]
    }
}

/// Everything shuffle knows when it draws an order.
#[derive(Debug, Default)]
pub struct Weigher {
    pub traits: Arc<Traits>,
    /// `recommend::taste_scores()`
    pub taste: Arc<HashMap<String, f64>>,
    /// when each song was played last (Unix time)
    pub last_played: Arc<HashMap<String, f64>>,
    pub session: Session,
    /// 2.40: how much each part of the sitting matters to this listener (`learn::learn()`)
    pub strengths: Arc<Strengths>,
    pub now: f64,
}

impl Weigher {
    pub fn weight(&self, path: &str) -> f64 {
        (self.leaning(path) + SESSION * self.fit(path)).exp2()
    }

    /// What the user thinks of a song, less how recently it was played: the weight's power of
    /// two without the sitting.
    pub(crate) fn leaning(&self, path: &str) -> f64 {
        let taste = (self.taste.get(path).copied().unwrap_or(0.0) / TASTE_FULL).clamp(-1.0, 1.0);
        let fresh = self.last_played.get(path).map_or(0.0, |at| 0.5f64.powf((self.now - at).max(0.0) / 86400.0 / FRESH_DAYS));
        TASTE * taste - FRESH * fresh
    }

    /// How well a song fits the session by what it is made of.
    pub(crate) fn fit(&self, path: &str) -> f64 {
        self.traits.of(path).map_or(0.0, |t| self.session.parts(t).iter().zip(&self.strengths.session).map(|(x, s)| x * s).sum())
    }

    pub(crate) fn artist(&self, path: &str) -> Option<u32> {
        self.traits.of(path).and_then(|t| t.artists.first().copied())
    }

    fn album(&self, path: &str) -> Option<u32> {
        self.traits.of(path).and_then(|t| t.album)
    }

    /// `path`'s place in the draw `seed`: the smallest comes first.
    fn place(&self, seed: u64, path: &str) -> f64 {
        luck(seed, path) / self.weight(path)
    }

    /// The order of `songs` in the draw `seed`, after the songs `before` (oldest first).
    pub fn arrange(&self, songs: Vec<String>, before: &[String], seed: u64) -> Vec<String> {
        let mut placed: Vec<(f64, String)> = songs.into_iter().map(|p| (self.place(seed, &p), p)).collect();
        placed.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let mut order: Vec<String> = placed.into_iter().map(|(_, p)| p).collect();
        // an artist's albums apart, in the places the artist's songs have
        let mut of_artist: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, p) in order.iter().enumerate() {
            if let Some(a) = self.artist(p) {
                of_artist.entry(a).or_default().push(i);
            }
        }
        let recent = &before[before.len().saturating_sub(SPREAD)..];
        for (artist, at) in of_artist {
            let albums: Vec<Option<u32>> = at.iter().map(|i| self.album(&order[*i])).collect();
            if at.len() < 3 || albums.iter().all(|a| *a == albums[0]) {
                continue;
            }
            let last: Vec<Option<u32>> = recent.iter().filter(|p| self.artist(p) == Some(artist)).map(|p| self.album(p)).collect();
            let songs: Vec<String> = spread(&albums, &last).into_iter().map(|k| std::mem::take(&mut order[at[k]])).collect();
            for (i, p) in at.into_iter().zip(songs) {
                order[i] = p;
            }
        }
        let artists: Vec<Option<u32>> = order.iter().map(|p| self.artist(p)).collect();
        let last: Vec<Option<u32>> = recent.iter().map(|p| self.artist(p)).collect();
        spread(&artists, &last).into_iter().map(|i| std::mem::take(&mut order[i])).collect()
    }

    /// The song of `songs` a shuffle starts with.
    pub fn first<'a>(&self, songs: impl IntoIterator<Item = &'a String>, seed: u64) -> Option<String> {
        songs.into_iter().map(|p| (self.place(seed, p), p)).min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1))).map(|(_, p)| p.clone())
    }
}

/// `path`'s luck in the draw `seed`: divided by its weight it is its place, and a song with twice
/// the weight is twice as likely to come first.
pub(crate) fn luck(seed: u64, path: &str) -> f64 {
    // FNV-1a of the path, stirred with the draw's seed
    let hash = path.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3));
    let u = ((SplitMix64::new(seed ^ hash).next() >> 12) as f64 + 0.5) / (1u64 << 52) as f64;
    -u.ln()
}

/// `keys` (a song's artist; None: no limit) taken in an order in which equal ones are apart and
/// which otherwise stays as it is: indexes into `keys`.  After a song its artist waits for
/// up to `SPREAD` others, fewer when the artist has many of the songs left (half of an even
/// share), and an artist with half of the songs left goes at once, or they would meet at the
/// end.  `before`: the keys of the songs played before, oldest first.
pub(crate) fn spread(keys: &[Option<u32>], before: &[Option<u32>]) -> Vec<usize> {
    // songs without a key are groups of their own
    let mut of: HashMap<u32, usize> = HashMap::new();
    let mut groups: Vec<VecDeque<usize>> = vec![];
    for (i, k) in keys.iter().enumerate() {
        let g = match k {
            Some(k) => *of.entry(*k).or_insert(groups.len()),
            None => groups.len(),
        };
        if g == groups.len() {
            groups.push(VecDeque::new());
        }
        groups[g].push_back(i);
    }
    let gap = |left: usize, count: usize| SPREAD.min(left / count.max(1) / 2);
    let mut ready: BTreeSet<(usize, usize)> = BTreeSet::new(); // (first song, group)
    let mut waiting: BinaryHeap<Reverse<(usize, usize)>> = BinaryHeap::new(); // (from which place, group)
    let mut largest: BTreeSet<(usize, usize)> = groups.iter().enumerate().map(|(g, v)| (v.len(), g)).collect();
    let mut prev = usize::MAX;
    // place 0 is the first one after `before`
    let mut held: HashMap<usize, usize> = HashMap::new();
    for (ago, k) in before.iter().rev().enumerate() {
        let Some(g) = k.and_then(|k| of.get(&k).copied()) else { continue };
        if ago == 0 {
            prev = g;
        }
        let until = gap(keys.len(), groups[g].len()).saturating_sub(ago);
        let h = held.entry(g).or_insert(0);
        *h = (*h).max(until);
    }
    for (g, v) in groups.iter().enumerate() {
        match held.get(&g) {
            Some(until) if *until > 0 => waiting.push(Reverse((*until, g))),
            _ => {
                ready.insert((v[0], g));
            }
        }
    }
    let mut out = Vec::with_capacity(keys.len());
    while out.len() < keys.len() {
        let (at, left) = (out.len(), keys.len() - out.len());
        while let Some(Reverse((from, g))) = waiting.peek().copied() {
            if from > at {
                break;
            }
            waiting.pop();
            ready.insert((groups[g][0], g));
        }
        let must = largest.last().filter(|(n, g)| *g != prev && 2 * n >= left && *n > 1).map(|(_, g)| *g);
        let pick = must
            .or_else(|| ready.iter().map(|(_, g)| *g).find(|g| *g != prev))
            .or_else(|| waiting.iter().map(|Reverse(x)| *x).filter(|(_, g)| *g != prev).min().map(|(_, g)| g))
            .unwrap_or(prev);
        let n = groups[pick].len();
        largest.remove(&(n, pick));
        ready.remove(&(groups[pick][0], pick));
        waiting.retain(|Reverse((_, g))| *g != pick);
        out.push(groups[pick].pop_front().unwrap());
        if n > 1 {
            largest.insert((n - 1, pick));
            waiting.push(Reverse((at + 1 + gap(left - 1, n - 1), pick)));
        }
        prev = pick;
    }
    out
}
