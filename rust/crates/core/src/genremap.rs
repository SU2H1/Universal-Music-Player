//! 2.9 (item 11): the genre map of Every Noise at Once (https://everynoise.com/, made by
//! Glenn McDonald), bundled as `assets/genremap/everynoise.tsv` (6,291 genres, read from
//! the page `engenremap.html` as the owner of this project saved it on 2026-12-08;
//! `assets/genremap/README.md` says how): each genre's place on the map, `left` and `top`
//! in the site's pixels (up the map is more mechanical and electric, down more organic;
//! left denser and more atmospheric, right spikier and bouncier), and its colour.  The site
//! states no licence; the owner decided to bundle it, credited (`CREDIT`) in About, the
//! READMEs and the release notes.
//!
//! A song's genre is on the map only when it is exactly one of the map's names (the user's
//! choice of 2026-12-08: nothing is matched automatically), compared by
//! `musiclib::genre_key()` (case and the spaces around "/" and "&" do not count).  A genre
//! field of several genres (1d) is looked up genre by genre (`places()`).  The user's own
//! map (`UserMap`, `genremap.json` beside player.json) renames map genres to fit the
//! library, adds genres of the user's own at places of their choosing, and counts library
//! genres as a map genre (`include()`: the Song Map's Properties, so a "Hip-Hop/Rap" can
//! count as rap); `map()` is the bundled map with those changes.  `suggest()` and
//! `did_you_mean()` help typing a genre.
//!
//! A library genre the map does not have is placed by how its songs sound (the user's ask of
//! 2026-12-23, "auto place genre on map that doesn't exist based on analysis"): `genreplace.rs`
//! works the places out and `set_auto()` puts them on `map()`.  Such a genre is only shown
//! there (`shown_at()`); it is still not a genre of the map: `counts()` is false, it has no
//! `positions_of()`, it keeps its warning sign, and it is never suggested.  A place the user gives it wins.
//!
//! Everything here is integer arithmetic on whole pixels, so the answers are the same on
//! every computer: distances are rounded square roots (`distance()`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use crate::json::{self, Obj, Value};
use crate::musiclib::genre_key;
use crate::pyunicode::{casefold, strip};

/// The map as bundled (name, left, top, colour per line; lines starting with '#' are notes).
const DATA: &str = include_str!("../../../../assets/genremap/everynoise.tsv");

/// The credit shown in About and the READMEs.
pub const CREDIT: &str = "The genre map: Every Noise at Once by Glenn McDonald (everynoise.com).";

/// How far (in the map's pixels) a genre still counts as a neighbour: one at distance `d`
/// weighs `(NEAR_PX - d) / NEAR_PX`.
pub const NEAR_PX: i64 = 500;

/// The map's size in pixels: places of the user's own genres are kept inside it.
pub const WIDTH: i64 = 1500;
pub const HEIGHT: i64 = 22700;
/// Room right of the map's last places for the names that begin there.
pub const NAME_ROOM: i64 = 240;

/// The user's own map: the file, its format and the variable that moves it (tests).
pub const FILE: &str = "genremap.json";
pub const FORMAT: &str = "universal-music-player-genremap";
pub const VERSION: i64 = 1;
pub const ENV: &str = "REALHIRES_GENREMAP";

/// The colour of a genre the user adds (a quiet grey, like the map's least coloured ones).
pub const ADDED_COLOUR: &str = "#808080";

/// The reasons the user's changes can be refused (English; the apps translate them).
pub const EMPTY_NAME: &str = "Type a name for the genre.";
pub const NAME_TAKEN: &str = "The map already has a genre of that name.";
pub const NOT_ON_MAP: &str = "That genre is not on the map.";
pub const NOT_ADDED: &str = "Only genres you added can be removed from the map.";
pub const NOT_A_MAP: &str = "This file is not a genre map of Universal Music Player.";
pub const ALREADY_COUNTS: &str = "That genre already counts as this genre of the map.";
pub const FIXED_MESSAGES: [&str; 6] = [EMPTY_NAME, NAME_TAKEN, NOT_ON_MAP, NOT_ADDED, NOT_A_MAP, ALREADY_COUNTS];

#[derive(Clone, Debug, PartialEq)]
pub struct Genre {
    /// the name shown and matched (the user's name for a renamed genre)
    pub name: String,
    pub left: i64,
    pub top: i64,
    /// "#rrggbb"
    pub colour: String,
    /// the map's own name of a genre the user renamed
    pub original: Option<String>,
    /// a genre the user added
    pub added: bool,
    /// a library genre the app placed by how its songs sound (`set_auto()`)
    pub auto: bool,
    /// the library's genres the user counts as this one (Properties' +, 2.9), as typed
    pub included: Vec<String>,
}

