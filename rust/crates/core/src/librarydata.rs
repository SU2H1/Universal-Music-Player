//! 2.8 (issue #13 item 13): a library's own data travels with the library.
//!
//! The likes, dislikes, playlists, colour labels, songs' own equalizers and mood choices,
//! and the play history of the songs inside a library folder are also written into the
//! folder itself, as `.universal-music-player/library.json`, with every path relative to the
//! folder; the Quality Check results, moods and loudness measurements of its songs go into
//! `.universal-music-player/analysis.json` next to it.  So a library on a USB drive brings
//! them along to another computer, and to the same computer under another drive letter.
//!
//! A song is found again by its path inside the library folder, and when that fails by
//! the fingerprint the saved results use (`store::fingerprint()`: the size and the first and
//! last 64 KB).  What another computer wrote is merged only when the user says so (`plan()`,
//! then `apply()`): likes and dislikes as a union (a song liked on one computer and disliked
//! on the other asks), playlists by name (another playlist of the same name asks: merge,
//! keep both, or keep this computer's), the play history by start time without doubles, and
//! labels, songs' equalizers and mood choices only where this computer has none.  Until
//! then the file is left as it is (`Local::waiting()`), so nothing of the other computer is
//! lost.  The analysis is only a cache and is taken in silently, by relative path and size.
//!
//! Export My Data writes the same data for every library folder (and the songs elsewhere,
//! by their full paths) into one file with the EQ presets, themes, tabs, components, the
//! layout and the settings (`export()`), and Import My Data reads it back (`read_export()`).
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{params_from_iter, types::Value as Sql, Connection};
use unicode_normalization::UnicodeNormalization;

use crate::json::{self, Obj, Style, Value};
use crate::playerstate::PlayerState;
use crate::pyunicode::casefold;
use crate::stats::Play;

/// The hidden folder at the top of a library folder, and its files.
pub const DIR_NAME: &str = ".universal-music-player";
pub const DATA_FILE: &str = "library.json";
pub const ANALYSIS_FILE: &str = "analysis.json";
pub const FORMAT: &str = "universal-music-player-library";
pub const ANALYSIS_FORMAT: &str = "universal-music-player-analysis";
pub const EXPORT_FORMAT: &str = "universal-music-player-data";
pub const VERSION: i64 = 1;
/// This computer's id and the other computers' data it has merged, beside player.json.
pub const LOCAL_FILE: &str = "library-data.json";
pub const LOCAL_ENV: &str = "REALHIRES_LIBRARY_DATA";

/// The columns of a play in the files, in this order (a reader goes by the names).
pub const PLAY_FIELDS: [&str; 11] =
    ["path", "started", "seconds", "duration", "title", "artist", "album", "album_artist", "genre", "year", "composer"];
/// ... and the place of a play, kept only in an export (a library on a drive never carries
/// where its songs were played).
pub const PLACE_FIELDS: [&str; 6] = ["city", "region", "country", "country_code", "latitude", "longitude"];

/// The tables of the analysis: (database, table).  Results come from results.sqlite, the
/// others from library.sqlite.  The columns that only mean something on this computer are
/// left out (`mtime_ns`, the graphs).
pub const ANALYSIS_TABLES: [&str; 3] = ["results", "moods", "loudness"];
const LEFT_OUT: [&str; 5] = ["path", "mtime_ns", "graphs", "spectro", "gbytes"];

/// Messages the app shows (core texts, translated through `tr_text()`).
pub const NOT_LIBRARY_DATA: &str = "This file is not data of Universal Music Player.";
pub const NEWER_DATA: &str = "This file was written by a newer version of the app; update the app to read it.";
pub const FIXED_MESSAGES: [&str; 2] = [NOT_LIBRARY_DATA, NEWER_DATA];

// --------------------------------------------------------------------- paths ---

pub fn data_path(root: &str) -> PathBuf {
    Path::new(root).join(DIR_NAME).join(DATA_FILE)
}

pub fn analysis_path(root: &str) -> PathBuf {
    Path::new(root).join(DIR_NAME).join(ANALYSIS_FILE)
}

/// A library folder as paths inside it start: absolute, without a separator at its end.
pub fn clean_root(root: &str) -> String {
    let a = crate::paths::abspath(root);
    let t = a.trim_end_matches(['/', '\\']);
    if t.is_empty() {
        a
    } else {
        t.to_string()
    }
}

fn is_sep(c: char) -> bool {
    c == '/' || (cfg!(windows) && c == '\\')
}

/// The path of a song inside a library folder, with '/' between folders, or None when the
/// song is not inside it (on Windows letters of any case match).
pub fn rel_of(root: &str, path: &str) -> Option<String> {
    if root.is_empty() {
        return None;
    }
    let root = clean_root(root);
    let head = path.get(..root.len())?;
    let same = if cfg!(windows) { head.to_lowercase() == root.to_lowercase() } else { head == root };
    let rest = &path[root.len()..];
    let mut chars = rest.chars();
    let first = chars.next()?;
    // a root that already ends with a separator ("/" or "C:\") is followed by the name
    let rel = if root.ends_with(is_sep) { rest } else if is_sep(first) { chars.as_str() } else { return None };
    if !same || rel.is_empty() {
        return None;
    }
    Some(if cfg!(windows) { rel.replace('\\', "/") } else { rel.to_string() })
}

/// Whether a relative path from a file stays inside its folder (no "..", not absolute).
fn safe_rel(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.starts_with('/')
        && !rel.starts_with('\\')
        && !rel.contains(':')
        && !rel.split(['/', '\\']).any(|part| part == ".." || part.is_empty())
}

/// The song at `rel` inside `root` on this computer ("" for a root: `rel` is a full path,
/// as an export keeps songs outside the library folders).
pub fn join(root: &str, rel: &str) -> Option<String> {
    if root.is_empty() {
        return (!rel.is_empty()).then(|| rel.to_string());
    }
    if !safe_rel(rel) {
        return None;
    }
    let root = clean_root(root);
    let sep = std::path::MAIN_SEPARATOR;
    let rel = if cfg!(windows) { rel.replace('/', "\\") } else { rel.to_string() };
    Some(if root.ends_with(is_sep) { format!("{root}{rel}") } else { format!("{root}{sep}{rel}") })
}

/// Whether two library folders are the same (any case of letters on Windows).
pub fn same_root(a: &str, b: &str) -> bool {
    let (a, b) = (clean_root(a), clean_root(b));
    if cfg!(windows) {
        a.to_lowercase() == b.to_lowercase()
    } else {
        a == b
    }
}

// ------------------------------------------------------------ this computer ---

/// This computer's id, and for each library (by its id) the time the data of another
/// computer was written that this computer has merged or found nothing new in; the same
/// for the analysis; and the songs whose like or dislike the user kept against another
/// computer's (they are not asked about again).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Local {
    pub computer: String,
    pub seen: BTreeMap<String, f64>,
    pub analysis: BTreeMap<String, f64>,
    pub kept: BTreeMap<String, Vec<String>>,
}

/// `$REALHIRES_LIBRARY_DATA`, else beside player.json (so a test that moves player.json
/// moves it too).
pub fn local_path() -> PathBuf {
    std::env::var_os(LOCAL_ENV).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| {
        let player = crate::playerstate::default_path();
        player.parent().map(Path::to_path_buf).unwrap_or_else(crate::store::data_dir).join(LOCAL_FILE)
    })
}

