//! For You: playlists made from likes, retention and listening time (2.5), as
//! `realhires/recommend.py` makes them; its docstring explains the formula and the
//! mixes, and this module repeats every step in the same order
//! (`tests/recommend_vectors.rs` against `tests/python_recommend.json`).
//!
//! Per song (`song_stats()`): `r` of a play is the part of the song heard, `w` its
//! recency weight (`0.5 ** (age in days / 60)`); the retention is
//! `(Σ w·r + 1) / (Σ w + 2)`, the time `Σ w·seconds·r`, and the score
//! ±2 for a like or a dislike + 4 × (retention − 0.5) + log2(1 + time / 180).
//! The mixes (`mixes()`): Favourites Mix, On Repeat, Rediscover, New For You and the
//! Daily Mix (in the order of SHA-1(date + path)), each with at most four songs of an
//! artist (the Daily Mix three), a mix under five songs left out.
//!
//! 2.9 (item 11): New For You (and so the Daily Mix, which draws from it) no longer asks for
//! the exact genre of the songs the user knows but where a song's genre lies on the Every
//! Noise at Once map (`genremap`): the genre term of its rank is the mean score of the known
//! songs whose genres lie near it, each weighed by how near (`genremap::nearness()`), with one
//! more song of score 0 at full weight in the mean (`genre_terms()`).  A song whose
//! genre is not on the map keeps the exact genre's mean.
//!
//! 2.39 (the user's ask of 2026-12-22: "make it like YouTube Music's algorithm", "also the
//! curated playlists"): one rank of every song for this listener, `taste_scores()`: its own
//! score plus how much the user likes what it is made of (`affinities()`: artist, album and
//! genre as before, and since 2.39 its mood, tempo and decade).  New For You, the Moods pages
//! and shuffle (`taste.rs`) all use it.  Its means are smoothed (`Mean`): one more song of
//! score 0 counts in each, so one lucky song no longer beats an artist the user has loved for
//! years.  New For You and Rediscover are drawn anew every week (`week_of()`,
//! `DISCOVER_DRAW`, `REDISCOVER_DRAW`), so they do not show the same songs until those are
//! played, and the Daily Mix is made from what was known when its day began
//! (`When::midnight`), so it no longer changes while the user listens to it.
//!
//! 2.40 (the user's choice of 2026-12-22, after asking to "try reverse engineering YT algorithm"):
//! each part of a rank counts as much as it matters to this listener (`Known::strengths`,
//! `learn.rs`), and a song the user keeps seeing in a mix without playing it slowly gives way in
//! New For You and Rediscover (`Known::ignored`, `IGNORED_SHARE`; what YouTube's ranking does
//! with "previous impressions").  With 48 simulated listeners who look at ten songs of New For You
//! a day for 40 days, that let them find 27.0 new songs they hear to the end instead of 23.9 when
//! what they play has to do with their taste, and 31.4 instead of 32.0 (no real difference) when
//! it is chance.
//!
//! The same answers in both languages: sums run over the plays as given (oldest first)
//! and over the songs sorted by path, every tie is broken by the path, and nothing is
//! ordered or compared on a value that went through `powf` or `log2` except as whole
//! millionths (`key()`), because those two may differ in the last bit between
//! platforms.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

use sha1::{Digest, Sha1};

use crate::json::{Obj, Value};
use crate::learn::{self, Strengths};
use crate::moods::Mood;
use crate::musiclib::{artist_pieces, Track};
use crate::pyunicode::{casefold, strip};
use crate::samename;
use crate::stats::{counted, local_parts, Play};

/// a play's weight halves every 60 days
pub const HALF_LIFE_DAYS: f64 = 60.0;
/// the retention of a song nothing is known about
pub const PRIOR_R: f64 = 0.5;
/// ... worth two plays
pub const PRIOR_N: f64 = 2.0;
/// a play of a song without a known duration is whole after this
pub const NO_DURATION_SECONDS: f64 = 30.0;
pub const LIKE_POINTS: f64 = 2.0;
pub const RETENTION_POINTS: f64 = 4.0;
/// seconds of recent listening to the end that are worth one point
pub const TIME_UNIT: f64 = 180.0;

