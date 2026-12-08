//! 2.9 (item 11): the genre map of Every Noise at Once (https://everynoise.com/, made by
//! Glenn McDonald), bundled as `assets/genremap/everynoise.tsv` (6,291 genres, read from
//! the page `engenremap.html` as the owner of this project saved it on 2026-12-08;
//! `assets/genremap/README.md` says how): each genre's place on the map, `left` and `top`
//! in the site's pixels (up the map is more mechanical and electric, down more organic;
//! left denser and more atmospheric, right spikier and bouncier), and its colour.  The site
//! states no licence; the owner decided to bundle it, credited (`CREDIT`) in About, the
//! READMEs and the release notes.
//!
//! A song's genre tag finds its place by the words it shares with the map's names
//! (`locate()`), not by the exact name, so "Electronic", "J-Pop" or "Alternative/Indie"
//! find theirs too: the words are lower-cased and split at spaces, hyphens, slashes and
//! punctuation, and the similarity of two names is the Dice coefficient of their words
//! (twice the shared words over all words).  The genres with the best similarity, at
//! least `MIN_SIMILARITY`, give the place: their mean position (a single word such as
//! "electronic" lies amid every "electronic …" genre), or, for a tag made of several map
//! genres ("R&B/Soul": each genre found has only the tag's words), each of their places.  A field of several genres (1d)
//! is matched genre by genre (`places()`).
//!
//! Everything here is integer arithmetic on whole pixels, so the answers are the same on
//! every computer: distances are rounded square roots (`distance()`), and ties are broken
//! by the number of words and then the name.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, OnceLock};

use crate::pyunicode::casefold;

/// The map as bundled (name, left, top, colour per line; lines starting with '#' are notes).
const DATA: &str = include_str!("../../../../assets/genremap/everynoise.tsv");

/// The credit shown in About and the READMEs.
pub const CREDIT: &str = "For You's genre map: Every Noise at Once by Glenn McDonald (everynoise.com).";

/// The least similarity (in thousandths: 500 = half the words shared) that places a tag.
pub const MIN_SIMILARITY: i64 = 500;

/// How far (in the map's pixels) a genre still counts as a neighbour: one at distance `d`
/// weighs `(NEAR_PX - d) / NEAR_PX`.
pub const NEAR_PX: i64 = 500;

#[derive(Clone, Debug, PartialEq)]
pub struct Genre {
    pub name: String,
    pub left: i64,
    pub top: i64,
    /// "#rrggbb"
    pub colour: String,
}

/// Where a tag lies on the map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub left: i64,
    pub top: i64,
    /// thousandths (1000: the tag is a map genre's name)
    pub similarity: i64,
    /// the map genres it was placed by (indexes into `genres()`, in name order)
    pub genres: Vec<usize>,
    /// where it counts: its place, or for a tag made of several map genres ("R&B/Soul":
    /// every genre found has only words of the tag) each of their places
    pub points: Vec<(i64, i64)>,
}

pub struct GenreMap {
    pub genres: Vec<Genre>,
    /// a name's words → its index
    by_name: HashMap<Vec<String>, usize>,
    /// a word → the genres that have it
    by_word: HashMap<String, Vec<usize>>,
    words: Vec<Vec<String>>,
}

/// The words of a genre name: lower-cased (`casefold`), split at whitespace, hyphens,
/// slashes, underscores and punctuation; "&" between words and "and" are left out, but
/// "&" inside a word stays ("r&b").
pub fn words(name: &str) -> Vec<String> {
    let folded = casefold(name);
    let mut out = vec![];
    for w in folded.split(|c: char| c.is_whitespace() || matches!(c, '-' | '/' | '_' | ',' | ';' | ':' | '.' | '(' | ')' | '[' | ']' | '+' | '!' | '?' | '"' | '\'')) {
        let w = w.trim_matches('&');
        if !w.is_empty() && w != "and" {
            out.push(w.to_string());
        }
    }
    out
}

/// The Dice similarity of two word lists in thousandths, rounded down (repeated words
/// count once).
pub fn similarity(a: &[String], b: &[String]) -> i64 {
    let a: BTreeSet<&str> = a.iter().map(String::as_str).collect();
    let b: BTreeSet<&str> = b.iter().map(String::as_str).collect();
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let shared = a.intersection(&b).count() as i64;
    2000 * shared / (a.len() + b.len()) as i64
}

