//! How much each thing about a song matters to this listener (2.40, the user's choice of
//! 2026-12-22 after asking to "try reverse engineering YT algorithm": what Google's engineers
//! have published is that their ranking learns from what people do how much each signal counts,
//! while 2.39 used the same strengths for everyone).
//!
//! `Strengths` is a factor for each part of what `recommend::taste_scores()`, New For You and
//! `taste::Weigher` add up: 1 is 2.39's strength, 0 "does not matter to this listener".
//! `learn()` finds them from the play history alone, on this computer.  It goes through the
//! plays in order and writes down what each part said about the song just before it was played
//! (`Replay`), then fits a logistic regression of "heard for half of it or more" on those
//! parts.  Its prior is that every part counts as in 2.39: with few plays, no skips or parts
//! that say nothing, the factors stay near 1, and only what the history shows clearly moves
//! them.  The factors are then scaled so that the parts of a song's rank together, and those of
//! the sitting together, weigh as much as before: how strongly shuffle prefers one song over
//! another, and how much this sitting counts against the whole history, does not change, only why.
//! (Learning that balance too made long histories worse: a rank past `taste::TASTE_FULL` counts
//! no more, so strength moved there from the sitting was lost.)
//!
//! What is left out on purpose: how recently a song was played (`taste::FRESH`) keeps its
//! strength, since people do hear their favourites to the end again, and learning from that
//! would play the same songs more and more (the feedback loop described for YouTube Music's own
//! ranking); it is only in the fit so that the other parts are not blamed for it.  Likes are
//! not in the replay, because nothing says when a song was liked.
//!
//! Measured with 64 simulated listeners who each care about different things (1,000 songs, then
//! 15 sittings of 25 songs): 32.8 % of the songs would be skipped instead of 34.2 % after 60 days
//! of history (18 plays a day), 31.8 % instead of 32.9 % after 240 days and 35.7 % instead of
//! 36.5 % after 15; a song of New For You would be heard to the end 69.9 % of the time instead of
//! 68.4 %.  With the factors of another listener it was 33.6 %, and New For You got worse
//! (67.1 %): what is learned is personal.

use std::collections::HashMap;

use crate::recommend::{heard, score_of, weight, ERA_WEIGHT, MOOD_WEIGHT, PRIOR_N, PRIOR_R, TEMPO_WEIGHT};
use crate::stats::{counted, Play};
use crate::taste::{reaction, sitting, Session, Together, Traits, FRESH, FRESH_DAYS, SESSION, SESSION_PARTS, TASTE, TASTE_FULL};

/// the parts of a song's rank: its own plays, then what songs that share something with it
/// were worth
pub const TASTE_PARTS: usize = 7;
pub const OWN: usize = 0;
pub const ARTIST: usize = 1;
pub const ALBUM: usize = 2;
pub const GENRE: usize = 3;
pub const MOOD: usize = 4;
pub const TEMPO: usize = 5;
pub const ERA: usize = 6;

const PARTS: usize = TASTE_PARTS + SESSION_PARTS;
/// the regression's unknowns: the parts, how recently the song was played, the constant
const N: usize = PARTS + 2;

/// the newest plays that are learned from
pub const LEARN_PLAYS: usize = 3000;
/// fewer plays, or fewer skipped (or heard) ones, teach nothing
pub const LEARN_MIN: usize = 100;
pub const LEARN_MIN_EACH: usize = 20;
/// how sure 2.39's strengths are: the spread of the factors around 1 that is expected
pub const PRIOR_SPREAD: f64 = 1.0;
/// a part counts at most this many times as much as in 2.39
pub const MOST: f64 = 3.0;
/// a song's own plays never count for less than this
pub const LEAST_OWN: f64 = 0.5;

