//! Where the Song Map shows a library genre that the genre map does not have (the user's ask
//! of 2026-12-23: "auto place genre on map that doesn't exist based on analysis"): by how its
//! songs sound, never by its name.
//!
//! The mood analysis keeps 32 numbers of how each song sounds (`moodnet::sound()`).  Genres
//! whose place is known are the references: the library's own genres on the map, and the ones of
//! `assets/genremap/heard.tsv`, made from the Free Music Archive by
//! `rust/tools/gen_genre_sounds.py`, so that a library with few genres on the map has some too.
//! The place of any other genre follows from how much it sounds like each of them (kernel ridge
//! regression over the references' average sounds).
//!
//! It is a rough place.  `assets/genremap/README.md` has the figures: genres of the map placed
//! as if it did not have them.  So it is only shown (`GenreMap::shown_at()`); the mixes and
//! shuffle, which look 500 pixels around a genre, do not go by it.

use crate::genremap::{self, AutoPlace};
use crate::moodnet::SOUND;

/// A genre of the library: its name and how each of its analysed songs sounds.
pub type Songs<'a> = (&'a str, Vec<&'a [i8]>);

/// The genres heard in the Free Music Archive: a name of the map, the number of songs and
/// their average sound (two hexadecimal digits a number).
const HEARD: &str = include_str!("../../../../assets/genremap/heard.tsv");

/// How fast a reference counts less the less it sounds like the genre.
const KERNEL: f64 = 1.0;
/// How far a reference's place may be missed, and how much more so with few songs.
const LOOSE: f64 = 0.1;
const LOOSE_SONGS: f64 = 10.0;
/// References at most, those with the most songs first (the work grows with their cube).
const MOST: usize = 400;
/// Names nearer than this to each other would be drawn over one another.
const NAME_WIDTH: i64 = 150;
const NAME_HEIGHT: i64 = 20;

struct Reference {
    sound: Vec<f64>,
    songs: usize,
    place: (f64, f64),
}

/// The average of the sounds, one long; None without any.
fn average(sounds: &[&[i8]]) -> Option<Vec<f64>> {
    let mut sum = vec![0.0; SOUND];
    for s in sounds.iter().filter(|s| s.len() == SOUND) {
        for (a, v) in sum.iter_mut().zip(*s) {
            *a += *v as f64;
        }
    }
    let length = dot(&sum, &sum).sqrt();
    (length > 0.0).then(|| sum.into_iter().map(|v| v / length).collect())
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// `HEARD` as references, each at its genre's own place on the bundled map.
fn heard() -> &'static [Reference] {
    static ALL: std::sync::OnceLock<Vec<Reference>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let line = |l: &str| {
            let mut f = l.split('\t');
            let (name, songs, hex) = (f.next()?, f.next()?.parse().ok()?, f.next()?);
            let sound: Vec<i8> = (0..SOUND).filter_map(|i| u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()).map(|b| b as i8).collect();
            let (left, top) = genremap::bundled_place(name)?;
            Some(Reference { sound: average(&[&sound])?, songs, place: (left as f64, top as f64) })
        };
        HEARD.lines().filter(|l| !l.starts_with('#')).filter_map(line).collect()
    })
}

fn alike(a: &[f64], b: &[f64]) -> f64 {
    (-KERNEL * (1.0 - dot(a, b))).exp()
}

/// Solves `a` x = `b` for both columns of `b`; `a` is symmetric and positive definite (Cholesky).
fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let n = b.len();
    for j in 0..n {
        for i in j..n {
            let s = a[i][j] - dot(&a[i][..j], &a[j][..j]);
            a[i][j] = if i == j { s.max(1e-12).sqrt() } else { s / a[j][j] };
        }
    }
    for c in 0..2 {
        for i in 0..n {
            let s: f64 = (0..i).map(|k| a[i][k] * b[k][c]).sum();
            b[i][c] = (b[i][c] - s) / a[i][i];
        }
        for i in (0..n).rev() {
            let s: f64 = (i + 1..n).map(|k| a[k][i] * b[k][c]).sum();
            b[i][c] = (b[i][c] - s) / a[i][i];
        }
    }
    b
}

/// The places of those of the library's `genres` that the map does not have; one without an
/// analysed song gets none.
pub fn place(genres: &[Songs]) -> Vec<AutoPlace> {
    let map = genremap::map();
    let mut off: Vec<(&str, Vec<f64>)> = vec![];
    let mut own: Vec<Reference> = vec![];
    for (name, sounds) in genres {
        let Some(sound) = average(sounds) else { continue };
        if !map.counts(name) {
            off.push((name, sound));
            continue;
        }
        for i in map.positions_of(name) {
            let g = &map.genres[i];
            own.push(Reference { sound: sound.clone(), songs: sounds.len(), place: (g.left as f64, g.top as f64) });
        }
    }
    if off.is_empty() {
        return vec![];
    }
    let mut refs: Vec<&Reference> = own.iter().chain(heard()).collect();
    refs.sort_by_key(|r| std::cmp::Reverse(r.songs));
    refs.truncate(MOST);
    let n = refs.len() as f64;
    let middle = [refs.iter().map(|r| r.place.0).sum::<f64>() / n, refs.iter().map(|r| r.place.1).sum::<f64>() / n];
    let a = refs
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let loose = LOOSE * (1.0 + LOOSE_SONGS / r.songs.max(1) as f64);
            refs.iter().enumerate().map(|(j, s)| alike(&r.sound, &s.sound) + if i == j { loose } else { 0.0 }).collect()
        })
        .collect();
    let weights = solve(a, refs.iter().map(|r| [r.place.0 - middle[0], r.place.1 - middle[1]]).collect());

    off.sort_by(|a, b| a.0.cmp(b.0));
    let mut out: Vec<AutoPlace> = vec![];
    for (name, sound) in off {
        let like: Vec<f64> = refs.iter().map(|r| alike(&r.sound, &sound)).collect();
        let at = |c: usize, most: i64| {
            let v = middle[c] + like.iter().zip(&weights).map(|(k, w)| k * w[c]).sum::<f64>();
            (v.round() as i64).clamp(0, most)
        };
        let (left, mut top) = (at(0, genremap::WIDTH), at(1, genremap::HEIGHT));
        // genres of the same songs get the same place: one below the other
        while out.iter().any(|o| (o.left - left).abs() < NAME_WIDTH && (o.top - top).abs() < NAME_HEIGHT) {
            top += NAME_HEIGHT;
        }
        // the colour of the map around it
        let near = map.genres.iter().filter(|g| !g.auto && !g.added).min_by_key(|g| genremap::distance((g.left, g.top), (left, top)));
        let colour = near.map_or(genremap::ADDED_COLOUR.to_string(), |g| g.colour.clone());
        out.push(AutoPlace { name: name.to_string(), left, top, colour });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solves_both_columns() {
        let x = solve(vec![vec![4.0, 2.0, 0.6], vec![2.0, 5.0, 1.0], vec![0.6, 1.0, 3.0]], vec![[9.8, 4.0], [15.0, 2.0], [11.6, 0.6]]);
        for (got, want) in x.iter().zip([[1.0, 1.0], [2.0, 0.0], [3.0, 0.0]]) {
            assert!((got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9, "{x:?}");
        }
    }

    #[test]
    fn every_genre_heard_is_on_the_map() {
        let lines = HEARD.lines().filter(|l| !l.starts_with('#')).count();
        assert!(lines >= 40 && heard().len() == lines, "{} of {lines}", heard().len());
    }
}
