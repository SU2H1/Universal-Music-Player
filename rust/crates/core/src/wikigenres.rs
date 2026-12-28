//! 2.65 (the user's asks of 2026-12-28, "is it possible to add genre data for albums from
//! wiki?" and "if Album has multiple genre, add them but no duplicates. Add some guardrail for
//! that. Maybe only add genres that are on song map?"): the genres an album has on Wikipedia,
//! added to those of its songs' tags.
//!
//! An album's article names its genres in its infobox (`infobox_genres()`), as links with a
//! text of their own; `webinfo.rs` asks for the article (the English one, else the Japanese
//! one, whose links are turned into the English articles') and keeps what it names.
//! `Matcher` is the guardrail: a genre counts only when it is one of the genre map's
//! (`genremap.rs`), hyphens, spaces, accents and a "music" at the end aside, and everything
//! else is left out.  `apply()` gives each song of an album the genres it does not have
//! already (`Track::wiki_genre`), spelled as the library spells them, each once.
//!
//! The files are never written: `Track::genre` stays what the tag says, and
//! `Track::genre_field()` is the two together, which is what the pages, the Song Map, the
//! mixes and the shuffles go by.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::genremap::{self, Genre, GenreMap};
use crate::json::Value;
use crate::musiclib::{self, Track};
use crate::textmatch;

/// The languages whose articles are asked for an album's genres, the first one first.
pub const LANGS: [&str; 2] = ["en", "ja"];
/// An article naming more genres than this is cut there.
const MAX_GENRES: usize = 20;
/// A longer text is not the name of a genre.
const MAX_NAME: usize = 80;

/// A genre as an article names it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Named {
    /// the words the article shows
    pub label: String,
    /// the title of the article they link to ("" without a link)
    pub target: String,
    /// `target` is the title of an English article
    pub english: bool,
}

// ---------------------------------------------------------------- wikitext ---

