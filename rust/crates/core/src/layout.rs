//! A layout of your own (2.5, `docs/player-spec.md` item 11e), the port of
//! `realhires/layout.py`: which entries the sidebar and the Library page show and in
//! which order, the sidebar on the left or the right and its width, the playback bar at
//! the top or the bottom, Now Playing's cover on the left or the right, comfortable or
//! compact rows in song lists, and the page the app starts on.
//!
//! Kept in `player.json` as `layout` (`PlayerState::layout`), exported and imported as a
//! file of the format `universal-music-player-layout`.  Checked against Python's answers
//! in `tests/python_layout.json` (`rust/tools/gen_layout_vectors.py`, `layout_vectors.rs`).
//!
//! An entry the layout does not know (a newer version's, a new playlist or tab) is shown
//! after the entry that comes before it by default (`arrange()`), so nothing can disappear
//! by an update; Library and Settings always stay in the sidebar.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::json::{self, Obj, Style, Value};

pub const FORMAT: &str = "universal-music-player-layout";
pub const VERSION: i64 = 1;
pub const MAX_FILE_BYTES: u64 = 64 * 1024;
/// keys kept per list
pub const MAX_ENTRIES: usize = 500;
/// characters of a key
pub const MAX_KEY: usize = 300;

pub const SIDEBAR_WIDTH: i64 = 220;
pub const SIDEBAR_MIN_WIDTH: i64 = 180;
pub const SIDEBAR_MAX_WIDTH: i64 = 360;

pub const SIDES: [&str; 2] = ["left", "right"];
pub const BAR_PLACES: [&str; 2] = ["top", "bottom"];
pub const COVER_SIDES: [&str; 2] = ["left", "right"];
pub const ROW_SIZES: [&str; 2] = ["comfortable", "compact"];
pub const START_LIBRARY: &str = "library";
pub const START_LAST: &str = "last";

/// The choices as the apps show them (English; translated by the apps).
pub const SIDE_LABELS: [(&str, &str); 2] = [("left", "On the left"), ("right", "On the right")];
pub const BAR_LABELS: [(&str, &str); 2] = [("top", "At the top"), ("bottom", "At the bottom")];
pub const COVER_LABELS: [(&str, &str); 2] = [("left", "On the left"), ("right", "On the right")];
pub const ROW_LABELS: [(&str, &str); 2] = [("comfortable", "Comfortable"), ("compact", "Compact")];
pub const START_LAST_LABEL: &str = "The page that was open last";

/// 2.11 (the user's themes of 2026-12-09; issue #13 item 16): the layout's style, which
/// decides how the app finds its pages: "standard" is the sidebar of entries (2.5's layout),
/// "mainstream" an icon rail with the most played covers, chips on the Library page and the
/// playback bar at the bottom, "ethical" a sidebar in sections with a Home of rows, and
/// "skinhead" no sidebar but a top bar of Home, Library (with its own tabs) and More.
/// Every page and action stays reachable in every style (the user's rule of 2026-12-09).
/// "style" is written to the layout only when it is not "standard", so a layout of
/// 2.5..2.10 is read and written as before.
pub const STYLES: [&str; 4] = ["standard", "mainstream", "ethical", "skinhead"];
pub const STYLE_LABELS: [(&str, &str); 4] =
    [("standard", "Standard"), ("mainstream", "Mainstream"), ("ethical", "Ethical"), ("skinhead", "Skin Head")];

/// The Skin Head layout's Library tabs (2.11), in their order: (tab, English name).  Each
/// opens a page the app already has (Recents = Recently Played); every other page is in the
/// top bar's More menu.
pub const SKINHEAD_TABS: [(&str, &str); 5] =
    [("played", "Recents"), ("playlists", "Playlists"), ("artists", "Artists"), ("albums", "Albums"), ("songs", "Songs")];

/// The Ethical layout's sidebar sections (2.11), in their order: (section, English heading).
/// Every entry is in one of them (`ethical_section()`), so none is left out.
pub const ETHICAL_SECTIONS: [(&str, &str); 3] = [("music", "Music"), ("collection", "Collection"), ("playlists", "Playlists")];
/// The entries the Ethical sidebar names its own way: (key, English name).  Explore is the
/// Song Map (the user's words: "explore should be the map").
pub const ETHICAL_NAMES: [(&str, &str); 3] = [("library", "Home"), ("songmap", "Explore"), ("songs", "Songs")];

/// The Ethical sidebar's section of an entry: "music" (Home, Explore, For You, Moods,
/// Recently Played, Your Stats), "playlists" (each playlist and New Playlist…) or
/// "collection" (the rest: the library's pages, Liked and Disliked Songs, the tabs…).
pub fn ethical_section(key: &str) -> &'static str {
    match key {
        "library" | "songmap" | "foryou" | "moods" | "played" | "stats" => "music",
        "new_playlist" => "playlists",
        k if k.starts_with(PLAYLIST_PREFIX) => "playlists",
        _ => "collection",
    }
}

/// An entry's English name in the Ethical sidebar.
pub fn ethical_name(key: &str) -> &'static str {
    ETHICAL_NAMES.iter().find(|(k, _)| *k == key).map(|(_, n)| *n).unwrap_or_else(|| entry_name(key))
}
/// The icon rail's width (Mainstream), in pixels.
pub const RAIL_WIDTH: i64 = 72;

/// The built-in theme a style switches to when its built-in layout is chosen (the theme
/// stays interchangeable afterwards).
pub fn style_theme(style: &str) -> Option<&'static str> {
    match style {
        "mainstream" => Some("Mainstream"),
        "ethical" => Some("Ethical"),
        "skinhead" => Some("Skin Head"),
        _ => None,
    }
}

/// 2.28: the style a built-in theme brings when it is clicked (the user's ask of 2026-12-10:
/// "If user clicks on theme's everything should match, not just colour, placement of each
/// UI"): Mainstream, Ethical and Skin Head their own, every other built-in theme and Match
/// the system the standard layout; None for the user's own themes (the layout stays).
pub fn theme_style(theme: &str) -> Option<&'static str> {
    match theme {
        "Mainstream" => Some("mainstream"),
        "Ethical" => Some("ethical"),
        "Skin Head" => Some("skinhead"),
        t if t == crate::themes::SYSTEM || crate::themes::builtin(t).is_some() => Some("standard"),
        _ => None,
    }
}