/// a mix with fewer songs is left out
pub const MIN_SONGS: usize = 5;
pub const MAX_PER_ARTIST: usize = 4;
pub const DAILY_PER_ARTIST: usize = 3;
/// the artist limit gives way until a mix has this many songs
pub const MIN_FILL: usize = 12;
pub const FAVOURITES_SIZE: usize = 50;
pub const ON_REPEAT_SIZE: usize = 30;
pub const ON_REPEAT_DAYS: f64 = 30.0;
pub const REDISCOVER_SIZE: usize = 30;
pub const REDISCOVER_DAYS: f64 = 60.0;
pub const REDISCOVER_PLAYS: i64 = 3;
pub const REDISCOVER_RETENTION: f64 = 0.6;
pub const DISCOVER_SIZE: usize = 30;
/// New For You leaves out songs skipped more often than this
pub const DISCOVER_SKIPS: i64 = 1;
pub const DAILY_SIZE: usize = 40;
pub const DAILY_REDISCOVER: usize = 8;
pub const DAILY_DISCOVER: usize = 8;
/// each part of the Daily Mix is drawn from this many times its songs
pub const DAILY_POOL: usize = 3;
/// 2.10: the month's For You playlist (`monthly_mix()`): its size and its parts, drawn as
/// the Daily Mix's are
pub const MONTHLY_SIZE: usize = 50;
pub const MONTHLY_REDISCOVER: usize = 10;
pub const MONTHLY_DISCOVER: usize = 10;
/// 2.39: how much a song's mood, tempo and decade count beside its artist, album and genre
/// (`affinities()`): each is the difference between what the user thinks of songs like that and
/// of all the songs they know, so a trait they have no opinion on changes nothing.
pub const MOOD_WEIGHT: f64 = 0.5;
pub const TEMPO_WEIGHT: f64 = 0.25;
pub const ERA_WEIGHT: f64 = 0.25;
/// 2.39: how much the week's draw (`weekly()`, times points of score) counts in New For You,
/// where more of it would let worse songs in for better ones (about half of the mix stays from
/// one week to the next in a library with many songs to choose from) ...
pub const DISCOVER_DRAW: f64 = 0.1;
/// ... and in Rediscover, whose songs are all loved ones
pub const REDISCOVER_DRAW: f64 = 0.5;
/// 2.40: what a suggestion loses for each day the user saw it in a mix and did not play it, from
/// the second day on, as a share of the mix's draw (`DISCOVER_DRAW`, `REDISCOVER_DRAW`): 0.05
/// points in New For You (0.1 and more brought worse songs in sooner than they found better
/// ones) and 0.25 in Rediscover, whose songs are all loved ones ...
pub const IGNORED_SHARE: f64 = 0.5;
/// ... for at most this many days
pub const IGNORED_MOST: u32 = 6;
const DAY: f64 = 86400.0;

/// id, name, description (English; the apps show them through `i18n::tr()`)
pub const MIXES: [(&str, &str, &str); 5] = [
    ("favourites", "Favourites Mix", "The songs you like and listen to the most."),
    ("on_repeat", "On Repeat", "What you played most in the last 30 days."),
    ("rediscover", "Rediscover", "Songs you loved and have not played for a while."),
    ("discover", "New For You", "Songs you have not played yet, close to what you like."),
    ("daily", "Daily Mix", "A different mix every day: favourites, old loves and new songs."),
];
pub const HOW_NOTE: &str = "Made on this computer from your likes, how much of each song you listen to, the time you spend with it \
     and what your favourites have in common: artist, album, mood, tempo, decade and where their genres lie on the Every Noise at Once \
     genre map. Your skips teach it which of these matter to you, and songs you keep seeing here without playing them slowly give way \
     to others.";
pub const EMPTY_NOTE: &str = "Play and like some songs, and your mixes will appear here.";

/// What the app knows about the listener and the library: what every mix is made from.
#[derive(Clone, Copy)]
pub struct Known<'a> {
    pub tracks: &'a [Track],
    /// oldest first, as `Library::plays()` gives them
    pub plays: &'a [Play],
    pub liked: &'a [String],
    pub disliked: &'a [String],
    /// the songs' moods as the player shows them (a song not analysed yet has none)
    pub moods: &'a HashMap<String, Mood>,
    /// 2.40: how much each part of a rank matters to this listener (`learn::learn()`; None: as
    /// in 2.39)
    pub strengths: Option<&'a Strengths>,
    /// 2.40: on how many earlier days each song was on the screen in a mix without being played
    /// (`musiclib::Library::ignored()`; None: not known)
    pub ignored: Option<&'a HashMap<String, u32>>,
}

/// The moment the mixes are made for.
#[derive(Clone, Debug, PartialEq)]
pub struct When {
    pub now: f64,
    /// when the local day of `now` began: the Daily Mix is made from what was known then
    pub midnight: f64,
    /// `day_of(now)`, the Daily Mix's
    pub day: String,
    /// `week_of(now)`, the draw of New For You and Rediscover
    pub week: String,
}