/// Where the first `needle` (ASCII) is in `s`, in any case.
fn find_ascii(s: &str, needle: &str) -> Option<usize> {
    s.as_bytes().windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// `s` without what lies between `open` and `close` (both ASCII); an unclosed one runs to the end.
fn without(s: &str, open: &str, close: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = find_ascii(rest, open) {
        out.push_str(&rest[..i]);
        match find_ascii(&rest[i..], close) {
            Some(j) => rest = &rest[i + j + close.len()..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// Wikitext without its comments, footnotes and other tags (a line break stays one), its
/// entities decoded.
fn clean(wikitext: &str) -> String {
    let text = without(wikitext, "<!--", "-->");
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let tag = &rest[i..];
        let name: String = tag[1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '/').collect::<String>().to_lowercase();
        // (a "<" that starts no tag is a character like any other)
        let Some(end) = tag.find('>').filter(|_| !name.is_empty()) else {
            out.push('<');
            rest = &tag[1..];
            continue;
        };
        rest = &tag[end + 1..];
        match name.trim_matches('/') {
            "ref" | "gallery" | "math" if !name.starts_with('/') && !tag[..end].ends_with('/') => {
                let close = format!("</{}", name.trim_matches('/'));
                let Some(j) = find_ascii(rest, &close) else { break };
                let after = &rest[j..];
                rest = after.find('>').map_or("", |k| &after[k + 1..]);
            }
            "br" | "li" | "p" | "div" => out.push('\n'),
            _ => {}
        }
    }
    out.push_str(rest);
    out.replace("&nbsp;", " ").replace("&#160;", " ").replace("&middot;", "·").replace("&bull;", "•").replace("&amp;", "&").replace("&#38;", "&")
}

/// The end of the template (`{{…}}`) that starts at `at`, after its closing braces.
fn template_end(s: &str, at: usize) -> Option<usize> {
    let b = s.as_bytes();
    let (mut i, mut depth) = (at, 0usize);
    while i + 1 < b.len() {
        match (b[i], b[i + 1]) {
            (b'{', b'{') => {
                depth += 1;
                i += 2;
            }
            (b'}', b'}') => {
                depth = depth.checked_sub(1)?;
                i += 2;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => i += 1,
        }
    }
    None
}

/// What stands between the "|"s of a template or link, those inside another one aside.
fn arguments(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let (mut out, mut start, mut depth, mut i) = (vec![], 0, 0usize, 0);
    while i < b.len() {
        let pair = (b[i], b.get(i + 1).copied().unwrap_or(0));
        match pair {
            (b'{', b'{') | (b'[', b'[') => {
                depth += 1;
                i += 2;
                continue;
            }
            (b'}', b'}') | (b']', b']') => {
                depth = depth.saturating_sub(1);
                i += 2;
                continue;
            }
            (b'|', _) if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(&s[start..]);
    out
}

/// A template's name as names are compared.
fn template_name(s: &str) -> String {
    let n = s.replace('_', " ").to_lowercase();
    let n = n.trim();
    n.strip_prefix("template:").unwrap_or(n).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A template's argument with a name ("a = b"): the name and the value.
fn named_argument(arg: &str) -> Option<(String, &str)> {
    let (k, v) = arg.split_once('=')?;
    let k = k.trim();
    (!k.contains(['[', '{', '<', '|'])).then(|| (k.to_lowercase(), v.trim()))
}

/// The arguments of a template without a name of their own (or numbered: "1 = a"), in order.
fn positional<'a>(args: &[&'a str]) -> Vec<&'a str> {
    args.iter()
        .filter_map(|a| match named_argument(a) {
            Some((k, v)) => k.bytes().all(|b| b.is_ascii_digit()).then_some(v),
            None => Some(a.trim()),
        })
        .collect()
}

/// Whether an infobox is of an album, a single or a song (by what follows "infobox").
fn is_music_infobox(kind: &str) -> bool {
    matches!(kind, "album" | "ep" | "single" | "song" | "musical composition" | "soundtrack")
}

/// What the first infobox of an album (single, song) in `text` says as its genre.
fn genre_argument(text: &str) -> Option<String> {
    let mut at = 0;
    while let Some(i) = text[at..].find("{{").map(|i| at + i) {
        let Some(end) = template_end(text, i) else {
            at = i + 2;
            continue;
        };
        let args = arguments(&text[i + 2..end - 2]);
        let name = template_name(args[0]);
        if name.strip_prefix("infobox").is_some_and(|k| is_music_infobox(k.trim())) {
            return args[1..].iter().find_map(|a| {
                let (k, v) = named_argument(a)?;
                (matches!(k.as_str(), "genre" | "genres" | "ジャンル") && !v.is_empty()).then(|| v.to_string())
            });
        }
        at = i + 2;
    }
    None
}

/// The templates that show each of their arguments: lists, and what keeps words together.
const LISTS: [&str; 30] = [
    "hlist", "hlist-comma", "flatlist", "flat list", "plainlist", "plain list", "ubl", "ubt", "ublist", "unbulleted list",
    "unbulleted", "bulleted list", "bulletedlist", "blist", "bullist", "ulist", "olist", "ordered list", "cslist", "csv",
    "comma separated entries", "comma-separated entries", "nowrap", "nobr", "nobreak", "small", "smaller", "longitem",
    "collapsible list", "plain",
];

/// `value` with its templates turned into what they show: a list's entries on lines of their
/// own, a link to an article of another Wikipedia as a link; any other template (a footnote, a
/// "citation needed") shows nothing.
fn shown(value: &str, depth: usize) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(i) = rest.find("{{") {
        out.push_str(&rest[..i]);
        let Some(end) = template_end(rest, i).filter(|_| depth < 8) else {
            return out; // (never closed)
        };
        let args = arguments(&rest[i + 2..end - 2]);
        let plain = positional(&args[1..]);
        match template_name(args[0]).as_str() {
            n if LISTS.contains(&n) => {
                for a in plain {
                    out.push('\n');
                    out.push_str(&shown(a, depth + 1));
                }
                out.push('\n');
            }
            "仮リンク" | "ill" | "illm" | "interlanguage link" | "interlanguage link multi" => {
                if let Some(label) = plain.first() {
                    let english = plain.iter().position(|a| *a == "en").and_then(|i| plain.get(i + 1)).filter(|t| !t.is_empty());
                    match english {
                        Some(t) => out.push_str(&format!("[[:en:{t}|{label}]]")),
                        None => out.push_str(&format!("[[{label}]]")),
                    }
                }
            }
            "lang" => out.push_str(plain.get(1).unwrap_or(&"")),
            "·" | "•" | "dot" | "middot" | "bull" | "bullet" | "," => out.push('\n'),
            _ => {}
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// The link whose inside is `s` ("Soul music|soul", ":en:City pop|シティ・ポップ").
fn link(s: &str) -> Option<Named> {
    let (target, label) = s.split_once('|').unwrap_or((s, ""));
    let mut target = target.replace('_', " ").trim().trim_start_matches(':').trim().to_string();
    let mut english = false;
    if let Some((space, rest)) = target.split_once(':') {
        match space.trim().to_lowercase().as_str() {
            "en" => {
                english = true;
                target = rest.trim().to_string();
            }
            "file" | "image" | "category" | "ファイル" | "画像" | "カテゴリ" | "wikt" | "help" | "template" | "wikipedia" => return None,
            _ => {}
        }
    }
    let target = target.split('#').next().unwrap_or("").trim().to_string();
    let label = label.rsplit('|').next().unwrap_or("").trim();
    let label = if label.is_empty() { target.clone() } else { label.to_string() };
    (!label.is_empty()).then_some(Named { label, target, english })
}

/// The genres that a genre argument lists: its links, and what stands between separators
/// without one.
fn listed(value: &str) -> Vec<Named> {
    let value = value.replace("'''", "").replace("''", "");
    let mut out: Vec<Named> = vec![];
    let (mut text, mut links): (String, Vec<Named>) = (String::new(), vec![]);
    let mut flush = |text: &mut String, links: &mut Vec<Named>| {
        let plain = text.trim().to_string();
        text.clear();
        if links.is_empty() && !plain.is_empty() {
            links.push(Named { label: plain, ..Default::default() });
        }
        for l in links.drain(..) {
            if l.label.chars().count() <= MAX_NAME && !out.contains(&l) && out.len() < MAX_GENRES {
                out.push(l);
            }
        }
    };
    let mut rest = value.as_str();
    while let Some(c) = rest.chars().next() {
        if let Some(inside) = rest.strip_prefix("[[") {
            if let Some(end) = inside.find("]]") {
                links.extend(link(&inside[..end]));
                rest = &inside[end + 2..];
                continue;
            }
        }
        if matches!(c, '\n' | ',' | ';' | '*' | '·' | '•' | '/' | '、' | '，' | '；' | '／') {
            flush(&mut text, &mut links);
        } else {
            text.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    flush(&mut text, &mut links);
    out
}

/// The genres named in the infobox of an album's article (`wikitext`: its lead section);
/// none when the article is not about an album (a film's, a game's) or names none.
pub fn infobox_genres(wikitext: &str) -> Vec<Named> {
    let text = clean(wikitext);
    genre_argument(&text).map(|v| listed(&shown(&v, 0))).unwrap_or_default()
}

/// The wikitext in an answer of `prop=revisions` (`rvprop=content`, `rvslots=main`).
pub fn wikitext_of(data: &Value) -> Option<String> {
    let page = data.get("query")?.get("pages")?.as_array()?.first()?;
    let slot = page.get("revisions")?.as_array()?.first()?.get("slots")?.get("main")?;
    slot.get("content")?.as_str().map(str::to_string)
}

/// The English titles in an answer of `prop=langlinks` (`lllang=en`, `redirects=1`): the title
/// asked for -> the English article's.
pub fn english_titles(data: &Value) -> HashMap<String, String> {
    let Some(q) = data.get("query") else { return HashMap::new() };
    let list = |k: &str| q.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let mut found: HashMap<String, String> = HashMap::new();
    for page in list("pages") {
        let english = page.get("langlinks").and_then(Value::as_array).and_then(|l| l.iter().find(|x| text(x, "lang") == "en"));
        if let Some(t) = english.map(|x| text(x, "title")).filter(|t| !t.is_empty()) {
            found.insert(text(&page, "title"), t);
        }
    }
    // a title written another way, or of a redirect, leads to its page
    let moved: Vec<(String, String)> = list("redirects").iter().chain(&list("normalized")).map(|r| (text(r, "from"), text(r, "to"))).collect();
    for _ in 0..2 {
        for (from, to) in &moved {
            if let Some(t) = found.get(to).cloned() {
                found.entry(from.clone()).or_insert(t);
            }
        }
    }
    found
}

/// The genres as the store keeps them (a line each: what the article shows, a tab, and the
/// title of the article it links to), and read back.
pub fn to_text(genres: &[Named]) -> String {
    let one = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    genres.iter().map(|g| format!("{}\t{}", one(&g.label), one(&g.target))).collect::<Vec<_>>().join("\n")
}

pub fn from_text(text: &str) -> Vec<Named> {
    text.lines()
        .filter_map(|l| {
            let (label, target) = l.split_once('\t').unwrap_or((l, ""));
            (!label.is_empty()).then(|| Named { label: label.into(), target: target.into(), english: true })
        })
        .collect()
}

// ------------------------------------------------------------ the guardrail ---

/// A genre's name as the names of genres are compared here: without case, accents, spaces and
/// hyphens, "&" as "and" ("Hip-Hop" and "hip hop", "Drum & Bass" and "drum and bass").
pub fn loose(name: &str) -> String {
    textmatch::fold(&name.replace(['&', '＆'], " and ")).split(' ').collect()
}

/// Genres that Wikipedia (or a song's tag) and the genre map call by different names.
const OTHER_NAMES: [(&str, &str); 29] = [
    ("electronic dance music", "edm"),
    ("electronic body music", "ebm"),
    ("philadelphia soul", "philly soul"),
    ("punk rock", "punk"),
    ("heavy metal", "metal"),
    ("gangsta rap", "gangster rap"),
    ("west coast hip hop", "west coast rap"),
    ("memphis rap", "memphis hip hop"),
    ("british hip hop", "uk hip hop"),
    ("surf rock", "surf music"),
    ("rock n roll", "rock-and-roll"),
    ("neo-psychedelia", "neo-psychedelic"),
    ("latin trap", "trap latino"),
    ("anime song", "anime"),
    ("denpa song", "denpa-kei"),
    ("idm", "intelligent dance music"),
    ("fusion", "jazz fusion"),
    ("ost", "soundtrack"),
    ("new wave of british heavy metal", "nwobhm"),
    ("french house", "filter house"),
    ("electro-funk", "electro"),
    ("conscious rap", "conscious hip hop"),
    ("hip hop culture", "hip hop"), // (what the Japanese ヒップホップ links to)
    ("techno-pop", "synthpop"),
    ("technopop", "synthpop"),
    ("japanese rock", "j-rock"),
    ("japanese hip hop", "j-rap"),
    ("popular music", "pop"),
    ("ポップス", "pop"),
];

/// Genres of the map that are one genre under several names: a song with one of them does not
/// get another.
const ONE_GENRE: [&[&str]; 2] = [&["r&b", "contemporary r&b", "rhythm and blues"], &["hip hop", "rap"]];

/// Finds the genre of the map that an article means.
pub struct Matcher {
    map: Arc<GenreMap>,
    /// `loose()` of the genres' names -> where they are in `map.genres`
    names: HashMap<String, usize>,
    /// a genre of `ONE_GENRE` -> the first of its names
    one: HashMap<usize, usize>,
}

impl Matcher {
    pub fn new(map: Arc<GenreMap>) -> Matcher {
        let mut names: HashMap<String, usize> = HashMap::new();
        // (not those the app placed itself: they are not genres of the map)
        let on_map = || map.genres.iter().enumerate().filter(|(_, g)| !g.auto);
        for (i, g) in on_map() {
            names.entry(loose(&g.name)).or_insert(i);
        }
        for (i, g) in on_map() {
            for n in g.original.iter().chain(&g.included) {
                names.entry(loose(n)).or_insert(i);
            }
        }
        for (other, name) in OTHER_NAMES {
            if let Some(&i) = names.get(&loose(name)) {
                names.entry(loose(other)).or_insert(i);
            }
        }
        names.remove("");
        let mut one = HashMap::new();
        for same in ONE_GENRE {
            let places: Vec<usize> = same.iter().filter_map(|n| names.get(&loose(n)).copied()).collect();
            one.extend(places.iter().map(|i| (*i, places[0])));
        }
        Matcher { map, names, one }
    }

    /// The place that stands for the genre at `i`: the same for all names of one genre.
    fn one(&self, i: usize) -> usize {
        self.one.get(&i).copied().unwrap_or(i)
    }

    /// The matcher of the map as the user has it now, made once for each change of it.
    pub fn now() -> Arc<Matcher> {
        static MADE: Mutex<Option<(u64, Arc<Matcher>)>> = Mutex::new(None);
        let gen = genremap::user_generation();
        let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
        match made.as_ref() {
            Some((g, m)) if *g == gen => m.clone(),
            _ => {
                let m = Arc::new(Matcher::new(genremap::map()));
                *made = Some((gen, m.clone()));
                m
            }
        }
    }

    /// Where the genre called `name` is in the map; a "(music)" or "music" at its end does
    /// not count when the name with it is not there.
    fn position(&self, name: &str) -> Option<usize> {
        let bare = name.find(" (").map_or(name, |i| &name[..i]);
        [name, bare].iter().find_map(|n| {
            let key = loose(n);
            self.names.get(&key).or_else(|| self.names.get(key.strip_suffix("music")?)).copied()
        })
    }

    /// The genre of the map an article means by `g`, None when it is not on it.  Of what the
    /// article shows and the article it links to the more exact one counts: "hardcore" that
    /// links to Hardcore punk is hardcore punk, "UK drill" that links to Drill is uk drill.  Of
    /// two names of one genre it is the one shown ("R&B" that links to Contemporary R&B).
    pub fn find(&self, g: &Named) -> Option<usize> {
        let (label, target) = (self.position(&g.label), self.position(&g.target));
        match (label, target) {
            (Some(a), Some(b)) if self.one(a) == self.one(b) => Some(a),
            (Some(a), Some(b)) => {
                let len = |i: usize| self.map.genres[i].name.chars().count();
                Some(if len(a) > len(b) { a } else { b })
            }
            (a, b) => a.or(b),
        }
    }
}

/// Words of the map's names (all in small letters) that are written in capitals.
const CAPITALS: [&str; 40] = [
    "r&b", "edm", "idm", "ebm", "uk", "us", "nz", "dj", "dnb", "ccm", "cedm", "vgm", "ost", "mpb", "opm", "nyc", "ny", "dc", "slc",
    "stl", "nwobhm", "dmv", "lds", "rva", "atl", "bc", "nyhc", "ukhc", "ukg", "usbm", "bgm", "asmr", "dfw", "okc", "nrg", "ecm",
    "uae", "lldm", "osdm", "cv",
];

/// The name shown for a genre of the map: one the user gave it stays as it is.
fn shown_name(g: &Genre) -> String {
    if g.added || g.original.is_some() { g.name.clone() } else { written(&g.name) }
}

/// A name of the map (in small letters) as a genre is written: "hip hop" as "Hip Hop", "j-pop"
/// as "J-Pop", "uk garage" as "UK Garage".
pub fn written(name: &str) -> String {
    let word = |w: &str, first: bool| -> String {
        if CAPITALS.contains(&w) {
            return w.to_uppercase();
        }
        if !first && matches!(w, "and" | "of" | "the" | "in" | "'n'") {
            return w.to_string();
        }
        let mut c = w.chars();
        c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
    };
    let mut out = String::with_capacity(name.len());
    for (i, w) in name.split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        for (j, part) in w.split('-').enumerate() {
            if j > 0 {
                out.push('-');
            }
            out.push_str(&word(part, i + j == 0));
        }
    }
    out
}

// ------------------------------------------------------- the library's songs ---

/// The names the user gave genres that come from Wikipedia (`loose()` of the genre -> the
/// name), kept in player.json: renaming or merging such a genre cannot change a file.
pub type Renamed = BTreeMap<String, String>;

/// `from` is called `to` from now on, when it is a genre of the map or was given its name here;
/// the names given before follow.
pub fn rename(names: &mut Renamed, from: &str, to: &str) {
    rename_with(&Matcher::now(), names, from, to);
}

fn rename_with(matcher: &Matcher, names: &mut Renamed, from: &str, to: &str) {
    let old = loose(from);
    if old.is_empty() || loose(to).is_empty() {
        return;
    }
    for v in names.values_mut() {
        if loose(v) == old {
            *v = to.to_string();
        }
    }
    if let Some(i) = matcher.position(from) {
        names.insert(loose(&matcher.map.genres[i].name), to.to_string());
    }
}

/// Gives the songs the genres their albums have on Wikipedia (`Track::wiki_genre`, joined by
/// ", ").  `found`: what the articles name, by `webinfo::genres_key()` (empty: the setting is
/// off); an album whose article names none, or none of the map, gets nothing.  Whether any
/// song's changed.
pub fn apply(tracks: &mut [Track], found: &HashMap<String, Vec<Named>>, renamed: &Renamed) -> bool {
    apply_with(&Matcher::now(), tracks, found, renamed)
}

fn apply_with(matcher: &Matcher, tracks: &mut [Track], found: &HashMap<String, Vec<Named>>, renamed: &Renamed) -> bool {
    let mut changed = false;
    if found.is_empty() {
        for t in tracks.iter_mut().filter(|t| !t.wiki_genre.is_empty()) {
            t.wiki_genre.clear();
            changed = true;
        }
        return changed;
    }
    let known = musiclib::known_genres_in(tracks.iter().map(|t| t.genre.as_str()));
    // the genres of each field of the tags, and how the library writes each genre
    let mut own: HashMap<String, Vec<String>> = HashMap::new();
    let mut spelled: HashMap<String, HashMap<String, usize>> = HashMap::new();
    for t in tracks.iter() {
        let genres = own.entry(t.genre.clone()).or_insert_with(|| musiclib::split_genres(&t.genre, &known));
        for g in genres.iter() {
            *spelled.entry(loose(g)).or_default().entry(g.clone()).or_default() += 1;
        }
    }
    let spelling: HashMap<String, String> = spelled
        .into_iter()
        .filter_map(|(key, names)| {
            // the one on the map first (exactly its name), then the one most songs have
            let best = names.into_iter().max_by_key(|(n, count)| (matcher.map.counts(n), *count, std::cmp::Reverse(n.clone())))?;
            Some((key, best.0))
        })
        .collect();
    // each album's genres: the name to show, and where the map has it
    let mut albums: HashMap<String, Vec<(String, usize)>> = HashMap::new();
    let mut fields: HashMap<(String, String), String> = HashMap::new();
    for t in tracks.iter_mut() {
        let album = t.song().album_key();
        let genres = albums.entry(album.clone()).or_insert_with(|| {
            let names = (!t.album.is_empty()).then(|| found.get(&crate::webinfo::genres_key(&t.album_by(), &t.album))).flatten();
            let mut out: Vec<(String, usize)> = vec![];
            for i in names.into_iter().flatten().filter_map(|g| matcher.find(g)) {
                let g = &matcher.map.genres[i];
                let name = renamed.get(&loose(&g.name)).cloned().unwrap_or_else(|| shown_name(g));
                let name = spelling.get(&loose(&name)).cloned().unwrap_or(name);
                if !out.iter().any(|(n, j)| matcher.one(*j) == matcher.one(i) || loose(n) == loose(&name)) {
                    out.push((name, i));
                }
            }
            out
        });
        let field = if genres.is_empty() {
            String::new()
        } else {
            let genres = &*genres;
            let own = &own;
            fields.entry((album, t.genre.clone())).or_insert_with(|| new_ones(genres, &own[&t.genre], matcher)).clone()
        };
        if t.wiki_genre != field {
            t.wiki_genre = field;
            changed = true;
        }
    }
    changed
}

/// Those of an album's genres (name, place in the map) that a song with the genres `own` does
/// not have: neither under another spelling, nor as a part of one ("Hip-Hop/Rap" has rap).
fn new_ones(genres: &[(String, usize)], own: &[String], matcher: &Matcher) -> String {
    let mut names: HashSet<String> = HashSet::new();
    let mut places: HashSet<usize> = HashSet::new();
    for g in own {
        for part in g.split(['/', '&', ',', '／', '＆']).chain([g.as_str()]) {
            names.insert(loose(part));
            places.extend(matcher.position(part).map(|i| matcher.one(i)));
        }
        places.extend(matcher.map.positions_of(g).into_iter().map(|i| matcher.one(i)));
    }
    let new: Vec<&str> = genres.iter().filter(|(n, i)| !places.contains(&matcher.one(*i)) && !names.contains(&loose(n))).map(|(n, _)| n.as_str()).collect();
    new.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::genremap::UserMap;

    fn names(wikitext: &str) -> Vec<(String, String)> {
        infobox_genres(wikitext).into_iter().map(|g| (g.label, g.target)).collect()
    }

    fn pairs(want: &[(&str, &str)]) -> Vec<(String, String)> {
        want.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    /// An article's lead with this genre argument in its infobox, as articles have it.
    fn album(genre: &str) -> String {
        format!(
            "{{{{Short description|2015 album}}}}\n{{{{Use mdy dates}}}}\n{{{{Infobox album\n| name       = Night Drive\n| type = studio\n\
             | cover = Night.jpg\n| released = {{{{Start date|2015|3|15}}}}\n| genre = {genre}\n| length = {{{{Duration|m=78}}}}\n\
             | producer = {{{{hlist|[[Ann Example]]|Bob}}}}\n}}}}\n'''''Night Drive''''' is an album of [[jazz]]."
        )
    }

    #[test]
    fn the_infobox_of_an_album() {
        // the ways articles list genres: a template, stars, commas, line breaks, plain words
        let hlist = album("{{hlist|[[Conscious hip hop]]<ref name=\"a\">{{cite web|url=http://x|title=[[Pop]], a}}</ref>|[[jazz rap]]|[[Soul music|soul]]<ref name=a />}}");
        let want = pairs(&[("Conscious hip hop", "Conscious hip hop"), ("jazz rap", "jazz rap"), ("soul", "Soul music")]);
        assert_eq!(names(&hlist), want);
        let flat = album("{{flatlist|\n* [[Conscious hip hop]]\n* [[jazz rap]]{{efn|Some say [[rock music|rock]].}}\n* {{nowrap|[[Soul music|soul]]}}\n}}");
        assert_eq!(names(&flat), want);
        assert_eq!(names(&album("[[Conscious hip hop]], [[jazz rap]] <small>(early)</small> / [[Soul music|soul]]")), want);
        assert_eq!(names(&album("<!-- sourced only! [[Pop]] -->[[Conscious hip hop]]<br />[[jazz rap]]<br>''[[Soul_music|soul]]''")), want);
        assert_eq!(names(&album("Rock, pop music")), pairs(&[("Rock", ""), ("pop music", "")]));
        assert_eq!(names(&album("[[Rock music#Alternative|alternative]] · [[pop]]")), pairs(&[("alternative", "Rock music"), ("pop", "pop")]));
        // the same one twice, a picture, a footnote only
        assert_eq!(names(&album("[[Pop]], [[Pop]], [[File:x.png|20px]] [[J-pop]]{{citation needed}}")), pairs(&[("Pop", "Pop"), ("J-pop", "J-pop")]));
        assert_eq!(names(&album("")), vec![]);
        assert_eq!(names(&album("{{citation needed}}")), vec![]);
        // a Japanese article
        let ja = "{{Infobox Album\n| Name = 夜\n| Genre = [[J-POP]]<br/>{{仮リンク|シティ・ポップ|en|City pop}}、[[:en:AOR|AOR]]\n| Label = X\n}}\n『夜』は";
        assert_eq!(names(ja), pairs(&[("J-POP", "J-POP"), ("シティ・ポップ", "City pop"), ("AOR", "AOR")]));
        assert_eq!(infobox_genres(ja).iter().map(|g| g.english).collect::<Vec<_>>(), [false, true, true]);
        // not an album: a game, a film, a band; an infobox after another one
        for other in ["{{Infobox video game|genre = [[Role-playing game|Role-playing]]}}", "{{Infobox musical artist|genre = [[Rock]]}}", "No infobox. [[Rock]]", ""] {
            assert_eq!(names(other), vec![], "{other}");
        }
        assert_eq!(names(&format!("{{{{Infobox film|genre=Drama}}}}\n{}", album("[[Pop]]"))), pairs(&[("Pop", "Pop")]));
        assert_eq!(names("{{infobox_song|genre=[[Pop]]}}"), pairs(&[("Pop", "Pop")]));
        // broken wikitext is never a problem
        let whole = album("{{hlist|[[Pop music|Pop]]|日本語<ref>x</ref>|[[Rock]]}}");
        for (i, _) in whole.char_indices() {
            infobox_genres(&whole[..i]);
            infobox_genres(&whole[i..]);
        }
        // kept as text and read back
        let g = infobox_genres(&hlist);
        assert_eq!(to_text(&g), "Conscious hip hop\tConscious hip hop\njazz rap\tjazz rap\nsoul\tSoul music");
        assert_eq!(from_text(&to_text(&g)).iter().map(|x| (x.label.clone(), x.target.clone())).collect::<Vec<_>>(), want);
        assert_eq!(from_text(""), vec![]);
    }

    fn map_of(user: &UserMap) -> Matcher {
        let base: Vec<Genre> = genremap::parse(&genremap::names().map(|n| format!("{n}\t1\t1\t#808080\n")).collect::<String>());
        Matcher::new(Arc::new(GenreMap::build(&base, user)))
    }

    fn found(m: &Matcher, label: &str, target: &str) -> Option<String> {
        m.find(&Named { label: label.into(), target: target.into(), english: true }).map(|i| m.map.genres[i].name.clone())
    }

    #[test]
    fn only_genres_of_the_map() {
        let m = map_of(&UserMap::default());
        for (label, target, want) in [
            ("Hip-hop", "Hip-hop", "hip hop"),
            ("conscious hip-hop", "Conscious hip hop", "conscious hip hop"),
            ("soul", "Soul music", "soul"),
            ("Neo-soul", "Neo soul", "neo soul"),
            ("R&B", "Contemporary R&B", "r&b"),
            ("contemporary R&B", "Contemporary R&B", "contemporary r&b"),
            ("rhythm and blues", "Rhythm and blues", "rhythm and blues"),
            ("Synth-pop", "Synth-pop", "synthpop"),
            ("Drum & bass", "Drum and bass", "drum and bass"),
            ("Kayōkyoku", "Kayōkyoku", "kayokyoku"),
            ("ポップス", "Pop music", "pop"),
            ("Children's music", "Children's music", "children's music"),
            ("trap", "Trap music", "trap"),
            ("Dancehall", "Dancehall (music)", "dancehall"),
            // the more exact one of what is shown and what it links to
            ("hardcore", "Hardcore punk", "hardcore punk"),
            ("UK drill", "Drill music", "uk drill"),
            ("electro", "Electropop", "electropop"),
            // other names of the same genre
            ("EDM", "Electronic dance music", "edm"),
            ("gangsta rap", "Gangsta rap", "gangster rap"),
            ("heavy metal", "Heavy metal music", "metal"),
            // as Japanese articles have them
            ("ヒップホップ", "Hip-hop culture", "hip hop"),
            ("テクノ", "Techno-pop", "synthpop"),
            ("ロック", "Japanese rock", "j-rock"),
            ("ポップス", "Popular music", "pop"),
        ] {
            assert_eq!(found(&m, label, target).as_deref(), Some(want), "{label} -> {target}");
        }
        for not in ["Electronic", "Dance", "Americana", "Progressive soul", "Latin", "and", "music", "", "(early)", "ロック"] {
            assert_eq!(found(&m, not, ""), None, "{not}");
        }
        // every name of the map is found by itself, and each other name leads to one
        for (i, g) in m.map.genres.iter().enumerate() {
            assert_eq!(m.position(&g.name), Some(i), "{}", g.name);
        }
        for (other, name) in OTHER_NAMES {
            assert_eq!(found(&m, other, "").as_deref(), Some(name), "{other}");
        }
        // the user's own map: a genre renamed, one added, one counted as another
        let mut user = UserMap::default();
        user.renamed.insert("city pop".into(), "シティポップ".into());
        user.included.insert("rap".into(), vec!["Bars".into()]);
        user.added.push(Genre { name: "Electronic".into(), left: 1, top: 1, colour: "#808080".into(), original: None, added: true, auto: false, included: vec![] });
        let m = map_of(&user);
        assert_eq!(found(&m, "City pop", "City pop").as_deref(), Some("シティポップ"));
        assert_eq!(found(&m, "Bars", "").as_deref(), Some("rap"));
        assert_eq!(found(&m, "electronic", "Electronic music").as_deref(), Some("Electronic"));
    }

    #[test]
    fn one_genre_under_two_names() {
        let m = map_of(&UserMap::default());
        for name in ONE_GENRE.iter().flat_map(|names| names.iter()) {
            assert_eq!(m.position(name).map(|i| m.map.genres[i].name.as_str()), Some(*name), "on the map");
        }
        let article = [("Soul", "Soul music"), ("rhythm and blues", "Rhythm and blues"), ("R&B", "Contemporary R&B"), ("hip-hop", "Hip-hop")];
        let article = article.iter().map(|(l, t)| Named { label: l.to_string(), target: t.to_string(), english: true }).collect();
        let found = HashMap::from([(crate::webinfo::genres_key("The Band", "Night"), article)]);
        let mut tracks = vec![song("1", "Night", ""), song("2", "Night", "R&B/Soul"), song("3", "Night", "Rap"), song("4", "Night", "Contemporary R&B; Hip-Hop/Rap")];
        apply_with(&m, &mut tracks, &found, &Renamed::new());
        let got: Vec<&str> = tracks.iter().map(|t| t.wiki_genre.as_str()).collect();
        assert_eq!(got, ["Soul, Rhythm and Blues, Hip Hop", "Hip Hop", "Soul, Rhythm and Blues", "Soul"]);
    }

    #[test]
    fn names_as_genres_are_written() {
        for (name, want) in [
            ("hip hop", "Hip Hop"),
            ("j-pop", "J-Pop"),
            ("alternative r&b", "Alternative R&B"),
            ("uk garage", "UK Garage"),
            ("drum and bass", "Drum and Bass"),
            ("rock-and-roll", "Rock-and-Roll"),
            ("edm", "EDM"),
            ("lo-fi", "Lo-Fi"),
            ("children's music", "Children's Music"),
        ] {
            assert_eq!(written(name), want);
        }
    }

    fn song(path: &str, album: &str, genre: &str) -> Track {
        Track { path: path.into(), title: path.into(), artist: "The Band".into(), album: album.into(), genre: genre.into(), ..Default::default() }
    }

    fn linked(names: &[&str]) -> Vec<Named> {
        names.iter().map(|n| Named { label: n.to_string(), target: n.to_string(), english: true }).collect()
    }

    #[test]
    fn the_songs_get_what_they_lack() {
        let m = map_of(&UserMap::default());
        let mut found = HashMap::new();
        found.insert(crate::webinfo::genres_key("The Band", "Night"), linked(&["Hip-hop music", "Jazz rap", "Electronic music", "Soul music", "jazz-rap"]));
        found.insert(crate::webinfo::genres_key("The Band", "Day"), linked(&["Electronic music"]));
        found.insert(crate::webinfo::genres_key("The Band", "Dusk"), linked(&["City pop"]));
        let mut tracks = vec![
            song("1", "Night", ""),
            song("2", "Night", "Hip-Hop/Rap"),
            song("3", "Night (Deluxe)", "Soul;Jazz Rap"),
            song("4", "Day", ""),
            song("5", "Other", "Hip-Hop"),
            song("6", "Other", "Hip-Hop"),
            song("7", "Dusk", "J-Pop"),
        ];
        let fields = |tracks: &[Track]| tracks.iter().map(|t| t.genre_field().into_owned()).collect::<Vec<_>>();
        let tags: Vec<String> = tracks.iter().map(|t| t.genre.clone()).collect();
        assert!(apply_with(&m, &mut tracks, &found, &Renamed::new()));
        // every one of the map once, as the library writes it; never one the song has already
        assert_eq!(fields(&tracks), ["Hip-Hop, Jazz Rap, Soul", "Hip-Hop/Rap, Jazz Rap, Soul", "Soul;Jazz Rap, Hip-Hop", "", "Hip-Hop", "Hip-Hop", "J-Pop, City Pop"]);
        assert_eq!(tracks.iter().map(|t| t.genre.clone()).collect::<Vec<_>>(), tags, "the tags are not touched");
        assert!(!apply_with(&m, &mut tracks, &found, &Renamed::new()), "the same again");
        // the groups of the Genres page: no genre twice, and a tag that was whole stays whole
        let groups = musiclib::genres(&tracks).into_iter().map(|g| (g.name, g.tracks.len())).collect::<Vec<_>>();
        let want = [("City Pop", 1), ("Hip-Hop", 4), ("Hip-Hop/Rap", 1), ("J-Pop", 1), ("Jazz Rap", 3), ("Soul", 3), ("Unknown Genre", 1)];
        assert_eq!(groups, want.iter().map(|(n, c)| (n.to_string(), *c)).collect::<Vec<_>>());
        // to a phone and back
        assert_eq!(Track::from_json(&tracks[0].to_json()).as_ref(), Some(&tracks[0]));
        assert!(tracks[3].to_json().get("wiki_genre").is_none());
        // renamed: the user's name, and nothing twice where the song has it
        let mut names = Renamed::new();
        rename_with(&m, &mut names, "City Pop", "Shiny");
        rename_with(&m, &mut names, "Shiny", "シティポップ");
        rename_with(&m, &mut names, "Jazz Rap", "Soul");
        rename_with(&m, &mut names, "Something of my own", "Pop"); // (no genre an article could name)
        assert_eq!(names.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>(), [("citypop", "シティポップ"), ("jazzrap", "Soul")]);
        assert!(apply_with(&m, &mut tracks, &found, &names));
        assert_eq!(fields(&tracks), ["Hip-Hop, Soul", "Hip-Hop/Rap, Soul", "Soul;Jazz Rap, Hip-Hop", "", "Hip-Hop", "Hip-Hop", "J-Pop, シティポップ"]);
        // turned off
        assert!(apply_with(&m, &mut tracks, &HashMap::new(), &names));
        assert_eq!(fields(&tracks), tags);
    }
}