/// The factor of each part; 1 everywhere is what 2.39 did for everyone.
#[derive(Clone, Debug, PartialEq)]
pub struct Strengths {
    /// `OWN` ... `ERA`
    pub taste: [f64; TASTE_PARTS],
    /// this sitting's, in the order of `taste::Session::parts()`
    pub session: [f64; SESSION_PARTS],
}

impl Default for Strengths {
    fn default() -> Strengths {
        Strengths { taste: [1.0; TASTE_PARTS], session: [1.0; SESSION_PARTS] }
    }
}

/// Σ score and Σ share of the known songs with a trait.
type Sum = (f64, f64);

/// The listener's taste as it was before each play, kept up to date play by play: the same
/// parts as `recommend::affinities()` without the likes.
struct Replay<'a> {
    traits: &'a Traits,
    /// per song: Σ w·r, Σ w, Σ w·seconds·r (`recommend::song_stats()`), at the time of the last play
    songs: HashMap<&'a str, ([f64; 3], f64)>,
    /// the score each known song is in the sums with
    scores: HashMap<&'a str, f64>,
    sums: HashMap<u32, Sum>,
    all: Sum,
}

impl<'a> Replay<'a> {
    fn score(&self, path: &str, now: f64) -> f64 {
        self.songs.get(path).map_or(0.0, |(s, at)| {
            let old = weight(now - at);
            score_of(false, false, (old * s[0] + PRIOR_R * PRIOR_N) / (old * s[1] + PRIOR_N), old * s[2])
        })
    }

    /// What each part says about a song now, in points of `taste_scores()`.
    fn parts(&self, path: &str, now: f64) -> [f64; TASTE_PARTS] {
        let mut out = [0.0; TASTE_PARTS];
        out[OWN] = self.score(path, now);
        let Some(t) = self.traits.of(path) else { return out };
        let sum = |id: u32| self.sums.get(&id).copied().unwrap_or((0.0, 0.0));
        let mean = |id: Option<u32>| id.map_or(0.0, |id| sum(id).0 / (sum(id).1 + 1.0));
        let usual = if self.all.1 > 0.0 { self.all.0 / self.all.1 } else { 0.0 };
        let against = |id: u32| (sum(id).0 - usual * sum(id).1) / (sum(id).1 + 1.0);
        out[ARTIST] = 2.0 * mean(t.artists.first().copied()) / 4.0;
        out[ALBUM] = mean(t.album) / 4.0;
        let (mut a, mut b) = (0.0, 0.0);
        for g in t.genres.iter() {
            for (near, w) in self.traits.near(*g) {
                a += w * sum(*near).0;
                b += w * sum(*near).1;
            }
        }
        let k = t.genres.len().max(1) as f64;
        out[GENRE] = (a / k) / (b / k + 1.0) / 4.0;
        out[MOOD] = MOOD_WEIGHT * t.moods.iter().map(|m| against(*m)).sum::<f64>() / t.moods.len().max(1) as f64;
        out[TEMPO] = TEMPO_WEIGHT * t.tempo.map_or(0.0, against);
        out[ERA] = ERA_WEIGHT * t.era.map_or(0.0, against);
        out
    }

    fn put(&mut self, path: &str, score: f64, sign: f64) {
        let Some(t) = self.traits.of(path) else { return };
        let mut add = |id: u32, share: f64| {
            let s = self.sums.entry(id).or_insert((0.0, 0.0));
            s.0 += sign * score * share;
            s.1 += sign * share;
        };
        for id in t.artists.first().into_iter().chain(&t.album).chain(&t.tempo).chain(&t.era) {
            add(*id, 1.0);
        }
        for ids in [t.genres.as_slice(), t.moods.as_slice()] {
            for id in ids {
                add(*id, 1.0 / ids.len() as f64);
            }
        }
        self.all.0 += sign * score;
        self.all.1 += sign;
    }