impl Genre {
    /// The genre's own name: the map's for a genre the user renamed, else its name (the key
    /// of the user's inclusions, which a rename does not change).
    pub fn own_name(&self) -> &str {
        self.original.as_deref().unwrap_or(&self.name)
    }
}

pub struct GenreMap {
    /// sorted by name, then the ones placed by the app (`Genre::auto`)
    pub genres: Vec<Genre>,
    /// `genre_key()` of a name → its index
    by_key: HashMap<String, usize>,
    /// `genre_key()` of a library genre the user included → the genres it counts as
    by_alias: HashMap<String, Vec<usize>>,
    /// `genre_key()` of a genre the app placed → its index
    by_auto: HashMap<String, usize>,
    /// every `genre_key()` above: the known genres when a name is split into its parts
    /// (`parts()`)
    keys: std::collections::HashSet<String>,
    /// the names case-folded (without those the app placed), for `suggest()` and `did_you_mean()`
    folded: Vec<String>,
}

/// A library genre the map does not have, where the app places it (`genreplace.rs`).
#[derive(Clone, Debug, PartialEq)]
pub struct AutoPlace {
    pub name: String,
    pub left: i64,
    pub top: i64,
    /// "#rrggbb"
    pub colour: String,
}

/// The user's changes to the map (`genremap.json`): map genres renamed (the map's own name →
/// the user's, both as typed), genres added, and the library's genres counted as a map genre
/// (a genre's own name, `Genre::own_name()` → the library's genres, as typed).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserMap {
    pub renamed: BTreeMap<String, String>,
    pub added: Vec<Genre>,
    pub included: BTreeMap<String, Vec<String>>,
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

/// The bundled map's genres, read once.
fn bundled() -> &'static [Genre] {
    static BUNDLED: std::sync::OnceLock<Vec<Genre>> = std::sync::OnceLock::new();
    BUNDLED.get_or_init(|| parse(DATA))
}

/// Where the bundled map has the genre of exactly this name of its own.
pub fn bundled_place(name: &str) -> Option<(i64, i64)> {
    bundled().iter().find(|g| g.name == name).map(|g| (g.left, g.top))
}

/// The genres of a map file in the bundled format (name, left, top, colour per line).
pub fn parse(data: &str) -> Vec<Genre> {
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
        genres.push(Genre { name: f[0].to_string(), left, top, colour: f[3].trim().to_string(), original: None, added: false, auto: false, included: vec![] });
    }
    genres
}

impl GenreMap {
    /// `base` with the user's changes: renamed genres take the user's name, added ones join;
    /// a change whose name another genre already has is left out (the first one wins).
    pub fn build(base: &[Genre], user: &UserMap) -> GenreMap {
        let renamed: HashMap<String, &String> = user.renamed.iter().map(|(k, v)| (genre_key(k), v)).collect();
        let mut genres: Vec<Genre> = Vec::with_capacity(base.len() + user.added.len());
        for g in base {
            let mut g = g.clone();
            if let Some(new) = renamed.get(&genre_key(&g.name)) {
                let new = strip(new).to_string();
                if !new.is_empty() && genre_key(&new) != genre_key(&g.name) {
                    g.original = Some(std::mem::replace(&mut g.name, new));
                }
            }
            genres.push(g);
        }
        for a in &user.added {
            let mut a = a.clone();
            a.name = strip(&a.name).to_string();
            a.added = true;
            a.original = None;
            genres.push(a);
        }
        genres.sort_by(|a, b| a.name.cmp(&b.name).then(a.added.cmp(&b.added)));
        let mut by_key = HashMap::new();
        let mut kept = vec![];
        for g in genres {
            let k = genre_key(&g.name);
            if k.is_empty() || by_key.contains_key(&k) {
                continue;
            }
            by_key.insert(k, kept.len());
            kept.push(g);
        }
        // the library's genres the user counts as a genre of the map, by its own name
        let own: HashMap<String, usize> = kept.iter().enumerate().map(|(i, g)| (genre_key(g.own_name()), i)).collect();
        let mut by_alias: HashMap<String, Vec<usize>> = HashMap::new();
        for (k, names) in &user.included {
            let Some(&i) = own.get(&genre_key(k)) else { continue };
            for n in names {
                let (n, key) = (strip(n), genre_key(n));
                if key.is_empty() || key == genre_key(&kept[i].name) || kept[i].included.iter().any(|x| genre_key(x) == key) {
                    continue;
                }
                kept[i].included.push(n.to_string());
                by_alias.entry(key).or_default().push(i);
            }
        }
        let folded = kept.iter().map(|g| casefold(&g.name)).collect();
        let keys = by_key.keys().chain(by_alias.keys()).cloned().collect();
        GenreMap { genres: kept, by_key, by_alias, by_auto: HashMap::new(), keys, folded }
    }