impl When {
    pub fn at(now: f64) -> When {
        let t = local_parts(now);
        let minutes = (now / 60.0).floor() - (t.hour * 60 + t.minute) as f64;
        When { now, midnight: minutes * 60.0, day: day_of(now), week: week_of(now) }
    }
}

/// What the history says about one song.
#[derive(Clone, Debug, PartialEq)]
pub struct SongStats {
    pub path: String,
    /// counted plays (`stats::counted()`)
    pub plays: i64,
    /// logged plays that are not counted
    pub skips: i64,
    /// every logged second
    pub seconds: f64,
    /// Unix time of the newest play, 0.0 = never
    pub last_played: f64,
    /// recency-weighted, smoothed part of the song heard
    pub retention: f64,
    /// recency-weighted seconds, each play's by the part heard
    pub time: f64,
    pub score: f64,
    /// the same without the recency weight
    pub plain_retention: f64,
    pub plain_score: f64,
    /// counted plays of the last `ON_REPEAT_DAYS` days
    pub recent_plays: i64,
    /// seconds of the last `ON_REPEAT_DAYS` days
    pub recent_seconds: f64,
    pub liked: bool,
    pub disliked: bool,
}

impl SongStats {
    pub fn new(path: &str) -> SongStats {
        SongStats {
            path: path.to_string(),
            plays: 0,
            skips: 0,
            seconds: 0.0,
            last_played: 0.0,
            retention: PRIOR_R,
            time: 0.0,
            score: 0.0,
            plain_retention: PRIOR_R,
            plain_score: 0.0,
            recent_plays: 0,
            recent_seconds: 0.0,
            liked: false,
            disliked: false,
        }
    }

    pub fn to_json(&self) -> Value {
        Obj::new()
            .put("path", self.path.as_str())
            .put("plays", self.plays)
            .put("skips", self.skips)
            .put("seconds", self.seconds)
            .put("last_played", self.last_played)
            .put("retention", self.retention)
            .put("time", self.time)
            .put("score", self.score)
            .put("plain_retention", self.plain_retention)
            .put("plain_score", self.plain_score)
            .put("recent_plays", self.recent_plays)
            .put("recent_seconds", self.recent_seconds)
            .put("liked", self.liked)
            .put("disliked", self.disliked)
            .build()
    }
}

/// `x` in whole millionths: what scores and seconds are ordered and compared by.
pub fn key(x: f64) -> i64 {
    (x * 1e6 + 0.5).floor() as i64
}

/// The part of a song that one play heard, 0..1.
pub fn heard(seconds: f64, duration: f64) -> f64 {
    let seconds = if seconds > 0.0 { seconds } else { 0.0 };
    let part = if duration > 0.0 { seconds / duration } else { seconds / NO_DURATION_SECONDS };
    if part < 1.0 {
        part
    } else {
        1.0
    }
}

/// The recency weight of a play that old (a play "in the future" counts as now).
pub fn weight(age_seconds: f64) -> f64 {
    let age = if age_seconds > 0.0 { age_seconds } else { 0.0 };
    0.5f64.powf(age / DAY / HALF_LIFE_DAYS)
}

pub fn score_of(liked: bool, disliked: bool, retention: f64, seconds: f64) -> f64 {
    let like = (if liked { LIKE_POINTS } else { 0.0 }) - (if disliked { LIKE_POINTS } else { 0.0 });
    like + RETENTION_POINTS * (retention - PRIOR_R) + (1.0 + seconds / TIME_UNIT).log2()
}