    fn played(&mut self, p: &'a Play) {
        let path = p.path.as_str();
        let r = heard(p.seconds, p.duration);
        let e = self.songs.entry(path).or_insert(([0.0; 3], p.started));
        let old = weight(p.started - e.1);
        e.0 = [old * e.0[0] + r, old * e.0[1] + 1.0, old * e.0[2] + p.seconds.max(0.0) * r];
        e.1 = p.started;
        let before = self.scores.get(path).copied();
        if before.is_some() || counted(p) {
            if let Some(s) = before {
                self.put(path, s, -1.0);
            }
            let s = self.score(path, p.started);
            self.put(path, s, 1.0);
            self.scores.insert(path, s);
        }
    }
}

/// The strengths the plays (oldest first) teach; 2.39's when they teach nothing.
pub fn learn(traits: &Traits, together: &Together, plays: &[Play]) -> Strengths {
    let mut replay = Replay { traits, songs: HashMap::new(), scores: HashMap::new(), sums: HashMap::new(), all: (0.0, 0.0) };
    let mut last: HashMap<&str, f64> = HashMap::new();
    let from = plays.len().saturating_sub(LEARN_PLAYS);
    let end = plays.last().map_or(0.0, |p| p.started);
    // what each part said, whether the song was heard, and how much the play counts
    let mut rows: Vec<([f64; N], bool, f64)> = vec![];
    for (i, p) in plays.iter().enumerate() {
        if let (true, Some(t)) = (i >= from, traits.of(&p.path)) {
            let mut x = [0.0; N];
            let parts = replay.parts(&p.path, p.started);
            let points: f64 = parts.iter().sum();
            // more than `TASTE_FULL` points count as that many (`taste::Weigher::weight()`)
            let full = if points.abs() > TASTE_FULL { TASTE_FULL / points.abs() } else { 1.0 };
            for (x, part) in x.iter_mut().zip(parts) {
                *x = part * full * TASTE / TASTE_FULL;
            }
            let sofar: Vec<(String, f64)> = sitting(&plays[..i], p.started).iter().map(|p| (p.path.clone(), reaction(p, false, false))).collect();
            for (x, part) in x[TASTE_PARTS..].iter_mut().zip(Session::new(traits, together, &sofar).parts(t)) {
                *x = part * SESSION;
            }
            x[PARTS] = last.get(p.path.as_str()).map_or(0.0, |at| -FRESH * 0.5f64.powf((p.started - at).max(0.0) / 86400.0 / FRESH_DAYS));
            x[PARTS + 1] = 1.0;
            rows.push((x, heard(p.seconds, p.duration) >= 0.5, weight((end - p.started) / 3.0)));
        }
        replay.played(p);
        last.insert(&p.path, p.started);
    }
    let kept = rows.iter().filter(|r| r.1).count();
    if rows.len() < LEARN_MIN || kept.min(rows.len() - kept) < LEARN_MIN_EACH {
        return Strengths::default();
    }
    let Some(f) = factors(&rows) else { return Strengths::default() };
    let mut out = Strengths::default();
    out.taste.copy_from_slice(&f[..TASTE_PARTS]);
    out.session.copy_from_slice(&f[TASTE_PARTS..]);
    out
}