/// The built-in layout of a style: the default layout with that style (Mainstream, Ethical
/// and Skin Head: the playback bar at the bottom).
pub fn builtin(style: &str) -> Layout {
    let mut l = Layout::default();
    if STYLES.contains(&style) {
        l.style = style.to_string();
    }
    if style == "mainstream" || style == "ethical" || style == "skinhead" {
        l.bar = "bottom".into();
    }
    l
}

/// `layout` with another style, its other choices kept (Mainstream, Ethical and Skin Head:
/// the playback bar at the bottom, where their full-screen player and rail expect it).
pub fn with_style(layout: &Layout, style: &str) -> Layout {
    let mut l = layout.clone();
    if STYLES.contains(&style) {
        l.style = style.to_string();
    }
    if style == "mainstream" || style == "ethical" || style == "skinhead" {
        l.bar = "bottom".into();
    }
    l
}

/// The sidebar's entries in their default order: (key, English name). "head:" keys are
/// the headings; the user's playlists come before New Playlist…, the tabs before New Tab….
pub const SIDEBAR: [(&str, &str); 27] = [
    ("library", "Library"),
    ("head:library", "Library"),
    ("songs", "All Songs"),
    ("folders", "Folders"),
    // 2.13 (issue #13 item 10): music of other computers on the local network
    ("network", "Network"),
    ("albums", "Albums"),
    ("artists", "Artists"),
    ("album_artists", "Album Artists"),
    ("genres", "Genres"),
    // 2.9 (issue #13 item 11): the Every Noise at Once genre map to explore
    ("songmap", "Song Map"),
    ("years", "Years"),
    ("composers", "Composers"),
    ("moods", "Moods"),
    // 2.28 (the user's ask of 2026-12-10): the audiobooks, out of the music's lists
    ("audiobooks", "Audiobooks"),
    ("head:playlists", "Playlists"),
    ("playlists", "Playlists"),
    ("foryou", "For You"),
    ("liked", "Liked Songs"),
    ("disliked", "Disliked Songs"),
    // 2.28: the automatic playlist of the songs marked instrumental
    ("instrumental", "Instrumental"),
    ("new_playlist", "New Playlist…"),
    ("head:tabs", "Tabs"),
    ("new_tab", "New Tab…"),
    ("head:history", "History"),
    ("played", "Recently Played"),
    ("recent", "Recently Added"),
    ("stats", "Your Stats"),
];
/// Issue #13 item 9 (the user's ask of 2026-12-13, "make bottom tab customizable"): the pages a
/// phone's tabs at the foot can open, in the order Settings offers them: (key, English name).
/// "home" is the phone's Home, "eq" the Equalizer as a page, "more" what the Library page does
/// not list; the others are the sidebar's entries of the same keys.
pub const PHONE_TABS: [(&str, &str); 16] = [
    ("home", "Home"),
    ("library", "Library"),
    ("foryou", "For You"),
    ("songmap", "Song Map"),
    ("eq", "Equalizer"),
    ("search", "Search"),
    ("songs", "All Songs"),
    ("albums", "Albums"),
    ("artists", "Artists"),
    ("playlists", "Playlists"),
    ("liked", "Liked Songs"),
    ("played", "Recently Played"),
    ("stats", "Your Stats"),
    ("quality", "Quality Check"),
    ("more", "More"),
    ("settings", "Settings"),
];
/// The phone's tabs unless the user chose others, left to right (the user's words: "Home …, song
/// map, EQ, search").
pub const PHONE_TABS_DEFAULT: [&str; 4] = ["home", "songmap", "eq", "search"];
/// Android's Ethical layout (the user's ask of 2026-12-22, to finish the themes on the phone): its
/// own tabs unless the user chose others there: Home, Explore (the Song Map), Collection (the
/// Library page), EQ and Search.
pub const PHONE_TABS_ETHICAL: [&str; 5] = ["home", "songmap", "library", "eq", "search"];
/// The names of a phone's tabs that the Ethical layout calls its own way.
pub const PHONE_NAMES_ETHICAL: [(&str, &str); 2] = [("songmap", "Explore"), ("library", "Collection")];
/// Android's Skin Head layout has no tabs at the foot but a bar at the top; these are its pages
/// in the order a sideways swipe goes through them: Home, Library's five (`SKINHEAD_TABS`), EQ
/// and Search.
pub const PHONE_PAGES_SKINHEAD: [&str; 8] = ["home", "played", "playlists", "artists", "albums", "songs", "eq", "search"];
/// The most tabs a phone's foot has.
pub const PHONE_TABS_MOST: usize = 5;
/// APK 1.1: the tabs that lead to every page (Home's ☰, the Library page, More); one of them is
/// always among a phone's tabs, so no page is out of reach (`clean_phone_tabs()`).
pub const PHONE_TABS_ROOT: [&str; 3] = ["home", "library", "more"];

/// How a phone's full-screen player shows the cover (the user's asks of 2026-12-14): "across"
/// fills the top of the screen from edge to edge and fades into the cover's colour (the
/// default, "I want the jacket to be seamless"), "square" is the square jacket of before ("Have
/// whatever you have right now as a option").  Written to the layout only when "square".
pub const PHONE_COVERS: [&str; 2] = ["across", "square"];
pub const PHONE_COVER_LABELS: [(&str, &str); 2] = [("across", "Across the screen"), ("square", "Square")];
/// Android 1.3.0 (the user's ask of 2026-12-15, "Implement this to default"): the phone's
/// full-screen player shows the song's waveform with Play in its middle, or the thin bar of
/// before
pub const PHONE_SEEKS: [&str; 2] = ["waveform", "bar"];
pub const PHONE_SEEK_LABELS: [(&str, &str); 2] = [("waveform", "Waveform"), ("bar", "Thin bar")];

/// The phone's tabs of `value`: known keys, each once, at most `PHONE_TABS_MOST`; none gives the
/// default.  APK 1.1: without Home, Library or More (`PHONE_TABS_ROOT`) Home comes first.
pub fn clean_phone_tabs(value: Option<&Value>) -> Vec<String> {
    clean_tabs_or(value, &PHONE_TABS_DEFAULT)
}