/// The statistics of every song that was played, liked or disliked, by its path
/// (plays oldest first, as `Library::plays()` gives them).
pub fn song_stats(plays: &[Play], liked: &[String], disliked: &[String], now: f64) -> HashMap<String, SongStats> {
    let liked: HashSet<&str> = liked.iter().map(String::as_str).collect();
    let disliked: HashSet<&str> = disliked.iter().map(String::as_str).collect();
    let mut out: HashMap<String, SongStats> = HashMap::new();
    // Σ w·r, Σ w, Σ w·seconds·r, Σ r, n, Σ seconds·r
    let mut sums: HashMap<String, [f64; 6]> = HashMap::new();
    let recent = now - ON_REPEAT_DAYS * DAY;
    for p in plays {
        let s = out.entry(p.path.clone()).or_insert_with(|| SongStats::new(&p.path));
        let a = sums.entry(p.path.clone()).or_insert([0.0; 6]);
        let seconds = if p.seconds > 0.0 { p.seconds } else { 0.0 };
        let c = counted(p);
        if c {
            s.plays += 1;
        } else {
            s.skips += 1;
        }
        s.seconds += seconds;
        if p.started > s.last_played {
            s.last_played = p.started;
        }
        if p.started >= recent {
            s.recent_seconds += seconds;
            if c {
                s.recent_plays += 1;
            }
        }
        let r = heard(seconds, p.duration);
        let w = weight(now - p.started);
        a[0] += w * r;
        a[1] += w;
        a[2] += w * seconds * r;
        a[3] += r;
        a[4] += 1.0;
        a[5] += seconds * r;
    }
    for path in liked.iter().chain(disliked.iter()) {
        if !out.contains_key(*path) {
            out.insert(path.to_string(), SongStats::new(path));
        }
    }
    for (path, s) in out.iter_mut() {
        let a = sums.get(path).copied().unwrap_or([0.0; 6]);
        s.liked = liked.contains(path.as_str());
        s.disliked = disliked.contains(path.as_str());
        s.retention = (a[0] + PRIOR_R * PRIOR_N) / (a[1] + PRIOR_N);
        s.time = a[2];
        s.score = score_of(s.liked, s.disliked, s.retention, s.time);
        s.plain_retention = (a[3] + PRIOR_R * PRIOR_N) / (a[4] + PRIOR_N);
        s.plain_score = score_of(s.liked, s.disliked, s.plain_retention, a[5]);
    }
    out
}

// --------------------------------------------------------------- artists ---

/// The artist a song counts for in the mixes' limits: the first name of its artist
/// field (else of its album artist), in any case; "" without one.  2.62: two artists with the
/// same name are two (`samename.rs`).
pub fn artist_key(t: &Track) -> String {
    let mut pieces = artist_pieces(&t.artist);
    if pieces.is_empty() {
        pieces = artist_pieces(&t.album_artist);
    }
    let first = samename::page_names(pieces.into_iter().take(1).collect(), t);
    first.first().map(|p| casefold(p)).unwrap_or_default()
}

/// The album a song belongs to for New For You ("" without an album tag).
pub fn album_key(t: &Track) -> String {
    let album = casefold(strip(&t.album));
    if album.is_empty() {
        return album;
    }
    let artist = if t.album_artist.is_empty() { &t.artist } else { &t.album_artist };
    format!("{album}\u{0}{}", casefold(strip(artist)))
}

pub fn genre_key(t: &Track) -> String {
    casefold(strip(&t.genre))
}

/// The first `size` of `paths` with at most `per_artist` songs of an artist (songs
/// without an artist, "", are not limited), in their order.  While that leaves fewer
/// than `MIN_FILL` songs and some were refused, the limit rises by one.
pub fn limit_artists(paths: &[String], artist_of: &dyn Fn(&str) -> String, size: usize, per_artist: usize) -> Vec<String> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut taken: Vec<usize> = vec![];
    let mut rest: Vec<usize> = (0..paths.len()).collect();
    let (mut limit, mut target) = (per_artist, size);
    while !rest.is_empty() && taken.len() < target {
        let mut left = vec![];
        for i in rest {
            let k = artist_of(&paths[i]);
            if taken.len() < target && (k.is_empty() || counts.get(&k).copied().unwrap_or(0) < limit) {
                taken.push(i);
                if !k.is_empty() {
                    *counts.entry(k).or_insert(0) += 1;
                }
            } else {
                left.push(i);
            }
        }
        rest = left;
        limit += 1;
        target = size.min(MIN_FILL);
    }
    taken.sort();
    taken.into_iter().map(|i| paths[i].clone()).collect()
}

/// `paths` with two songs of one artist not following each other where that can be
/// avoided, otherwise in their order: each place gets the first song left whose artist
/// is not the one before it; an artist who has half of the songs left (or more) goes
/// first, or their songs would meet at the end.
pub fn spread_artists(paths: &[String], artist_of: &dyn Fn(&str) -> String) -> Vec<String> {
    let mut left: Vec<(String, String)> = paths.iter().map(|p| (p.clone(), artist_of(p))).collect();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for (_, k) in &left {
        if !k.is_empty() {
            *counts.entry(k.clone()).or_insert(0) += 1;
        }
    }
    let mut out = Vec::with_capacity(left.len());
    let mut prev = String::new();
    while !left.is_empty() {
        let n = left.len();
        // an artist who needs every other place from here on
        let pick = left
            .iter()
            .position(|(_, k)| !k.is_empty() && *k != prev && 2 * counts[k] >= n)
            .or_else(|| left.iter().position(|(_, k)| k.is_empty() || *k != prev))
            .unwrap_or(0);
        let (path, k) = left.remove(pick);
        if !k.is_empty() {
            *counts.get_mut(&k).unwrap() -= 1;
        }
        prev = k;
        out.push(path);
    }
    out
}