    /// This map with the genres the app placed; one that already counts as a genre of the map
    /// is left out.
    fn with_auto(mut self, auto: &[AutoPlace]) -> GenreMap {
        for a in auto {
            let key = genre_key(&a.name);
            if key.is_empty() || self.counts(&a.name) || self.by_auto.contains_key(&key) {
                continue;
            }
            self.by_auto.insert(key, self.genres.len());
            self.genres.push(Genre {
                name: a.name.clone(),
                left: a.left.clamp(0, WIDTH),
                top: a.top.clamp(0, HEIGHT),
                colour: a.colour.clone(),
                original: None,
                added: false,
                auto: true,
                included: vec![],
            });
        }
        self
    }

    /// The genre of exactly this name (case and the spaces around "/" and "&" do not count),
    /// also one the app placed.
    pub fn find(&self, name: &str) -> Option<&Genre> {
        self.position(name).map(|i| &self.genres[i])
    }

    /// Where `find()`'s genre is in `genres`.
    pub fn position(&self, name: &str) -> Option<usize> {
        let key = genre_key(name);
        self.by_key.get(&key).or_else(|| self.by_auto.get(&key)).copied()
    }

    /// The genre of exactly this name and those the user included it in, without repeats.
    fn own_positions(&self, key: &str, out: &mut Vec<usize>) {
        for &i in self.by_key.get(key).into_iter().chain(self.by_alias.get(key).map(Vec::as_slice).unwrap_or(&[])) {
            if !out.contains(&i) {
                out.push(i);
            }
        }
    }

    /// 2.9.1: the parts of a name that is not on the map itself but joins genres that each
    /// are, by exactly their names (or as the user included them): "Hip Hop/Rap" is hip hop
    /// and rap, "R&B/Soul" r&b and soul.  The name is split at ";", ",", "/" and "&" as genre
    /// fields are (1d, `musiclib::split_genres()`), with the map's names as the known genres
    /// (so "R&B" stays whole); None unless there are two parts or more and every one is on
    /// the map.  The Genres page still shows such a genre whole.
    pub fn parts(&self, name: &str) -> Option<Vec<String>> {
        let key = genre_key(name);
        if key.is_empty() || self.by_key.contains_key(&key) || self.by_alias.contains_key(&key) {
            return None;
        }
        let parts = crate::musiclib::split_genres(name, &self.keys);
        let each = |p: &String| {
            let k = genre_key(p);
            self.by_key.contains_key(&k) || self.by_alias.contains_key(&k)
        };
        (parts.len() >= 2 && parts.iter().all(each)).then_some(parts)
    }

    /// Where the genres are that a library genre counts as: the one of exactly its name, and
    /// those the user included it in (Properties' +), without repeats; for a name made of
    /// genres of the map (`parts()`), those of each part.  Not where the app placed a genre (`shown_at()`).
    pub fn positions_of(&self, name: &str) -> Vec<usize> {
        let mut out = vec![];
        self.own_positions(&genre_key(name), &mut out);
        if out.is_empty() {
            for p in self.parts(name).unwrap_or_default() {
                self.own_positions(&genre_key(&p), &mut out);
            }
        }
        out
    }

    /// Where the Song Map shows a library genre: its `positions_of()`, or where the app placed
    /// it.  The mixes and shuffle do not go by such a place: it is a few thousand pixels off
    /// (`genreplace.rs` has the figures), and they look only `NEAR_PX` around.
    pub fn shown_at(&self, name: &str) -> Vec<usize> {
        let mut out = self.positions_of(name);
        if out.is_empty() {
            out.extend(self.by_auto.get(&genre_key(name)));
        }
        out
    }

    /// Whether a library genre counts as some genre of the map (by its exact name, as the
    /// user included it, or by its parts); one the app placed does not.
    pub fn counts(&self, name: &str) -> bool {
        let key = genre_key(name);
        self.by_key.contains_key(&key) || self.by_alias.contains_key(&key) || self.parts(name).is_some()
    }

    /// The map's names for what the user is typing, best first, at most `n`: the name
    /// itself, then names that start with it, then names with a word that starts with it,
    /// then names that hold it; shorter names first within each, then by name.
    pub fn suggest(&self, typed: &str, n: usize) -> Vec<&str> {
        let t = casefold(strip(typed));
        if t.is_empty() || n == 0 {
            return vec![];
        }
        let mut hits: Vec<(u8, usize, &str)> = vec![];
        for (g, f) in self.genres.iter().zip(&self.folded) {
            let rank = if *f == t {
                0
            } else if f.starts_with(&t) {
                1
            } else if f.match_indices(&t).any(|(i, _)| f[..i].ends_with(|c: char| c == ' ' || c == '-' || c == '/' || c == '&')) {
                2
            } else if f.contains(&t) {
                3
            } else {
                continue;
            };
            hits.push((rank, f.chars().count(), g.name.as_str()));
        }
        hits.sort();
        hits.into_iter().take(n).map(|(_, _, name)| name).collect()
    }