/// The rounded distance of two places in whole pixels (the integer square root of the
/// squared distance, rounded to the nearest whole number).
pub fn distance(a: (i64, i64), b: (i64, i64)) -> i64 {
    let (dx, dy) = (a.0 - b.0, a.1 - b.1);
    let sq = (dx * dx + dy * dy) as u64;
    let mut r = (sq as f64).sqrt() as u64;
    while r * r > sq {
        r -= 1;
    }
    while (r + 1) * (r + 1) <= sq {
        r += 1;
    }
    // round: r + 1 when sq is nearer (r + 1)² than r², i.e. sq > r² + r
    if sq > r * r + r {
        r += 1;
    }
    r as i64
}

/// How much a neighbour at distance `d` counts, in thousandths (0 from `NEAR_PX` on).
pub fn nearness(d: i64) -> i64 {
    if d >= NEAR_PX {
        0
    } else {
        1000 * (NEAR_PX - d) / NEAR_PX
    }
}

impl GenreMap {
    pub fn parse(data: &str) -> GenreMap {
        let mut genres = vec![];
        for line in data.lines() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() < 4 {
                continue;
            }
            let (Ok(left), Ok(top)) = (f[1].trim().parse::<i64>(), f[2].trim().parse::<i64>()) else { continue };
            genres.push(Genre { name: f[0].to_string(), left, top, colour: f[3].trim().to_string() });
        }
        genres.sort_by(|a, b| a.name.cmp(&b.name));
        let words: Vec<Vec<String>> = genres.iter().map(|g| words(&g.name)).collect();
        let mut by_name = HashMap::new();
        let mut by_word: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, w) in words.iter().enumerate() {
            by_name.entry(w.clone()).or_insert(i);
            let unique: BTreeSet<&String> = w.iter().collect();
            for x in unique {
                by_word.entry(x.clone()).or_default().push(i);
            }
        }
        GenreMap { genres, by_name, by_word, words }
    }

    /// Where one genre `tag` lies (None: nothing similar enough).
    pub fn locate(&self, tag: &str) -> Option<Place> {
        let w = words(tag);
        if w.is_empty() {
            return None;
        }
        if let Some(&i) = self.by_name.get(&w) {
            let g = &self.genres[i];
            return Some(Place { left: g.left, top: g.top, similarity: 1000, genres: vec![i], points: vec![(g.left, g.top)] });
        }
        let mut candidates: BTreeSet<usize> = BTreeSet::new();
        for x in &w {
            if let Some(list) = self.by_word.get(x) {
                candidates.extend(list.iter().copied());
            }
        }
        let mut best = 0i64;
        let mut fewest = usize::MAX;
        let mut chosen: Vec<usize> = vec![];
        for i in candidates {
            let s = similarity(&w, &self.words[i]);
            if s < MIN_SIMILARITY || s < best {
                continue;
            }
            let n = self.words[i].len();
            if s > best || n < fewest {
                best = s;
                fewest = n;
                chosen.clear();
            }
            if n == fewest {
                chosen.push(i);
            }
        }
        if chosen.is_empty() {
            return None;
        }
        let k = chosen.len() as i64;
        let (sl, st) = chosen.iter().fold((0i64, 0i64), |(l, t), &i| (l + self.genres[i].left, t + self.genres[i].top));
        let (left, top) = ((sl + k / 2).div_euclid(k), (st + k / 2).div_euclid(k));
        let parts = chosen.len() > 1 && chosen.iter().all(|&i| self.words[i].iter().all(|x| w.contains(x)));
        let points = if parts { chosen.iter().map(|&i| (self.genres[i].left, self.genres[i].top)).collect() } else { vec![(left, top)] };
        Some(Place { left, top, similarity: best, genres: chosen, points })
    }
}

/// The bundled map, read once.
pub fn map() -> &'static GenreMap {
    static MAP: OnceLock<GenreMap> = OnceLock::new();
    MAP.get_or_init(|| GenreMap::parse(DATA))
}

/// Every genre name of the map (the genre names that are never split, 1d).
pub fn names() -> impl Iterator<Item = &'static str> {
    map().genres.iter().map(|g| g.name.as_str())
}