/// 32 hex digits from the system's random numbers.
pub fn new_id() -> String {
    use ring::rand::SecureRandom;
    let mut b = [0u8; 16];
    if ring::rand::SystemRandom::new().fill(&mut b).is_err() {
        use sha1::Digest;
        let seed = format!("{:?}{}{:?}", std::time::SystemTime::now(), std::process::id(), std::thread::current().id());
        b.copy_from_slice(&sha1::Sha1::digest(seed.as_bytes())[..16]);
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn times(v: Option<&Value>) -> BTreeMap<String, f64> {
    v.and_then(Value::as_object)
        .map(|o| o.iter().filter_map(|(k, t)| t.as_f64().map(|t| (k.clone(), t))).collect())
        .unwrap_or_default()
}

impl Local {
    /// The file, or a new id (saved at once) when there is none.
    pub fn load(path: &Path) -> Local {
        let v = crate::keepfile::load(path).value();
        let mut local = Local {
            computer: v.as_ref().and_then(|v| v.get("computer")).and_then(Value::as_str).unwrap_or("").to_string(),
            seen: times(v.as_ref().and_then(|v| v.get("seen"))),
            // 2.50.1: a new name, so that every file is looked at once more: until then a file
            // counted as taken in although this computer's older rows had kept its rows out
            analysis: times(v.as_ref().and_then(|v| v.get("analysis_taken"))),
            kept: v
                .as_ref()
                .and_then(|v| v.get("kept"))
                .and_then(Value::as_object)
                .map(|o| o.iter().map(|(k, l)| (k.clone(), strs(Some(l)))).collect())
                .unwrap_or_default(),
        };
        if local.computer.len() < 8 {
            local.computer = new_id();
            let _ = local.save(path);
        }
        local
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let map = |m: &BTreeMap<String, f64>| Value::Object(m.iter().map(|(k, t)| (k.clone(), Value::Float(*t))).collect());
        let v = Obj::new()
            .put("computer", self.computer.as_str())
            .put("seen", map(&self.seen))
            .put("analysis_taken", map(&self.analysis))
            .put("kept", Value::Object(self.kept.iter().map(|(k, l)| (k.clone(), str_array(l))).collect()))
            .build();
        crate::keepfile::save(path, &(json::dumps(&v, Style::PRETTY) + "\n"))
    }

    /// Whether this file holds data of another computer that this computer has not merged
    /// (or found nothing new in) yet: then it must not be written over.
    pub fn waiting(&self, data: &LibraryData) -> bool {
        data.computer != self.computer && self.seen.get(&data.library) != Some(&data.written)
    }

    /// The same for an analysis file: another computer's, not taken in yet.
    pub fn analysis_waiting(&self, a: &Analysis) -> bool {
        a.computer != self.computer && self.analysis.get(&a.library) != Some(&a.written)
    }
}

/// Write a file through a temporary one beside it, so it is never left half written.
pub fn write_file(path: &Path, text: &str) -> std::io::Result<()> {
    crate::keepfile::write(path, text)
}

/// Create the hidden folder of a library (hidden on Windows too, where a leading dot does
/// not hide it).
pub fn make_dir(root: &str) -> std::io::Result<PathBuf> {
    let dir = Path::new(root).join(DIR_NAME);
    if !dir.is_dir() {
        std::fs::create_dir_all(&dir)?;
        if cfg!(windows) {
            let _ = crate::probe::command("attrib").arg("+h").arg(&dir).status();
        }
    }
    Ok(dir)
}

// ------------------------------------------------------------------ the data ---

/// A song the data speaks of: its path inside the library, size and fingerprint ("" when
/// not known).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SongRef {
    pub rel: String,
    pub size: i64,
    pub fp: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SharedPlaylist {
    pub name: String,
    pub created: f64,
    pub songs: Vec<String>,
    /// its colour label, "" for none
    pub label: String,
}

/// The data of one library folder (paths relative to it), or of an export's songs outside
/// the library folders (`root` "", full paths).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LibraryData {
    /// the library's own id (random, kept by every computer that writes the file)
    pub library: String,
    /// the computer that wrote it last
    pub computer: String,
    pub written: f64,
    /// where the library folder was on that computer
    pub root: String,
    pub app: String,
    pub songs: Vec<SongRef>,
    pub liked: Vec<String>,
    pub disliked: Vec<String>,
    pub playlists: Vec<SharedPlaylist>,
    /// (kind, key, colour): songs by their relative path, the others as player.json keeps them
    pub labels: Vec<(String, String, String)>,
    pub song_eq: Vec<(String, String)>,
    pub song_moods: Vec<(String, Vec<String>)>,
    /// 2.44: the user's own moods, which `song_moods` may name
    pub own_moods: Vec<crate::moods::OwnMood>,
    /// `path` relative; `place` only in an export
    pub plays: Vec<Play>,
    /// 2.30 (issue #13 1bn): the layout of the computer that wrote it (Customize Layout), so a
    /// computer still on the default layout takes it; None in an export (it carries the
    /// layout with the rest of player.json) and in files of older versions
    pub layout: Option<crate::layout::Layout>,
}

fn strs(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn text(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or("").to_string()
}

fn num(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).filter(|x| x.is_finite()).unwrap_or(0.0)
}

fn str_array(items: &[String]) -> Value {
    Value::Array(items.iter().map(|s| Value::Str(s.clone())).collect())
}

fn play_row(p: &Play, places: bool) -> Value {
    let s = |x: &String| Value::Str(x.clone());
    let mut row = vec![
        s(&p.path),
        Value::Float(p.started),
        Value::Float(p.seconds),
        Value::Float(p.duration),
        s(&p.title),
        s(&p.artist),
        s(&p.album),
        s(&p.album_artist),
        s(&p.genre),
        s(&p.year),
        s(&p.composer),
    ];
    if places {
        match &p.place {
            Some(pl) => row.extend([
                s(&pl.city),
                s(&pl.region),
                s(&pl.country),
                s(&pl.country_code),
                pl.latitude.into(),
                pl.longitude.into(),
            ]),
            None => row.extend(std::iter::repeat_n(Value::Null, PLACE_FIELDS.len())),
        }
    }
    Value::Array(row)
}

/// Plays as a table: `{"fields": [...], "rows": [[...], ...]}` (2.16: also the connected
/// library's history).
pub(crate) fn plays_json(plays: &[Play], places: bool) -> Value {
    let mut fields: Vec<&str> = PLAY_FIELDS.to_vec();
    if places {
        fields.extend(PLACE_FIELDS);
    }
    Obj::new()
        .put("fields", Value::Array(fields.iter().map(|f| Value::Str(f.to_string())).collect()))
        .put("rows", Value::Array(plays.iter().map(|p| play_row(p, places)).collect()))
        .build()
}

pub(crate) fn plays_from(v: Option<&Value>) -> Vec<Play> {
    let Some(v) = v else { return vec![] };
    let fields = strs(v.get("fields"));
    let at = |name: &str| fields.iter().position(|f| f == name);
    let (Some(ip), Some(is)) = (at("path"), at("started")) else { return vec![] };
    let cols: Vec<Option<usize>> = PLAY_FIELDS.iter().map(|f| at(f)).collect();
    let place_cols: Vec<Option<usize>> = PLACE_FIELDS.iter().map(|f| at(f)).collect();
    let rows = v.get("rows").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    rows.iter()
        .filter_map(|r| {
            let r = r.as_array()?;
            let get = |i: Option<usize>| i.and_then(|i| r.get(i));
            let t = |k: usize| text(get(cols[k]));
            let path = text(r.get(ip));
            let started = r.get(is).and_then(Value::as_f64).filter(|x| x.is_finite())?;
            if path.is_empty() {
                return None;
            }
            let place = place_cols.iter().any(|c| get(*c).is_some_and(|v| !v.is_null())).then(|| crate::places::Place {
                city: text(get(place_cols[0])),
                region: text(get(place_cols[1])),
                country: text(get(place_cols[2])),
                country_code: text(get(place_cols[3])),
                latitude: get(place_cols[4]).and_then(Value::as_f64),
                longitude: get(place_cols[5]).and_then(Value::as_f64),
            });
            Some(Play {
                path,
                started,
                seconds: num(get(cols[2])),
                duration: num(get(cols[3])),
                title: t(4),
                artist: t(5),
                album: t(6),
                album_artist: t(7),
                genre: t(8),
                year: t(9),
                composer: t(10),
                place,
            })
        })
        .collect()
}

impl LibraryData {
    pub fn to_json(&self, places: bool) -> Value {
        let songs = self
            .songs
            .iter()
            .map(|s| Obj::new().put("path", s.rel.as_str()).put("size", s.size).put("fingerprint", s.fp.as_str()).build())
            .collect();
        let playlists = self
            .playlists
            .iter()
            .map(|p| {
                Obj::new()
                    .put("name", p.name.as_str())
                    .put("created", p.created)
                    .put("songs", str_array(&p.songs))
                    .put_if("label", !p.label.is_empty(), || Value::Str(p.label.clone()))
                    .build()
            })
            .collect();
        let labels = self
            .labels
            .iter()
            .map(|(k, key, c)| Obj::new().put("kind", k.as_str()).put("key", key.as_str()).put("color", c.as_str()).build())
            .collect();
        let plays = plays_json(&self.plays, places);
        Obj::new()
            .put("format", FORMAT)
            .put("version", VERSION)
            .put("library", self.library.as_str())
            .put("computer", self.computer.as_str())
            .put("written", self.written)
            .put("root", self.root.as_str())
            .put("app", self.app.as_str())
            .put("songs", Value::Array(songs))
            .put("liked", str_array(&self.liked))
            .put("disliked", str_array(&self.disliked))
            .put("playlists", Value::Array(playlists))
            .put("labels", Value::Array(labels))
            .put("song_eq", Value::Object(self.song_eq.iter().map(|(k, c)| (k.clone(), Value::Str(c.clone()))).collect()))
            .put("song_moods", Value::Object(self.song_moods.iter().map(|(k, m)| (k.clone(), str_array(m))).collect()))
            .put_if("own_moods", !self.own_moods.is_empty(), || crate::moods::own_moods_json(&self.own_moods))
            .put("plays", plays)
            .put_if("layout", self.layout.is_some(), || self.layout.as_ref().map(crate::layout::Layout::to_json).unwrap_or(Value::Null))
            .build()
    }

    /// The data of a file of the format, or an error that says why not.
    pub fn from_json(v: &Value) -> Result<LibraryData, String> {
        if v.get("format").and_then(Value::as_str) != Some(FORMAT) {
            return Err(NOT_LIBRARY_DATA.into());
        }
        if v.get("version").and_then(Value::as_i64).unwrap_or(0) > VERSION {
            return Err(NEWER_DATA.into());
        }
        let songs = v
            .get("songs")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|s| {
                        let rel = text(s.get("path"));
                        (!rel.is_empty()).then(|| SongRef {
                            rel,
                            size: s.get("size").and_then(Value::as_i64).unwrap_or(0),
                            fp: text(s.get("fingerprint")),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let playlists = v
            .get("playlists")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|p| {
                        let name = crate::playerstate::clean_name(&text(p.get("name")));
                        (!name.is_empty()).then(|| SharedPlaylist {
                            name,
                            created: num(p.get("created")),
                            songs: strs(p.get("songs")),
                            label: crate::playerstate::clean_label_color(&text(p.get("label"))),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let labels = v
            .get("labels")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|l| {
                        let (kind, key) = (text(l.get("kind")), text(l.get("key")));
                        let color = crate::playerstate::clean_label_color(&text(l.get("color")));
                        (crate::playerstate::LABEL_KINDS.contains(&kind.as_str()) && !key.is_empty() && !color.is_empty())
                            .then_some((kind, key, color))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let pairs = |key: &str| -> Vec<(String, Value)> { v.get(key).and_then(Value::as_object).cloned().unwrap_or_default() };
        Ok(LibraryData {
            library: text(v.get("library")),
            computer: text(v.get("computer")),
            written: num(v.get("written")),
            root: text(v.get("root")),
            app: text(v.get("app")),
            songs,
            liked: strs(v.get("liked")),
            disliked: strs(v.get("disliked")),
            playlists,
            labels,
            song_eq: pairs("song_eq").into_iter().filter_map(|(k, c)| c.as_str().map(|c| (k, c.to_string()))).collect(),
            song_moods: pairs("song_moods").into_iter().map(|(k, m)| (k, strs(Some(&m)))).filter(|(_, m)| !m.is_empty()).collect(),
            own_moods: crate::moods::own_moods_from(v.get("own_moods")),
            plays: plays_from(v.get("plays")),
            layout: v.get("layout").filter(|l| l.as_object().is_some()).map(crate::layout::Layout::from_json),
        })
    }

    /// The text of the file as it is written.
    pub fn file_text(&self) -> String {
        json::dumps(&self.to_json(false), Style { indent: None, compact: true, ensure_ascii: false, sort_keys: false }) + "\n"
    }

    /// The same data whoever wrote it and when (to leave a file that would not change alone).
    pub fn same_content(&self, other: &LibraryData) -> bool {
        let strip = |d: &LibraryData| LibraryData { computer: String::new(), written: 0.0, app: String::new(), ..d.clone() };
        strip(self) == strip(other)
    }

    /// Whether it holds anything at all.
    pub fn is_empty(&self) -> bool {
        self.liked.is_empty()
            && self.disliked.is_empty()
            && self.playlists.is_empty()
            && self.labels.is_empty()
            && self.song_eq.is_empty()
            && self.song_moods.is_empty()
            && self.plays.is_empty()
    }
}

/// The library data in a library folder: None when there is none, an error when it cannot
/// be used.
pub fn read(root: &str) -> Option<Result<LibraryData, String>> {
    let text = match std::fs::read_to_string(data_path(root)) {
        Ok(t) => t,
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => return None,
        // 2.38.1: a file that cannot be read now is not "none", which would be written over
        // (it may be another computer's data)
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => return Some(Err(NOT_LIBRARY_DATA.into())),
        Err(e) => return Some(Err(e.to_string())),
    };
    Some(json::parse(&text).map_err(|_| NOT_LIBRARY_DATA.to_string()).and_then(|v| LibraryData::from_json(&v)))
}

pub fn write(root: &str, data: &LibraryData) -> std::io::Result<()> {
    make_dir(root)?;
    write_file(&data_path(root), &data.file_text())
}

// -------------------------------------------------------- collecting the data ---

/// What this computer knows, from which a library's data is made.
pub struct Source<'a> {
    pub state: &'a PlayerState,
    /// the whole play history (`Library::plays(0.0, None)`)
    pub plays: &'a [Play],
}

/// The data of the songs inside `root` ("" = the songs inside none of `others`, by their full
/// paths, for an export).  `song_info` gives a song's size and fingerprint ("" when it is not
/// worked out now), or None when the file is gone.  `places` keeps where each song was played
/// (an export only).
pub fn collect(
    root: &str,
    others: &[String],
    src: &Source,
    song_info: &mut dyn FnMut(&str) -> Option<(i64, String)>,
    places: bool,
) -> LibraryData {
    let rel = |p: &str| -> Option<String> {
        if root.is_empty() {
            (!p.is_empty() && !others.iter().any(|o| rel_of(o, p).is_some())).then(|| p.to_string())
        } else {
            rel_of(root, p)
        }
    };
    let st = src.state;
    let liked: Vec<String> = st.liked.iter().filter_map(|p| rel(p)).collect();
    let disliked: Vec<String> = st.disliked.iter().filter_map(|p| rel(p)).collect();
    let playlists: Vec<SharedPlaylist> = st
        .playlists
        .iter()
        .filter_map(|pl| {
            let songs: Vec<String> = pl.songs.iter().filter_map(|p| rel(p)).collect();
            (!songs.is_empty()).then(|| SharedPlaylist {
                name: pl.name.clone(),
                created: pl.created,
                songs,
                label: st.label_of("playlist", &pl.id).unwrap_or("").to_string(),
            })
        })
        .collect();
    let mut labels = vec![];
    for ((kind, key), color) in &st.labels {
        match kind.as_str() {
            "song" => {
                if let Some(r) = rel(key) {
                    labels.push((kind.clone(), r, color.clone()));
                }
            }
            "playlist" => {} // with its playlist
            _ => labels.push((kind.clone(), key.clone(), color.clone())),
        }
    }
    let song_eq: Vec<(String, String)> = st.song_eq.iter().filter_map(|(p, c)| rel(p).map(|r| (r, c.clone()))).collect();
    let song_moods: Vec<(String, Vec<String>)> =
        st.song_moods.iter().filter_map(|(p, m)| rel(p).map(|r| (r, m.clone()))).collect();
    // the songs named above, with what finds them on another drive
    let mut named: BTreeMap<String, String> = BTreeMap::new();
    let mut name = |p: &str| {
        if let Some(r) = rel(p) {
            named.entry(r).or_insert_with(|| p.to_string());
        }
    };
    st.liked.iter().chain(&st.disliked).for_each(|p| name(p));
    st.playlists.iter().flat_map(|pl| &pl.songs).for_each(|p| name(p));
    st.labels.keys().filter(|(k, _)| k == "song").for_each(|(_, p)| name(p));
    st.song_eq.keys().chain(st.song_moods.keys()).for_each(|p| name(p));
    let songs = named
        .into_iter()
        .filter_map(|(r, p)| song_info(&p).map(|(size, fp)| SongRef { rel: r, size, fp }))
        .collect();
    let mut plays: Vec<Play> = src
        .plays
        .iter()
        .filter_map(|p| {
            rel(&p.path).map(|r| Play { path: r, place: if places { p.place.clone() } else { None }, ..p.clone() })
        })
        .collect();
    plays.sort_by(|a, b| a.started.total_cmp(&b.started));
    LibraryData {
        // 2.30 (issue #13 1bn): a library folder's file carries the layout too (an export, which
        // keeps the places, has it with player.json's other parts)
        layout: (!root.is_empty() && !places).then(|| st.layout.clone()),
        root: if root.is_empty() { String::new() } else { clean_root(root) },
        songs,
        liked,
        disliked,
        playlists,
        labels,
        song_eq,
        song_moods,
        own_moods: st.own_moods.clone(),
        plays,
        ..Default::default()
    }
}

// ------------------------------------------------------------ finding songs ---

/// Finds the songs of another computer's data on this one: by the path inside each of
/// `roots` (tried in order), then by size and fingerprint among the library's songs.
pub struct Matcher<'a> {
    roots: Vec<String>,
    known: HashMap<String, String>,
    by_size: HashMap<i64, Vec<String>>,
    fp: &'a mut dyn FnMut(&str) -> Option<String>,
    fps: HashMap<String, Option<String>>,
}

/// A path as the matcher compares it: a letter with its mark is one letter however the
/// computer spells it (on exFAT and FAT drives macOS lists "ガ" as "カ" and its mark,
/// Windows as one letter).
fn key_of(path: &str) -> String {
    let path: String = path.nfc().collect();
    if cfg!(windows) {
        path.replace('/', "\\").to_lowercase()
    } else {
        path
    }
}

impl<'a> Matcher<'a> {
    /// `tracks`: the library's songs (path, size); `fp`: a song's fingerprint on this
    /// computer (`store::fingerprint()`), None when it cannot be read.
    pub fn new(roots: Vec<String>, tracks: &[(String, i64)], fp: &'a mut dyn FnMut(&str) -> Option<String>) -> Self {
        let mut by_size: HashMap<i64, Vec<String>> = HashMap::new();
        for (p, s) in tracks {
            by_size.entry(*s).or_default().push(p.clone());
        }
        Matcher {
            roots,
            known: tracks.iter().map(|(p, _)| (key_of(p), p.clone())).collect(),
            by_size,
            fp,
            fps: HashMap::new(),
        }
    }

    /// The song by its path alone: a song of the library first, in any of the folders,
    /// then a file that is there but not read into the library yet.
    pub fn find_rel(&mut self, rel: &str) -> Option<String> {
        let cands: Vec<String> = self.roots.iter().filter_map(|root| join(root, rel)).collect();
        if let Some(p) = cands.iter().find_map(|c| self.known.get(&key_of(c))) {
            return Some(p.clone());
        }
        cands.into_iter().find(|c| Path::new(c).is_file())
    }

    /// The song by its path, then by its size and fingerprint.
    pub fn find(&mut self, song: Option<&SongRef>, rel: &str) -> Option<String> {
        if let Some(p) = self.find_rel(rel) {
            return Some(p);
        }
        let song = song.filter(|s| s.size > 0 && !s.fp.is_empty())?;
        let cands = self.by_size.get(&song.size)?.clone();
        for c in cands {
            let fp = match self.fps.get(&c) {
                Some(f) => f.clone(),
                None => {
                    let f = (self.fp)(&c);
                    self.fps.insert(c.clone(), f.clone());
                    f
                }
            };
            if fp.as_deref() == Some(song.fp.as_str()) {
                return Some(c);
            }
        }
        None
    }

    /// Where a song not found here would be (its path inside the first library folder).
    pub fn would_be(&self, rel: &str) -> Option<String> {
        self.roots.first().and_then(|r| join(r, rel))
    }
}

// ------------------------------------------------------------------ merging ---

/// What another computer's data adds to this one, with local paths.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub library: String,
    pub computer: String,
    pub written: f64,
    pub like: Vec<String>,
    pub dislike: Vec<String>,
    /// (song, liked there): liked there and disliked here, or the other way round
    pub conflicts: Vec<(String, bool)>,
    pub new_playlists: Vec<SharedPlaylist>,
    /// (this computer's playlist id, the other's playlist of the same name): it has songs
    /// this one does not
    pub changed_playlists: Vec<(String, SharedPlaylist)>,
    pub labels: Vec<(String, String, String)>,
    pub song_eq: Vec<(String, String)>,
    pub song_moods: Vec<(String, Vec<String>)>,
    /// 2.44: the other computer's own moods; those a song of `song_moods` is in come along
    pub own_moods: Vec<crate::moods::OwnMood>,
    pub plays: Vec<Play>,
    /// songs it speaks of that are not on this computer
    pub missing: usize,
    /// 2.30 (issue #13 1bn): the other computer's layout, when this computer still has the
    /// default one and the other's is not
    pub layout: Option<crate::layout::Layout>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.like.is_empty()
            && self.dislike.is_empty()
            && self.conflicts.is_empty()
            && self.new_playlists.is_empty()
            && self.changed_playlists.is_empty()
            && self.labels.is_empty()
            && self.song_eq.is_empty()
            && self.song_moods.is_empty()
            && self.plays.is_empty()
            && self.layout.is_none()
    }

    /// Another plan's additions too (an export with several libraries).
    pub fn extend(&mut self, other: Plan) {
        let have: HashSet<String> = self.like.iter().chain(&self.dislike).cloned().collect();
        self.like.extend(other.like.into_iter().filter(|p| !have.contains(p)));
        self.dislike.extend(other.dislike.into_iter().filter(|p| !have.contains(p)));
        self.conflicts.extend(other.conflicts);
        self.new_playlists.extend(other.new_playlists);
        self.changed_playlists.extend(other.changed_playlists);
        let labels: HashSet<(String, String)> = self.labels.iter().map(|(k, key, _)| (k.clone(), key.clone())).collect();
        self.labels.extend(other.labels.into_iter().filter(|(k, key, _)| !labels.contains(&(k.clone(), key.clone()))));
        self.song_eq.extend(other.song_eq);
        self.song_moods.extend(other.song_moods);
        self.own_moods.extend(other.own_moods);
        let plays: HashSet<(i64, String)> = self.plays.iter().map(play_key).collect();
        self.plays.extend(other.plays.into_iter().filter(|p| !plays.contains(&play_key(p))));
        self.missing += other.missing;
        if self.layout.is_none() {
            self.layout = other.layout;
        }
    }

    /// The playlists of the same name are shown once each (several libraries of an export
    /// can name the same playlist).
    pub fn join_playlists(&mut self) {
        let mut new: Vec<SharedPlaylist> = vec![];
        for p in std::mem::take(&mut self.new_playlists) {
            match new.iter_mut().find(|n| casefold(&n.name) == casefold(&p.name)) {
                Some(n) => n.songs.extend(p.songs.into_iter().filter(|s| !n.songs.contains(s)).collect::<Vec<_>>()),
                None => new.push(p),
            }
        }
        self.new_playlists = new;
        let mut changed: Vec<(String, SharedPlaylist)> = vec![];
        for (id, p) in std::mem::take(&mut self.changed_playlists) {
            match changed.iter_mut().find(|(i, _)| *i == id) {
                Some((_, n)) => n.songs.extend(p.songs.into_iter().filter(|s| !n.songs.contains(s)).collect::<Vec<_>>()),
                None => changed.push((id, p)),
            }
        }
        self.changed_playlists = changed;
    }
}

/// A play the same on both computers: the same start (to the millisecond) and title.
fn play_key(p: &Play) -> (i64, String) {
    ((p.started * 1000.0).round() as i64, casefold(&p.title))
}

/// What `data` adds to this computer's `state` and `plays`.
pub fn plan(data: &LibraryData, state: &PlayerState, plays: &[Play], m: &mut Matcher) -> Plan {
    let songs: HashMap<&str, &SongRef> = data.songs.iter().map(|s| (s.rel.as_str(), s)).collect();
    let mut found: HashMap<String, Option<String>> = HashMap::new();
    let mut missing: HashSet<String> = HashSet::new();
    let mut local = |rel: &str| -> Option<String> {
        if let Some(f) = found.get(rel) {
            return f.clone();
        }
        let f = m.find(songs.get(rel).copied(), rel);
        if f.is_none() {
            missing.insert(rel.to_string());
        }
        found.insert(rel.to_string(), f.clone());
        f
    };
    let mut plan = Plan { library: data.library.clone(), computer: data.computer.clone(), written: data.written, ..Default::default() };
    // 2.30 (issue #13 1bn): a layout chosen there comes along to a computer on the default one
    // (where both chose one, this computer's stays, as for the other things)
    plan.layout = data.layout.as_ref().filter(|l| !l.is_default() && state.layout.is_default()).map(crate::layout::Layout::cleaned);
    for (rels, liked) in [(&data.liked, true), (&data.disliked, false)] {
        for rel in rels {
            let Some(p) = local(rel) else { continue };
            let (same, other) = if liked { (state.is_liked(&p), state.is_disliked(&p)) } else { (state.is_disliked(&p), state.is_liked(&p)) };
            if same || plan.like.contains(&p) || plan.dislike.contains(&p) {
                continue;
            }
            if other {
                if !plan.conflicts.iter().any(|(c, _)| *c == p) {
                    plan.conflicts.push((p, liked));
                }
            } else if liked {
                plan.like.push(p);
            } else {
                plan.dislike.push(p);
            }
        }
    }
    for pl in &data.playlists {
        let songs: Vec<String> = pl.songs.iter().filter_map(|r| local(r)).fold(vec![], |mut v, p| {
            if !v.contains(&p) {
                v.push(p);
            }
            v
        });
        let there = SharedPlaylist { songs, ..pl.clone() };
        match state.playlists.iter().find(|h| casefold(&h.name) == casefold(&pl.name)) {
            None => {
                if !there.songs.is_empty() {
                    plan.new_playlists.push(there);
                }
            }
            Some(here) => {
                if there.songs.iter().any(|s| !here.songs.contains(s)) {
                    plan.changed_playlists.push((here.id.clone(), there));
                }
            }
        }
    }
    for (kind, key, color) in &data.labels {
        let key = if kind == "song" {
            match local(key) {
                Some(p) => p,
                None => continue,
            }
        } else {
            key.clone()
        };
        if state.label_of(kind, &key).is_none() && !plan.labels.iter().any(|(k, x, _)| k == kind && *x == key) {
            plan.labels.push((kind.clone(), key, color.clone()));
        }
    }
    for (rel, choice) in &data.song_eq {
        if let Some(p) = local(rel) {
            if state.song_eq_of(&p).is_empty() && !crate::playerstate::clean_song_eq(choice).is_empty() {
                plan.song_eq.push((p, choice.clone()));
            }
        }
    }
    plan.own_moods = data.own_moods.clone();
    for (rel, moods) in &data.song_moods {
        if let Some(p) = local(rel) {
            if state.song_moods_of(&p).is_empty() {
                plan.song_moods.push((p, moods.clone()));
            }
        }
    }
    let mut have: HashSet<(i64, String)> = plays.iter().map(play_key).collect();
    for play in &data.plays {
        if !have.insert(play_key(play)) {
            continue;
        }
        // a play keeps its place in the history even when its song is not here now
        let path = found.get(&play.path).cloned().flatten().or_else(|| m.find_rel(&play.path)).or_else(|| m.would_be(&play.path));
        if let Some(path) = path {
            plan.plays.push(Play { path, ..play.clone() });
        }
    }
    plan.missing = missing.len();
    plan
}

/// How to settle a song liked on one computer and disliked on the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    Mine,
    Theirs,
}

/// What to do with another playlist of the same name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaylistChoice {
    /// add its songs that are missing to this computer's playlist
    Merge,
    /// add it as a playlist of its own ("Road 2")
    KeepBoth,
    /// leave this computer's playlist as it is
    KeepMine,
}

pub const PLAYLIST_CHOICES: [PlaylistChoice; 3] = [PlaylistChoice::Merge, PlaylistChoice::KeepBoth, PlaylistChoice::KeepMine];

/// Merge a plan into the state (the plays go into the history with `Library::add_plays()`):
/// `playlists` holds a choice for each of `plan.changed_playlists` (Merge when missing).
/// True when the state changed.
pub fn apply(plan: &Plan, state: &mut PlayerState, conflicts: Keep, playlists: &[PlaylistChoice], now: f64) -> bool {
    let before = state.clone();
    for p in &plan.like {
        if !state.is_disliked(p) {
            state.set_liked(p, true);
        }
    }
    for p in &plan.dislike {
        if !state.is_liked(p) {
            state.set_disliked(p, true);
        }
    }
    if conflicts == Keep::Theirs {
        for (p, liked) in &plan.conflicts {
            if *liked {
                state.set_liked(p, true);
            } else {
                state.set_disliked(p, true);
            }
        }
    }
    let add = |state: &mut PlayerState, pl: &SharedPlaylist| {
        let id = state.create_playlist(&pl.name, &pl.songs, now);
        if let Some(p) = state.playlists.iter_mut().find(|p| p.id == id) {
            if pl.created > 0.0 {
                p.created = pl.created;
            }
        }
        if !pl.label.is_empty() {
            state.set_label("playlist", &id, Some(&pl.label));
        }
    };
    for pl in &plan.new_playlists {
        // another playlist may have taken the name since the plan was made
        match state.playlists.iter().find(|h| casefold(&h.name) == casefold(&pl.name)).map(|h| h.id.clone()) {
            Some(id) => {
                state.add_to_playlist(&id, &pl.songs);
            }
            None => add(state, pl),
        }
    }
    for (i, (id, pl)) in plan.changed_playlists.iter().enumerate() {
        match playlists.get(i).copied().unwrap_or(PlaylistChoice::Merge) {
            PlaylistChoice::Merge => {
                state.add_to_playlist(id, &pl.songs);
                if !pl.label.is_empty() && state.label_of("playlist", id).is_none() {
                    state.set_label("playlist", id, Some(&pl.label));
                }
            }
            PlaylistChoice::KeepBoth => add(state, pl),
            PlaylistChoice::KeepMine => {}
        }
    }
    for (kind, key, color) in &plan.labels {
        if state.label_of(kind, key).is_none() {
            state.set_label(kind, key, Some(color));
        }
    }
    for (p, choice) in &plan.song_eq {
        if state.song_eq_of(p).is_empty() {
            state.set_song_eq(std::slice::from_ref(p), choice);
        }
    }
    for (p, moods) in &plan.song_moods {
        if state.song_moods_of(p).is_empty() {
            // 2.44: an own mood the song is in is made here too, unless there is one of that
            // name (however it is written) already, which the song then goes into
            let mut moods = moods.clone();
            for o in &plan.own_moods {
                if moods.iter().map(|c| crate::moods::said(c)).any(|(m, on, _)| on && m == o.name) {
                    let _ = state.save_own_mood(None, &o.name, o.auto);
                }
                let low = o.name.to_lowercase();
                if let Some(here) = state.own_moods.iter().find(|h| h.name.to_lowercase() == low) {
                    for c in moods.iter_mut() {
                        *c = crate::moods::renamed_choice(c, &o.name, &here.name);
                    }
                }
            }
            let clean = crate::moods::clean_choices(moods.iter().map(String::as_str), &state.own_moods);
            if !clean.is_empty() {
                state.song_moods.insert(p.clone(), clean);
            }
        }
    }
    if let Some(l) = plan.layout.as_ref().filter(|_| state.layout.is_default()) {
        state.layout = l.cleaned();
    }
    *state != before
}

/// The same computer's data under another drive letter or mount point: every path of the
/// state inside the old folder, with its new path.
pub fn moved_pairs(state: &PlayerState, old_root: &str, new_root: &str) -> Vec<(String, String)> {
    let mut paths: Vec<&String> = state.liked.iter().chain(&state.disliked).collect();
    paths.extend(state.playlists.iter().flat_map(|p| &p.songs));
    paths.extend(state.labels.keys().filter(|(k, _)| k == "song").map(|(_, p)| p));
    paths.extend(state.song_eq.keys().chain(state.song_moods.keys()));
    if !state.last_path.is_empty() {
        paths.push(&state.last_path);
    }
    let mut seen = HashSet::new();
    paths
        .into_iter()
        .filter(|p| seen.insert(p.as_str()))
        .filter_map(|p| rel_of(old_root, p).and_then(|r| join(new_root, &r)).map(|n| (p.clone(), n)))
        .collect()
}

// ----------------------------------------------------------------- analysis ---

/// The analysis of a library's songs: rows of each table of `ANALYSIS_TABLES`, with the
/// song's relative path in "path".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Analysis {
    pub library: String,
    pub computer: String,
    pub written: f64,
    /// what the tables held when it was written (`signature()`), to write it again only
    /// when they changed
    pub signature: String,
    pub tables: Vec<(String, Vec<Vec<(String, Value)>>)>,
}

fn sql_to_value(v: Sql) -> Option<Value> {
    match v {
        Sql::Null => Some(Value::Null),
        Sql::Integer(i) => Some(Value::Int(i)),
        Sql::Real(f) => Some(Value::Float(f)),
        Sql::Text(t) => Some(Value::Str(t)),
        Sql::Blob(_) => None,
    }
}

fn value_to_sql(v: &Value) -> Sql {
    match v {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(*b as i64),
        Value::Int(i) => Sql::Integer(*i),
        Value::Float(f) => Sql::Real(*f),
        Value::Str(s) => Sql::Text(s.clone()),
        other => Sql::Text(json::dumps(other, Style::COMPACT)),
    }
}

fn columns(db: &Connection, table: &str) -> Vec<String> {
    let Ok(mut st) = db.prepare(&format!("PRAGMA table_info(\"{table}\")")) else { return vec![] };
    st.query_map([], |r| r.get::<_, String>(1)).map(|it| it.filter_map(Result::ok).collect()).unwrap_or_default()
}

/// The rows of a table whose path is inside `root`, with the relative path.
fn table_rows(db: &Connection, table: &str, root: &str) -> Vec<Vec<(String, Value)>> {
    let cols = columns(db, table);
    if !cols.iter().any(|c| c == "path") {
        return vec![];
    }
    let keep: Vec<(usize, &String)> = cols.iter().enumerate().filter(|(_, c)| !LEFT_OUT.contains(&c.as_str())).collect();
    let ip = cols.iter().position(|c| c == "path").unwrap_or(0);
    let Ok(mut st) = db.prepare(&format!("SELECT * FROM \"{table}\" ORDER BY path")) else { return vec![] };
    let rows = st.query_map([], |r| {
        let path: String = r.get(ip)?;
        let mut row = vec![];
        for (i, c) in &keep {
            if let Some(v) = sql_to_value(r.get::<_, Sql>(*i)?) {
                row.push(((*c).clone(), v));
            }
        }
        Ok((path, row))
    });
    let Ok(rows) = rows else { return vec![] };
    rows.filter_map(Result::ok)
        .filter_map(|(path, mut row)| {
            let rel = rel_of(root, &path)?;
            row.insert(0, ("path".to_string(), Value::Str(rel)));
            Some(row)
        })
        .collect()
}

/// What the analysis tables hold for the songs inside `root`, cheaply: the count, the newest
/// row and a sum over the files' sizes and times and the rows' versions of each, so a changed
/// table writes the file again (the sum since 2.50.3: a row whose file got new tags or lyrics,
/// `Library::retag()`, or that another computer's took the place of, keeps its row number).
pub fn signature(results: Option<&Connection>, library: Option<&Connection>, root: &str) -> String {
    let root = clean_root(root);
    let mut parts = vec![];
    for table in ANALYSIS_TABLES {
        let db = if table == "results" { results } else { library };
        let Some(db) = db else { continue };
        let have = columns(db, table);
        if have.is_empty() {
            continue;
        }
        let by = made_by(table);
        let sum = if ["size", "mtime_ns", by].iter().all(|n| have.iter().any(|c| c == n)) {
            // (each part is kept small, because SQLite's sum() fails when it overflows)
            format!("coalesce(sum(size % 1000003 + mtime_ns / 1000000 % 1000000007 + 7 * coalesce(\"{by}\", 0)), 0)")
        } else {
            "0".to_string()
        };
        // a cheap range over the paths that start with the folder (exact case)
        let (lo, hi) = (format!("{root}{}", std::path::MAIN_SEPARATOR), format!("{root}{}", (std::path::MAIN_SEPARATOR as u8 + 1) as char));
        let q = format!("SELECT count(*), coalesce(max(rowid), 0), {sum} FROM \"{table}\" WHERE path >= ?1 AND path < ?2");
        if let Ok((n, max, sum)) = db.query_row(&q, [&lo, &hi], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))) {
            parts.push(format!("{table}:{n}:{max}:{sum}"));
        }
    }
    parts.join(" ")
}