    /// The map's name the user most likely meant when `typed` is not on the map (a typo of
    /// up to one character in four, at least one: letters swapped, missing, extra or wrong),
    /// None when it is on the map or nothing is that close.  The fewest changes win, then the
    /// name nearest in length, then by name.
    pub fn did_you_mean(&self, typed: &str) -> Option<&str> {
        let t: Vec<char> = casefold(strip(typed)).chars().collect();
        if t.is_empty() || self.counts(typed) {
            return None;
        }
        let most = (t.len() / 4).max(1);
        let mut best: Option<(usize, usize, &str)> = None;
        for (g, f) in self.genres.iter().zip(&self.folded) {
            let f: Vec<char> = f.chars().collect();
            if f.len().abs_diff(t.len()) > most {
                continue;
            }
            let d = edits(&t, &f, most);
            if d <= most {
                let cand = (d, f.len().abs_diff(t.len()), g.name.as_str());
                if best.is_none_or(|b| cand < b) {
                    best = Some(cand);
                }
            }
        }
        best.map(|(_, _, name)| name)
    }
}

/// The optimal-string-alignment distance of `a` and `b` (insertions, deletions, changes and
/// swaps of two neighbouring letters), or more than `most` when it is more than that.
fn edits(a: &[char], b: &[char], most: usize) -> usize {
    let (n, m) = (a.len(), b.len());
    let mut prev2 = vec![0usize; m + 1];
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut cur = vec![0usize; m + 1];
    for i in 1..=n {
        cur[0] = i;
        let mut low = cur[0];
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(prev2[j - 2] + 1);
            }
            cur[j] = v;
            low = low.min(v);
        }
        if low > most {
            return most + 1;
        }
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[m]
}

// ------------------------------------------------------------ the user's map ---

/// Where the user's map is kept: `$REALHIRES_GENREMAP`, else beside `player.json`.
pub fn path() -> PathBuf {
    std::env::var_os(ENV).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| {
        let player = crate::playerstate::default_path();
        player.parent().map(Path::to_path_buf).unwrap_or_else(crate::store::data_dir).join(FILE)
    })
}

impl UserMap {
    pub fn to_json(&self) -> Value {
        let renamed = Value::Object(self.renamed.iter().map(|(k, v)| (k.clone(), Value::Str(v.clone()))).collect());
        let added = Value::Array(
            self.added
                .iter()
                .map(|g| Obj::new().put("name", g.name.as_str()).put("left", g.left).put("top", g.top).put("colour", g.colour.as_str()).build())
                .collect(),
        );
        let included = Value::Object(
            self.included.iter().map(|(k, v)| (k.clone(), Value::Array(v.iter().map(|n| Value::Str(n.clone())).collect()))).collect(),
        );
        Obj::new().put("format", FORMAT).put("version", VERSION).put("renamed", renamed).put("added", added).put("included", included).build()
    }

    /// A map file's changes (Err for a file of another kind); values that are no name or
    /// place are left out, places kept inside the map.
    pub fn from_json(v: &Value) -> Result<UserMap, String> {
        if v.get("format").and_then(Value::as_str) != Some(FORMAT) {
            return Err(NOT_A_MAP.into());
        }
        let mut out = UserMap::default();
        if let Some(r) = v.get("renamed").and_then(Value::as_object) {
            for (k, x) in r {
                if let Some(x) = x.as_str() {
                    if !strip(k).is_empty() && !strip(x).is_empty() {
                        out.renamed.insert(strip(k).to_string(), strip(x).to_string());
                    }
                }
            }
        }
        if let Some(a) = v.get("added").and_then(Value::as_array) {
            for g in a {
                let name = g.get("name").and_then(Value::as_str).map(strip).unwrap_or_default();
                let (Some(left), Some(top)) = (g.get("left").and_then(Value::as_i64), g.get("top").and_then(Value::as_i64)) else { continue };
                if name.is_empty() {
                    continue;
                }
                let colour = g.get("colour").and_then(Value::as_str).filter(|c| is_colour(c)).unwrap_or(ADDED_COLOUR);
                out.added.push(Genre {
                    name: name.to_string(),
                    left: left.clamp(0, WIDTH),
                    top: top.clamp(0, HEIGHT),
                    colour: colour.to_lowercase(),
                    original: None,
                    added: true,
                    auto: false,
                    included: vec![],
                });
            }
        }
        if let Some(inc) = v.get("included").and_then(Value::as_object) {
            for (k, list) in inc {
                let names: Vec<String> =
                    list.as_array().map(|a| a.iter().filter_map(Value::as_str).map(strip).filter(|n| !n.is_empty()).map(str::to_string).collect()).unwrap_or_default();
                if !strip(k).is_empty() && !names.is_empty() {
                    out.included.insert(strip(k).to_string(), names);
                }
            }
        }
        Ok(out)
    }