/// `clean_phone_tabs()` with another default (the Ethical layout's).
fn clean_tabs_or(value: Option<&Value>, default: &[&str]) -> Vec<String> {
    let mut out = keys_of(value, |k| PHONE_TABS.iter().any(|(x, _)| *x == k));
    if out.is_empty() {
        return default.iter().map(|k| k.to_string()).collect();
    }
    if !out.iter().any(|k| PHONE_TABS_ROOT.contains(&k.as_str())) {
        out.insert(0, PHONE_TABS_ROOT[0].to_string());
    }
    out.truncate(PHONE_TABS_MOST);
    out
}

/// The tabs a phone's foot has in a style unless the user chose others.
pub fn default_phone_tabs(style: &str) -> &'static [&'static str] {
    if style == "ethical" {
        &PHONE_TABS_ETHICAL
    } else {
        &PHONE_TABS_DEFAULT
    }
}

/// APK 1.1 (the tab chooser): the layout with these tabs at a phone's foot, cleaned as
/// `clean_phone_tabs()` cleans them.  The Ethical layout keeps its own (`Layout::ethical_tabs`),
/// so choosing a theme brings its tabs and going back brings back the ones chosen there.
pub fn set_phone_tabs<A: AsRef<str>>(layout: &Layout, tabs: &[A]) -> Layout {
    let mut lay = layout.clone();
    let keys: Vec<String> = tabs.iter().map(|t| t.as_ref().to_string()).collect();
    let tabs = clean_phone_tabs(Some(&strings(&keys)));
    if lay.ethical() {
        lay.ethical_tabs = tabs;
    } else {
        lay.phone_tabs = tabs;
    }
    lay.cleaned()
}

/// At the bottom of the sidebar, always in this order.
pub const FOOT: [(&str, &str); 2] = [("quality", "Quality Check"), ("settings", "Settings")];
/// Never hidden.
pub const ALWAYS: [&str; 2] = ["library", "settings"];
/// The Library page's entries (the tabs come after them).
pub const LIBRARY: [(&str, &str); 20] = [
    ("songs", "All Songs"),
    ("folders", "Folders"),
    ("network", "Network"), // 2.13 (item 10)
    ("albums", "Albums"),
    ("artists", "Artists"),
    ("album_artists", "Album Artists"),
    ("genres", "Genres"),
    ("songmap", "Song Map"), // 2.9 (item 11)
    ("years", "Years"),
    ("composers", "Composers"),
    ("moods", "Moods"),
    ("audiobooks", "Audiobooks"), // 2.28
    ("playlists", "Playlists"),
    ("foryou", "For You"),
    ("liked", "Liked Songs"),
    ("disliked", "Disliked Songs"),
    ("instrumental", "Instrumental"), // 2.28
    ("played", "Recently Played"),
    ("recent", "Recently Added"),
    ("stats", "Your Stats"),
];
pub const PLAYLIST_PREFIX: &str = "playlist:";
pub const TAB_PREFIX: &str = "tab:";
/// 2.46: an add-on with a screen of its own (its id), such as Karaoke, after Audiobooks: it is
/// opened there, without a song playing.  It is no page the app can start on.
pub const ADDON_PREFIX: &str = "addon:";
pub const HEAD_PREFIX: &str = "head:";
const ACTIONS: [&str; 2] = ["new_playlist", "new_tab"];

/// The keys of the layout, in the order it is written (2.11: and "style" last, only when it
/// is not "standard").
pub const KEYS: [&str; 10] = [
    "sidebar_order",
    "sidebar_hidden",
    "sidebar_side",
    "sidebar_width",
    "bar",
    "library_order",
    "library_hidden",
    "cover",
    "rows",
    "start",
];

pub const NOT_A_LAYOUT: &str = "This file is not a layout of Universal Music Player.";
pub const UNKNOWN_VERSION: &str = "This layout has a format version that Universal Music Player does not know.";
pub const NEWER_VERSION: &str = "This layout was made by a newer version of Universal Music Player. Update the app to use it.";
pub const TOO_LARGE: &str = "The file is larger than 64 KB, which no layout is.";
pub const UNREADABLE: &str = "The file could not be read.";
pub const FIXED_MESSAGES: [&str; 5] = [NOT_A_LAYOUT, UNKNOWN_VERSION, NEWER_VERSION, TOO_LARGE, UNREADABLE];

/// A file that is not a layout, or that cannot be read or written; the text says why.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutError(pub String);

impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LayoutError {}

/// The sidebar's list or the Library page's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Sidebar,
    Library,
}

impl Part {
    pub fn from_name(name: &str) -> Option<Part> {
        match name {
            "sidebar" => Some(Part::Sidebar),
            "library" => Some(Part::Library),
            _ => None,
        }
    }
}

/// A layout, always clean (`from_json()` and every change clean it).
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub sidebar_order: Vec<String>,
    pub sidebar_hidden: Vec<String>,
    pub sidebar_side: String,
    pub sidebar_width: i64,
    pub bar: String,
    pub library_order: Vec<String>,
    pub library_hidden: Vec<String>,
    pub cover: String,
    pub rows: String,
    pub start: String,
    /// 2.11: one of `STYLES`
    pub style: String,
    /// issue #13 item 9: a phone's tabs at the foot, left to right (`PHONE_TABS`)
    pub phone_tabs: Vec<String>,
    /// Android: the same in the Ethical layout (`PHONE_TABS_ETHICAL` unless chosen)
    pub ethical_tabs: Vec<String>,
    /// issue #13 item 9: one of `PHONE_COVERS`
    pub phone_cover: String,
    /// Android 1.3.0: one of `PHONE_SEEKS`
    pub phone_seek: String,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            sidebar_order: vec![],
            sidebar_hidden: vec![],
            sidebar_side: SIDES[0].into(),
            sidebar_width: SIDEBAR_WIDTH,
            bar: BAR_PLACES[0].into(),
            library_order: vec![],
            library_hidden: vec![],
            cover: COVER_SIDES[0].into(),
            rows: ROW_SIZES[0].into(),
            start: START_LIBRARY.into(),
            style: STYLES[0].into(),
            phone_tabs: PHONE_TABS_DEFAULT.iter().map(|k| k.to_string()).collect(),
            ethical_tabs: PHONE_TABS_ETHICAL.iter().map(|k| k.to_string()).collect(),
            phone_cover: PHONE_COVERS[0].into(),
            phone_seek: PHONE_SEEKS[0].into(),
        }
    }
}