// ------------------------------------------------------------------ the day ---

/// The local date of `now` as the Daily Mix uses it: "2026-11-25".
pub fn day_of(now: f64) -> String {
    let t = local_parts(now);
    format!("{:04}-{:02}-{:02}", t.year, t.month, t.day)
}

/// 2.39: the local week of `now` for the draw of New For You and Rediscover: the date of its
/// Monday, "2026-12-21".
pub fn week_of(now: f64) -> String {
    let t = local_parts(now);
    // from noon, so an hour of summer time never reaches another day
    let noon = now - (t.hour as f64 - 12.0) * 3600.0;
    day_of(noon - t.wday as f64 * DAY)
}

/// 2.39: `path`'s luck in the week's draw: a Gumbel number made from SHA-1(week + path).
/// Sorting by score plus a share of it is a draw in which a better song has the better chance,
/// not a certainty.
pub fn weekly(week: &str, path: &str) -> f64 {
    let hex = day_hash(week, path);
    let n = u64::from_str_radix(&hex[..12], 16).unwrap_or(0) as f64;
    let u = (n + 0.5) / (1u64 << 48) as f64;
    -(-u.ln()).ln()
}

pub fn day_hash(day: &str, path: &str) -> String {
    let mut h = Sha1::new();
    h.update(day.as_bytes());
    h.update(path.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// `paths` in the day's order: by SHA-1(day + path), then the path.
pub fn day_order(day: &str, paths: &[String]) -> Vec<String> {
    let mut keyed: Vec<(String, &String)> = paths.iter().map(|p| (day_hash(day, p), p)).collect();
    keyed.sort();
    keyed.into_iter().map(|(_, p)| p.clone()).collect()
}

// ---------------------------------------------------------------- the mixes ---

/// The songs each mix chooses from, best first, before the limit per artist.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Candidates {
    pub favourites: Vec<String>,
    pub on_repeat: Vec<String>,
    pub rediscover: Vec<String>,
    pub discover: Vec<String>,
}

/// One mix: its id, name and description in English (`MIXES`) and its songs in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Mix {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub paths: Vec<String>,
}

fn by_key(mut rows: Vec<(i64, i64, &str)>) -> Vec<String> {
    rows.sort();
    rows.into_iter().map(|(_, _, p)| p.to_string()).collect()
}

/// 2.9 (item 11): the genre term of each genre field of `library` (sorted by path), from the
/// songs the user knows (`known`: played, liked or disliked) and their scores: the mean score
/// of the known songs near the field's places on the Every Noise at Once map
/// (`genremap::places_with()`: each of its genres whose name is exactly on the map), each
/// weighed by its nearness (`genremap::nearness()`), with one
/// more song of score 0 at full weight (1000) in the mean, so few or far neighbours count
/// less and the nearer genre more.  A known song with several places gives each its share,
/// and a field with several places takes the mean of its places.  None for a field off the
/// map.
pub fn genre_terms<'a>(library: &[&'a Track], known: &dyn Fn(&Track) -> Option<f64>) -> HashMap<Cow<'a, str>, Option<f64>> {
    // the fields split as the Genres page splits them (1d), each genre exactly on the map
    let whole = crate::musiclib::known_genres_in(library.iter().map(|t| t.genre.as_str()));
    let mut places: HashMap<Cow<'a, str>, Vec<(i64, i64)>> = HashMap::new();
    for t in library {
        let field = t.genre_field();
        if !places.contains_key(&field) {
            let at = crate::genremap::places_with(&field, &whole);
            places.insert(field, at);
        }
    }
    // each place of the known songs: (Σ score × share, Σ share), in the order of the places
    let mut near: BTreeMap<(i64, i64), (f64, f64)> = BTreeMap::new();
    for t in library {
        let Some(score) = known(t) else { continue };
        let q = &places[&t.genre_field()];
        let n = q.len() as f64;
        for x in q {
            let e = near.entry(*x).or_insert((0.0, 0.0));
            e.0 += score / n;
            e.1 += 1.0 / n;
        }
    }
    places
        .into_iter()
        .map(|(field, places)| {
            if places.is_empty() {
                return (field, None);
            }
            let (mut a, mut b) = (0.0f64, 0.0f64);
            for x in &places {
                for (q, (sa, sb)) in &near {
                    let w = crate::genremap::nearness(crate::genremap::distance(*x, *q));
                    if w > 0 {
                        a += w as f64 * sa;
                        b += w as f64 * sb;
                    }
                }
            }
            let k = places.len() as f64;
            (field, Some((a / k) / (b / k + 1000.0)))
        })
        .collect()
}