/// The analysis of the songs inside `root`.
pub fn collect_analysis(results: Option<&Connection>, library: Option<&Connection>, root: &str) -> Analysis {
    let mut tables = vec![];
    for table in ANALYSIS_TABLES {
        let db = if table == "results" { results } else { library };
        if let Some(db) = db {
            tables.push((table.to_string(), table_rows(db, table, root)));
        }
    }
    Analysis { signature: signature(results, library, root), tables, ..Default::default() }
}

impl Analysis {
    pub fn to_json(&self) -> Value {
        let tables = self
            .tables
            .iter()
            .map(|(t, rows)| (t.clone(), Value::Array(rows.iter().map(|r| Value::Object(r.clone())).collect())))
            .collect();
        Obj::new()
            .put("format", ANALYSIS_FORMAT)
            .put("version", VERSION)
            .put("library", self.library.as_str())
            .put("computer", self.computer.as_str())
            .put("written", self.written)
            .put("signature", self.signature.as_str())
            .put("tables", Value::Object(tables))
            .build()
    }

    pub fn from_json(v: &Value) -> Option<Analysis> {
        if v.get("format").and_then(Value::as_str) != Some(ANALYSIS_FORMAT) || v.get("version").and_then(Value::as_i64).unwrap_or(0) > VERSION {
            return None;
        }
        let tables = v
            .get("tables")
            .and_then(Value::as_object)
            .map(|o| {
                o.iter()
                    .filter(|(t, _)| ANALYSIS_TABLES.contains(&t.as_str()))
                    .map(|(t, rows)| {
                        let rows = rows.as_array().map(|a| a.iter().filter_map(|r| r.as_object().cloned()).collect()).unwrap_or_default();
                        (t.clone(), rows)
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(Analysis {
            library: text(v.get("library")),
            computer: text(v.get("computer")),
            written: num(v.get("written")),
            signature: text(v.get("signature")),
            tables,
        })
    }

    pub fn file_text(&self) -> String {
        json::dumps(&self.to_json(), Style { indent: None, compact: true, ensure_ascii: false, sort_keys: false }) + "\n"
    }
}

pub fn read_analysis(root: &str) -> Option<Analysis> {
    let text = std::fs::read_to_string(analysis_path(root)).ok()?;
    Analysis::from_json(&json::parse(&text).ok()?)
}

/// The size and time of a folder's analysis file (None: there is none), to see without reading
/// it whether another computer has written it since.
pub fn analysis_stamp(root: &str) -> Option<(i64, i64)> {
    crate::store::stat(&analysis_path(root).to_string_lossy()).ok()
}

pub fn write_analysis(root: &str, a: &Analysis) -> std::io::Result<()> {
    make_dir(root)?;
    write_file(&analysis_path(root), &a.file_text())
}

/// Whether `ours` (`collect_analysis()` of `root`) holds something for the other computers that
/// the file `there` does not: a song whose file is here as it was analysed, and which `there`
/// lacks, has by an older version of the analysis or as its file was before.  Songs that are
/// gone do not count, or two computers that keep different ones would write in turns for ever.
pub fn adds(ours: &Analysis, there: &Analysis, root: &str) -> bool {
    fn row_of(table: &str, row: &[(String, Value)]) -> Option<((String, String), i64, i64)> {
        let get = |k: &str| row.iter().find(|(c, _)| c == k).map(|(_, v)| v);
        let int = |k: &str| get(k).and_then(Value::as_i64).unwrap_or(0);
        // (the Quality Check keeps a row for each set of detection settings)
        let settings = get("skey").and_then(Value::as_str).unwrap_or("").to_string();
        Some(((key_of(get("path")?.as_str()?), settings), int("size"), int(made_by(table))))
    }
    ours.tables.iter().any(|(table, rows)| {
        let known: HashMap<(String, String), (i64, i64)> = there
            .tables
            .iter()
            .filter(|(t, _)| t == table)
            .flat_map(|(_, rows)| rows.iter().filter_map(|r| row_of(table, r)).map(|(k, size, version)| (k, (size, version))))
            .collect();
        rows.iter().any(|row| {
            let Some((key, size, version)) = row_of(table, row) else { return false };
            if known.get(&key).is_some_and(|(s, v)| *s == size && *v >= version) {
                return false;
            }
            let rel = row.iter().find(|(c, _)| c == "path").and_then(|(_, v)| v.as_str()).unwrap_or("");
            join(root, rel).and_then(|p| crate::store::stat(&p).ok()).is_some_and(|(s, _)| s == size)
        })
    })
}

/// The column of an analysis table that says which version of the analysis made a row.
fn made_by(table: &str) -> &'static str {
    if table == "results" {
        "detector"
    } else {
        "version"
    }
}

/// Take in the rows of the analysis whose songs this computer has (the same path inside
/// the library and the same size); they get the file's modification time here.  A row this
/// computer has already stays when it is as good: made by the same or a newer version of
/// the analysis, for the file as it is now.  One of an older version, or of the file before
/// it changed, gives way (until 2.50.1 it did not, and the song was analysed again).
/// Returns how many rows were taken in; an error when the tables cannot be written now.
pub fn import_analysis(a: &Analysis, results: Option<&Connection>, library: Option<&Connection>, m: &mut Matcher) -> rusqlite::Result<usize> {
    let mut taken = 0;
    for (table, rows) in &a.tables {
        let db = if table == "results" { results } else { library };
        let Some(db) = db else { continue };
        let have = columns(db, table);
        let by = made_by(table);
        if ["mtime_ns", "size", by].iter().any(|n| !have.iter().any(|c| c == n)) {
            continue;
        }
        // the files are looked at first, so the tables are locked only for the writes
        let mut found = vec![];
        for row in rows {
            let get = |k: &str| row.iter().find(|(c, _)| c == k).map(|(_, v)| v);
            let Some(rel) = get("path").and_then(Value::as_str) else { continue };
            let Some(size) = get("size").and_then(Value::as_i64) else { continue };
            let Some(path) = m.find_rel(rel) else { continue };
            let Ok((here_size, mtime)) = crate::store::stat(&path) else { continue };
            if here_size == size {
                found.push((path, size, mtime, get(by).and_then(Value::as_i64).unwrap_or(0), row));
            }
        }
        db.execute_batch("BEGIN IMMEDIATE")?;
        for (path, size, mtime, version, row) in found {
            // a row of the file as it was before goes, unless a newer analysis made it
            let gone = format!("DELETE FROM \"{table}\" WHERE path = ?1 AND (size IS NOT ?2 OR mtime_ns IS NOT ?3) AND coalesce(\"{by}\", 0) <= ?4");
            let _ = db.prepare_cached(&gone).and_then(|mut st| st.execute(rusqlite::params![path, size, mtime, version]));
            let mut cols = vec!["path".to_string(), "mtime_ns".to_string()];
            let mut vals = vec![Sql::Text(path), Sql::Integer(mtime)];
            for (c, v) in row {
                if c != "path" && c != "mtime_ns" && have.contains(c) && !LEFT_OUT.contains(&c.as_str()) {
                    cols.push(c.clone());
                    vals.push(value_to_sql(v));
                }
            }
            let marks = (1..=cols.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
            let names = cols.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", ");
            let sets = cols.iter().map(|c| format!("\"{c}\" = excluded.\"{c}\"")).collect::<Vec<_>>().join(", ");
            let sql = format!(
                "INSERT INTO \"{table}\" ({names}) VALUES ({marks}) \
                 ON CONFLICT DO UPDATE SET {sets} WHERE coalesce(\"{by}\", 0) < coalesce(excluded.\"{by}\", 0)"
            );
            taken += db.prepare_cached(&sql).and_then(|mut st| st.execute(params_from_iter(vals.iter()))).unwrap_or(0);
        }
        if let Err(e) = db.execute_batch("COMMIT") {
            let _ = db.execute_batch("ROLLBACK");
            return Err(e);
        }
    }
    Ok(taken)
}

// ------------------------------------------------------------------- export ---

/// Export My Data: the data of every library folder and of the songs elsewhere, with the
/// user's own files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Export {
    pub computer: String,
    pub written: f64,
    pub app: String,
    pub libraries: Vec<LibraryData>,
    /// EQ presets, layout and DSP chain presets as player.json keeps them
    pub player: Vec<(String, Value)>,
    /// files by their path inside the data or settings folder: "settings.json",
    /// "themes.json", "themes/<name>.json", "tabs/<name>.json", "components/<name>.json"
    pub files: Vec<(String, String)>,
}

/// The keys of player.json an export carries.
pub const PLAYER_KEYS: [&str; 3] = ["eq_presets", "layout", "dsp"];

impl Export {
    pub fn to_json(&self) -> Value {
        Obj::new()
            .put("format", EXPORT_FORMAT)
            .put("version", VERSION)
            .put("computer", self.computer.as_str())
            .put("written", self.written)
            .put("app", self.app.as_str())
            .put("libraries", Value::Array(self.libraries.iter().map(|l| l.to_json(true)).collect()))
            .put("player", Value::Object(self.player.clone()))
            .put("files", Value::Object(self.files.iter().map(|(k, t)| (k.clone(), Value::Str(t.clone()))).collect()))
            .build()
    }

    pub fn text(&self) -> String {
        json::dumps(&self.to_json(), Style { indent: Some(1), compact: false, ensure_ascii: false, sort_keys: false }) + "\n"
    }

    pub fn from_json(v: &Value) -> Result<Export, String> {
        if v.get("format").and_then(Value::as_str) != Some(EXPORT_FORMAT) {
            return Err(NOT_LIBRARY_DATA.into());
        }
        if v.get("version").and_then(Value::as_i64).unwrap_or(0) > VERSION {
            return Err(NEWER_DATA.into());
        }
        let libraries = v
            .get("libraries")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|l| LibraryData::from_json(l).ok()).collect())
            .unwrap_or_default();
        let player = v
            .get("player")
            .and_then(Value::as_object)
            .map(|o| o.iter().filter(|(k, _)| PLAYER_KEYS.contains(&k.as_str())).cloned().collect())
            .unwrap_or_default();
        let files = v
            .get("files")
            .and_then(Value::as_object)
            .map(|o| o.iter().filter_map(|(k, t)| (export_file_ok(k)).then(|| t.as_str().map(|t| (k.clone(), t.to_string()))).flatten()).collect())
            .unwrap_or_default();
        Ok(Export {
            computer: text(v.get("computer")),
            written: num(v.get("written")),
            app: text(v.get("app")),
            libraries,
            player,
            files,
        })
    }
}