// ------------------------------------------------------------------ keys ---

fn dynamic(key: &str) -> bool {
    [PLAYLIST_PREFIX, TAB_PREFIX, ADDON_PREFIX].iter().any(|p| key.starts_with(p) && key.len() > p.len())
}

fn sized(key: &str) -> bool {
    let n = key.chars().count();
    n > 0 && n <= MAX_KEY
}

pub fn is_heading(key: &str) -> bool {
    key.starts_with(HEAD_PREFIX)
}

/// A key of the sidebar's list (its scrolling part: everything but Quality Check and Settings).
pub fn sidebar_key(key: &str) -> bool {
    sized(key) && (SIDEBAR.iter().any(|(k, _)| *k == key) || dynamic(key))
}

/// A key of the Library page's list.
pub fn library_key(key: &str) -> bool {
    sized(key) && (LIBRARY.iter().any(|(k, _)| *k == key) || (dynamic(key) && !key.starts_with(PLAYLIST_PREFIX)))
}

/// An entry that is a page (one the app can start on): the sidebar's entries but the
/// headings and New Playlist… / New Tab…, and Quality Check (not Settings).
pub fn page_key(key: &str) -> bool {
    (sidebar_key(key) && !is_heading(key) && !ACTIONS.contains(&key) && !key.starts_with(ADDON_PREFIX)) || key == "quality"
}

/// The English name of a fixed entry or heading ("" for a playlist, a tab or an add-on).
pub fn entry_name(key: &str) -> &'static str {
    LIBRARY.iter().chain(SIDEBAR.iter()).chain(FOOT.iter()).rev().find(|(k, _)| *k == key).map(|(_, n)| *n).unwrap_or("")
}

fn dedup(keys: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    keys.into_iter().filter(|k| seen.insert(k.clone())).collect()
}

/// Every entry of the sidebar's list in its default order, with the user's playlists
/// (their ids) and tabs (their names).
pub fn sidebar_entries<P: AsRef<str>, T: AsRef<str>>(playlists: &[P], tabs: &[T]) -> Vec<String> {
    let mut out = vec![];
    for (key, _) in SIDEBAR {
        if key == "new_playlist" {
            out.extend(playlists.iter().map(|p| p.as_ref()).filter(|p| !p.is_empty()).map(|p| format!("{PLAYLIST_PREFIX}{p}")));
        }
        if key == "new_tab" {
            out.extend(tabs.iter().map(|t| t.as_ref()).filter(|t| !t.is_empty()).map(|t| format!("{TAB_PREFIX}{t}")));
        }
        out.push(key.to_string());
    }
    dedup(out)
}

/// Every entry of the Library page in its default order: the sixteen, then the tabs.
pub fn library_entries<T: AsRef<str>>(tabs: &[T]) -> Vec<String> {
    let out = LIBRARY
        .iter()
        .map(|(k, _)| k.to_string())
        .chain(tabs.iter().map(|t| t.as_ref()).filter(|t| !t.is_empty()).map(|t| format!("{TAB_PREFIX}{t}")));
    dedup(out)
}

/// `entries` (the sidebar's or the Library page's) with the add-ons that have a screen of their
/// own (their ids) after Audiobooks.
pub fn with_addons<A: AsRef<str>>(mut entries: Vec<String>, addons: &[A]) -> Vec<String> {
    let at = entries.iter().position(|k| k == "audiobooks").map_or(entries.len(), |i| i + 1);
    entries.splice(at..at, addons.iter().map(|a| format!("{ADDON_PREFIX}{}", a.as_ref())));
    entries
}

// ---------------------------------------------------------------- values ---

fn keys_of(value: Option<&Value>, valid: impl Fn(&str) -> bool) -> Vec<String> {
    let Some(Value::Array(items)) = value else { return vec![] };
    let mut out = dedup(items.iter().filter_map(Value::as_str).filter(|k| valid(k)).map(str::to_string));
    out.truncate(MAX_ENTRIES);
    out
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

/// The sidebar's width: a number of pixels (rounded, half to even) within
/// SIDEBAR_MIN_WIDTH..SIDEBAR_MAX_WIDTH; anything else gives the default.
pub fn clean_width(value: Option<&Value>) -> i64 {
    let w = match value {
        Some(Value::Int(i)) => *i,
        Some(Value::Float(f)) if f.is_finite() => f.round_ties_even() as i64,
        _ => return SIDEBAR_WIDTH,
    };
    w.clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
}

fn choice(value: Option<&Value>, choices: &[&str]) -> String {
    value.and_then(Value::as_str).filter(|v| choices.contains(v)).unwrap_or(choices[0]).to_string()
}

/// The start page: "library", "last" or an entry that is a page.
pub fn clean_start(value: Option<&Value>) -> String {
    match value.and_then(Value::as_str) {
        Some(v) if v == START_LAST || page_key(v) => v.to_string(),
        _ => START_LIBRARY.to_string(),
    }
}

/// The page open last as it is kept in player.json ("" when it is not a page).
pub fn clean_last(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).filter(|v| page_key(v)).unwrap_or("").to_string()
}

fn strings(v: &[String]) -> Value {
    Value::Array(v.iter().cloned().map(Value::Str).collect())
}

impl Layout {
    /// The layout of `data`, with unknown keys and values dropped and the defaults filled in.
    pub fn from_json(data: &Value) -> Layout {
        let d = |k: &str| data.get(k);
        Layout {
            sidebar_order: keys_of(d("sidebar_order"), sidebar_key),
            sidebar_hidden: sorted(keys_of(d("sidebar_hidden"), |k| (sidebar_key(k) || k == "quality") && !ALWAYS.contains(&k))),
            sidebar_side: choice(d("sidebar_side"), &SIDES),
            sidebar_width: clean_width(d("sidebar_width")),
            bar: choice(d("bar"), &BAR_PLACES),
            library_order: keys_of(d("library_order"), library_key),
            library_hidden: sorted(keys_of(d("library_hidden"), library_key)),
            cover: choice(d("cover"), &COVER_SIDES),
            rows: choice(d("rows"), &ROW_SIZES),
            start: clean_start(d("start")),
            style: choice(d("style"), &STYLES),
            phone_tabs: clean_phone_tabs(d("phone_tabs")),
            ethical_tabs: clean_tabs_or(d("ethical_tabs"), &PHONE_TABS_ETHICAL),
            phone_cover: choice(d("phone_cover"), &PHONE_COVERS),
            phone_seek: choice(d("phone_seek"), &PHONE_SEEKS),
        }
    }