/// The mean score of the known songs that share something, with one more song of score 0 in it
/// (2.39): a single song says less than ten.
#[derive(Clone, Copy, Debug, Default)]
struct Mean {
    sum: f64,
    n: f64,
}

impl Mean {
    fn add(&mut self, score: f64, share: f64) {
        self.sum += score * share;
        self.n += share;
    }

    fn get(&self) -> f64 {
        self.sum / (self.n + 1.0)
    }
}

/// The decade of a song ("1990"), "" without a year.
fn era_key(t: &Track) -> String {
    match crate::playqueue::era_of(&t.year) {
        0 => String::new(),
        y => y.to_string(),
    }
}

/// 2.39: how much the user likes what each song of `library` (sorted by path) is made of, from
/// the scores of the songs they know (played, liked or disliked): (2 × its artist + its album +
/// its genre) / 4, each the smoothed mean of the known songs that share it (the genre by the
/// map, `genre_terms()`), plus what they think of songs in its mood, at its tempo and from its
/// decade, compared with all the songs they know (`MOOD_WEIGHT` ...).  A missing tag, or a song
/// whose mood is not analysed yet, counts 0.
pub fn affinities<'a>(library: &[&'a Track], stats: &HashMap<String, SongStats>, moods: &HashMap<String, Mood>, strengths: Option<&Strengths>) -> HashMap<&'a str, f64> {
    let s = strengths.map_or([1.0; learn::TASTE_PARTS], |s| s.taste);
    let known = |t: &Track| stats.get(&t.path).filter(|s| s.plays > 0 || s.liked || s.disliked).map(|s| s.score);
    let labels = |t: &Track| -> (Vec<String>, String) {
        moods.get(&t.path).map(|m| (m.moods().map(str::to_string).collect(), m.tempo.clone())).unwrap_or_default()
    };
    let keys_of: [fn(&Track) -> String; 4] = [artist_key, album_key, genre_key, era_key];
    let mut means: [HashMap<String, Mean>; 4] = Default::default();
    let mut mood: HashMap<String, Mean> = HashMap::new();
    let mut tempo: HashMap<String, Mean> = HashMap::new();
    let mut all = Mean::default();
    for t in library {
        let Some(score) = known(t) else { continue };
        all.add(score, 1.0);
        for (table, key_of) in means.iter_mut().zip(keys_of) {
            let k = key_of(t);
            if !k.is_empty() {
                table.entry(k).or_default().add(score, 1.0);
            }
        }
        let (in_moods, at) = labels(t);
        let share = 1.0 / in_moods.len().max(1) as f64;
        for m in in_moods {
            mood.entry(m).or_default().add(score, share);
        }
        if !at.is_empty() {
            tempo.entry(at).or_default().add(score, 1.0);
        }
    }
    // against the mean of everything known: songs with the trait pull it from there, not from 0
    let usual = if all.n > 0.0 { all.sum / all.n } else { 0.0 };
    let against = |m: Option<&Mean>| m.map_or(0.0, |m| (m.sum - usual * m.n) / (m.n + 1.0));
    let terms = genre_terms(library, &known);
    library
        .iter()
        .map(|t| {
            let mean = |i: usize| means[i].get(&keys_of[i](t)).map_or(0.0, Mean::get);
            // 2.9 (item 11): the genre term from the map, the exact genre's mean for a genre off it
            let genre = terms.get(&t.genre_field()).copied().flatten().unwrap_or_else(|| mean(2));
            let (in_moods, at) = labels(t);
            let of_moods = in_moods.iter().map(|m| against(mood.get(m))).sum::<f64>() / in_moods.len().max(1) as f64;
            let sound = s[learn::MOOD] * MOOD_WEIGHT * of_moods
                + s[learn::TEMPO] * TEMPO_WEIGHT * against(tempo.get(&at))
                + s[learn::ERA] * ERA_WEIGHT * against(means[3].get(&era_key(t)));
            let made_of = 2.0 * s[learn::ARTIST] * mean(0) + s[learn::ALBUM] * mean(1) + s[learn::GENRE] * genre;
            (t.path.as_str(), made_of / 4.0 + sound)
        })
        .collect()
}

/// Each path of `tracks` once (the last track of a path), by path.
fn by_path(tracks: &[Track]) -> Vec<&Track> {
    tracks.iter().map(|t| (t.path.as_str(), t)).collect::<BTreeMap<_, _>>().into_values().collect()
}