    /// The user's map from its file (an empty one when there is none or it cannot be read).
    pub fn load(path: &Path) -> UserMap {
        crate::keepfile::load(path).value().and_then(|v| UserMap::from_json(&v).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::keepfile::save(path, &json::dumps(&self.to_json(), json::Style::PRETTY))
    }

    /// Gives the map genre now called `current` the name `new` (back to the map's own name
    /// when `new` is it); a genre the user added is renamed in place.
    pub fn rename(&mut self, current: &str, new: &str) -> Result<(), String> {
        let new = strip(new);
        if new.is_empty() {
            return Err(EMPTY_NAME.into());
        }
        let map = GenreMap::build(bundled(), self);
        let Some(g) = map.find(current).cloned() else { return Err(NOT_ON_MAP.into()) };
        if let Some(other) = map.find(new) {
            if genre_key(&other.name) != genre_key(&g.name) {
                return Err(NAME_TAKEN.into());
            }
        }
        if g.added {
            if let Some(a) = self.added.iter_mut().find(|a| genre_key(&a.name) == genre_key(&g.name)) {
                a.name = new.to_string();
            }
            // its inclusions follow it to the new name
            if let Some(k) = self.included.keys().find(|k| genre_key(k) == genre_key(&g.name)).cloned() {
                let list = self.included.remove(&k).unwrap_or_default();
                self.included.insert(new.to_string(), list);
            }
            return Ok(());
        }
        let own = g.original.clone().unwrap_or_else(|| g.name.clone());
        self.renamed.retain(|k, _| genre_key(k) != genre_key(&own));
        if genre_key(new) != genre_key(&own) {
            self.renamed.insert(own, new.to_string());
        }
        Ok(())
    }

    /// Adds a genre of the user's own at a place of the map.
    pub fn add(&mut self, name: &str, left: i64, top: i64) -> Result<(), String> {
        let name = strip(name);
        if name.is_empty() {
            return Err(EMPTY_NAME.into());
        }
        if GenreMap::build(bundled(), self).find(name).is_some() {
            return Err(NAME_TAKEN.into());
        }
        self.added.push(Genre {
            name: name.to_string(),
            left: left.clamp(0, WIDTH),
            top: top.clamp(0, HEIGHT),
            colour: ADDED_COLOUR.into(),
            original: None,
            added: true,
            auto: false,
            included: vec![],
        });
        Ok(())
    }

    /// Counts the library's genre `library` as the map genre now called `genre` too
    /// (Properties' +): its songs are placed there, and it is on the map.
    pub fn include(&mut self, genre: &str, library: &str) -> Result<(), String> {
        let library = strip(library);
        if library.is_empty() {
            return Err(EMPTY_NAME.into());
        }
        let map = GenreMap::build(bundled(), self);
        let Some(g) = map.find(genre) else { return Err(NOT_ON_MAP.into()) };
        let key = genre_key(library);
        if key == genre_key(&g.name) || g.included.iter().any(|x| genre_key(x) == key) {
            return Err(ALREADY_COUNTS.into());
        }
        let own = g.own_name().to_string();
        let k = self.included.keys().find(|k| genre_key(k) == genre_key(&own)).cloned().unwrap_or(own);
        self.included.entry(k).or_default().push(library.to_string());
        Ok(())
    }

    /// Takes `library` out of the map genre now called `genre` (nothing when it was not in it).
    pub fn exclude(&mut self, genre: &str, library: &str) -> Result<(), String> {
        let map = GenreMap::build(bundled(), self);
        let Some(g) = map.find(genre) else { return Err(NOT_ON_MAP.into()) };
        let own = genre_key(g.own_name());
        let key = genre_key(library);
        for (k, list) in self.included.iter_mut() {
            if genre_key(k) == own {
                list.retain(|x| genre_key(x) != key);
            }
        }
        self.included.retain(|_, l| !l.is_empty());
        Ok(())
    }

    /// Removes a genre the user added.
    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        let before = self.added.len();
        self.added.retain(|a| genre_key(&a.name) != genre_key(name));
        if self.added.len() == before {
            return Err(NOT_ADDED.into());
        }
        self.included.retain(|k, _| genre_key(k) != genre_key(name));
        Ok(())
    }
}

fn is_colour(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit())
}

// ------------------------------------------------------------------ the map ---