    pub fn to_json(&self) -> Value {
        Obj::new()
            .put("sidebar_order", strings(&self.sidebar_order))
            .put("sidebar_hidden", strings(&self.sidebar_hidden))
            .put("sidebar_side", self.sidebar_side.as_str())
            .put("sidebar_width", Value::Int(self.sidebar_width))
            .put("bar", self.bar.as_str())
            .put("library_order", strings(&self.library_order))
            .put("library_hidden", strings(&self.library_hidden))
            .put("cover", self.cover.as_str())
            .put("rows", self.rows.as_str())
            .put("start", self.start.as_str())
            .put_if("style", self.style != STYLES[0], || Value::Str(self.style.clone()))
            .put_if("phone_tabs", self.phone_tabs.iter().map(String::as_str).ne(PHONE_TABS_DEFAULT), || strings(&self.phone_tabs))
            .put_if("ethical_tabs", self.ethical_tabs.iter().map(String::as_str).ne(PHONE_TABS_ETHICAL), || strings(&self.ethical_tabs))
            .put_if("phone_cover", self.phone_cover != PHONE_COVERS[0], || Value::Str(self.phone_cover.clone()))
            .put_if("phone_seek", self.phone_seek != PHONE_SEEKS[0], || Value::Str(self.phone_seek.clone()))
            .build()
    }

    /// The same layout cleaned again (after a field was set by hand).
    pub fn cleaned(&self) -> Layout {
        Layout::from_json(&self.to_json())
    }

    pub fn is_default(&self) -> bool {
        self.cleaned() == Layout::default()
    }

    /// The tabs chosen for a phone's foot in this layout's style.
    pub fn chosen_phone_tabs(&self) -> &Vec<String> {
        if self.ethical() {
            &self.ethical_tabs
        } else {
            &self.phone_tabs
        }
    }

    /// A phone's full-screen player shows the square jacket instead of the cover across the screen.
    pub fn square_cover(&self) -> bool {
        self.phone_cover == "square"
    }

    /// A phone's full-screen player shows the thin position bar instead of the song's waveform.
    pub fn thin_seek_bar(&self) -> bool {
        self.phone_seek == "bar"
    }

    pub fn sidebar_right(&self) -> bool {
        self.sidebar_side == "right"
    }

    pub fn bar_bottom(&self) -> bool {
        self.bar == "bottom"
    }

    pub fn cover_right(&self) -> bool {
        self.cover == "right"
    }

    pub fn compact(&self) -> bool {
        self.rows == "compact"
    }

    /// 2.11: the Mainstream style (icon rail, chips, `STYLES`)
    pub fn mainstream(&self) -> bool {
        self.style == "mainstream"
    }

    /// 2.11: the Ethical layout (a sidebar in sections, Home of rows, full screen in the
    /// jacket's colour).
    pub fn ethical(&self) -> bool {
        self.style == "ethical"
    }

    /// 2.11: the Skin Head layout (no sidebar; a top bar of Home, Library and More).
    pub fn skinhead(&self) -> bool {
        self.style == "skinhead"
    }

    fn lists(&self, part: Part) -> (&Vec<String>, &Vec<String>) {
        match part {
            Part::Sidebar => (&self.sidebar_order, &self.sidebar_hidden),
            Part::Library => (&self.library_order, &self.library_hidden),
        }
    }

    fn lists_mut(&mut self, part: Part) -> (&mut Vec<String>, &mut Vec<String>) {
        match part {
            Part::Sidebar => (&mut self.sidebar_order, &mut self.sidebar_hidden),
            Part::Library => (&mut self.library_order, &mut self.library_hidden),
        }
    }
}

// -------------------------------------------------------- the merge rule ---

/// The entries of `available` (in their default order) as `order` arranges them: those it
/// names in its order; each one it does not name (a newer version's entry, a new playlist or
/// tab) right after the entry that comes before it by default, at the start when none does.
/// Keys of `order` that are not available are left out.
pub fn arrange<O: AsRef<str>, A: AsRef<str>>(order: &[O], available: &[A]) -> Vec<String> {
    let avail = dedup(available.iter().map(|k| k.as_ref().to_string()));
    let have: HashSet<&str> = avail.iter().map(String::as_str).collect();
    let mut out: Vec<String> = dedup(order.iter().map(|k| k.as_ref().to_string())).into_iter().filter(|k| have.contains(k.as_str())).collect();
    let known: HashSet<String> = out.iter().cloned().collect();
    let mut anchor: Option<&str> = None;
    for k in &avail {
        if !known.contains(k) {
            let at = anchor.and_then(|a| out.iter().position(|x| x == a)).map(|i| i + 1).unwrap_or(0);
            out.insert(at, k.clone());
        }
        anchor = Some(k);
    }
    out
}

/// Every entry of a list as it is arranged, with whether it is shown (the Customize Layout lists).
pub fn rows<A: AsRef<str>>(layout: &Layout, part: Part, available: &[A]) -> Vec<(String, bool)> {
    let (order, hidden) = layout.lists(part);
    arrange(order, available)
        .into_iter()
        .map(|k| {
            let on = ALWAYS.contains(&k.as_str()) || !hidden.contains(&k);
            (k, on)
        })
        .collect()
}

/// The keys the sidebar's list shows, in order; a heading with no shown entry under it
/// (before the next heading) is left out.
pub fn shown_sidebar<A: AsRef<str>>(layout: &Layout, available: &[A]) -> Vec<String> {
    let keys: Vec<String> = rows(layout, Part::Sidebar, available).into_iter().filter(|(_, on)| *on).map(|(k, _)| k).collect();
    keys.iter()
        .enumerate()
        .filter(|(i, k)| !is_heading(k) || keys.get(i + 1).is_some_and(|n| !is_heading(n)))
        .map(|(_, k)| k.clone())
        .collect()
}