/// The factors of the parts from what they said about each play.
fn factors(rows: &[([f64; N], bool, f64)]) -> Option<[f64; PARTS]> {
    // first how well 2.39's sum of the parts tells what is heard: the slope every part has
    // when they all count as before
    let whole: Vec<(Vec<f64>, bool, f64)> =
        rows.iter().map(|(x, y, w)| (vec![x[..PARTS].iter().sum(), x[PARTS], 1.0], *y, *w)).collect();
    let slope = fit(&whole, &[0.0; 3], &[0.01; 3])?[0];
    if slope <= 0.05 {
        return None; // the history says nothing about what this listener likes
    }
    // then each part's own slope, expected near that one
    let mut mean = [slope; N];
    let mut hold = [1.0 / (PRIOR_SPREAD * slope).powi(2); N];
    (mean[PARTS], mean[PARTS + 1]) = (0.0, 0.0);
    (hold[PARTS], hold[PARTS + 1]) = (0.01, 0.01);
    let all: Vec<(Vec<f64>, bool, f64)> = rows.iter().map(|(x, y, w)| (x.to_vec(), *y, *w)).collect();
    let b = fit(&all, &mean, &hold)?;
    let mut f = [0.0; PARTS];
    for (f, b) in f.iter_mut().zip(&b) {
        *f = (b / slope).clamp(0.0, MOST);
    }
    f[OWN] = f[OWN].max(LEAST_OWN);
    // the song's rank and the sitting each as strong as before
    for part in [0..TASTE_PARTS, TASTE_PARTS..PARTS] {
        let spread = |f: &[f64; PARTS]| {
            let v: Vec<f64> = rows.iter().map(|r| part.clone().map(|i| f[i] * r.0[i]).sum()).collect();
            let m = v.iter().sum::<f64>() / v.len() as f64;
            (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
        };
        let (before, after) = (spread(&[1.0; PARTS]), spread(&f));
        if before > 1e-9 && after > 1e-9 {
            for i in part {
                f[i] = (f[i] * before / after).min(MOST);
            }
        } else {
            f[part].fill(1.0);
        }
    }
    f.iter().all(|x| x.is_finite()).then_some(f)
}

/// Logistic regression by Newton's method with a normal prior (`mean`, and `hold` = 1 / its
/// variance): the slopes, None when they cannot be found.
fn fit(rows: &[(Vec<f64>, bool, f64)], mean: &[f64], hold: &[f64]) -> Option<Vec<f64>> {
    let n = mean.len();
    let mut b = mean.to_vec();
    for _ in 0..30 {
        let mut g: Vec<f64> = (0..n).map(|i| -hold[i] * (b[i] - mean[i])).collect();
        let mut h = vec![vec![0.0; n]; n];
        for (i, r) in h.iter_mut().enumerate() {
            r[i] = hold[i];
        }
        for (x, y, w) in rows {
            let z: f64 = x.iter().zip(&b).map(|(x, b)| x * b).sum();
            let p = 1.0 / (1.0 + (-z).exp());
            let e = w * (f64::from(u8::from(*y)) - p);
            let v = w * p * (1.0 - p);
            for i in 0..n {
                g[i] += e * x[i];
                for j in 0..=i {
                    h[i][j] += v * x[i] * x[j];
                }
            }
        }
        let step = solve(&mut h, g)?;
        // a step too long (songs told apart perfectly) is cut
        let long = step.iter().fold(0.0f64, |m, s| m.max(s.abs()));
        let cut = if long > 2.0 { 2.0 / long } else { 1.0 };
        for (b, s) in b.iter_mut().zip(&step) {
            *b += cut * s;
        }
        if long < 1e-9 {
            break;
        }
    }
    b.iter().all(|x| x.is_finite()).then_some(b)
}

/// x with h·x = g for a symmetric positive h given by its lower half (Cholesky).
fn solve(h: &mut [Vec<f64>], mut g: Vec<f64>) -> Option<Vec<f64>> {
    let n = g.len();
    for i in 0..n {
        for j in 0..=i {
            let s = h[i][j] - (0..j).map(|k| h[i][k] * h[j][k]).sum::<f64>();
            if i == j {
                if s.is_nan() || s <= 0.0 {
                    return None;
                }
                h[i][i] = s.sqrt();
            } else {
                h[i][j] = s / h[j][j];
            }
        }
    }
    for i in 0..n {
        g[i] = (g[i] - (0..i).map(|k| h[i][k] * g[k]).sum::<f64>()) / h[i][i];
    }
    for i in (0..n).rev() {
        g[i] = (g[i] - (i + 1..n).map(|k| h[k][i] * g[k]).sum::<f64>()) / h[i][i];
    }
    Some(g)
}