/// The folders of the user's own files an export carries (in the data folder).
pub const EXPORT_FOLDERS: [&str; 3] = ["themes", "tabs", "components"];

/// Whether a name in an export's files may be written here: "settings.json", "themes.json",
/// or one ".json" file directly inside one of `EXPORT_FOLDERS`.
pub fn export_file_ok(name: &str) -> bool {
    if name == "settings.json" || name == "themes.json" {
        return true;
    }
    let mut parts = name.split('/');
    let (Some(folder), Some(file), None) = (parts.next(), parts.next(), parts.next()) else { return false };
    EXPORT_FOLDERS.contains(&folder)
        && file.to_lowercase().ends_with(".json")
        && !file.starts_with('.')
        && !file.contains(['\\', ':'])
        && file.len() <= 200
}

pub fn read_export(path: &Path) -> Result<Export, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let v = json::parse(&text).map_err(|_| NOT_LIBRARY_DATA.to_string())?;
    Export::from_json(&v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rhr-libdata-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn play(path: &str, started: f64, title: &str) -> Play {
        Play { path: path.into(), started, seconds: 100.0, duration: 200.0, title: title.into(), artist: "A".into(), ..Default::default() }
    }

    #[test]
    fn paths_inside_a_library() {
        let root = tmp("rel");
        let r = root.to_string_lossy().to_string();
        let song = join(&r, "Album/01 One.flac").unwrap();
        assert_eq!(rel_of(&r, &song).as_deref(), Some("Album/01 One.flac"));
        assert_eq!(rel_of(&format!("{r}{}", std::path::MAIN_SEPARATOR), &song).as_deref(), Some("Album/01 One.flac"));
        assert_eq!(rel_of(&r, &format!("{r}x/a.flac")), None, "a folder whose name only starts the same is another");
        assert_eq!(rel_of(&r, &r), None);
        assert_eq!(join(&r, "../x.flac"), None);
        assert_eq!(join(&r, "/etc/passwd"), None);
        assert_eq!(join(&r, "a//b"), None);
        assert_eq!(join("", "/m/x.flac").as_deref(), Some("/m/x.flac"));
    }

    #[test]
    fn local_ids_and_what_was_seen() {
        let d = tmp("local");
        let path = d.join(LOCAL_FILE);
        let a = Local::load(&path);
        assert_eq!(a.computer.len(), 32);
        assert_eq!(Local::load(&path).computer, a.computer, "the id is kept");
        let mut b = a.clone();
        b.seen.insert("lib".into(), 12.5);
        b.kept.insert("lib".into(), vec!["/m/a.flac".into()]);
        b.save(&path).unwrap();
        assert_eq!(Local::load(&path), b);
        let data = LibraryData { library: "lib".into(), computer: "other".into(), written: 13.0, ..Default::default() };
        assert!(b.waiting(&data));
        assert!(!b.waiting(&LibraryData { written: 12.5, ..data.clone() }));
        assert!(!b.waiting(&LibraryData { computer: a.computer.clone(), ..data }));
    }

    /// Computer A's library on a drive goes to computer B at another path, and comes back.
    #[test]
    fn a_library_travels_to_another_computer_and_merges() {
        let base = tmp("travel");
        let (a_root, b_root) = (base.join("A").join("Music"), base.join("B").join("usb"));
        for root in [&a_root, &b_root] {
            for rel in ["X/01 one.flac", "X/02 two.flac", "Y/03 three.flac"] {
                let p = root.join(rel);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(&p, format!("audio of {rel}")).unwrap();
            }
        }
        let a = a_root.to_string_lossy().to_string();
        let b = b_root.to_string_lossy().to_string();
        // B's copy of three.flac was renamed: found by its fingerprint
        std::fs::rename(b_root.join("Y/03 three.flac"), b_root.join("Y/03 Three (renamed).flac")).unwrap();
        let ja = |r: &str| join(&a, r).unwrap();
        let jb = |r: &str| join(&b, r).unwrap();
        let mut sa = PlayerState::default();
        sa.set_liked(&ja("X/01 one.flac"), true);
        sa.set_liked(&ja("Y/03 three.flac"), true);
        sa.set_disliked(&ja("X/02 two.flac"), true);
        sa.set_liked("/elsewhere/z.flac", true);
        sa.create_playlist("Road", &[ja("X/01 one.flac"), ja("Y/03 three.flac")], 1000.0);
        let road = sa.playlists[0].id.clone();
        sa.set_label("playlist", &road, Some("#ff3b30"));
        sa.create_playlist("Mine", &[ja("X/02 two.flac")], 1001.0);
        sa.set_label("song", &ja("X/01 one.flac"), Some("#34c759"));
        sa.set_label("artist", "Somebody", Some("#007aff"));
        sa.set_song_eq(&[ja("X/02 two.flac")], "builtin:Rock");
        sa.set_song_mood(&[ja("X/01 one.flac")], "Happy");
        // 2.44: two moods of A's own; B has one of them, written another way
        for (name, auto) in [("Night Drive", true), ("Focus", false), ("Unused", true)] {
            sa.save_own_mood(None, name, auto).unwrap();
        }
        sa.set_song_mood(&[ja("X/02 two.flac")], "Night Drive");
        sa.set_song_mood(&[ja("X/02 two.flac")], "Focus");
        let plays_a = vec![play(&ja("X/01 one.flac"), 100.0, "One"), play(&ja("Y/03 three.flac"), 200.0, "Three"), play("/elsewhere/z.flac", 300.0, "Z")];
        let mut info = |p: &str| {
            let size = std::fs::metadata(p).ok()?.len() as i64;
            Some((size, crate::store::fingerprint(p, size).unwrap_or_default()))
        };
        let mut data = collect(&a, &[], &Source { state: &sa, plays: &plays_a }, &mut info, false);
        data.library = "L1".into();
        data.computer = "A".into();
        data.written = 5000.0;
        assert_eq!(data.liked, vec!["X/01 one.flac", "Y/03 three.flac"], "only the songs inside the library");
        assert_eq!(data.plays.len(), 2);
        assert_eq!(data.playlists.len(), 2);
        assert_eq!(data.playlists[0].label, "#ff3b30");
        // the file round-trips
        let text = data.file_text();
        let back = LibraryData::from_json(&json::parse(&text).unwrap()).unwrap();
        assert_eq!(back, data);
        // computer B: one song disliked there that A liked, a playlist "road" of its own,
        // one play already there (the same start and title)
        let mut sb = PlayerState::default();
        sb.set_disliked(&jb("X/01 one.flac"), true);
        sb.create_playlist("road", &[jb("X/02 two.flac")], 2000.0);
        sb.save_own_mood(None, "FOCUS", true).unwrap();
        let plays_b = vec![play(&jb("X/01 one.flac"), 100.0, "One")];
        let tracks: Vec<(String, i64)> = ["X/01 one.flac", "X/02 two.flac", "Y/03 Three (renamed).flac"]
            .iter()
            .map(|r| (jb(r), std::fs::metadata(jb(r)).unwrap().len() as i64))
            .collect();
        let mut fp = |p: &str| {
            let size = std::fs::metadata(p).ok()?.len() as i64;
            crate::store::fingerprint(p, size).ok()
        };
        let mut m = Matcher::new(vec![b.clone()], &tracks, &mut fp);
        let plan = plan(&back, &sb, &plays_b, &mut m);
        let renamed = jb("Y/03 Three (renamed).flac");
        assert_eq!(plan.like, vec![renamed.clone()], "found by its fingerprint");
        assert_eq!(plan.conflicts, vec![(jb("X/01 one.flac"), true)]);
        assert_eq!(plan.dislike, vec![jb("X/02 two.flac")]);
        assert_eq!(plan.new_playlists.len(), 1);
        assert_eq!(plan.new_playlists[0].name, "Mine");
        assert_eq!(plan.changed_playlists.len(), 1);
        assert_eq!(plan.changed_playlists[0].1.songs, vec![jb("X/01 one.flac"), renamed.clone()]);
        assert_eq!(plan.plays.len(), 1, "the play already there is not added twice");
        assert_eq!(plan.plays[0].path, renamed);
        assert!(plan.labels.contains(&("song".into(), jb("X/01 one.flac"), "#34c759".into())));
        assert!(plan.labels.contains(&("artist".into(), "somebody".into(), "#007aff".into())));
        assert_eq!(plan.song_eq, vec![(jb("X/02 two.flac"), "builtin:Rock".into())]);
        assert_eq!(plan.missing, 0);
        // keep this computer's choice in the conflict, merge the playlist
        let mut merged = sb.clone();
        assert!(apply(&plan, &mut merged, Keep::Mine, &[PlaylistChoice::Merge], 3000.0));
        assert_eq!(merged.own_moods.iter().map(|o| (o.name.as_str(), o.auto)).collect::<Vec<_>>(), [("FOCUS", true), ("Night Drive", true)]);
        assert_eq!(merged.song_moods_of(&jb("X/02 two.flac")), ["Night Drive", "FOCUS"]);
        assert!(merged.is_disliked(&jb("X/01 one.flac")));
        assert!(merged.is_liked(&renamed));
        assert!(merged.is_disliked(&jb("X/02 two.flac")));
        let road_b = merged.playlists.iter().find(|p| p.name == "road").unwrap();
        assert_eq!(road_b.songs, vec![jb("X/02 two.flac"), jb("X/01 one.flac"), renamed.clone()]);
        assert_eq!(merged.label_of("playlist", &road_b.id), Some("#ff3b30"));
        let mine = merged.playlists.iter().find(|p| p.name == "Mine").unwrap();
        assert_eq!(mine.created, 1001.0);
        assert_eq!(merged.song_moods_of(&jb("X/01 one.flac")), ["Happy".to_string()]);
        // take theirs, keep both playlists
        let mut theirs = sb.clone();
        apply(&plan, &mut theirs, Keep::Theirs, &[PlaylistChoice::KeepBoth], 3000.0);
        assert!(theirs.is_liked(&jb("X/01 one.flac")));
        assert!(theirs.playlists.iter().any(|p| p.name == "Mine"));
        assert!(theirs.playlists.iter().any(|p| p.name == "Road 2"), "{:?}", theirs.playlists);
        // nothing new after merging
        let mut m = Matcher::new(vec![b.clone()], &tracks, &mut fp);
        let mut plays_after = plays_b.clone();
        plays_after.extend(plan.plays.clone());
        let again0 = plan_fn(&back, &merged, &plays_after, &mut m);
        let again = Plan { conflicts: vec![], ..again0 }; // the conflict stays: this computer kept its own choice
        assert!(again.is_empty(), "{again:?}");
        // the same computer under another drive letter: its paths move
        let pairs = moved_pairs(&sa, &a, &b);
        assert!(pairs.contains(&(ja("X/01 one.flac"), jb("X/01 one.flac"))));
        assert!(!pairs.iter().any(|(o, _)| o == "/elsewhere/z.flac"));
    }

    fn plan_fn(data: &LibraryData, state: &PlayerState, plays: &[Play], m: &mut Matcher) -> Plan {
        plan(data, state, plays, m)
    }

    #[test]
    fn analysis_rows_travel_by_path_and_size() {
        let base = tmp("analysis");
        let (a_root, b_root) = (base.join("A"), base.join("B"));
        for root in [&a_root, &b_root] {
            std::fs::create_dir_all(root.join("X")).unwrap();
            std::fs::write(root.join("X/s.flac"), b"0123456789").unwrap();
            std::fs::write(root.join("X/t.flac"), b"01234").unwrap();
        }
        std::fs::write(b_root.join("X/t.flac"), b"012345678").unwrap(); // another size there
        let (a, b) = (a_root.to_string_lossy().to_string(), b_root.to_string_lossy().to_string());
        let db_a = Connection::open_in_memory().unwrap();
        let db_b = Connection::open_in_memory().unwrap();
        for db in [&db_a, &db_b] {
            db.execute_batch(
                "CREATE TABLE moods (path TEXT PRIMARY KEY, size INTEGER, mtime_ns INTEGER, bpm INTEGER, energy REAL, \
                 brightness REAL, key TEXT, mode TEXT, labels TEXT, version INTEGER)",
            )
            .unwrap();
        }
        for (rel, size) in [("X/s.flac", 10), ("X/t.flac", 5)] {
            db_a.execute(
                "INSERT INTO moods VALUES (?1, ?2, 7, 120, 0.5, 0.25, 'C', 'major', '{}', 3)",
                rusqlite::params![join(&a, rel).unwrap(), size],
            )
            .unwrap();
        }
        let an = collect_analysis(None, Some(&db_a), &a);
        assert_eq!(an.tables.len(), 2);
        assert_eq!(an.tables[0].1.len(), 2);
        assert!(an.signature.contains("moods:2:"));
        let back = Analysis::from_json(&json::parse(&an.file_text()).unwrap()).unwrap();
        assert_eq!(back.tables, an.tables);
        let mut fp = |_: &str| None;
        let mut m = Matcher::new(vec![b.clone()], &[], &mut fp);
        assert_eq!(import_analysis(&back, None, Some(&db_b), &mut m).unwrap(), 1, "only the song of the same size");
        let (bpm, mtime): (i64, i64) = db_b
            .query_row("SELECT bpm, mtime_ns FROM moods WHERE path = ?1", [join(&b, "X/s.flac").unwrap()], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(bpm, 120);
        assert_eq!(mtime, crate::store::stat(&join(&b, "X/s.flac").unwrap()).unwrap().1, "this computer's time");
        assert_eq!(import_analysis(&back, None, Some(&db_b), &mut m).unwrap(), 0, "never twice");
    }

    /// 2.50.1 (the user's report "Why is it reanalyzing songs when it already has on my windows
    /// pc, same ssd"): rows this computer has already kept another computer's newer ones out.
    #[test]
    fn a_better_row_takes_the_place_of_the_one_here_2501() {
        use crate::moods::{Mood, MoodStore, ANALYSER_VERSION};
        let base = tmp("better-rows");
        let (pc, mac) = (base.join("E/Music Center"), base.join("Volumes/Music Center"));
        // as Windows writes "ガ" and "é", and as macOS lists them on an exFAT drive
        let names = [("a.flac", "a.flac"), ("b.flac", "b.flac"), ("c.flac", "c.flac"), ("d.flac", "d.flac"), ("\u{30ac}\u{e9}.flac", "\u{30ab}\u{3099}e\u{301}.flac")];
        for (there, here) in names {
            for (root, name) in [(&pc, there), (&mac, here)] {
                std::fs::create_dir_all(root).unwrap();
                std::fs::write(root.join(name), b"0123456789").unwrap();
            }
        }
        let song = |root: &Path, name: &str| crate::paths::abspath(&root.join(name).to_string_lossy());
        let of = |path: &str| crate::store::stat(path).unwrap();
        let mood = |bpm: i64| Mood { bpm, ..Default::default() };
        let (pc_db, mac_db) = (base.join("pc.sqlite"), base.join("mac.sqlite"));
        let (pc_moods, mac_moods) = (MoodStore::open(Some(&pc_db)).unwrap(), MoodStore::open(Some(&mac_db)).unwrap());
        let (pc_con, mac_con) = (Connection::open(&pc_db).unwrap(), Connection::open(&mac_db).unwrap());
        for (there, _) in names {
            let p = song(&pc, there);
            pc_moods.put(&p, of(&p).0, of(&p).1, &mood(200)).unwrap();
        }
        // the Mac: a and the last song by the analysis before, b before its file changed, c as good
        // as the PC's, d by a newer analysis than the PC's
        for (name, size, version) in [("a.flac", 10, 1), ("b.flac", 9, ANALYSER_VERSION), ("c.flac", 10, ANALYSER_VERSION), ("d.flac", 10, ANALYSER_VERSION + 1), (names[4].1, 10, 1)] {
            let p = song(&mac, name);
            mac_moods.put(&p, size, of(&p).1, &mood(100)).unwrap();
            mac_con.execute("UPDATE moods SET version = ?1 WHERE path = ?2", rusqlite::params![version, p]).unwrap();
        }
        let tracks: Vec<crate::musiclib::Track> = names
            .iter()
            .map(|(_, n)| song(&mac, n))
            .map(|p| crate::musiclib::Track { size: of(&p).0, mtime_ns: of(&p).1, path: p, ..Default::default() })
            .collect();
        assert_eq!(mac_moods.todo(&tracks).len(), 3, "a, b and the last one, before the PC's rows come in");
        let known: Vec<(String, i64)> = tracks.iter().map(|t| (t.path.clone(), t.size)).collect();
        let take_in = |from: &Connection, root: &str, into: &Connection, to: &str, known: &[(String, i64)]| {
            let an = Analysis::from_json(&json::parse(&collect_analysis(None, Some(from), root).file_text()).unwrap()).unwrap();
            let mut fp = |_: &str| None;
            import_analysis(&an, None, Some(into), &mut Matcher::new(vec![to.to_string()], known, &mut fp)).unwrap()
        };
        let (pc_root, mac_root) = (clean_root(&pc.to_string_lossy()), clean_root(&mac.to_string_lossy()));
        assert_eq!(take_in(&pc_con, &pc_root, &mac_con, &mac_root, &known), 3);
        assert!(mac_moods.todo(&tracks).is_empty(), "nothing is analysed again: {:?}", mac_moods.todo(&tracks));
        let bpm = |store: &MoodStore, root: &Path, name: &str| store.get(&song(root, name)).unwrap().bpm;
        assert_eq!(names.map(|(_, n)| bpm(&mac_moods, &mac, n)), [200, 200, 100, 100, 200]);
        assert_eq!(mac_moods.all().len(), 5, "one row a song, under the name the Mac lists");
        // back to the PC: only the row of the newer analysis comes in, and it counts as done there
        let at_pc: Vec<(String, i64)> = names.iter().map(|(n, _)| (song(&pc, n), 10)).collect();
        assert_eq!(take_in(&mac_con, &mac_root, &pc_con, &pc_root, &at_pc), 1);
        assert_eq!(names.map(|(n, _)| bpm(&pc_moods, &pc, n)), [200, 200, 200, 100, 200]);
        assert_eq!(take_in(&mac_con, &mac_root, &pc_con, &pc_root, &at_pc), 0);
    }

    /// 2.50.3: what a computer writes over another's analysis for, and what it leaves alone.
    #[test]
    fn a_file_that_lacks_nothing_is_not_written_over_2503() {
        let root = tmp("adds");
        // the song as Windows spells it; the other computer (a Mac) spells it its way
        std::fs::write(root.join("\u{30ac}.flac"), b"0123456789").unwrap();
        let root = clean_root(&root.to_string_lossy());
        let row = |path: &str, size: i64, version: i64| {
            vec![("path".to_string(), Value::Str(path.into())), ("size".to_string(), Value::Int(size)), ("version".to_string(), Value::Int(version))]
        };
        let of = |rows: Vec<Vec<(String, Value)>>| Analysis { tables: vec![("moods".into(), rows)], ..Default::default() };
        let ours = of(vec![row("\u{30ac}.flac", 10, 2), row("gone.flac", 10, 2)]);
        for (rows, adds_to) in [
            (vec![row("\u{30ab}\u{3099}.flac", 10, 2)], false), // (the song that is gone does not count)
            (vec![row("\u{30ab}\u{3099}.flac", 10, 3)], false),
            (vec![row("\u{30ab}\u{3099}.flac", 10, 1)], true),
            (vec![row("\u{30ab}\u{3099}.flac", 9, 2)], true),
            (vec![row("another.flac", 10, 2)], true),
            (vec![], true),
        ] {
            assert_eq!(adds(&ours, &of(rows.clone()), &root), adds_to, "{rows:?}");
        }
        // a row of the file before it changed says nothing new; the same path in another table does
        assert!(!adds(&of(vec![row("\u{30ac}.flac", 9, 2)]), &of(vec![]), &root));
        assert!(adds(&ours, &Analysis { tables: vec![("loudness".into(), ours.tables[0].1.clone())], ..Default::default() }, &root));
    }

    /// The Quality Check results by the same rule; the graphs stay with the file they show.
    #[test]
    fn results_of_a_newer_detector_come_in_2501() {
        let root = tmp("newer-results");
        std::fs::write(root.join("s.flac"), b"0123456789").unwrap();
        let root = clean_root(&root.to_string_lossy());
        let path = join(&root, "s.flac").unwrap();
        let mtime = crate::store::stat(&path).unwrap().1;
        let db = |detector: i64, mtime: i64| {
            let db = Connection::open_in_memory().unwrap();
            db.execute_batch(
                "CREATE TABLE results (path TEXT NOT NULL, skey TEXT NOT NULL, size INTEGER NOT NULL, mtime_ns INTEGER NOT NULL, \
                 detector INTEGER NOT NULL, graphs BLOB, PRIMARY KEY (path, skey))",
            )
            .unwrap();
            db.execute("INSERT INTO results VALUES (?1, 'k', 10, ?2, ?3, x'01')", rusqlite::params![path, mtime, detector]).unwrap();
            db
        };
        let of = |db: &Connection| db.query_row("SELECT detector, graphs IS NOT NULL FROM results", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, bool>(1)?))).unwrap();
        let newer = collect_analysis(Some(&db(2, 5)), None, &root);
        let mut fp = |_: &str| None;
        let mut m = Matcher::new(vec![root.clone()], &[], &mut fp);
        let here = db(1, mtime);
        assert_eq!(import_analysis(&newer, Some(&here), None, &mut m).unwrap(), 1);
        assert_eq!(of(&here), (2, true), "the same file: its graphs stay");
        let here = db(2, mtime - 1);
        assert_eq!(import_analysis(&newer, Some(&here), None, &mut m).unwrap(), 1);
        assert_eq!(of(&here), (2, false), "the file changed since: its graphs go");
        let here = db(3, mtime);
        assert_eq!(import_analysis(&newer, Some(&here), None, &mut m).unwrap(), 0);
        assert_eq!(of(&here), (3, true));
    }

    #[test]
    fn exports_round_trip_and_refuse_strange_names() {
        let mut st = PlayerState::default();
        st.set_liked("/m/a.flac", true);
        let plays = vec![Play { place: Some(crate::places::Place { city: "Osaka".into(), latitude: Some(34.7), ..Default::default() }), ..play("/m/a.flac", 10.0, "A") }];
        let mut info = |_: &str| Some((10, "fp".to_string()));
        let lib = collect("", &[], &Source { state: &st, plays: &plays }, &mut info, true);
        assert_eq!(lib.liked, vec!["/m/a.flac"]);
        let e = Export {
            computer: "c".into(),
            written: 1.0,
            app: "2.8.0".into(),
            libraries: vec![lib],
            player: vec![("eq_presets".into(), Value::Array(vec![]))],
            files: vec![("themes/Night.json".into(), "{}".into()), ("settings.json".into(), "{}".into())],
        };
        let back = Export::from_json(&json::parse(&e.text()).unwrap()).unwrap();
        assert_eq!(back, e);
        assert_eq!(back.libraries[0].plays[0].place.as_ref().unwrap().city, "Osaka");
        for bad in ["../x.json", "themes/../../x.json", "themes/a/b.json", "tabs/.x.json", "other/x.json", "themes/x.exe", "themes\\x.json"] {
            assert!(!export_file_ok(bad), "{bad}");
        }
        assert!(Export::from_json(&json::parse("{\"format\": \"x\"}").unwrap()).is_err());
        assert_eq!(
            Export::from_json(&json::parse(&format!("{{\"format\": \"{EXPORT_FORMAT}\", \"version\": 9}}")).unwrap()).err().as_deref(),
            Some(NEWER_DATA)
        );
    }

    #[test]
    fn the_layout_comes_along_to_a_computer_on_the_default_one_230() {
        use crate::layout::Layout;
        let root = "/music";
        let custom = Layout { sidebar_hidden: vec!["network".into()], ..Default::default() };
        let mut sa = PlayerState::default();
        sa.layout = custom.clone();
        let mut info = |_: &str| None;
        let mut data = collect(root, &[], &Source { state: &sa, plays: &[] }, &mut info, false);
        assert_eq!(data.layout.as_ref(), Some(&custom), "a library folder's file carries the layout");
        assert_eq!(collect(root, &[], &Source { state: &sa, plays: &[] }, &mut info, true).layout, None, "an export has it elsewhere");
        data.library = "L".into();
        data.computer = "A".into();
        let back = LibraryData::from_json(&json::parse(&data.file_text()).unwrap()).unwrap();
        assert_eq!(back.layout.as_ref(), Some(&custom), "and it round-trips");
        // a computer on the default layout takes it
        let tracks: Vec<(String, i64)> = vec![];
        let mut fp = |_: &str| None;
        let mut m = Matcher::new(vec![root.into()], &tracks, &mut fp);
        let mut sb = PlayerState::default();
        let plan = plan(&back, &sb, &[], &mut m);
        assert_eq!(plan.layout.as_ref(), Some(&custom));
        assert!(!plan.is_empty(), "the layout alone is something to bring in");
        assert!(apply(&plan, &mut sb, Keep::Mine, &[], 1.0));
        assert_eq!(sb.layout, custom);
        // one that chose its own keeps it
        let mut sc = PlayerState::default();
        sc.layout = Layout { bar: "bottom".into(), ..Default::default() };
        let mut m = Matcher::new(vec![root.into()], &tracks, &mut fp);
        assert_eq!(plan_fn(&back, &sc, &[], &mut m).layout, None);
        // an older version's file has none
        let mut old = json::parse(&data.file_text()).unwrap();
        if let Value::Object(items) = &mut old {
            items.retain(|(k, _)| k != "layout");
        }
        assert_eq!(LibraryData::from_json(&old).unwrap().layout, None);
    }
}