/// The entries at the bottom of the sidebar: Quality Check (unless hidden) and Settings.
pub fn shown_foot(layout: &Layout) -> Vec<&'static str> {
    FOOT.iter().map(|(k, _)| *k).filter(|k| ALWAYS.contains(k) || !layout.sidebar_hidden.iter().any(|h| h == k)).collect()
}

/// The keys the Library page shows, in order.
pub fn shown_library<A: AsRef<str>>(layout: &Layout, available: &[A]) -> Vec<String> {
    rows(layout, Part::Library, available).into_iter().filter(|(_, on)| *on).map(|(k, _)| k).collect()
}

// --------------------------------------------------------------- changes ---

pub fn set_order<K: AsRef<str>>(layout: &Layout, part: Part, keys: &[K]) -> Layout {
    let mut lay = layout.clone();
    *lay.lists_mut(part).0 = keys.iter().map(|k| k.as_ref().to_string()).collect();
    lay.cleaned()
}

/// Up (-1) or Down (+1) in the arranged list; the whole list is kept as the order.
pub fn move_entry<A: AsRef<str>>(layout: &Layout, part: Part, available: &[A], key: &str, delta: i64) -> Layout {
    let mut keys = arrange(layout.lists(part).0, available);
    let Some(i) = keys.iter().position(|k| k == key) else { return layout.cleaned() };
    let j = (i as i64 + delta).clamp(0, keys.len() as i64 - 1) as usize;
    let k = keys.remove(i);
    keys.insert(j, k);
    set_order(layout, part, &keys)
}

/// Drag: the entry gets the place `index` in the arranged list (its index after the move).
pub fn move_to<A: AsRef<str>>(layout: &Layout, part: Part, available: &[A], key: &str, index: i64) -> Layout {
    let mut keys = arrange(layout.lists(part).0, available);
    let Some(i) = keys.iter().position(|k| k == key) else { return layout.cleaned() };
    let k = keys.remove(i);
    let at = index.clamp(0, keys.len() as i64) as usize;
    keys.insert(at, k);
    set_order(layout, part, &keys)
}

/// Show or hide an entry (Library and Settings stay).
pub fn set_shown(layout: &Layout, part: Part, key: &str, shown: bool) -> Layout {
    let mut lay = layout.clone();
    let hidden = lay.lists_mut(part).1;
    hidden.retain(|k| k != key);
    if !shown {
        hidden.push(key.to_string());
    }
    lay.cleaned()
}

/// One of the choices: sidebar_side, sidebar_width, bar, cover, rows or start (None for another name).
pub fn set_value(layout: &Layout, name: &str, value: &Value) -> Option<Layout> {
    if !["sidebar_side", "sidebar_width", "bar", "cover", "rows", "start", "phone_cover", "phone_seek"].contains(&name) {
        return None;
    }
    let Value::Object(mut items) = layout.to_json() else { unreachable!() };
    if !items.iter().any(|(k, _)| k == name) {
        // (a value written only when it is not the default)
        items.push((name.to_string(), value.clone()));
    }
    for (k, v) in items.iter_mut() {
        if k == name {
            *v = value.clone();
        }
    }
    Some(Layout::from_json(&Value::Object(items)))
}

/// A tab was renamed: its place, whether it is shown, and the start page follow it.
pub fn rename_tab(layout: &Layout, old: &str, new: &str) -> Layout {
    let mut lay = layout.clone();
    if old.is_empty() || new.is_empty() || old == new {
        return lay.cleaned();
    }
    let (a, b) = (format!("{TAB_PREFIX}{old}"), format!("{TAB_PREFIX}{new}"));
    let swap = |keys: &mut Vec<String>| {
        *keys = keys.iter().filter(|k| **k != b).map(|k| if *k == a { b.clone() } else { k.clone() }).collect();
    };
    swap(&mut lay.sidebar_order);
    swap(&mut lay.sidebar_hidden);
    swap(&mut lay.library_order);
    swap(&mut lay.library_hidden);
    if lay.start == a {
        lay.start = b.clone();
    }
    lay.cleaned()
}

// ------------------------------------------------------------- the start ---

/// The start pages the menu offers: Library, the page open last, then each entry of the
/// sidebar that is a page (in the default order) and Quality Check.
pub fn start_choices<A: AsRef<str>>(available: &[A]) -> Vec<String> {
    let mut out = vec![START_LIBRARY.to_string(), START_LAST.to_string()];
    out.extend(available.iter().map(|k| k.as_ref()).filter(|k| page_key(k) && *k != START_LIBRARY).map(str::to_string));
    out.push("quality".into());
    dedup(out)
}

/// The page to start on: an entry key (Library when the chosen entry, or the page open
/// last, is not there any more).
pub fn start_page<A: AsRef<str>>(layout: &Layout, last: &str, available: &[A]) -> String {
    let want = if layout.start == START_LAST { last } else { layout.start.as_str() };
    let ok = want == "quality" || want == START_LIBRARY || available.iter().any(|k| k.as_ref() == want && page_key(want));
    if ok { want.to_string() } else { START_LIBRARY.to_string() }
}

// ----------------------------------------------------------------- files ---

/// The text of a layout file.
pub fn layout_text(layout: &Layout) -> String {
    let data = Obj::new().put("format", FORMAT).put("version", Value::Int(VERSION)).put("layout", layout.cleaned().to_json()).build();
    json::dumps(&data, Style::PRETTY) + "\n"
}

/// The layout of a layout file's text.
pub fn parse_layout(text: &str) -> Result<Layout, LayoutError> {
    let err = |m: &str| Err(LayoutError(m.to_string()));
    let Ok(data) = json::parse(text.trim_start_matches('\u{feff}')) else { return err(NOT_A_LAYOUT) };
    if !matches!(data, Value::Object(_))
        || data.get("format").and_then(Value::as_str) != Some(FORMAT)
        || !matches!(data.get("layout"), Some(Value::Object(_)))
    {
        return err(NOT_A_LAYOUT);
    }
    let version = match data.get("version") {
        Some(Value::Int(v)) if *v >= 1 => *v,
        _ => return err(UNKNOWN_VERSION),
    };
    if version > VERSION {
        return err(NEWER_VERSION);
    }
    Ok(Layout::from_json(data.get("layout").unwrap()))
}