/// 2.39: every song of the library ranked for this listener: its own score plus its affinity
/// (`affinities()`).  0 for a song nothing is known about; a disliked or skipped song sinks.
pub fn taste_scores(k: &Known, now: f64) -> HashMap<String, f64> {
    let stats = song_stats(k.plays, k.liked, k.disliked, now);
    let library = by_path(k.tracks);
    let near = affinities(&library, &stats, k.moods, k.strengths);
    let own = k.strengths.map_or(1.0, |s| s.taste[learn::OWN]);
    near.into_iter().map(|(p, a)| (p.to_string(), a + own * stats.get(p).map_or(0.0, |s| s.score))).collect()
}

/// `paths` with the best `scores` first (`taste_scores()`, compared through `key()`); songs of
/// equal score keep their order.  The Moods pages' order.
pub fn taste_order(paths: &[String], scores: &HashMap<String, f64>) -> Vec<String> {
    let mut out = paths.to_vec();
    out.sort_by_key(|p| -key(scores.get(p).copied().unwrap_or(0.0)));
    out
}

/// The songs each mix chooses from at `now`, best first; `week` (`week_of()`) draws New For You
/// and Rediscover.
pub fn candidates(k: &Known, now: f64, week: &str) -> Candidates {
    let stats = song_stats(k.plays, k.liked, k.disliked, now);
    let dis: HashSet<&str> = k.disliked.iter().map(String::as_str).collect();
    let library = by_path(k.tracks);
    let songs: Vec<&Track> = library.iter().copied().filter(|t| !dis.contains(t.path.as_str())).collect();
    let blank = SongStats::new("");
    let st = |t: &Track| stats.get(&t.path).unwrap_or(&blank);
    // 2.40: what the user keeps seeing and not playing gives way to the songs after it; it only
    // changes the order, so a mix is never empty for it
    let ignored = |path: &str| {
        let days = k.ignored.and_then(|i| i.get(path)).copied().unwrap_or(0);
        IGNORED_SHARE * days.saturating_sub(1).min(IGNORED_MOST) as f64
    };

    let favourites = by_key(songs.iter().filter(|t| key(st(t).score) > 0).map(|t| (-key(st(t).score), 0, t.path.as_str())).collect());
    let on_repeat = by_key(
        songs
            .iter()
            .filter(|t| st(t).recent_plays > 0 && key(st(t).score) > 0)
            .map(|t| (-st(t).recent_plays, -key(st(t).recent_seconds), t.path.as_str()))
            .collect(),
    );
    let before = now - REDISCOVER_DAYS * DAY;
    let rediscover = by_key(
        songs
            .iter()
            .filter(|t| {
                let s = st(t);
                0.0 < s.last_played
                    && s.last_played < before
                    && key(s.plain_score) > 0
                    && (s.liked || (s.plays >= REDISCOVER_PLAYS && s.plain_retention >= REDISCOVER_RETENTION))
            })
            .map(|t| (-key(st(t).plain_score + REDISCOVER_DRAW * (weekly(week, &t.path) - ignored(&t.path))), 0, t.path.as_str()))
            .collect(),
    );
    let near = affinities(&library, &stats, k.moods, k.strengths);
    let own = k.strengths.map_or(1.0, |s| s.taste[learn::OWN]);
    let mut ranks = vec![];
    for t in &songs {
        let s = st(t);
        if s.plays > 0 || s.liked || s.skips > DISCOVER_SKIPS {
            continue;
        }
        let rank = near[t.path.as_str()] + own * s.score;
        if key(rank) > 0 {
            ranks.push((-key(rank + DISCOVER_DRAW * (weekly(week, &t.path) - ignored(&t.path))), 0, t.path.as_str()));
        }
    }
    Candidates { favourites, on_repeat, rediscover, discover: by_key(ranks) }
}

fn first(v: &[String], n: usize) -> &[String] {
    &v[..v.len().min(n)]
}

/// The Daily Mix of `day` from the mixes' candidates (see the Python module's text).
pub fn daily_mix(day: &str, pools: &Candidates, artist_of: &dyn Fn(&str) -> String) -> Vec<String> {
    drawn_mix(day, pools, artist_of, (DAILY_SIZE, DAILY_REDISCOVER, DAILY_DISCOVER, DAILY_PER_ARTIST))
}