/// `map().locate(tag)`, remembered for the process (a library has few distinct genres).
pub fn locate(tag: &str) -> Option<Place> {
    static SEEN: OnceLock<Mutex<HashMap<String, Option<Place>>>> = OnceLock::new();
    let key = casefold(crate::pyunicode::strip(tag));
    let seen = SEEN.get_or_init(Default::default);
    if let Some(hit) = seen.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return hit.clone();
    }
    let place = map().locate(&key);
    let mut s = seen.lock().unwrap_or_else(|e| e.into_inner());
    if s.len() > 100_000 {
        s.clear();
    }
    s.insert(key, place.clone());
    place
}

/// The places of a genre field: each of its genres (`musiclib::split_genres()` with the
/// names never split) that lies on the map, without repeats, in the field's order.
pub fn places(field: &str) -> Vec<(i64, i64)> {
    let whole = crate::musiclib::whole_genre_names();
    let mut out: Vec<(i64, i64)> = vec![];
    for g in crate::musiclib::split_genres(field, &whole) {
        if let Some(p) = locate(&g) {
            for q in p.points {
                if !out.contains(&q) {
                    out.push(q);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_map_reads_and_tags_find_their_places() {
        let m = map();
        assert_eq!(m.genres.len(), 6291);
        assert!(m.genres.windows(2).all(|w| w[0].name < w[1].name), "sorted by name, each once");
        let pop = m.locate("Pop").unwrap();
        assert_eq!((pop.left, pop.top, pop.similarity), (783, 4997, 1000));
        // a tag's words, not its spelling
        assert_eq!(m.locate("J-Pop").unwrap().genres, m.locate("j pop").unwrap().genres);
        assert_eq!(m.genres[m.locate("J-Pop").unwrap().genres[0]].name, "j-pop");
        assert_eq!(m.genres[m.locate("Hip-Hop").unwrap().genres[0]].name, "hip hop");
        assert_eq!(m.genres[m.locate("R&B").unwrap().genres[0]].name, "r&b");
        // a word on its own lies amid the genres that have it
        let el = m.locate("Electronic").unwrap();
        assert!(el.genres.len() > 3 && el.similarity == 666, "{el:?}");
        assert!(el.genres.iter().all(|i| m.genres[*i].name.starts_with("electronic ") || m.genres[*i].name.ends_with(" electronic")));
        // half the words at least
        let alt = m.locate("Alternative/Indie").unwrap();
        assert!(alt.similarity >= MIN_SIMILARITY, "{alt:?}");
        assert_eq!(el.points, vec![(el.left, el.top)]);
        // a tag made of two map genres counts at both places, not halfway between them
        let rs = m.locate("R&B/Soul").unwrap();
        let at = |n: &str| m.genres.iter().find(|g| g.name == n).map(|g| (g.left, g.top)).unwrap();
        assert_eq!(rs.points, vec![at("r&b"), at("soul")]);
        assert!(m.locate("Podcast About Cooking Pasta Slowly").is_none());
        assert!(m.locate("").is_none() && m.locate("&").is_none());
    }

    #[test]
    fn words_similarity_and_whole_pixel_distances() {
        assert_eq!(words("Alternative/Indie Rock & Roll"), ["alternative", "indie", "rock", "roll"]);
        assert_eq!(words("R&B"), ["r&b"]);
        assert_eq!(words("Drum and Bass"), ["drum", "bass"]);
        let w = |s: &str| words(s);
        assert_eq!(similarity(&w("indie pop"), &w("indie pop")), 1000);
        assert_eq!(similarity(&w("indie"), &w("indie pop")), 666);
        assert_eq!(similarity(&w("rock"), &w("pop")), 0);
        assert_eq!(distance((0, 0), (3, 4)), 5);
        assert_eq!(distance((0, 0), (1, 1)), 1); // 1.414
        assert_eq!(distance((0, 0), (1, 2)), 2); // 2.236
        assert_eq!(distance((0, 0), (2, 3)), 4); // 3.606
        assert_eq!(distance((10, 10), (10, 10)), 0);
        assert_eq!(nearness(0), 1000);
        assert_eq!(nearness(250), 500);
        assert_eq!(nearness(NEAR_PX), 0);
    }

    #[test]
    fn a_field_of_several_genres_is_placed_genre_by_genre() {
        let p = places("Pop; J-Pop");
        assert_eq!(p.len(), 2);
        assert_eq!(p[0], (783, 4997));
        assert!(places("Not A Genre At All Here").is_empty());
        assert_eq!(places("Pop;pop"), vec![(783, 4997)]);
        // "R&B/Soul" is one genre that is never split (1d), placed at both of its genres
        assert_eq!(places("R&B/Soul").len(), 2);
    }
}