pub fn import_layout(path: &Path) -> Result<Layout, LayoutError> {
    let meta = std::fs::metadata(path).map_err(|_| LayoutError(UNREADABLE.into()))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(LayoutError(TOO_LARGE.into()));
    }
    let raw = std::fs::read(path).map_err(|_| LayoutError(UNREADABLE.into()))?;
    if raw.len() as u64 > MAX_FILE_BYTES {
        return Err(LayoutError(TOO_LARGE.into()));
    }
    let text = String::from_utf8(raw).map_err(|_| LayoutError(NOT_A_LAYOUT.into()))?;
    parse_layout(&text)
}

/// Write a layout file (through a temp file).
pub fn export_layout(layout: &Layout, path: &Path) -> Result<PathBuf, LayoutError> {
    let text = layout_text(layout);
    let folder = path.parent().map(Path::to_path_buf).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| PathBuf::from("."));
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = folder.join(format!(".layout-{}-{stamp}.tmp", std::process::id()));
    let res = crate::keepfile::create(&tmp, text.as_bytes()).and_then(|_| std::fs::rename(&tmp, path));
    match res {
        Ok(()) => Ok(path.to_path_buf()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(LayoutError(format!("The layout could not be exported: {e}")))
        }
    }
}

#[cfg(test)]
mod tests {