/// A mix drawn as the Daily Mix is, in the order of `seed` (a day, or a month for
/// `monthly_mix()`): `rediscover` songs from the best of Rediscover, `discover` from New For
/// You and the rest from the Favourites Mix, at most `per_artist` songs of an artist (more
/// until the mix has `MIN_FILL` songs), each part drawn from `DAILY_POOL` times its songs.
fn drawn_mix(
    seed: &str,
    pools: &Candidates,
    artist_of: &dyn Fn(&str) -> String,
    (size, rediscover, discover, per_artist): (usize, usize, usize, usize),
) -> Vec<String> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut chosen: Vec<String> = vec![];
    let mut seen: HashSet<String> = HashSet::new();
    let mut take = |pool: &[String], quota: usize, limit: usize, chosen: &mut Vec<String>| {
        let mut got = 0;
        for p in pool {
            if got >= quota {
                break;
            }
            let k = artist_of(p);
            if seen.contains(p) || (!k.is_empty() && counts.get(&k).copied().unwrap_or(0) >= limit) {
                continue;
            }
            seen.insert(p.clone());
            chosen.push(p.clone());
            got += 1;
            if !k.is_empty() {
                *counts.entry(k).or_insert(0) += 1;
            }
        }
        got
    };
    take(&day_order(seed, first(&pools.rediscover, DAILY_POOL * rediscover)), rediscover, per_artist, &mut chosen);
    take(&day_order(seed, first(&pools.discover, DAILY_POOL * discover)), discover, per_artist, &mut chosen);
    let rest = size - rediscover - discover;
    let favourites = day_order(seed, first(&pools.favourites, DAILY_POOL * rest));
    let room = size - chosen.len();
    take(&favourites, room, per_artist, &mut chosen);
    let mut limit = per_artist;
    while chosen.len() < MIN_FILL {
        limit += 1;
        let room = MIN_FILL - chosen.len();
        // nothing taken: every favourite is in the mix
        if take(&favourites, room, limit, &mut chosen) == 0 {
            break;
        }
    }
    spread_artists(&day_order(seed, &chosen), artist_of)
}

/// The local month of `now` as the month's For You playlist uses it: "2026-12".
pub fn month_of(now: f64) -> String {
    let t = local_parts(now);
    format!("{:04}-{:02}", t.year, t.month)
}

/// 2.10 (the user's ask of 2026-12-09: "make a for you playlist for every month"): the songs
/// of `month`'s ("YYYY-MM", `month_of(now)`) For You playlist, up to `MONTHLY_SIZE`: drawn
/// as the Daily Mix is (favourites, songs to rediscover and new songs close to what the
/// user likes), in the month's order; empty when it would have fewer than `MIN_SONGS`.
pub fn monthly_mix(k: &Known, when: &When, month: &str) -> Vec<String> {
    let pools = candidates(k, when.now, &when.week);
    let artists: HashMap<&str, String> = k.tracks.iter().map(|t| (t.path.as_str(), artist_key(t))).collect();
    let artist_of = |path: &str| artists.get(path).cloned().unwrap_or_default();
    let mix = drawn_mix(month, &pools, &artist_of, (MONTHLY_SIZE, MONTHLY_REDISCOVER, MONTHLY_DISCOVER, MAX_PER_ARTIST));
    if mix.len() < MIN_SONGS {
        return vec![];
    }
    mix
}

/// The mixes at `when`, in `MIXES`' order, those with fewer than `MIN_SONGS` songs left out.
/// The Daily Mix is drawn from what was known at midnight (2.39), so listening to it does not
/// change it; a song disliked today leaves it all the same.
pub fn mixes(k: &Known, when: &When) -> Vec<Mix> {
    let pools = candidates(k, when.now, &when.week);
    let earlier = &k.plays[..k.plays.partition_point(|p| p.started < when.midnight)];
    let morning = candidates(&Known { plays: earlier, ..*k }, when.midnight, &when.week);
    let artists: HashMap<&str, String> = k.tracks.iter().map(|t| (t.path.as_str(), artist_key(t))).collect();
    let artist_of = |path: &str| artists.get(path).cloned().unwrap_or_default();
    // (all of it is from today for someone who only just started: then from what is known now)
    let mut daily = daily_mix(&when.day, &morning, &artist_of);
    if daily.len() < MIN_SONGS {
        daily = daily_mix(&when.day, &pools, &artist_of);
    }
    let limited = |pool: &[String], size: usize| spread_artists(&limit_artists(pool, &artist_of, size, MAX_PER_ARTIST), &artist_of);
    let mut paths = [
        limited(&pools.favourites, FAVOURITES_SIZE),
        limited(&pools.on_repeat, ON_REPEAT_SIZE),
        limited(&pools.rediscover, REDISCOVER_SIZE),
        limited(&pools.discover, DISCOVER_SIZE),
        daily,
    ];
    MIXES
        .iter()
        .zip(paths.iter_mut())
        .filter(|(_, p)| p.len() >= MIN_SONGS)
        .map(|((id, name, description), p)| Mix { id, name, description, paths: std::mem::take(p) })
        .collect()
}