static MAP: RwLock<Option<Arc<GenreMap>>> = RwLock::new(None);
static USER: RwLock<Option<UserMap>> = RwLock::new(None);
static AUTO: RwLock<Vec<AutoPlace>> = RwLock::new(vec![]);
static GENERATION: AtomicU64 = AtomicU64::new(1);
static USER_GENERATION: AtomicU64 = AtomicU64::new(1);

/// Goes up whenever the map changes (`set_user_map()`, `set_auto()`, `reload()`), for the
/// apps' memos.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// Goes up whenever the user's map changes, but not with `set_auto()`: what the places the app
/// works out depend on.
pub fn user_generation() -> u64 {
    USER_GENERATION.load(Ordering::Relaxed)
}

fn build_now(user: &UserMap) -> Arc<GenreMap> {
    Arc::new(GenreMap::build(bundled(), user).with_auto(&AUTO.read().unwrap_or_else(|e| e.into_inner())))
}

/// The library's genres the map does not have, where the app places them; they replace the
/// ones placed before.
pub fn set_auto(places: Vec<AutoPlace>) {
    {
        let mut auto = AUTO.write().unwrap_or_else(|e| e.into_inner());
        if *auto == places {
            return;
        }
        *auto = places;
    }
    *MAP.write().unwrap_or_else(|e| e.into_inner()) = Some(build_now(&user_map()));
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// The map as the player uses it: the bundled map with the user's changes (read from
/// `path()` the first time) and the genres the app placed.
pub fn map() -> Arc<GenreMap> {
    if let Some(m) = MAP.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return m.clone();
    }
    let user = user_map();
    let m = build_now(&user);
    *MAP.write().unwrap_or_else(|e| e.into_inner()) = Some(m.clone());
    m
}

/// The user's changes as they are now.
pub fn user_map() -> UserMap {
    if let Some(u) = USER.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return u.clone();
    }
    let u = UserMap::load(&path());
    *USER.write().unwrap_or_else(|e| e.into_inner()) = Some(u.clone());
    u
}

/// The user changed the map: `map()` follows from now on, and the file is written.
pub fn set_user_map(user: UserMap) -> std::io::Result<()> {
    let r = user.save(&path());
    *MAP.write().unwrap_or_else(|e| e.into_inner()) = Some(build_now(&user));
    *USER.write().unwrap_or_else(|e| e.into_inner()) = Some(user);
    USER_GENERATION.fetch_add(1, Ordering::Relaxed);
    GENERATION.fetch_add(1, Ordering::Relaxed);
    r
}

/// Reads the user's map from its file again (another `REALHIRES_GENREMAP` in the tests).
pub fn reload() {
    AUTO.write().unwrap_or_else(|e| e.into_inner()).clear();
    *USER.write().unwrap_or_else(|e| e.into_inner()) = None;
    *MAP.write().unwrap_or_else(|e| e.into_inner()) = None;
    USER_GENERATION.fetch_add(1, Ordering::Relaxed);
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

/// Whether a library genre is on the map: under exactly this name, or included by the user
/// in a genre of the map (Properties' +).
pub fn on_map(name: &str) -> bool {
    map().counts(name)
}

/// Every genre name of the bundled map, as the map has them (before the user's changes).
pub fn names() -> impl Iterator<Item = &'static str> {
    bundled().iter().map(|g| g.name.as_str())
}

/// The places of a genre field: each of its genres (`musiclib::split_genres()` with
/// `known`, the genres never split) that is on the map, without repeats, in the field's order.
pub fn places_with(field: &str, known: &std::collections::HashSet<String>) -> Vec<(i64, i64)> {
    let map = map();
    let mut out: Vec<(i64, i64)> = vec![];
    for g in crate::musiclib::split_genres(field, known) {
        for i in map.positions_of(&g) {
            let p = &map.genres[i];
            if !out.contains(&(p.left, p.top)) {
                out.push((p.left, p.top));
            }
        }
    }
    out
}

/// `places_with()` with only the genre names that are never split (`whole_genre_names()`).
pub fn places(field: &str) -> Vec<(i64, i64)> {
    places_with(field, &crate::musiclib::whole_genre_names())
}