    /// Issue #13 item 9 (the user's ask of 2026-12-13): a phone's tabs at the foot are Home, Song
    /// Map, EQ and Search unless chosen otherwise; a layout keeps the ones chosen (known keys,
    /// each once, at most five) and writes them only when they are not the default, so the
    /// layouts of earlier versions read and write as before.
    #[test]
    fn a_phones_tabs_are_kept_clean() {
        let l = Layout::default();
        assert_eq!(l.phone_tabs, ["home", "songmap", "eq", "search"]);
        assert!(l.to_json().get("phone_tabs").is_none());
        let data = crate::json::parse(r#"{"phone_tabs": ["library", "eq", "toaster", "eq", "home", "search", "more", "settings", "songs"]}"#).unwrap();
        let mine = Layout::from_json(&data);
        assert_eq!(mine.phone_tabs, ["library", "eq", "home", "search", "more"], "known, once, five at most");
        assert_eq!(Layout::from_json(&mine.to_json()).phone_tabs, mine.phone_tabs);
        assert!(!mine.is_default());
        // the full-screen cover: across the screen unless the square one was chosen
        assert_eq!(l.phone_cover, "across");
        assert!(!l.square_cover() && l.to_json().get("phone_cover").is_none());
        let square = set_value(&l, "phone_cover", &Value::Str("square".into())).unwrap();
        assert!(square.square_cover() && square.to_json().get("phone_cover").is_some());
        assert!(Layout::from_json(&square.to_json()).square_cover());
        let back = set_value(&square, "phone_cover", &Value::Str("across".into())).unwrap();
        assert!(!back.square_cover() && back.to_json().get("phone_cover").is_none());
        let odd = crate::json::parse(r#"{"phone_cover": "round"}"#).unwrap();
        assert_eq!(Layout::from_json(&odd).phone_cover, "across", "an unknown value: the default");
        // Android 1.3.0: the waveform by default, the thin bar as a choice
        assert!(!l.thin_seek_bar() && l.to_json().get("phone_seek").is_none());
        let bar = set_value(&l, "phone_seek", &Value::Str("bar".into())).unwrap();
        assert!(bar.thin_seek_bar() && Layout::from_json(&bar.to_json()).thin_seek_bar());
        let back = set_value(&bar, "phone_seek", &Value::Str("waveform".into())).unwrap();
        assert!(!back.thin_seek_bar() && back.to_json().get("phone_seek").is_none());
        let odd = crate::json::parse(r#"{"phone_seek": "dots"}"#).unwrap();
        assert_eq!(Layout::from_json(&odd).phone_seek, "waveform", "an unknown value: the default");
        let none = crate::json::parse(r#"{"phone_tabs": []}"#).unwrap();
        assert_eq!(Layout::from_json(&none).phone_tabs, PHONE_TABS_DEFAULT, "no tab at all: the default");
        // APK 1.1: Home, Library or More stays, so every page can be reached
        let lost = crate::json::parse(r#"{"phone_tabs": ["eq", "search", "songs", "albums", "artists"]}"#).unwrap();
        assert_eq!(Layout::from_json(&lost).phone_tabs, ["home", "eq", "search", "songs", "albums"], "Home first, five at most");
        let chosen = set_phone_tabs(&l, &["search", "library", "eq"]);
        assert_eq!(chosen.phone_tabs, ["search", "library", "eq"]);
        assert_eq!(Layout::from_json(&chosen.to_json()).phone_tabs, chosen.phone_tabs, "kept in the layout file");
        assert_eq!(set_phone_tabs(&chosen, &["eq"]).phone_tabs, ["home", "eq"]);
        assert!(set_phone_tabs(&chosen, &PHONE_TABS_DEFAULT).to_json().get("phone_tabs").is_none(), "the default is not written");
        // the Ethical layout's tabs are its own: its default, a choice there, and the standard
        // layout's choice left as it was
        let ethical = with_style(&chosen, "ethical");
        assert_eq!(*ethical.chosen_phone_tabs(), PHONE_TABS_ETHICAL);
        assert!(ethical.to_json().get("ethical_tabs").is_none(), "the default is not written");
        let four = set_phone_tabs(&ethical, &["home", "songmap", "eq", "search"]);
        assert_eq!(*Layout::from_json(&four.to_json()).chosen_phone_tabs(), ["home", "songmap", "eq", "search"], "Collection taken off stays off");
        assert_eq!(*with_style(&four, "standard").chosen_phone_tabs(), chosen.phone_tabs);
        assert_eq!(default_phone_tabs("ethical"), PHONE_TABS_ETHICAL);
        assert_eq!(default_phone_tabs("skinhead"), PHONE_TABS_DEFAULT);
        assert!(PHONE_PAGES_SKINHEAD.iter().all(|k| PHONE_TABS.iter().any(|(x, _)| x == k)));
        assert!(SKINHEAD_TABS.iter().all(|(k, _)| PHONE_PAGES_SKINHEAD.contains(k)));
    }

    /// 2.46: an add-on's screen is an entry of the sidebar and of the Library page, after
    /// Audiobooks; it can be moved and hidden as the others, and the app cannot start on it.
    #[test]
    fn an_add_ons_screen_is_an_entry() {
        let none: [&str; 0] = [];
        let key = "addon:ump.karaoke";
        for entries in [sidebar_entries(&none, &none), library_entries(&none)] {
            let with = with_addons(entries.clone(), &["ump.karaoke"]);
            assert_eq!(with.len(), entries.len() + 1);
            let at = with.iter().position(|k| k == key).unwrap();
            assert_eq!(with[at - 1], "audiobooks");
            assert_eq!(with_addons(entries.clone(), &none), entries);
        }
        assert!(sidebar_key(key) && library_key(key) && !page_key(key));
        assert!(!sidebar_key("addon:") && !library_key("addon:"));
    }

    /// 2.11 (issue #13 item 16: "provide it to github"): `docs/layouts/mainstream.json` is the
    /// built-in Mainstream layout, in the layout file format, so it imports as Mainstream.
    #[test]
    fn the_mainstream_layout_file_is_the_built_in_one() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/layouts/mainstream.json");
        let text = std::fs::read_to_string(&file).expect("docs/layouts/mainstream.json");
        assert_eq!(text.replace("\r\n", "\n"), layout_text(&builtin("mainstream")));
        let l = parse_layout(&text).unwrap();
        assert!(l.mainstream() && l.bar_bottom());
        // a 2.5..2.10 layout (no style) is Standard, and Standard writes no "style"
        assert_eq!(Layout::default().style, "standard");
        assert!(Layout::default().to_json().get("style").is_none());
        assert_eq!(Layout::from_json(&builtin("mainstream").to_json()).style, "mainstream");
        assert_eq!(Layout::from_json(&crate::json::parse(r#"{"style": "fancy"}"#).unwrap()).style, "standard");
        // another style keeps the other choices
        let mut mine = Layout::default();
        mine.cover = "right".into();
        let m = with_style(&mine, "mainstream");
        assert_eq!((m.cover.as_str(), m.style.as_str(), m.bar.as_str()), ("right", "mainstream", "bottom"));
        assert_eq!(style_theme("mainstream"), Some("Mainstream"));
        assert_eq!(style_theme("standard"), None);
    }

    /// 2.11: the Ethical layout is `docs/layouts/ethical.json`, with its theme and the bar at
    /// the bottom, and every sidebar entry is in one of its sections.
    #[test]
    fn the_ethical_layout_file_is_the_built_in_one() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/layouts/ethical.json");
        let text = std::fs::read_to_string(&file).expect("docs/layouts/ethical.json");
        assert_eq!(text.replace("\r\n", "\n"), layout_text(&builtin("ethical")));
        let l = parse_layout(&text).unwrap();
        assert!(l.ethical() && !l.mainstream() && l.bar_bottom());
        assert_eq!(style_theme("ethical"), Some("Ethical"));
        let sections: Vec<&str> = ETHICAL_SECTIONS.iter().map(|(k, _)| *k).collect();
        for key in sidebar_entries(&["p1"], &["T"]).iter().chain(FOOT.iter().map(|(k, _)| k.to_string()).collect::<Vec<_>>().iter()) {
            assert!(sections.contains(&ethical_section(key)), "{key}");
            assert!(is_heading(key) || !ethical_name(key).is_empty() || key.contains(':'), "{key} has a name");
        }
        assert_eq!(ethical_section("songmap"), "music");
        assert_eq!(ethical_name("songmap"), "Explore");
        assert_eq!(ethical_name("library"), "Home");
        assert_eq!(ethical_section("playlist:p1"), "playlists");
        assert_eq!(ethical_section("liked"), "collection");
        assert_eq!(ethical_name("liked"), "Liked Songs");
    }

    /// 2.11: the Skin Head layout is `docs/layouts/skinhead.json`, with its theme and the bar
    /// at the bottom; its Library tabs are pages the app has.
    #[test]
    fn the_skinhead_layout_file_is_the_built_in_one() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/layouts/skinhead.json");
        let text = std::fs::read_to_string(&file).expect("docs/layouts/skinhead.json");
        assert_eq!(text.replace("\r\n", "\n"), layout_text(&builtin("skinhead")));
        let l = parse_layout(&text).unwrap();
        assert!(l.skinhead() && !l.ethical() && !l.mainstream() && l.bar_bottom());
        assert_eq!(style_theme("skinhead"), Some("Skin Head"));
        let keys: Vec<&str> = SIDEBAR.iter().map(|(k, _)| *k).chain(LIBRARY.iter().map(|(k, _)| *k)).collect();
        for (tab, _) in SKINHEAD_TABS {
            assert!(keys.contains(&tab), "{tab}");
        }
        assert_eq!(with_style(&Layout::default(), "skinhead").style, "skinhead");
    }

    use super::*;

    #[test]
    fn a_new_playlist_comes_after_the_one_before_it() {
        let av = sidebar_entries(&["a", "b"], &["T"]);
        let lay = move_entry(&Layout::default(), Part::Sidebar, &av, "playlist:b", -100);
        assert_eq!(lay.sidebar_order[0], "playlist:b");
        let av2 = sidebar_entries(&["a", "b", "c"], &["T"]);
        let shown = shown_sidebar(&lay, &av2);
        assert_eq!(&shown[..2], &["playlist:b".to_string(), "playlist:c".to_string()]);
    }

    #[test]
    fn files_round_trip() {
        let dir = std::env::temp_dir().join(format!("rhr-layout-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("mine.json");
        let lay = set_value(&Layout::default(), "bar", &Value::Str("bottom".into())).unwrap();
        export_layout(&lay, &p).unwrap();
        assert_eq!(import_layout(&p).unwrap(), lay);
        std::fs::write(&p, vec![b' '; MAX_FILE_BYTES as usize + 1]).unwrap();
        assert_eq!(import_layout(&p).unwrap_err().0, TOO_LARGE);
        assert_eq!(import_layout(&dir.join("none.json")).unwrap_err().0, UNREADABLE);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