/// Whether two genre fields' places (`places()`) lie near each other: some pair closer than
/// `NEAR_PX` (shuffle's Nearby genres, 2.9).
pub fn near(a: &[(i64, i64)], b: &[(i64, i64)]) -> bool {
    a.iter().any(|p| b.iter().any(|q| nearness(distance(*p, *q)) > 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundled_map() -> GenreMap {
        GenreMap::build(bundled(), &UserMap::default())
    }

    #[test]
    fn the_bundled_map_and_exact_names_only() {
        let m = bundled_map();
        assert_eq!(m.genres.len(), 6291);
        assert!(m.genres.windows(2).all(|w| w[0].name < w[1].name), "sorted by name, each once");
        let pop = m.find("Pop").unwrap();
        assert_eq!((pop.left, pop.top), (783, 4997));
        // case and the spaces around "/" and "&" do not count, nothing else is matched
        assert_eq!(m.find("J-POP").unwrap().name, "j-pop");
        assert_eq!(m.find("R & B").unwrap().name, "r&b");
        for not in ["Hip-Hop", "Electronic", "R&B/Soul", "j pop", "Alternative/Indie", "", "&"] {
            assert!(m.find(not).is_none(), "{not}");
        }
    }

    #[test]
    fn suggestions_and_did_you_mean() {
        let m = bundled_map();
        let s = m.suggest("jaz", 5);
        assert_eq!(s[0], "jazz", "{s:?}");
        assert!(s.iter().all(|x| x.contains("jaz")), "{s:?}");
        // a word that starts with it comes before a name that only holds it
        let s = m.suggest("bop", 50);
        let at = |n: &str| s.iter().position(|x| *x == n);
        assert!(at("bebop").is_none_or(|b| at("hard bop").is_some_and(|h| h < b)), "{s:?}");
        assert!(m.suggest("", 5).is_empty() && m.suggest("jazz", 0).is_empty());
        assert_eq!(m.did_you_mean("Jaz"), Some("jazz"));
        assert_eq!(m.did_you_mean("hip hpo"), Some("hip hop"));
        assert_eq!(m.did_you_mean("bebpo"), Some("bebop"));
        assert_eq!(m.did_you_mean("jazz"), None, "on the map");
        assert_eq!(m.did_you_mean("Qwertyuiop"), None, "nothing close");
        assert_eq!(edits(&['a', 'b'], &['b', 'a'], 3), 1);
        assert_eq!(edits(&['a', 'b', 'c'], &['x', 'y', 'z'], 1), 2);
    }

    #[test]
    fn the_users_map_renames_and_adds() {
        let mut u = UserMap::default();
        u.rename("hip hop", "Hip-Hop").unwrap();
        u.add("Anison", 520, 5200).unwrap();
        assert_eq!(u.add("anison", 1, 1), Err(NAME_TAKEN.to_string()));
        assert_eq!(u.add("  ", 1, 1), Err(EMPTY_NAME.to_string()));
        assert_eq!(u.rename("Hip-Hop", "jazz"), Err(NAME_TAKEN.to_string()));
        assert_eq!(u.rename("no such genre", "X"), Err(NOT_ON_MAP.to_string()));
        let m = GenreMap::build(bundled(), &u);
        let h = m.find("Hip-Hop").unwrap();
        assert_eq!((h.original.as_deref(), h.left, h.top), (Some("hip hop"), 1086, 6854));
        assert!(m.find("hip hop").is_none(), "the map's own name gives way to the user's");
        let a = m.find("anison").unwrap();
        assert!(a.added && (a.left, a.top) == (520, 5200) && a.colour == ADDED_COLOUR);
        assert_eq!(m.genres.len(), 6292);
        // renaming back drops the change, an added genre is renamed in place and removed
        u.rename("Hip-Hop", "hip hop").unwrap();
        assert!(u.renamed.is_empty());
        u.rename("Anison", "Anime Songs").unwrap();
        assert_eq!(u.added[0].name, "Anime Songs");
        assert_eq!(u.remove("jazz"), Err(NOT_ADDED.to_string()));
        u.remove("anime songs").unwrap();
        assert!(u.added.is_empty());
        // the file keeps the changes; another file is refused
        u.rename("rock", "Rock & Roll Classics").unwrap();
        u.add("Mine", 99999, -5).unwrap();
        let back = UserMap::from_json(&json::parse(&json::dumps(&u.to_json(), json::Style::PRETTY)).unwrap()).unwrap();
        assert_eq!(back.renamed, u.renamed);
        assert_eq!((back.added[0].left, back.added[0].top), (WIDTH, 0), "kept inside the map");
        assert_eq!(UserMap::from_json(&json::parse("{\"format\": \"other\"}").unwrap()), Err(NOT_A_MAP.to_string()));
    }

    #[test]
    fn library_genres_included_in_a_map_genre() {
        let mut u = UserMap::default();
        u.include("rap", "Hip-Hop/Rap").unwrap();
        u.include("RAP", "rap/hip hop").unwrap();
        u.include("hip hop", "rap/hip hop").unwrap();
        assert_eq!(u.include("rap", "hip-hop / rap"), Err(ALREADY_COUNTS.to_string()));
        assert_eq!(u.include("rap", "Rap"), Err(ALREADY_COUNTS.to_string()), "its own name");
        assert_eq!(u.include("no such genre", "X"), Err(NOT_ON_MAP.to_string()));
        assert_eq!(u.include("rap", " "), Err(EMPTY_NAME.to_string()));
        let m = GenreMap::build(bundled(), &u);
        let rap = m.position("rap").unwrap();
        let hip = m.position("hip hop").unwrap();
        assert_eq!(m.genres[rap].included, vec!["Hip-Hop/Rap".to_string(), "rap/hip hop".to_string()]);
        assert_eq!(m.positions_of("hip-hop / rap"), vec![rap]);
        let mut both = m.positions_of("Rap/Hip Hop");
        both.sort();
        let mut want = vec![rap, hip];
        want.sort();
        assert_eq!(both, want);
        assert_eq!(m.positions_of("rap"), vec![rap]);
        assert!(m.counts("Hip-Hop/Rap") && !m.counts("Hip-Hop") && m.find("Hip-Hop/Rap").is_none(), "find stays exact");
        // a rename keeps them (they belong to the map's own name), and they can be taken out
        u.rename("rap", "Rap Music").unwrap();
        let m = GenreMap::build(bundled(), &u);
        assert_eq!(m.positions_of("hip-hop/rap"), vec![m.position("Rap Music").unwrap()]);
        u.exclude("Rap Music", "HIP-HOP/RAP").unwrap();
        u.exclude("hip hop", "rap/hip hop").unwrap();
        assert_eq!(u.included.len(), 1);
        assert!(!GenreMap::build(bundled(), &u).counts("Hip-Hop/Rap"));
        // an added genre's inclusions follow its renames and leave with it
        u.add("Anison", 520, 5200).unwrap();
        u.include("Anison", "My Anime Mix").unwrap();
        u.rename("Anison", "Anime Songs").unwrap();
        assert!(GenreMap::build(bundled(), &u).positions_of("my anime mix") == vec![GenreMap::build(bundled(), &u).position("anime songs").unwrap()]);
        // the file keeps them
        let back = UserMap::from_json(&json::parse(&json::dumps(&u.to_json(), json::Style::PRETTY)).unwrap()).unwrap();
        assert_eq!(back, u);
        u.remove("Anime Songs").unwrap();
        assert!(u.included.keys().all(|k| genre_key(k) != genre_key("anime songs")));
    }

    #[test]
    fn names_made_of_map_genres_count_by_their_parts() {
        let m = GenreMap::build(bundled(), &UserMap::default());
        let (hip, rap) = (m.position("hip hop").unwrap(), m.position("rap").unwrap());
        // 2.9.1 (the user: "hip hop/rap has warning label"): not a map name, but hip hop and
        // rap are, so it counts at both places, whatever the case
        assert!(m.find("Hip Hop/Rap").is_none());
        assert_eq!(m.parts("Hip Hop/Rap"), Some(vec!["Hip Hop".to_string(), "Rap".to_string()]));
        assert_eq!(m.positions_of("HIP HOP / rap"), vec![hip, rap]);
        assert!(m.counts("Hip Hop/Rap") && m.did_you_mean("Hip Hop/Rap").is_none());
        // a part that is a map name with "&" stays whole
        assert_eq!(m.parts("R&B/Soul"), Some(vec!["R&B".to_string(), "Soul".to_string()]));
        // every part must be on the map exactly, and one part is no parts
        for name in ["Hip-Hop/Rap", "Rap/Qwertyuiop", "Drum & Bass", "Hip Hop", "jazz", ""] {
            assert_eq!(m.parts(name), None, "{name}");
        }
        assert!(!m.counts("Hip-Hop/Rap") && !m.counts("Rap/Qwertyuiop"));
        // a part the user included in a map genre counts as that genre
        let mut u = UserMap::default();
        u.include("hip hop", "Hip-Hop").unwrap();
        let m = GenreMap::build(bundled(), &u);
        assert_eq!(m.positions_of("Hip-Hop/Rap"), vec![hip, rap]);
    }

    #[test]
    fn whole_pixel_distances() {
        assert_eq!(distance((0, 0), (3, 4)), 5);
        assert_eq!(distance((0, 0), (1, 1)), 1); // 1.414
        assert_eq!(distance((0, 0), (1, 2)), 2); // 2.236
        assert_eq!(distance((0, 0), (2, 3)), 4); // 3.606
        assert_eq!(distance((10, 10), (10, 10)), 0);
        assert_eq!(nearness(0), 1000);
        assert_eq!(nearness(250), 500);
        assert_eq!(nearness(NEAR_PX), 0);
        assert!(near(&[(0, 0)], &[(0, 499)]) && !near(&[(0, 0)], &[(0, 500)]) && !near(&[], &[(0, 0)]));
    }
}
