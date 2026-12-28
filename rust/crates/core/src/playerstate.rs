//! What the player remembers (2.0), the counterpart of
//! `realhires/playerstate.py`: the same `player.json` next to the saved
//! results, so both versions share likes, volume, modes and the equalizer.

use std::path::{Path, PathBuf};

use crate::eq::EqState;
use crate::json::{self, Obj as ObjectBuilder, Value};
use crate::playqueue::{REPEAT_MODES, SHUFFLE_MODES};
use crate::pyunicode::casefold;
use crate::samename::{name_key, SameName};

pub const PLAYER_ENV: &str = "REALHIRES_PLAYER";
pub const FILE_NAME: &str = "player.json";
pub const STATE_VERSION: i64 = 1;
/// Characters of a playlist or preset name.
pub const MAX_NAME: usize = 80;
/// The size of the lyrics on Now Playing (A− / A+), in pixels.
pub const LYRICS_SIZE_DEFAULT: i64 = 26;
pub const LYRICS_SIZE_MIN: i64 = 16;
pub const LYRICS_SIZE_MAX: i64 = 48;
pub const LYRICS_SIZE_STEP: i64 = 2;

/// A lyrics size as saved (Python `clean_lyrics_size`): a whole number of pixels from
/// LYRICS_SIZE_MIN to LYRICS_SIZE_MAX (numbers and numeric text are rounded, half to
/// even); anything else gives the default.
pub fn clean_lyrics_size(value: Option<&Value>) -> i64 {
    match value.and_then(as_num) {
        Some(v) if v.is_finite() => crate::pyfmt::round_int(v).clamp(LYRICS_SIZE_MIN, LYRICS_SIZE_MAX),
        _ => LYRICS_SIZE_DEFAULT,
    }
}

/// The size of plain (not synced) lyrics shown at lyrics size `size`.
pub fn plain_lyrics_size(size: i64) -> i64 {
    crate::pyfmt::round_int(size.clamp(LYRICS_SIZE_MIN, LYRICS_SIZE_MAX) as f64 * 0.7)
}

/// The columns of song lists (2.1, chosen by the user per kind of list,
/// "columns" in player.json): every column in table order, and the defaults
/// (Python `SONG_COLUMNS`, `DEFAULT_COLUMNS`).
pub const SONG_COLUMNS: [&str; 18] = [
    "num", "title", "artist", "album", "album_artist", "composer", "genre", "year", "disc", "time", "quality", "format",
    "bit_rate", "bpm", "mood", "added", "file", "like",
];
pub const COLUMN_KINDS: [&str; 3] = ["songs", "folders", "album"];

/// The widths the user dragged song-list columns to (2.6, 1i; "column_widths" in
/// player.json, {kind: {column: width}}), in logical pixels at 100 % scale, kept within
/// these bounds.  A column without one shares what the set ones leave.
pub const COLUMN_WIDTH_MIN: f64 = 24.0;
pub const COLUMN_WIDTH_MAX: f64 = 2000.0;

/// A width for "column_widths": a whole number of pixels within the bounds, or None for
/// a value that is no width (not a number, infinite, zero or less).
pub fn clean_column_width(w: f64) -> Option<f64> {
    (w.is_finite() && w > 0.0).then(|| w.round().clamp(COLUMN_WIDTH_MIN, COLUMN_WIDTH_MAX))
}

pub fn default_columns(kind: &str) -> Vec<String> {
    let cols: &[&str] = if kind == "album" {
        &["num", "title", "artist", "album", "genre", "time", "quality", "like"]
    } else {
        &["title", "artist", "album", "genre", "time", "quality", "like"]
    };
    cols.iter().map(|c| c.to_string()).collect()
}

/// The known column names of `names`, in table order, with Title always there;
/// the default when none is left (Python `normalize_columns`).
pub fn normalize_columns(kind: &str, names: &[String]) -> Vec<String> {
    let wanted: Vec<&str> = SONG_COLUMNS.iter().copied().filter(|c| names.iter().any(|n| n == c)).collect();
    if wanted.is_empty() {
        return default_columns(kind);
    }
    SONG_COLUMNS.iter().filter(|c| **c == "title" || wanted.contains(c)).map(|c| c.to_string()).collect()
}

/// Colour labels (2.3, "allow user to color code anything"): {kind: {key: "#rrggbb"}} in
/// player.json (Python `LABEL_KINDS`).  The keys: a song's path, an album's key
/// (`playqueue::Song::album_key`), the name of an artist, album artist, genre or composer
/// (case-folded, as the groupings join names in any case), a year as written, a
/// playlist's id and a tab's name.
pub const LABEL_KINDS: [&str; 9] = ["song", "album", "artist", "album_artist", "genre", "year", "composer", "playlist", "tab"];
const FOLDED_KINDS: [&str; 4] = ["artist", "album_artist", "genre", "composer"];
/// The fixed colours of the Colour Label menu (Apple's system colours, which read on
/// light and dark themes); Custom… takes any other colour (Python `LABEL_COLORS`).
pub const LABEL_COLORS: [(&str, &str); 7] = [
    ("Red", "#ff3b30"),
    ("Orange", "#ff9500"),
    ("Yellow", "#ffcc00"),
    ("Green", "#34c759"),
    ("Blue", "#007aff"),
    ("Purple", "#af52de"),
    ("Grey", "#8e8e93"),
];

/// 2.10: what can be pinned to the top of its own page (`PlayerState::pins`).
pub const PIN_KINDS: [&str; 8] = ["song", "album", "artist", "album_artist", "genre", "year", "composer", "playlist"];

/// The key a pin of this kind is kept under ("" when it cannot be pinned): as a colour
/// label's (`label_key()`).
pub fn pin_key(kind: &str, key: &str) -> String {
    if PIN_KINDS.contains(&kind) {
        label_key(kind, key)
    } else {
        String::new()
    }
}

/// An item of a phone's Home grid: "album:<key>" or "song:<path>" with something after it.
/// APK 1.2: how many words searched for, and how many things opened from the results, a
/// phone's recent searches keep.
pub const RECENT_MAX: usize = 12;

/// APK 1.2: an album ("album:<key>"), artist ("artist:<name>") or song ("song:<path>") opened
/// from a phone's search results.
pub fn found_item_ok(item: &str) -> bool {
    ["album:", "artist:", "song:"].iter().any(|p| item.strip_prefix(p).is_some_and(|k| !k.is_empty()))
}

pub fn home_item_ok(item: &str) -> bool {
    ["album:", "song:"].iter().any(|p| item.strip_prefix(p).is_some_and(|k| !k.is_empty()))
}

/// "#rrggbb" in lower case, or "" for anything else (Python `clean_label_color`).
pub fn clean_label_color(value: &str) -> String {
    let v = crate::pyunicode::strip(value).to_lowercase();
    if v.len() == 7 && v.starts_with('#') && v[1..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        v
    } else {
        String::new()
    }
}

/// The key a label of this kind is kept under ("" when there is none): names of artists,
/// album artists, genres and composers case-folded, the others as they are (Python
/// `label_key`).
pub fn label_key(kind: &str, key: &str) -> String {
    if !LABEL_KINDS.contains(&kind) || key.is_empty() {
        return String::new();
    }
    if FOLDED_KINDS.contains(&kind) {
        casefold(key)
    } else {
        key.to_string()
    }
}

/// A playlist or preset name that cannot be used; the message says why.
#[derive(Clone, Debug, PartialEq)]
pub struct InvalidName(pub String);

impl std::fmt::Display for InvalidName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Spaces collapsed, at most MAX_NAME characters (Python `clean_name`).
pub fn clean_name(name: &str) -> String {
    let joined = name.split(|c: char| crate::pyunicode::is_space(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    joined.chars().take(MAX_NAME).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct EqPreset {
    pub name: String,
    pub eq: EqState,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub created: f64,
    pub songs: Vec<String>,
}

pub fn default_path() -> PathBuf {
    std::env::var_os(PLAYER_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::store::data_dir().join(FILE_NAME))
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayerState {
    pub liked: Vec<String>,
    pub volume: f64,
    pub muted: bool,
    pub shuffle: String,
    pub repeat: String,
    pub eq: EqState,
    pub last_path: String,
    pub last_position: f64,
    pub disliked: Vec<String>,
    pub eq_presets: Vec<EqPreset>,
    pub playlists: Vec<Playlist>,
    /// pixels, Now Playing's A− / A+
    pub lyrics_size: i64,
    /// the columns the user chose per kind of song list ("songs", "folders", "album")
    pub columns: Vec<(String, Vec<String>)>,
    /// 2.6 (1i): the widths the user dragged columns to: (kind, column) -> width
    pub column_widths: std::collections::BTreeMap<(String, String), f64>,
    /// the colour labels (2.3): (kind, key) -> "#rrggbb"
    pub labels: std::collections::BTreeMap<(String, String), String>,
    /// 2.5: the DSP chain, its presets and the VST plugins (`dspchain::clean_state()`)
    pub dsp: crate::dspchain::DspState,
    /// 2.5: a layout of your own (`layout::Layout`) and the page open last (an entry key)
    pub layout: crate::layout::Layout,
    pub last_page: String,
    /// 2.6 (1e): the songs with an equalizer of their own ("song_eq" in player.json):
    /// path -> "off", "builtin:<preset>" or "mine:<preset>" (`clean_song_eq()`); a song
    /// without one plays with the player's equalizer
    pub song_eq: std::collections::BTreeMap<String, String>,
    /// 2.6 (1am): the songs the user put into a mood or took out of one ("song_moods" in
    /// player.json): path -> "Happy" (added to it) or "not:Happy" (taken out of it), as
    /// `moods::clean_choice()` keeps them; the analysis learns from them (`moods::with_choices()`).
    /// 2.6.1 (1bd): several per song, one per mood (`moods::clean_choices()`); player.json
    /// holds one as a string, as 2.6.0 did, and several as a list
    pub song_moods: std::collections::BTreeMap<String, Vec<String>>,
    /// 2.44: the moods the user made, in their order ("own_moods" in player.json)
    pub own_moods: Vec<crate::moods::OwnMood>,
    /// 2.6 (1ar): what shuffle keeps to besides its mode (`playqueue::KEEP_OPTIONS`) and
    /// No repeats within N songs (`playqueue::GAP_CHOICES`, 0 off); "shuffle_keep" and
    /// "shuffle_gap" in player.json, written only when set
    pub shuffle_keep: Vec<String>,
    pub shuffle_gap: usize,
    /// 2.10 (the user's ask of 2026-12-09, "Top of their own page"): the pinned songs,
    /// albums, artists, album artists, genres, years, composers and playlists, as
    /// (kind, key) keyed as colour labels are (`label_key()`), in the order they were
    /// pinned; "pins" in player.json ({kind: [key, ...]}), written only when there is one
    pub pins: Vec<(String, String)>,
    /// issue #13 item 9 (the user's ask of 2026-12-13: "3x3 recently played can be pinned if
    /// user hold presses. Use can add song to 3x3 if they want and can select what song to
    /// remove"): a phone's Home grid. `home_pins` are its pinned albums ("album:<key>") and songs
    /// ("song:<path>") in the order pinned, shown first; `home_removed` the ones taken off it,
    /// with the time (a play after that brings an album back). "home_pins" and "home_removed"
    /// ([[item, time], ...]) in player.json, written only when there is one
    pub home_pins: Vec<String>,
    pub home_removed: Vec<(String, f64)>,
    /// APK 1.2 (issue #96, the user's ask of 2026-12-14: "When you click on search bar, should
    /// display past search results, should be able to remove them if they want"): a phone's
    /// recent searches, newest first, at most `RECENT_MAX` each: the words searched for, and
    /// what was opened from the results ("album:<key>", "artist:<name>", "song:<path>");
    /// "recent_searches" and "recent_found" in player.json, written only when there is one
    pub recent_searches: Vec<String>,
    pub recent_found: Vec<String>,
    /// issue #13 item 9 (the user's ask of 2026-12-13): a phone's full-screen player shows the
    /// song's quality as a short word ("Hi-Res") instead of its details ("24 BIT 48 KHZ …"); a
    /// tap on it switches; "quality_short" in player.json, written only when true
    pub quality_short: bool,
    /// issue #13 item 9 (the user's ask of 2026-12-13, "edit lock"): the equalizer's bands,
    /// pre-amps, presets and Reset cannot be changed until it is unlocked (turning it on or off
    /// still works); "eq_locked" in player.json, written only when true
    pub eq_locked: bool,
    /// 2.10 (the user's ask of 2026-12-09, "a For You playlist for every month"): the month
    /// ("YYYY-MM", `recommend::month_of()`) whose For You playlist was made last, so each
    /// month gets one (and not again after its playlist was deleted); "monthly_mix" in
    /// player.json, written only once one was made
    pub monthly_mix: String,
    /// 2.12 (the user's ask of 2026-12-09, "go back to ... the one you were using earlier"):
    /// the theme used before the one in use, for Settings → Appearance → Themes' Back to
    /// <theme>; "previous_theme" in player.json, written only once the theme was changed
    pub previous_theme: String,
    /// 2.13 (issue #13 item 10): the other computers added on the Network page by their
    /// address (description addresses on the local network); "network_places" in
    /// player.json, written only once one was added
    pub network_places: Vec<String>,
    /// 2.13 (item 10, third batch): the devices paired to control this player (only their
    /// tokens' SHA-256); "remote_paired" in player.json, written only once one was paired
    pub remote_paired: Vec<crate::remote::Paired>,
    /// 2.13 (item 10, third batch): the players this copy is paired with, to control them;
    /// "remote_links" in player.json
    pub remote_links: Vec<crate::remote::Link>,
    /// 2.16: the player whose library this one uses (its description address; "" = its own),
    /// connected again at the next start; "connected_library" in player.json
    pub connected_library: String,
    /// 2.14 (issue #13 item 7): the presets paired with output devices and kinds of device
    /// (`deviceeq`): key "device:<name>" or "kind:<kind>" -> a choice as `clean_song_eq()`
    /// keeps it; "device_eq" in player.json, written only once one was paired
    pub device_eq: std::collections::BTreeMap<String, String>,
    /// (2.14, not saved) while a paired preset is the equalizer (`use_device_eq()`): the
    /// player's own equalizer, which player.json keeps as "eq" meanwhile, so a change by
    /// hand lasts only for the session
    pub eq_own: Option<EqState>,
    /// (2.14, not saved) the key of the pairing in use ("" none)
    pub eq_paired: String,
    /// (2.14, not saved; setting `device_eq_wins`) whether the pairing in use plays the songs
    /// with an equalizer of their own too
    pub device_wins: bool,
    /// 2.19 (issue #13 item 4): the command-line encoders the user added to the converter;
    /// "encoders" in player.json, written only once one was added
    pub encoders: Vec<crate::convert::Encoder>,
    /// 2.19: the converter's last format (an encoder's name; "" = FLAC) and destination folder
    /// ("" = a "Converted" folder beside the songs); "convert_format", "convert_folder"
    pub convert_format: String,
    pub convert_folder: String,
    /// 2.26 (issue #13 item 3): where ripped CDs go ("" = the first library folder) and the
    /// read offsets the user set for drives (key: `cdrip::Drive::key()`); "rip_folder",
    /// "cd_offsets", written only once used
    pub rip_folder: String,
    pub cd_offsets: Vec<(String, i32)>,
    /// 2.28 (the user's ask of 2026-12-10, "label songs as audio books"): path -> true for a
    /// song labelled as an audiobook, false for one taken out of the audiobooks although its
    /// genre or file type makes it one (`rail::is_audiobook()`); only such choices are kept.
    /// "audiobooks" in player.json ({path: true|false}), written only when there is one,
    /// kept for the computer (every profile)
    pub audiobooks: std::collections::BTreeMap<String, bool>,
    /// 2.30 (issue #13 item 31): path -> the address of the song's music video the user gave
    /// (right-click on Watch Music Video), used instead of the YouTube search; "video_urls"
    /// in player.json, written only when there is one, kept for the computer (every profile)
    pub video_urls: std::collections::BTreeMap<String, String>,
    /// 2.57 (the user's ask of 2026-12-26): path -> the video file on this computer that the user
    /// gave the song, shown rather than an address of `video_urls` (which comes back when the file
    /// is taken away); "video_files" in player.json, a list of its own because players before 2.57
    /// and phones read `video_urls` as web addresses; written only when there is one, kept for the
    /// computer (every profile)
    pub video_files: std::collections::BTreeMap<String, String>,
    /// 2.35 (the user's ask of 2026-12-14, "albums, artist order can be arranged like by amount
    /// of songs, year, alphabet"): the order the Albums and Artists pages' cards are sorted in,
    /// page ("albums", "artists", "composers") -> an order of `CARD_ORDERS` with ":desc" for descending
    /// (`clean_card_order()`); "card_order" in player.json, written only once one was chosen
    pub card_order: std::collections::BTreeMap<String, String>,
    /// 2.42 (the user's ask of 2026-12-22, "allow user to hide/remove albums from artist
    /// discography since same artist may have the same name"): artist (its name as
    /// `artist_name_key()` keeps it) -> the keys of the albums hidden from its page
    /// (`Album::key`, which a renamed file keeps).  "hidden_albums" in player.json, written only
    /// when there is one, kept for the computer (every profile)
    pub hidden_albums: HiddenAlbums,
    /// 2.62 (the user's ask of 2026-12-27, "Same name but different artist, how to fix?"): the
    /// artists that share their name with another one, what the app calls each and the albums
    /// that are theirs (`samename.rs`, which `use_names()` gives them to).  "same_names" in
    /// player.json ([{artist, name, albums}]), written only when there is one, kept for the
    /// computer (every profile)
    pub same_names: Vec<SameName>,
    /// 2.65: what the user called genres that only Wikipedia names (`wikigenres::rename()`): no
    /// file has them, so their name is kept here.  "genre_names" in player.json, written only when
    /// there is one, kept for the computer (every profile)
    pub genre_names: crate::wikigenres::Renamed,
    /// 2.61 (the user's ask of 2026-12-27, "you should be able to pick whether jacket image or
    /// wiki image"): page ("artists", which the album artists follow, or "composers") -> the
    /// picture its cards and pages show (`PICTURE_COVER`; the photo from Wikipedia, which is
    /// every page's choice before one is made, is kept as no choice).  "card_pictures" in
    /// player.json, written only once covers were chosen
    pub card_pictures: std::collections::BTreeMap<String, String>,
    /// 2.61: an artist or composer (its name as `artist_name_key()` keeps it) -> the picture
    /// chosen for it alone (`PICTURE_PHOTO`, `PICTURE_COVER`), whatever its page shows.
    /// "own_pictures" in player.json, written only when there is one
    pub own_pictures: std::collections::BTreeMap<String, String>,
    /// 2.48 (the user's asks of 2026-12-23, "options to display artists instead of rows of songs,
    /// albums" and "add songs only no lrc"): what the page of a phone shows (one of
    /// `PHONE_VIEWS`) and whether songs are copied without their lyrics files; "phone_view",
    /// "phone_songs_only" in player.json, written only once changed
    pub phone_view: String,
    pub phone_songs_only: bool,
}

/// 2.48: the views of a phone's page; the first is the one before a choice.
pub const PHONE_VIEWS: [&str; 4] = ["artists", "albums", "songs", "playlists"];

/// 2.61: what an artist's or composer's picture shows: the photo from Wikipedia (an album cover
/// while there is none), or always its album covers.
pub const PICTURE_PHOTO: &str = "photo";
pub const PICTURE_COVER: &str = "cover";
/// 2.61: the pages whose pictures are chosen (`PlayerState::card_pictures`).
pub const PICTURE_PAGES: [&str; 2] = ["artists", "composers"];

/// 2.42: artist -> the keys of the albums hidden from its page (`PlayerState::hidden_albums`).
pub type HiddenAlbums = std::collections::BTreeMap<String, Vec<String>>;

/// 2.42: an artist's name as `hidden_albums` keeps it (in any case, as pages are found).
pub fn artist_name_key(name: &str) -> String {
    casefold(name.trim())
}

/// 2.35: the orders of the card pages that can be sorted, (page, its orders), the first of
/// each its default (the order the page had before 2.35); 2.61: Composers as Artists.
pub const CARD_ORDERS: [(&str, &[&str]); 3] = [
    ("albums", &["title", "artist", "year", "songs", "added", "plays"]),
    ("artists", &["name", "songs", "albums", "plays"]),
    ("composers", &["name", "songs", "albums", "plays"]),
];

/// 2.35: a page's card order as kept in "card_order": an order of the page's `CARD_ORDERS`,
/// with ":desc" when it runs from the highest (Z, newest, most) down; None for anything else.
pub fn clean_card_order(page: &str, order: &str) -> Option<String> {
    let (_, orders) = CARD_ORDERS.iter().find(|(p, _)| *p == page)?;
    let (key, desc) = match order.trim().strip_suffix(":desc") {
        Some(k) => (k, true),
        None => (order.trim(), false),
    };
    orders.contains(&key).then(|| if desc { format!("{key}:desc") } else { key.to_string() })
}

/// A song's own equalizer as kept in "song_eq" (2.6, 1e): "off", "builtin:<name>" of a
/// built-in preset, or "mine:<name>" of a user's preset (any name: a preset deleted later
/// is dropped by `delete_eq_preset()`); "" for anything else, which means the player's
/// equalizer.
pub fn clean_song_eq(choice: &str) -> String {
    if choice == "off" {
        return choice.into();
    }
    if let Some(name) = choice.strip_prefix("builtin:") {
        if crate::eq::PRESETS.iter().any(|(n, _)| *n == name) {
            return choice.into();
        }
    }
    if let Some(name) = choice.strip_prefix("mine:") {
        let clean = clean_name(name);
        if !clean.is_empty() {
            return format!("mine:{clean}");
        }
    }
    String::new()
}

impl Default for PlayerState {
    fn default() -> Self {
        PlayerState {
            liked: vec![],
            volume: 0.8,
            muted: false,
            shuffle: "off".into(),
            repeat: "off".into(),
            eq: EqState::default(),
            last_path: String::new(),
            last_position: 0.0,
            disliked: vec![],
            eq_presets: vec![],
            playlists: vec![],
            lyrics_size: LYRICS_SIZE_DEFAULT,
            columns: vec![],
            column_widths: Default::default(),
            labels: Default::default(),
            dsp: Default::default(),
            layout: Default::default(),
            last_page: String::new(),
            song_eq: Default::default(),
            song_moods: Default::default(),
            own_moods: vec![],
            shuffle_keep: vec![],
            shuffle_gap: 0,
            pins: vec![],
            home_pins: vec![],
            recent_searches: vec![],
            recent_found: vec![],
            quality_short: false,
            eq_locked: false,
            home_removed: vec![],
            monthly_mix: String::new(),
            previous_theme: String::new(),
            network_places: vec![],
            remote_paired: vec![],
            remote_links: vec![],
            connected_library: String::new(),
            device_eq: Default::default(),
            eq_own: None,
            eq_paired: String::new(),
            device_wins: true,
            encoders: vec![],
            convert_format: String::new(),
            convert_folder: String::new(),
            rip_folder: String::new(),
            cd_offsets: vec![],
            audiobooks: Default::default(),
            video_urls: Default::default(),
            video_files: Default::default(),
            card_pictures: Default::default(),
            own_pictures: Default::default(),
            card_order: Default::default(),
            hidden_albums: Default::default(),
            same_names: vec![],
            genre_names: Default::default(),
            phone_view: PHONE_VIEWS[0].into(),
            phone_songs_only: false,
        }
    }
}

impl PlayerState {
    pub fn is_liked(&self, path: &str) -> bool {
        self.liked.iter().any(|p| p == path)
    }

    pub fn is_disliked(&self, path: &str) -> bool {
        self.disliked.iter().any(|p| p == path)
    }

    pub fn set_liked(&mut self, path: &str, liked: bool) {
        self.liked.retain(|p| p != path);
        if liked {
            self.liked.push(path.to_string());
            self.disliked.retain(|p| p != path);
        }
        self.liked.sort();
        self.liked.dedup();
    }

    /// 2.28: whether the song is an audiobook: the user's choice (Add to Audiobooks, Remove
    /// from Audiobooks), else `natural` (its genre or file type, `rail::is_audiobook()`).
    pub fn is_audiobook(&self, path: &str, natural: bool) -> bool {
        self.audiobooks.get(path).copied().unwrap_or(natural)
    }

    /// 2.28: make the song an audiobook or not; only a choice that differs from `natural` is
    /// kept.  True when anything changed.
    pub fn set_audiobook(&mut self, path: &str, on: bool, natural: bool) -> bool {
        if path.is_empty() {
            return false;
        }
        let before = self.audiobooks.get(path).copied();
        let after = (on != natural).then_some(on);
        if before == after {
            return false;
        }
        match after {
            Some(v) => self.audiobooks.insert(path.to_string(), v),
            None => self.audiobooks.remove(path),
        };
        true
    }

    pub fn set_disliked(&mut self, path: &str, disliked: bool) {
        self.disliked.retain(|p| p != path);
        if disliked {
            self.disliked.push(path.to_string());
            self.liked.retain(|p| p != path);
        }
        self.disliked.sort();
        self.disliked.dedup();
    }

    /// A song was deleted (2.6, Delete Song…; Python `PlayerState.forget_song`): its like or
    /// dislike, its colour label and "the last song" go.  Its place in the playlists stays
    /// (they show it as missing, like a song whose file is gone).  True when anything was
    /// kept for it.
    pub fn forget_song(&mut self, path: &str) -> bool {
        if path.is_empty() {
            return false;
        }
        let mut changed = false;
        if self.is_liked(path) {
            self.liked.retain(|p| p != path);
            changed = true;
        }
        if self.is_disliked(path) {
            self.disliked.retain(|p| p != path);
            changed = true;
        }
        if self.labels.remove(&("song".to_string(), path.to_string())).is_some() {
            changed = true;
        }
        if self.set_pinned("song", path, false) {
            changed = true;
        }
        if self.song_eq.remove(path).is_some() {
            changed = true;
        }
        if self.song_moods.remove(path).is_some() {
            changed = true;
        }
        if self.audiobooks.remove(path).is_some() {
            changed = true; // 2.28
        }
        if self.video_urls.remove(path).is_some() {
            changed = true; // 2.30
        }
        if self.video_files.remove(path).is_some() {
            changed = true; // 2.57
        }
        if self.last_path == path {
            self.last_path.clear();
            self.last_position = 0.0;
            changed = true;
        }
        changed
    }

    /// A song's file was renamed (2.5, Tag Tools; Python `rename_path`): its like or
    /// dislike, its place in every playlist, its colour label and the song that was
    /// playing last follow it to the new path.  True when anything was kept under the
    /// old one.
    pub fn rename_path(&mut self, old: &str, new: &str) -> bool {
        if old.is_empty() || new.is_empty() || old == new {
            return false;
        }
        let mut changed = false;
        if self.is_liked(old) {
            self.liked.retain(|p| p != old && p != new);
            self.liked.push(new.to_string());
            self.liked.sort();
            self.disliked.retain(|p| p != new);
            changed = true;
        }
        if self.is_disliked(old) {
            self.disliked.retain(|p| p != old && p != new);
            if !self.is_liked(new) {
                self.disliked.push(new.to_string());
            }
            self.disliked.sort();
            changed = true;
        }
        for p in &mut self.playlists {
            if p.songs.iter().any(|s| s == old) {
                let mut songs: Vec<String> = vec![];
                for s in &p.songs {
                    let s = if s == old { new } else { s.as_str() };
                    if !songs.iter().any(|x| x == s) {
                        songs.push(s.to_string());
                    }
                }
                p.songs = songs;
                changed = true;
            }
        }
        if let Some(color) = self.labels.remove(&("song".to_string(), old.to_string())) {
            self.labels.insert(("song".to_string(), new.to_string()), color);
            changed = true;
        }
        // 2.28: the choice of audiobook or not follows the song
        if let Some(v) = self.audiobooks.remove(old) {
            self.audiobooks.insert(new.to_string(), v);
            changed = true;
        }
        // 2.30: so does its music video's address
        if let Some(v) = self.video_urls.remove(old) {
            self.video_urls.insert(new.to_string(), v);
            changed = true;
        }
        // 2.57: and its video file
        if let Some(v) = self.video_files.remove(old) {
            self.video_files.insert(new.to_string(), v);
            changed = true;
        }
        // issue #13 item 9: and on a phone's Home grid, at its place
        let (was, now) = (format!("song:{old}"), format!("song:{new}"));
        // (APK 1.2: and among a phone's recent searches)
        if self.recent_found.contains(&was) {
            self.recent_found.retain(|i| *i != now);
            for i in self.recent_found.iter_mut().filter(|i| **i == was) {
                *i = now.clone();
            }
            changed = true;
        }
        if self.home_pins.contains(&was) {
            self.home_pins.retain(|i| *i != now);
            for i in self.home_pins.iter_mut().filter(|i| **i == was) {
                *i = now.clone();
            }
            changed = true;
        }
        // 2.10: a pinned song stays pinned, at its place among the pins
        if self.pins.iter().any(|(k, p)| k == "song" && p == old) {
            self.pins.retain(|(k, p)| !(k == "song" && p == new));
            for pin in self.pins.iter_mut().filter(|(k, p)| k == "song" && p == old) {
                pin.1 = new.to_string();
            }
            changed = true;
        }
        if let Some(eq) = self.song_eq.remove(old) {
            self.song_eq.insert(new.to_string(), eq);
            changed = true;
        }
        if let Some(m) = self.song_moods.remove(old) {
            self.song_moods.insert(new.to_string(), m);
            changed = true;
        }
        if self.last_path == old {
            self.last_path = new.to_string();
            changed = true;
        }
        changed
    }

    // ---------------------------------------------------- colour labels ---
    /// The colour label ("#rrggbb") of a song, album, artist... or None.
    pub fn label_of(&self, kind: &str, key: &str) -> Option<&str> {
        let k = label_key(kind, key);
        if k.is_empty() {
            return None;
        }
        self.labels.get(&(kind.to_string(), k)).map(String::as_str)
    }

    /// Give a song, album, artist... a colour label, or take it away (None, or a value
    /// that is not a colour); returns the label it has now.
    pub fn set_label(&mut self, kind: &str, key: &str, color: Option<&str>) -> Option<String> {
        let k = label_key(kind, key);
        if k.is_empty() {
            return None;
        }
        let c = clean_label_color(color.unwrap_or(""));
        if c.is_empty() {
            self.labels.remove(&(kind.to_string(), k));
            None
        } else {
            self.labels.insert((kind.to_string(), k), c.clone());
            Some(c)
        }
    }

    // ---------------------------------------------------- a phone's Home ---
    /// Whether an album ("album:<key>") or song ("song:<path>") is pinned to a phone's Home.
    pub fn is_home_pinned(&self, item: &str) -> bool {
        self.home_pins.iter().any(|i| i == item)
    }

    /// Pin it to Home (after the pins it has, and no longer taken off it) or unpin it; true when
    /// that changed anything.
    pub fn set_home_pinned(&mut self, item: &str, on: bool) -> bool {
        if !home_item_ok(item) || self.is_home_pinned(item) == on {
            return false;
        }
        if on {
            self.home_pins.push(item.to_string());
            self.home_removed.retain(|(i, _)| i != item);
        } else {
            self.home_pins.retain(|i| i != item);
        }
        true
    }

    /// Take it off Home at `now` (unpinned too); a play after `now` brings an album back.
    pub fn remove_from_home(&mut self, item: &str, now: f64) {
        if !home_item_ok(item) {
            return;
        }
        self.home_pins.retain(|i| i != item);
        self.home_removed.retain(|(i, _)| i != item);
        self.home_removed.push((item.to_string(), now));
        // (the oldest go once there are many: they were played again long since or never are)
        if self.home_removed.len() > 200 {
            self.home_removed.remove(0);
        }
    }

    pub(crate) fn home_pins_json(&self) -> Value {
        Value::Array(self.home_pins.iter().cloned().map(Value::Str).collect())
    }

    pub(crate) fn home_removed_json(&self) -> Value {
        Value::Array(self.home_removed.iter().map(|(i, t)| Value::Array(vec![Value::Str(i.clone()), Value::Float(*t)])).collect())
    }

    /// The pins of Home and what was taken off it, from "home_pins" and "home_removed" of `data`.
    pub(crate) fn home_from(&mut self, data: &Value) {
        if let Some(Value::Array(given)) = data.get("home_pins") {
            for item in given.iter().filter_map(Value::as_str) {
                self.set_home_pinned(item, true);
            }
        }
        if let Some(Value::Array(given)) = data.get("home_removed") {
            for pair in given {
                if let Value::Array(pair) = pair {
                    if let [Value::Str(item), t] = pair.as_slice() {
                        if home_item_ok(item) {
                            self.home_removed.push((item.clone(), t.as_f64().unwrap_or(0.0)));
                        }
                    }
                }
            }
        }
    }

    // ------------------------------------------- a phone's recent searches ---
    /// Words searched for: first among the recent searches (once).
    pub fn note_search(&mut self, words: &str) -> bool {
        let w = words.trim();
        if w.is_empty() || self.recent_searches.first().is_some_and(|f| f == w) {
            return false;
        }
        self.recent_searches.retain(|s| s != w);
        self.recent_searches.insert(0, w.to_string());
        self.recent_searches.truncate(RECENT_MAX);
        true
    }

    /// An album, artist or song opened from the search results: first among them (once).
    pub fn note_found(&mut self, item: &str) -> bool {
        if !found_item_ok(item) || self.recent_found.first().is_some_and(|f| f == item) {
            return false;
        }
        self.recent_found.retain(|s| s != item);
        self.recent_found.insert(0, item.to_string());
        self.recent_found.truncate(RECENT_MAX);
        true
    }

    /// Take words searched for, or something opened, off the recent searches.
    pub fn forget_recent(&mut self, entry: &str) {
        self.recent_searches.retain(|s| s != entry);
        self.recent_found.retain(|s| s != entry);
    }

    /// When it was taken off Home, if it was.
    pub fn home_removed_at(&self, item: &str) -> Option<f64> {
        self.home_removed.iter().find(|(i, _)| i == item).map(|(_, t)| *t)
    }

    // ------------------------------------- albums hidden from an artist's page (2.42) ---
    /// Whether the album of this key is hidden from the artist's (album artist's) page.
    pub fn is_album_hidden(&self, artist: &str, album: &str) -> bool {
        !self.hidden_albums.is_empty() && self.hidden_albums.get(&artist_name_key(artist)).is_some_and(|v| v.iter().any(|k| k == album))
    }

    /// Hide an album from an artist's page, or show it there again; true when that changed
    /// anything.
    pub fn set_album_hidden(&mut self, artist: &str, album: &str, on: bool) -> bool {
        let artist = artist_name_key(artist);
        if artist.is_empty() || album.is_empty() || self.is_album_hidden(&artist, album) == on {
            return false;
        }
        if on {
            let v = self.hidden_albums.entry(artist).or_default();
            v.push(album.to_string());
            v.sort();
        } else if let Some(v) = self.hidden_albums.get_mut(&artist) {
            v.retain(|k| k != album);
            if v.is_empty() {
                self.hidden_albums.remove(&artist);
            }
        }
        true
    }

    /// An album is now another one (its name or album artist was changed): it stays hidden
    /// where it was.  True when it was hidden anywhere.
    pub fn hidden_album_renamed(&mut self, old: &str, new: &str) -> bool {
        if old.is_empty() || new.is_empty() || old == new {
            return false;
        }
        let mut changed = false;
        for v in self.hidden_albums.values_mut().filter(|v| v.iter().any(|k| k == old)) {
            v.retain(|k| k != old && k != new);
            v.push(new.to_string());
            v.sort();
            changed = true;
        }
        changed
    }

    /// Nothing is hidden from this artist's page any more; true when something was.
    pub fn show_albums_of(&mut self, artist: &str) -> bool {
        self.hidden_albums.remove(&artist_name_key(artist)).is_some()
    }

    // -------------------------------------- artists with the same name (2.62) ---
    /// The artist the app calls `name` because another one has that name in the tags.
    pub fn same_name(&self, name: &str) -> Option<&SameName> {
        self.same_names.iter().find(|s| name_key(&s.name) == name_key(name))
    }

    /// What the app calls the other artists named `artist` in the tags.
    pub fn same_names_of(&self, artist: &str) -> Vec<String> {
        self.same_names.iter().filter(|s| name_key(&s.artist) == name_key(artist)).map(|s| s.name.clone()).collect()
    }

    /// "Eve (2)", the first number that `taken` does not know.
    pub fn free_same_name(&self, artist: &str, taken: impl Fn(&str) -> bool) -> String {
        (2..).map(|n| format!("{artist} ({n})")).find(|name| self.same_name(name).is_none() && !taken(name)).unwrap_or_default()
    }

    /// The `artist` in the tags of this album (its key) is the one the app calls `name`; with
    /// `artist` itself as the name, the first one again.  True when that changed anything.
    pub fn set_same_name(&mut self, artist: &str, name: &str, album: &str) -> bool {
        let (artist, name) = (crate::pyunicode::strip(artist), crate::pyunicode::strip(name));
        let (who, called) = (name_key(artist), name_key(name));
        if who.is_empty() || called.is_empty() || album.is_empty() {
            return false;
        }
        let first = who == called;
        let of = |s: &SameName| name_key(&s.artist) == who && s.albums.iter().any(|k| k == album);
        let taken = |s: &SameName| name_key(&s.name) == called && name_key(&s.artist) != who;
        let now = self.same_names.iter().find(|s| of(s)).map(|s| name_key(&s.name));
        if now.as_ref().map_or(first, |n| *n == called) || self.same_names.iter().any(taken) {
            return false;
        }
        for s in self.same_names.iter_mut().filter(|s| name_key(&s.artist) == who) {
            s.albums.retain(|k| k != album);
        }
        if !first {
            match self.same_names.iter_mut().find(|s| name_key(&s.name) == called) {
                Some(s) => {
                    s.albums.push(album.to_string());
                    s.albums.sort();
                }
                None => self.same_names.push(SameName { artist: artist.into(), name: name.into(), albums: vec![album.to_string()] }),
            }
        }
        self.same_names.retain(|s| !s.albums.is_empty());
        true
    }

    /// The app calls the artist `old` `new` from now on, with the albums hidden from their page,
    /// their pins and their colours; false when no artist is called that, or `new` is taken.
    pub fn rename_same_name(&mut self, old: &str, new: &str) -> bool {
        let new = crate::pyunicode::strip(new);
        let (from, to) = (name_key(old), name_key(new));
        let taken = self.same_names.iter().any(|s| name_key(&s.name) == to && to != from || name_key(&s.artist) == to);
        let Some(s) = self.same_names.iter_mut().find(|s| name_key(&s.name) == from).filter(|_| !to.is_empty() && !taken) else {
            return false;
        };
        s.name = new.to_string();
        if from == to {
            return true;
        }
        if let Some(albums) = self.hidden_albums.remove(&artist_name_key(old)) {
            self.hidden_albums.insert(artist_name_key(new), albums);
        }
        if let Some(picture) = self.own_pictures.remove(&artist_name_key(old)) {
            self.own_pictures.insert(artist_name_key(new), picture);
        }
        for kind in ["artist", "album_artist", "composer"] {
            let (a, b) = (label_key(kind, old), label_key(kind, new));
            for pin in self.pins.iter_mut().filter(|p| p.0 == kind && p.1 == a) {
                pin.1.clone_from(&b);
            }
            if let Some(color) = self.labels.remove(&(kind.to_string(), a)) {
                self.labels.insert((kind.to_string(), b), color);
            }
        }
        true
    }

    /// No artist is called `name` by the app any more (their songs' tags name them now); true
    /// when one was.
    pub fn forget_same_name(&mut self, name: &str) -> bool {
        let n = self.same_names.len();
        self.same_names.retain(|s| name_key(&s.name) != name_key(name));
        self.same_names.len() < n
    }

    /// An album is now another one (its name or album artist was changed): it stays with the
    /// artist it was with.  True when it was with one of `same_names`.
    pub fn same_name_album_renamed(&mut self, old: &str, new: &str) -> bool {
        if old.is_empty() || new.is_empty() || old == new {
            return false;
        }
        let mut changed = false;
        for s in self.same_names.iter_mut().filter(|s| s.albums.iter().any(|k| k == old)) {
            s.albums.retain(|k| k != old && k != new);
            s.albums.push(new.to_string());
            s.albums.sort();
            changed = true;
        }
        changed
    }

    // ------------------------------------------ pictures of artists and composers (2.61) ---
    /// The picture the artist's or composer's page `page` (one of `PICTURE_PAGES`) shows.
    pub fn page_picture(&self, page: &str) -> &'static str {
        match self.card_pictures.get(page).map(String::as_str) {
            Some(PICTURE_COVER) => PICTURE_COVER,
            _ => PICTURE_PHOTO,
        }
    }

    /// Choose what a page's pictures show; true when that changed anything.
    pub fn set_page_picture(&mut self, page: &str, picture: &str) -> bool {
        if !PICTURE_PAGES.contains(&page) || ![PICTURE_PHOTO, PICTURE_COVER].contains(&picture) || self.page_picture(page) == picture {
            return false;
        }
        if picture == PICTURE_PHOTO {
            self.card_pictures.remove(page);
        } else {
            self.card_pictures.insert(page.to_string(), picture.to_string());
        }
        true
    }

    /// The picture chosen for this artist or composer alone; None when it follows its page.
    pub fn own_picture(&self, name: &str) -> Option<&'static str> {
        if self.own_pictures.is_empty() {
            return None;
        }
        match self.own_pictures.get(&artist_name_key(name)).map(String::as_str) {
            Some(PICTURE_COVER) => Some(PICTURE_COVER),
            Some(PICTURE_PHOTO) => Some(PICTURE_PHOTO),
            _ => None,
        }
    }

    /// Choose the picture of one artist or composer (None: as its page shows); true when that
    /// changed anything.
    pub fn set_own_picture(&mut self, name: &str, picture: Option<&str>) -> bool {
        let key = artist_name_key(name);
        match picture {
            Some(p) if key.is_empty() || ![PICTURE_PHOTO, PICTURE_COVER].contains(&p) => false,
            Some(p) => self.own_pictures.insert(key, p.to_string()).as_deref() != Some(p),
            None => self.own_pictures.remove(&key).is_some(),
        }
    }

    // ------------------------------------------------------------- pins ---
    /// Where a song (path), album (key), artist, album artist, genre, year, composer (name)
    /// or playlist (id) is among the pins of its kind (0 = pinned first), or None.
    pub fn pin_rank(&self, kind: &str, key: &str) -> Option<usize> {
        let k = pin_key(kind, key);
        if k.is_empty() {
            return None;
        }
        self.pins.iter().filter(|(pk, _)| pk == kind).position(|(_, pkey)| *pkey == k)
    }

    pub fn is_pinned(&self, kind: &str, key: &str) -> bool {
        self.pin_rank(kind, key).is_some()
    }

    /// Pin it (after the pins it has already) or unpin it; true when that changed anything.
    pub fn set_pinned(&mut self, kind: &str, key: &str, on: bool) -> bool {
        let k = pin_key(kind, key);
        if k.is_empty() || self.is_pinned(kind, key) == on {
            return false;
        }
        if on {
            self.pins.push((kind.to_string(), k));
        } else {
            self.pins.retain(|(pk, pkey)| !(pk == kind && *pkey == k));
        }
        true
    }

    /// `items` with the pinned ones of `kind` first, in the order they were pinned, and the
    /// others after them in the order they had (`key_of` gives an item's key).
    pub fn pinned_first<T: Clone>(&self, kind: &str, items: &[T], key_of: impl Fn(&T) -> String) -> Vec<T> {
        if !self.pins.iter().any(|(k, _)| k == kind) {
            return items.to_vec();
        }
        let rank: std::collections::HashMap<&str, usize> =
            self.pins.iter().filter(|(k, _)| k == kind).enumerate().map(|(r, (_, key))| (key.as_str(), r)).collect();
        let mut ranked: Vec<(usize, usize, &T)> = items
            .iter()
            .enumerate()
            .map(|(i, t)| (rank.get(pin_key(kind, &key_of(t)).as_str()).copied().unwrap_or(usize::MAX), i, t))
            .collect();
        ranked.sort_by_key(|(r, i, _)| (*r, *i));
        ranked.into_iter().map(|(_, _, t)| t.clone()).collect()
    }

    // ------------------------------------------------------ lyrics size ---
    /// A+ (+1) or A− (-1): LYRICS_SIZE_STEP pixels larger or smaller per step, within the
    /// limits; returns the new size.
    pub fn step_lyrics_size(&mut self, steps: i64) -> i64 {
        let now = self.lyrics_size.clamp(LYRICS_SIZE_MIN, LYRICS_SIZE_MAX);
        self.lyrics_size = now.saturating_add(steps.saturating_mul(LYRICS_SIZE_STEP)).clamp(LYRICS_SIZE_MIN, LYRICS_SIZE_MAX);
        self.lyrics_size
    }

    // ------------------------------------------------------- EQ presets ---
    pub fn eq_preset(&self, name: &str) -> Option<&EqPreset> {
        self.eq_presets.iter().find(|p| p.name == name)
    }

    pub fn check_preset_name(&self, name: &str, renaming: &str) -> Result<String, InvalidName> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err(InvalidName("Give the preset a name.".into()));
        }
        let key = casefold(&name);
        if crate::eq::PRESETS.iter().any(|(n, _)| casefold(n) == key) || key == casefold(crate::eq::CUSTOM) {
            return Err(InvalidName(format!("“{name}” is the name of a built-in preset; choose another one.")));
        }
        if self.eq_presets.iter().any(|p| casefold(&p.name) == key && p.name != renaming) {
            return Err(InvalidName(format!("You already have a preset called “{name}”.")));
        }
        Ok(name)
    }

    /// Keep `state` under `name`; with `replace`, a preset of that name is updated.
    pub fn save_eq_preset(&mut self, name: &str, state: &EqState, replace: bool) -> Result<String, InvalidName> {
        let clean = clean_name(name);
        if replace {
            if let Some(p) = self.eq_presets.iter_mut().find(|p| p.name == clean) {
                p.eq = state.clone();
                return Ok(clean);
            }
        }
        let clean = self.check_preset_name(name, "")?;
        self.eq_presets.push(EqPreset { name: clean.clone(), eq: state.clone() });
        Ok(clean)
    }

    pub fn rename_eq_preset(&mut self, old: &str, new: &str) -> Result<String, InvalidName> {
        if self.eq_preset(old).is_none() {
            return Err(InvalidName(format!("There is no preset called “{old}”.")));
        }
        let name = self.check_preset_name(new, old)?;
        if let Some(p) = self.eq_presets.iter_mut().find(|p| p.name == old) {
            p.name = name.clone();
        }
        // 2.6 (1e): songs with this preset of their own keep it under its new name
        let (from, to) = (format!("mine:{old}"), format!("mine:{name}"));
        // 2.14 (item 7): so do the devices paired with it
        for v in self.song_eq.values_mut().chain(self.device_eq.values_mut()) {
            if *v == from {
                *v = to.clone();
            }
        }
        Ok(name)
    }

    pub fn delete_eq_preset(&mut self, name: &str) {
        self.eq_presets.retain(|p| p.name != name);
        // 2.6 (1e): songs that had it go back to the player's equalizer
        let gone = format!("mine:{name}");
        self.song_eq.retain(|_, v| *v != gone);
        // 2.14 (item 7): devices paired with it are no longer paired
        self.device_eq.retain(|_, v| *v != gone);
    }

    // ---------------------------------- 2.6 (1am): the user's moods for songs ---
    /// The user's choices for a song (2.6.1, 1bd: several): "Happy" (put into that mood),
    /// "not:Happy" (taken out of it), "keep:Sad" or "keep:not:Sad" (2.43: left as it was when
    /// the user edited the song); none: the analysis decides.
    pub fn song_moods_of(&self, path: &str) -> &[String] {
        self.song_moods.get(path).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Put these songs into a mood as well ("Happy"), take them out of one ("not:Happy"),
    /// or leave them to the analysis again ("" or anything `moods::clean_choice()`
    /// refuses: every choice for them forgotten); a choice replaces the songs' earlier one
    /// about the same mood and keeps those about the others (2.6.1, 1bd).  True when
    /// anything changed.
    pub fn set_song_mood(&mut self, paths: &[String], choice: &str) -> bool {
        let clean = crate::moods::clean_choice(choice, &self.own_moods);
        let mut changed = false;
        for p in paths.iter().filter(|p| !p.is_empty()) {
            if clean.is_empty() {
                changed |= self.song_moods.remove(p).is_some();
                continue;
            }
            let had = self.song_moods_of(p).to_vec();
            let now = crate::moods::clean_choices(had.iter().map(String::as_str).chain([clean.as_str()]), &self.own_moods);
            if now != had {
                self.song_moods.insert(p.clone(), now);
                changed = true;
            }
        }
        changed
    }

    /// Keep every mood these songs' choices do not name as `shown` has it (2.43,
    /// `moods::keep_shown()`).  True when anything changed.
    pub fn keep_song_moods(&mut self, paths: &[String], shown: &std::collections::HashMap<String, crate::moods::Mood>) -> bool {
        let mut changed = false;
        for p in paths.iter().filter(|p| !p.is_empty()) {
            let now = crate::moods::keep_shown(self.song_moods_of(p), shown.get(p));
            if now.len() != self.song_moods_of(p).len() {
                self.song_moods.insert(p.clone(), now);
                changed = true;
            }
        }
        changed
    }

    // ---------------------------------------- 2.44: moods of the user's own ---
    /// Add a mood of the user's own, or change the one called `old`: its name (the songs
    /// follow it) and whether the app adds songs to it.  The name as it is kept, or why it
    /// is refused (English).
    pub fn save_own_mood(&mut self, old: Option<&str>, name: &str, auto: bool) -> Result<String, String> {
        let others: Vec<_> = self.own_moods.iter().filter(|o| Some(o.name.as_str()) != old).cloned().collect();
        let name = crate::moods::own_mood_name(name, &others)?;
        let mood = crate::moods::OwnMood { name: name.clone(), auto };
        match old.and_then(|old| self.own_moods.iter_mut().find(|o| o.name == old)) {
            Some(o) => {
                let from = std::mem::replace(o, mood).name;
                if from != name {
                    for list in self.song_moods.values_mut() {
                        for c in list.iter_mut() {
                            *c = crate::moods::renamed_choice(c, &from, &name);
                        }
                    }
                }
            }
            None => self.own_moods.push(mood),
        }
        Ok(name)
    }

    /// Delete a mood of the user's own: its songs leave it, and a song the user edited only
    /// for it follows the analysis again.
    pub fn delete_own_mood(&mut self, name: &str) {
        self.own_moods.retain(|o| o.name != name);
        let own = &self.own_moods;
        self.song_moods.retain(|_, list| {
            *list = crate::moods::clean_choices(list.iter().map(String::as_str), own);
            crate::moods::has_choice(list)
        });
    }

    // ------------------------------------------- 2.6 (1e): a song's own EQ ---
    /// The song's own equalizer ("off", "builtin:<name>", "mine:<name>"), or "" for the
    /// player's equalizer.
    pub fn song_eq_of(&self, path: &str) -> &str {
        self.song_eq.get(path).map(String::as_str).unwrap_or("")
    }

    /// Whether the output device's paired preset is in use and plays the songs with an
    /// equalizer of their own too (2.14, "Device EQ should win", setting `device_eq_wins`).
    pub fn songs_own_silenced(&self) -> bool {
        !self.eq_paired.is_empty() && self.device_wins
    }

    /// The song's own equalizer as it is heard now: "" while the output device's paired
    /// preset plays it (`songs_own_silenced()`), else `song_eq_of()`.
    pub fn song_eq_heard(&self, path: &str) -> &str {
        if self.songs_own_silenced() {
            ""
        } else {
            self.song_eq_of(path)
        }
    }

    /// Give these songs an equalizer of their own (`clean_song_eq()`), or the player's again
    /// ("" or anything else); true when anything changed.
    pub fn set_song_eq(&mut self, paths: &[String], choice: &str) -> bool {
        let clean = clean_song_eq(choice);
        let mut changed = false;
        for p in paths.iter().filter(|p| !p.is_empty()) {
            if clean.is_empty() {
                changed |= self.song_eq.remove(p).is_some();
            } else if self.song_eq.get(p) != Some(&clean) {
                self.song_eq.insert(p.clone(), clean.clone());
                changed = true;
            }
        }
        changed
    }

    /// What a song's own choice plays with: None for the player's equalizer (no choice,
    /// or a preset that no longer exists), Some(None) for Off, Some(Some(state)) for a
    /// preset, switched on (a built-in preset as the graphic equalizer alone).
    pub fn song_eq_state(&self, path: &str) -> Option<Option<EqState>> {
        Self::state_of_choice(self.song_eq.get(path)?, &self.eq_presets)
    }

    // -------------------------- 2.14 (item 7): the equalizer by output device ---
    /// The pairing that applies to the output device `device`: its own, else its kind's
    /// (`deviceeq::kind_of()`), as (key, choice).
    pub fn device_pairing(&self, device: &str) -> Option<(String, String)> {
        let own = crate::deviceeq::device_key(device.trim());
        let kind = crate::deviceeq::kind_of(device).map(crate::deviceeq::kind_key);
        [Some(own), kind].into_iter().flatten().find_map(|k| self.device_eq.get(&k).map(|c| (k, c.clone())))
    }

    /// What the pairing for `device` plays with, as `song_eq_state()` gives it: (key, None for
    /// Off or Some(state)); None when no pairing applies (or its preset no longer exists).
    pub fn device_eq_state(&self, device: &str) -> Option<(String, Option<EqState>)> {
        let (key, choice) = self.device_pairing(device)?;
        Self::state_of_choice(&choice, &self.eq_presets).map(|st| (key, st))
    }

    /// Pair a device or a kind of device (`deviceeq::clean_key()`) with a choice as
    /// `clean_song_eq()` keeps it, or unpair it ("" or anything else); true when anything
    /// changed.  The equalizer follows at the next `use_device_eq()`.
    pub fn set_device_eq(&mut self, key: &str, choice: &str) -> bool {
        let key = crate::deviceeq::clean_key(key);
        if key.is_empty() {
            return false;
        }
        let clean = clean_song_eq(choice);
        if clean.is_empty() {
            return self.device_eq.remove(&key).is_some();
        }
        if self.device_eq.get(&key) == Some(&clean)
            || (!self.device_eq.contains_key(&key) && self.device_eq.len() >= crate::deviceeq::MAX_PAIRINGS)
        {
            return false;
        }
        self.device_eq.insert(key, clean);
        true
    }

    /// The output device is `device` now (the app started, the device changed, or its
    /// pairing changed): the equalizer becomes the paired preset (Off: the player's own,
    /// switched off), the player's own being kept aside (`eq_own`); with no pairing, the
    /// player's own comes back.  True when the equalizer changed.
    pub fn use_device_eq(&mut self, device: &str) -> bool {
        let before = self.eq.clone();
        match self.device_eq_state(device) {
            Some((key, st)) => {
                let own = self.eq_own.take().unwrap_or_else(|| self.eq.clone());
                self.eq = st.unwrap_or_else(|| EqState { enabled: false, ..own.clone() });
                self.eq_own = Some(own);
                self.eq_paired = key;
            }
            None => {
                if let Some(own) = self.eq_own.take() {
                    self.eq = own;
                }
                self.eq_paired.clear();
            }
        }
        self.eq != before
    }

    fn state_of_choice(choice: &str, mine: &[EqPreset]) -> Option<Option<EqState>> {
        if choice == "off" {
            return Some(None);
        }
        if let Some(name) = choice.strip_prefix("builtin:") {
            let mut st = EqState { enabled: true, ..EqState::default() };
            st.apply_preset(name);
            return (st.preset == name).then_some(Some(st));
        }
        let name = choice.strip_prefix("mine:")?;
        let p = mine.iter().find(|p| p.name == name)?;
        Some(Some(EqState { enabled: true, ..p.eq.clone() }))
    }

    /// Every song's own equalizer as the audio engine takes it (path -> None for Off, or
    /// the preset's state); songs whose preset no longer exists are left out.
    pub fn song_eq_states(&self) -> std::collections::HashMap<String, Option<EqState>> {
        // 2.14 (item 7, the user's rule of 2026-12-09, "Device EQ should win"): while the
        // output device's paired preset is in use, every song plays with it (unless the
        // setting `device_eq_wins` lets the songs' own win)
        if self.songs_own_silenced() {
            return Default::default();
        }
        self.song_eq
            .iter()
            .filter_map(|(p, c)| Self::state_of_choice(c, &self.eq_presets).map(|s| (p.clone(), s)))
            .collect()
    }

    /// The name of the user preset the current EQ is, or "".  Whether the
    /// equalizer is on is not part of a preset (choosing one keeps the equalizer
    /// on), so it is not compared (Python `matching_eq_preset`).
    pub fn matching_eq_preset(&self) -> String {
        self.eq_presets
            .iter()
            .find(|p| EqState { enabled: self.eq.enabled, ..p.eq.clone() } == self.eq)
            .map(|p| p.name.clone())
            .unwrap_or_default()
    }

    // -------------------------------------------------------- playlists ---
    pub fn playlist(&self, id: &str) -> Option<&Playlist> {
        self.playlists.iter().find(|p| p.id == id)
    }

    pub fn unique_playlist_name(&self, name: &str, skip: &str) -> String {
        let mut base = clean_name(name);
        if base.is_empty() {
            base = "New Playlist".into();
        }
        let taken: Vec<String> = self.playlists.iter().filter(|p| p.id != skip).map(|p| casefold(&p.name)).collect();
        if !taken.contains(&casefold(&base)) {
            return base;
        }
        let mut n = 2;
        while taken.contains(&casefold(&format!("{base} {n}"))) {
            n += 1;
        }
        format!("{base} {n}")
    }

    /// A new playlist (a taken name gets " 2", " 3"...); returns its id.
    pub fn create_playlist(&mut self, name: &str, songs: &[String], now: f64) -> String {
        let mut id = format!("{:x}", (now * 1000.0) as i64);
        while self.playlist(&id).is_some() {
            id = format!("{:x}", i64::from_str_radix(&id, 16).unwrap_or(0) + 1);
        }
        let name = self.unique_playlist_name(name, "");
        self.playlists.push(Playlist { id: id.clone(), name, created: now, songs: vec![] });
        self.add_to_playlist(&id, songs);
        id
    }

    pub fn rename_playlist(&mut self, id: &str, name: &str) -> Result<String, InvalidName> {
        if self.playlist(id).is_none() {
            return Err(InvalidName("That playlist no longer exists.".into()));
        }
        if clean_name(name).is_empty() {
            return Err(InvalidName("Give the playlist a name.".into()));
        }
        let name = self.unique_playlist_name(name, id);
        if let Some(p) = self.playlists.iter_mut().find(|p| p.id == id) {
            p.name = name.clone();
        }
        Ok(name)
    }

    pub fn delete_playlist(&mut self, id: &str) {
        self.playlists.retain(|p| p.id != id);
        self.set_pinned("playlist", id, false); // 2.10: its pin goes with it
    }

    /// Add songs that are not in the playlist yet, at its end; returns how many.
    pub fn add_to_playlist(&mut self, id: &str, paths: &[String]) -> usize {
        let Some(p) = self.playlists.iter_mut().find(|p| p.id == id) else { return 0 };
        let mut added = 0;
        for path in paths {
            if !path.is_empty() && !p.songs.contains(path) {
                p.songs.push(path.clone());
                added += 1;
            }
        }
        added
    }

    pub fn remove_from_playlist(&mut self, id: &str, paths: &[String]) {
        if let Some(p) = self.playlists.iter_mut().find(|p| p.id == id) {
            p.songs.retain(|s| !paths.contains(s));
        }
    }

    /// Move a song up (-1) or down (+1).
    pub fn move_in_playlist(&mut self, id: &str, path: &str, delta: i64) {
        let Some(p) = self.playlists.iter_mut().find(|p| p.id == id) else { return };
        let Some(i) = p.songs.iter().position(|s| s == path) else { return };
        let j = (i as i64 + delta).clamp(0, p.songs.len() as i64 - 1) as usize;
        let s = p.songs.remove(i);
        p.songs.insert(j, s);
    }

    // ------------------------------------------------------------ columns ---
    /// The columns a kind of song list shows ("songs", "folders", "album").
    pub fn columns_of(&self, kind: &str) -> Vec<String> {
        match self.columns.iter().find(|(k, _)| k == kind) {
            Some((_, c)) => normalize_columns(kind, c),
            None => default_columns(kind),
        }
    }

    pub fn set_columns(&mut self, kind: &str, names: &[String]) -> Vec<String> {
        let cols = normalize_columns(kind, names);
        self.columns.retain(|(k, _)| k != kind);
        self.columns.push((kind.to_string(), cols.clone()));
        cols
    }

    /// Show or hide one column (Title stays).
    pub fn toggle_column(&mut self, kind: &str, name: &str) -> Vec<String> {
        let mut cols = self.columns_of(kind);
        if name == "title" || !SONG_COLUMNS.contains(&name) {
            return cols;
        }
        if cols.iter().any(|c| c == name) {
            cols.retain(|c| c != name);
        } else {
            cols.push(name.to_string());
        }
        self.set_columns(kind, &cols)
    }

    /// Back to the default columns, and their widths shared again (2.6, 1i).
    pub fn reset_columns(&mut self, kind: &str) -> Vec<String> {
        self.columns.retain(|(k, _)| k != kind);
        self.column_widths.retain(|(k, _), _| k != kind);
        self.columns_of(kind)
    }

    /// The width the user dragged a column of a kind of song list to (2.6, 1i).
    pub fn column_width(&self, kind: &str, name: &str) -> Option<f64> {
        self.column_widths.get(&(kind.to_string(), name.to_string())).copied()
    }

    /// Keeps a column's width (cleaned: `clean_column_width()`); None, or a value that is
    /// no width, lets the column share the free width again.  Unknown kinds and columns
    /// are ignored.
    pub fn set_column_width(&mut self, kind: &str, name: &str, width: Option<f64>) {
        if !COLUMN_KINDS.contains(&kind) || !SONG_COLUMNS.contains(&name) {
            return;
        }
        let key = (kind.to_string(), name.to_string());
        match width.and_then(clean_column_width) {
            Some(w) => {
                self.column_widths.insert(key, w);
            }
            None => {
                self.column_widths.remove(&key);
            }
        }
    }

    pub fn to_json(&self) -> Value {
        let mut liked = self.liked.clone();
        liked.sort();
        liked.dedup();
        let mut columns = ObjectBuilder::new();
        for k in COLUMN_KINDS {
            columns = columns.put(k, Value::Array(self.columns_of(k).into_iter().map(Value::Str).collect()));
        }
        ObjectBuilder::new()
            .put("_version", STATE_VERSION)
            .put("columns", columns.build())
            .put("liked", Value::Array(liked.into_iter().map(Value::Str).collect()))
            .put("volume", self.volume)
            .put("muted", self.muted)
            .put("shuffle", self.shuffle.as_str())
            // "stop after this song" is for the song playing now, never for the next start
            .put("repeat", if self.repeat == "stop" { "off" } else { self.repeat.as_str() })
            // 2.14 (item 7): the player's own equalizer, not a paired preset in use
            .put("eq", self.eq_own.as_ref().unwrap_or(&self.eq).to_json())
            .put(
                "last",
                ObjectBuilder::new().put("path", self.last_path.as_str()).put("position", self.last_position).build(),
            )
            .put("disliked", {
                let mut d = self.disliked.clone();
                d.sort();
                d.dedup();
                Value::Array(d.into_iter().map(Value::Str).collect())
            })
            .put(
                "eq_presets",
                Value::Array(
                    self.eq_presets
                        .iter()
                        .map(|p| ObjectBuilder::new().put("name", p.name.as_str()).put("eq", p.eq.to_json()).build())
                        .collect(),
                ),
            )
            .put(
                "playlists",
                Value::Array(
                    self.playlists
                        .iter()
                        .map(|p| {
                            ObjectBuilder::new()
                                .put("id", p.id.as_str())
                                .put("name", p.name.as_str())
                                .put("created", p.created)
                                .put("songs", Value::Array(p.songs.iter().cloned().map(Value::Str).collect()))
                                .build()
                        })
                        .collect(),
                ),
            )
            .put("lyrics_size", self.lyrics_size.clamp(LYRICS_SIZE_MIN, LYRICS_SIZE_MAX))
            .put("labels", {
                let mut labels = ObjectBuilder::new();
                for kind in LABEL_KINDS {
                    let mut of = ObjectBuilder::new();
                    let mut any = false;
                    for ((k, key), c) in &self.labels {
                        if k == kind {
                            of = of.put(key, c.as_str());
                            any = true;
                        }
                    }
                    if any {
                        labels = labels.put(kind, of.build());
                    }
                }
                labels.build()
            })
            // 2.11: a list of [kind, key] in the order pinned, which the icon rail of the
            // Mainstream layout follows across kinds (2.10.0 wrote {kind: [key, ...]})
            .put_if("pins", !self.pins.is_empty(), || {
                Value::Array(
                    self.pins.iter().map(|(k, key)| Value::Array(vec![Value::Str(k.clone()), Value::Str(key.clone())])).collect(),
                )
            })
            .put_if("home_pins", !self.home_pins.is_empty(), || self.home_pins_json())
            .put_if("recent_searches", !self.recent_searches.is_empty(), || Value::Array(self.recent_searches.iter().cloned().map(Value::Str).collect()))
            .put_if("recent_found", !self.recent_found.is_empty(), || Value::Array(self.recent_found.iter().cloned().map(Value::Str).collect()))
            .put_if("home_removed", !self.home_removed.is_empty(), || self.home_removed_json())
            .put_if("quality_short", self.quality_short, || Value::Bool(true))
            .put_if("eq_locked", self.eq_locked, || Value::Bool(true))
            .put_if("monthly_mix", !self.monthly_mix.is_empty(), || Value::Str(self.monthly_mix.clone()))
            .put_if("previous_theme", !self.previous_theme.is_empty(), || Value::Str(self.previous_theme.clone()))
            .put_if("network_places", !self.network_places.is_empty(), || {
                Value::Array(self.network_places.iter().cloned().map(Value::Str).collect())
            })
            .put_if("remote_paired", !self.remote_paired.is_empty(), || Value::Array(self.remote_paired.iter().map(|p| p.to_json()).collect()))
            .put_if("remote_links", !self.remote_links.is_empty(), || Value::Array(self.remote_links.iter().map(|l| l.to_json()).collect()))
            .put_if("connected_library", !self.connected_library.is_empty(), || Value::Str(self.connected_library.clone()))
            // 2.19 (item 4): only once used
            .put_if("encoders", !self.encoders.is_empty(), || Value::Array(self.encoders.iter().map(|e| e.to_json()).collect()))
            .put_if("convert_format", !self.convert_format.is_empty(), || Value::Str(self.convert_format.clone()))
            .put_if("convert_folder", !self.convert_folder.is_empty(), || Value::Str(self.convert_folder.clone()))
            // 2.26 (item 3): only once used
            .put_if("rip_folder", !self.rip_folder.is_empty(), || Value::Str(self.rip_folder.clone()))
            .put_if("cd_offsets", !self.cd_offsets.is_empty(), || {
                Value::Object(self.cd_offsets.iter().map(|(k, v)| (k.clone(), Value::Int(*v as i64))).collect())
            })
            // 2.28: only once a song was labelled
            .put_if("audiobooks", !self.audiobooks.is_empty(), || {
                Value::Object(self.audiobooks.iter().map(|(k, v)| (k.clone(), Value::Bool(*v))).collect())
            })
            // 2.30: only once a song was given one
            .put_if("video_urls", !self.video_urls.is_empty(), || {
                Value::Object(self.video_urls.iter().map(|(k, v)| (k.clone(), Value::Str(v.clone()))).collect())
            })
            // 2.57: only once a song was given one
            .put_if("video_files", !self.video_files.is_empty(), || {
                Value::Object(self.video_files.iter().map(|(k, v)| (k.clone(), Value::Str(v.clone()))).collect())
            })
            // 2.35: only once an order was chosen
            .put_if("card_order", !self.card_order.is_empty(), || {
                Value::Object(self.card_order.iter().map(|(k, v)| (k.clone(), Value::Str(v.clone()))).collect())
            })
            // 2.61: only once album covers were chosen for a page, or a picture for one artist
            .put_if("card_pictures", !self.card_pictures.is_empty(), || {
                Value::Object(self.card_pictures.iter().map(|(k, v)| (k.clone(), Value::Str(v.clone()))).collect())
            })
            .put_if("own_pictures", !self.own_pictures.is_empty(), || {
                Value::Object(self.own_pictures.iter().map(|(k, v)| (k.clone(), Value::Str(v.clone()))).collect())
            })
            // 2.42: only once an album was hidden
            .put_if("hidden_albums", !self.hidden_albums.is_empty(), || {
                let list = |v: &Vec<String>| Value::Array(v.iter().cloned().map(Value::Str).collect());
                Value::Object(self.hidden_albums.iter().map(|(k, v)| (k.clone(), list(v))).collect())
            })
            // 2.62: only once two artists with the same name were kept apart
            .put_if("same_names", !self.same_names.is_empty(), || {
                let one = |s: &SameName| {
                    ObjectBuilder::new()
                        .put("artist", s.artist.as_str())
                        .put("name", s.name.as_str())
                        .put("albums", Value::Array(s.albums.iter().cloned().map(Value::Str).collect()))
                        .build()
                };
                Value::Array(self.same_names.iter().map(one).collect())
            })
            // 2.65: only once a genre from Wikipedia was renamed
            .put_if("genre_names", !self.genre_names.is_empty(), || {
                Value::Object(self.genre_names.iter().map(|(k, v)| (k.clone(), Value::Str(v.clone()))).collect())
            })
            // 2.48: only once changed
            .put_if("phone_view", self.phone_view != PHONE_VIEWS[0], || Value::Str(self.phone_view.clone()))
            .put_if("phone_songs_only", self.phone_songs_only, || Value::Bool(true))
            .put("dsp", self.dsp.to_json())
            .put("layout", self.layout.cleaned().to_json())
            .put("last_page", crate::layout::clean_last(Some(&Value::Str(self.last_page.clone()))))
            // 2.6 (1i): only once a width was set, so the state equals the Python app's before
            .put_if("column_widths", !self.column_widths.is_empty(), || {
                let mut widths = ObjectBuilder::new();
                for kind in COLUMN_KINDS {
                    let mut of = ObjectBuilder::new();
                    let mut any = false;
                    for ((k, name), w) in &self.column_widths {
                        if k == kind {
                            of = of.put(name, *w);
                            any = true;
                        }
                    }
                    if any {
                        widths = widths.put(kind, of.build());
                    }
                }
                widths.build()
            })
            // 2.14 (item 7): only once a device was paired
            .put_if("device_eq", !self.device_eq.is_empty(), || {
                let mut of = ObjectBuilder::new();
                for (k, c) in &self.device_eq {
                    of = of.put(k, c.as_str());
                }
                of.build()
            })
            // 2.6 (1e): only once a song has an equalizer of its own
            .put_if("song_eq", !self.song_eq.is_empty(), || {
                let mut of = ObjectBuilder::new();
                for (p, c) in &self.song_eq {
                    of = of.put(p, c.as_str());
                }
                of.build()
            })
            // 2.6 (1ar): only once set
            .put_if("shuffle_keep", !self.shuffle_keep.is_empty(), || Value::Array(self.shuffle_keep.iter().map(|k| Value::from(k.as_str())).collect()))
            .put_if("shuffle_gap", self.shuffle_gap > 0, || Value::from(self.shuffle_gap as i64))
            // 2.44: only once the user has made a mood
            .put_if("own_moods", !self.own_moods.is_empty(), || crate::moods::own_moods_json(&self.own_moods))
            // 2.6 (1am): only once the user has put a song into a mood or taken one out
            .put_if("song_moods", !self.song_moods.is_empty(), || {
                let mut of = ObjectBuilder::new();
                for (p, c) in &self.song_moods {
                    // 2.6.1 (1bd): one as a string (as 2.6.0 wrote it), several as a list
                    of = match c.as_slice() {
                        [one] => of.put(p, one.as_str()),
                        _ => of.put(p, Value::Array(c.iter().map(|x| Value::from(x.as_str())).collect())),
                    };
                }
                of.build()
            })
            .build()
    }

    pub fn from_json(data: &Value) -> PlayerState {
        let mut st = PlayerState::default();
        if !matches!(data, Value::Object(_)) {
            return st;
        }
        if let Some(Value::Array(liked)) = data.get("liked") {
            let mut v: Vec<String> =
                liked.iter().filter_map(Value::as_str).filter(|p| !p.is_empty()).map(str::to_string).collect();
            v.sort();
            v.dedup();
            st.liked = v;
        }
        if let Some(v) = data.get("volume").and_then(as_num) {
            if !v.is_nan() {
                st.volume = v.max(0.0).min(1.0);
            }
        }
        st.muted = data.get("muted").is_some_and(Value::truthy);
        st.shuffle =
            data.get("shuffle").and_then(Value::as_str).filter(|m| SHUFFLE_MODES.contains(m)).unwrap_or("off").into();
        // "stop after this song" is for the song playing now, never for the next start
        st.repeat = data
            .get("repeat")
            .and_then(Value::as_str)
            .filter(|m| REPEAT_MODES.contains(m) && *m != "stop")
            .unwrap_or("off")
            .into();
        st.eq = EqState::from_json(data.get("eq").unwrap_or(&Value::Null));
        if let Some(Value::Array(d)) = data.get("disliked") {
            let mut v: Vec<String> = d
                .iter()
                .filter_map(Value::as_str)
                .filter(|p| !p.is_empty() && !st.liked.iter().any(|l| l == p))
                .map(str::to_string)
                .collect();
            v.sort();
            v.dedup();
            st.disliked = v;
        }
        if let Some(Value::Array(ps)) = data.get("eq_presets") {
            let mut seen: Vec<String> = vec![];
            for p in ps {
                if !matches!(p, Value::Object(_)) {
                    continue;
                }
                let name = clean_name(p.get("name").and_then(Value::as_str).unwrap_or(""));
                if !name.is_empty() && !seen.contains(&casefold(&name)) {
                    seen.push(casefold(&name));
                    st.eq_presets.push(EqPreset { name, eq: EqState::from_json(p.get("eq").unwrap_or(&Value::Null)) });
                }
            }
        }
        if let Some(Value::Array(ls)) = data.get("playlists") {
            for p in ls {
                let Some(id) = p.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else { continue };
                if st.playlists.iter().any(|x| x.id == id) {
                    continue;
                }
                let name = clean_name(p.get("name").and_then(Value::as_str).unwrap_or(""));
                let mut songs: Vec<String> = vec![];
                if let Some(Value::Array(ss)) = p.get("songs") {
                    for x in ss.iter().filter_map(Value::as_str).filter(|x| !x.is_empty()) {
                        if !songs.iter().any(|s| s == x) {
                            songs.push(x.to_string());
                        }
                    }
                }
                st.playlists.push(Playlist {
                    id: id.to_string(),
                    name: if name.is_empty() { "Playlist".into() } else { name },
                    created: p.get("created").and_then(as_num).filter(|v| !v.is_nan()).unwrap_or(0.0),
                    songs,
                });
            }
        }
        st.lyrics_size = clean_lyrics_size(data.get("lyrics_size"));
        if let Some(cols @ Value::Object(_)) = data.get("columns") {
            for k in COLUMN_KINDS {
                if let Some(v) = cols.get(k) {
                    let names: Vec<String> = match v {
                        Value::Array(a) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
                        _ => vec![],
                    };
                    st.columns.push((k.to_string(), normalize_columns(k, &names)));
                }
            }
        }
        if let Some(widths @ Value::Object(_)) = data.get("column_widths") {
            for kind in COLUMN_KINDS {
                if let Some(Value::Object(given)) = widths.get(kind) {
                    for (name, w) in given {
                        st.set_column_width(kind, name, as_num(w).filter(|_| !matches!(w, Value::Bool(_) | Value::Str(_))));
                    }
                }
            }
        }
        if let Some(labels @ Value::Object(_)) = data.get("labels") {
            for kind in LABEL_KINDS {
                if let Some(Value::Object(given)) = labels.get(kind) {
                    for (key, color) in given {
                        st.set_label(kind, key, color.as_str());
                    }
                }
            }
        }
        if let Some(Value::Array(given)) = data.get("pins") {
            for pin in given {
                if let Value::Array(pair) = pin {
                    if let [Value::Str(kind), Value::Str(key)] = pair.as_slice() {
                        st.set_pinned(kind, key, true);
                    }
                }
            }
        } else if let Some(pins @ Value::Object(_)) = data.get("pins") {
            // as 2.10.0 wrote them
            for kind in PIN_KINDS {
                if let Some(Value::Array(given)) = pins.get(kind) {
                    for key in given.iter().filter_map(Value::as_str) {
                        st.set_pinned(kind, key, true);
                    }
                }
            }
        }
        st.home_from(data);
        if let Some(Value::Array(given)) = data.get("recent_searches") {
            for words in given.iter().filter_map(Value::as_str).rev() {
                st.note_search(words);
            }
        }
        if let Some(Value::Array(given)) = data.get("recent_found") {
            for item in given.iter().filter_map(Value::as_str).rev() {
                st.note_found(item);
            }
        }
        st.quality_short = matches!(data.get("quality_short"), Some(Value::Bool(true)));
        st.eq_locked = matches!(data.get("eq_locked"), Some(Value::Bool(true)));
        if let Some(m) = data.get("monthly_mix").and_then(Value::as_str) {
            // "YYYY-MM" only
            let ok = m.len() == 7 && m.as_bytes()[4] == b'-' && m.bytes().enumerate().all(|(i, b)| i == 4 || b.is_ascii_digit());
            if ok {
                st.monthly_mix = m.to_string();
            }
        }
        if let Some(Value::Array(places)) = data.get("network_places") {
            for p in places.iter().filter_map(Value::as_str) {
                if crate::upnp::is_local_url(p) && !st.network_places.iter().any(|x| x == p) && st.network_places.len() < 20 {
                    st.network_places.push(p.to_string());
                }
            }
        }
        if let Some(c) = data.get("connected_library").and_then(Value::as_str).filter(|c| crate::upnp::is_local_url(c)) {
            st.connected_library = c.to_string();
        }
        if let Some(Value::Array(list)) = data.get("remote_paired") {
            for p in list.iter().filter_map(crate::remote::Paired::from_json) {
                if !st.remote_paired.iter().any(|x| x.id == p.id) && st.remote_paired.len() < 50 {
                    st.remote_paired.push(p);
                }
            }
        }
        if let Some(Value::Array(list)) = data.get("remote_links") {
            for l in list.iter().filter_map(crate::remote::Link::from_json) {
                if !st.remote_links.iter().any(|x| x.udn == l.udn && !l.udn.is_empty()) && st.remote_links.len() < 20 {
                    st.remote_links.push(l);
                }
            }
        }
        if let Some(Value::Array(list)) = data.get("encoders") {
            for e in list.iter().filter_map(crate::convert::Encoder::from_json) {
                if !st.encoders.iter().any(|x| x.name == e.name) && st.encoders.len() < crate::convert::MAX_ENCODERS {
                    st.encoders.push(e);
                }
            }
        }
        if let Some(f) = data.get("convert_format").and_then(Value::as_str) {
            st.convert_format = f.chars().take(crate::convert::MAX_NAME).collect();
        }
        if let Some(f) = data.get("convert_folder").and_then(Value::as_str) {
            st.convert_folder = f.trim().to_string();
        }
        if let Some(f) = data.get("rip_folder").and_then(Value::as_str) {
            st.rip_folder = f.trim().to_string();
        }
        if let Some(Value::Object(given)) = data.get("cd_offsets") {
            for (k, v) in given {
                let n = v.as_i64().filter(|n| n.abs() <= crate::cdrip::MAX_OFFSET as i64);
                if let Some(n) = n.filter(|_| !k.trim().is_empty() && st.cd_offsets.len() < 50) {
                    st.cd_offsets.retain(|(x, _)| x != k);
                    st.cd_offsets.push((k.clone(), n as i32));
                }
            }
        }
        if let Some(Value::Object(books)) = data.get("audiobooks") {
            for (k, v) in books {
                if let (false, Value::Bool(b)) = (k.is_empty(), v) {
                    st.audiobooks.insert(k.clone(), *b);
                }
            }
        }
        if let Some(Value::Object(urls)) = data.get("video_urls") {
            for (k, v) in urls {
                if let Some(url) = v.as_str().and_then(clean_video_url) {
                    if !k.is_empty() {
                        st.video_urls.insert(k.clone(), url);
                    }
                }
            }
        }
        if let Some(Value::Object(files)) = data.get("video_files") {
            for (k, v) in files {
                if let Some(file) = v.as_str().filter(|f| !f.is_empty() && !k.is_empty()) {
                    st.video_files.insert(k.clone(), file.to_string());
                }
            }
        }
        if let Some(Value::Object(orders)) = data.get("card_order") {
            for (page, v) in orders {
                if let Some(order) = v.as_str().and_then(|o| clean_card_order(page, o)) {
                    st.card_order.insert(page.clone(), order);
                }
            }
        }
        if let Some(Value::Object(pages)) = data.get("card_pictures") {
            for (page, v) in pages {
                st.set_page_picture(page, v.as_str().unwrap_or(""));
            }
        }
        if let Some(Value::Object(names)) = data.get("own_pictures") {
            for (name, v) in names {
                st.set_own_picture(name, Some(v.as_str().unwrap_or("")));
            }
        }
        if let Some(Value::Object(hidden)) = data.get("hidden_albums") {
            for (artist, albums) in hidden {
                for key in albums.as_array().into_iter().flatten().filter_map(Value::as_str) {
                    st.set_album_hidden(artist, key, true);
                }
            }
        }
        for s in data.get("same_names").and_then(Value::as_array).into_iter().flatten() {
            let of = |k: &str| s.get(k).and_then(Value::as_str).unwrap_or("");
            for key in s.get("albums").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                st.set_same_name(of("artist"), of("name"), key);
            }
        }
        if let Some(Value::Object(names)) = data.get("genre_names") {
            let given = |(k, v): &(String, Value)| Some((k.clone(), v.as_str().filter(|v| !v.trim().is_empty())?.to_string()));
            st.genre_names = names.iter().filter_map(given).collect();
        }
        if let Some(v) = data.get("phone_view").and_then(Value::as_str).filter(|v| PHONE_VIEWS.contains(v)) {
            st.phone_view = v.into();
        }
        st.phone_songs_only = matches!(data.get("phone_songs_only"), Some(Value::Bool(true)));
        if let Some(t) = data.get("previous_theme").and_then(Value::as_str) {
            let t = crate::themes::clean_name(t);
            if !t.is_empty() {
                st.previous_theme = t;
            }
        }
        if let Some(Value::Object(given)) = data.get("device_eq") {
            for (k, c) in given {
                let _ = st.set_device_eq(k, c.as_str().unwrap_or(""));
            }
        }
        if let Some(Value::Object(given)) = data.get("song_eq") {
            for (p, c) in given {
                let clean = clean_song_eq(c.as_str().unwrap_or(""));
                if !p.is_empty() && !clean.is_empty() {
                    st.song_eq.insert(p.clone(), clean);
                }
            }
        }
        if let Some(Value::Array(given)) = data.get("shuffle_keep") {
            let given: Vec<&str> = given.iter().filter_map(Value::as_str).collect();
            st.shuffle_keep = crate::playqueue::clean_keep(&given);
        }
        st.shuffle_gap = crate::playqueue::clean_gap(data.get("shuffle_gap").and_then(Value::as_i64).unwrap_or(0));
        st.own_moods = crate::moods::own_moods_from(data.get("own_moods")); // (before the songs' choices, which may name them)
        if let Some(Value::Object(given)) = data.get("song_moods") {
            for (p, c) in given {
                let clean = match c {
                    Value::Array(list) => crate::moods::clean_choices(list.iter().filter_map(Value::as_str), &st.own_moods),
                    other => crate::moods::clean_choices(other.as_str(), &st.own_moods),
                };
                if !p.is_empty() && !clean.is_empty() {
                    st.song_moods.insert(p.clone(), clean);
                }
            }
        }
        st.dsp = crate::dspchain::clean_state(data.get("dsp"));
        st.layout = crate::layout::Layout::from_json(data.get("layout").unwrap_or(&Value::Null));
        st.last_page = crate::layout::clean_last(data.get("last_page"));
        if let Some(last @ Value::Object(_)) = data.get("last") {
            st.last_path = last.get("path").and_then(Value::as_str).unwrap_or("").to_string();
            st.last_position = last.get("position").and_then(as_num).filter(|v| !v.is_nan()).unwrap_or(0.0).max(0.0);
        }
        st
    }
}

fn as_num(v: &Value) -> Option<f64> {
    match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Str(s) => crate::pyunicode::strip(s).parse().ok(),
        _ => None,
    }
}

pub fn load(path: Option<&Path>) -> PlayerState {
    let p = path.map(Path::to_path_buf).unwrap_or_else(default_path);
    // 2.38.1: a damaged file is kept beside it and the copy of the last start is used
    crate::keepfile::load(&p).value().map(|v| PlayerState::from_json(&v)).unwrap_or_default()
}

/// The file as it is, without keeping a copy or telling anything (2.38.1): Ok(None) when there
/// is none, Err when it is damaged or cannot be opened, which is no empty state.
pub fn peek(path: Option<&Path>) -> Result<Option<PlayerState>, ()> {
    let p = path.map(Path::to_path_buf).unwrap_or_else(default_path);
    Ok(crate::keepfile::peek(&p)?.map(|v| PlayerState::from_json(&v)))
}

pub fn save(state: &PlayerState, path: Option<&Path>) -> std::io::Result<PathBuf> {
    let p = path.map(Path::to_path_buf).unwrap_or_else(default_path);
    let style = json::Style { indent: Some(2), compact: false, ensure_ascii: false, sort_keys: true };
    crate::keepfile::save(&p, &(json::dumps(&state.to_json(), style) + "\n"))?;
    Ok(p)
}

/// 2.30 (issue #13 item 31): a music video's address as kept: the text typed, trimmed, when it
/// is a web address (http:// or https://, with something after it, no spaces inside); None
/// otherwise.  2.54: a site's embed code gives the address it shows (`videolink::embedded()`).
pub fn clean_video_url(text: &str) -> Option<String> {
    let embedded = crate::videolink::embedded(text);
    let t = embedded.as_deref().unwrap_or(text).trim();
    let rest = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://")).or_else(|| {
        let lower = t.to_ascii_lowercase();
        (lower.starts_with("https://") || lower.starts_with("http://")).then(|| &t[t.find("://").unwrap() + 3..])
    })?;
    (!rest.is_empty() && !t.chars().any(char::is_whitespace) && t.len() <= 2048).then(|| t.to_string())
}

#[cfg(test)]
mod tests {
    /// 2.10: pins are kept in the order they were made, by kind, through player.json, and
    /// follow a song that is renamed; a deleted song's pin goes.
    #[test]
    fn recent_searches_are_kept_newest_first_and_can_be_removed() {
        let mut st = PlayerState::default();
        assert!(st.note_search("chet baker") && st.note_search("  laufey ") && !st.note_search("laufey") && !st.note_search(" "));
        assert!(st.note_search("chet baker"));
        assert_eq!(st.recent_searches, vec!["chet baker".to_string(), "laufey".to_string()]);
        assert!(st.note_found("album:k1") && st.note_found("song:/m/a.flac") && !st.note_found("mood:x") && !st.note_found("artist:"));
        assert!(st.note_found("artist:Chet Baker"));
        for i in 0..20 {
            st.note_search(&format!("q{i}"));
        }
        assert_eq!(st.recent_searches.len(), RECENT_MAX);
        assert_eq!(st.recent_searches[0], "q19");
        let back = PlayerState::from_json(&st.to_json());
        assert_eq!((&back.recent_searches, &back.recent_found), (&st.recent_searches, &st.recent_found), "kept in player.json, in order");
        st.forget_recent("q19");
        st.forget_recent("song:/m/a.flac");
        assert_eq!(st.recent_searches[0], "q18");
        assert_eq!(st.recent_found, vec!["artist:Chet Baker".to_string(), "album:k1".to_string()]);
        assert!(PlayerState::default().to_json().get("recent_searches").is_none(), "written only when there is one");
    }

    #[test]
    fn a_phones_home_keeps_its_pins_and_what_was_taken_off_it() {
        let mut st = PlayerState::default();
        assert!(st.set_home_pinned("album:k1", true) && st.set_home_pinned("song:/m/a.flac", true));
        assert!(!st.set_home_pinned("album:k1", true) && !st.set_home_pinned("artist:x", true) && !st.set_home_pinned("song:", true));
        st.remove_from_home("album:k2", 50.0);
        st.remove_from_home("album:k1", 60.0);
        assert_eq!(st.home_pins, vec!["song:/m/a.flac".to_string()], "taking it off unpins it");
        assert_eq!(st.home_removed_at("album:k1"), Some(60.0));
        // pinning it again brings it back
        st.set_home_pinned("album:k2", true);
        assert_eq!(st.home_removed_at("album:k2"), None);
        // a renamed song keeps its pin
        assert!(st.rename_path("/m/a.flac", "/m/b.flac"));
        assert_eq!(st.home_pins, vec!["song:/m/b.flac".to_string(), "album:k2".to_string()]);
        let back = PlayerState::from_json(&crate::json::parse(&crate::json::dumps(&st.to_json(), crate::json::Style::COMPACT)).unwrap());
        assert_eq!((back.home_pins, back.home_removed), (st.home_pins.clone(), st.home_removed.clone()));
        let empty = crate::json::dumps(&PlayerState::default().to_json(), crate::json::Style::COMPACT);
        assert!(!empty.contains("home_pins") && !empty.contains("home_removed"), "written only when there is one");
        st.quality_short = true;
        st.eq_locked = true;
        let back = PlayerState::from_json(&st.to_json());
        assert!(back.quality_short && !empty.contains("quality_short"), "the short quality word is kept, written only when on");
        assert!(back.eq_locked && !empty.contains("eq_locked"), "the equalizer's lock is kept, written only when on");
    }

    #[test]
    fn pins_keep_their_order_and_follow_renames() {
        let mut st = PlayerState::default();
        assert!(st.set_pinned("artist", "Mira Calloway", true));
        assert!(st.set_pinned("song", "/m/b.flac", true));
        assert!(st.set_pinned("song", "/m/a.flac", true));
        assert!(!st.set_pinned("song", "/m/a.flac", true), "already pinned");
        assert!(!st.set_pinned("tab", "Mine", true), "tabs are not pinned");
        assert!(st.is_pinned("artist", "MIRA CALLOWAY"), "names in any case");
        assert_eq!(st.pin_rank("song", "/m/b.flac"), Some(0));
        assert_eq!(st.pin_rank("song", "/m/a.flac"), Some(1));
        let items = ["/m/c.flac", "/m/a.flac", "/m/d.flac", "/m/b.flac"].map(String::from);
        assert_eq!(st.pinned_first("song", &items, |s| s.clone()), ["/m/b.flac", "/m/a.flac", "/m/c.flac", "/m/d.flac"]);
        let back = PlayerState::from_json(&crate::json::parse(&crate::json::dumps(&st.to_json(), crate::json::Style::COMPACT)).unwrap());
        let of = |s: &PlayerState, kind: &str| -> Vec<String> { s.pins.iter().filter(|(k, _)| k == kind).map(|(_, v)| v.clone()).collect() };
        for kind in PIN_KINDS {
            assert_eq!(of(&back, kind), of(&st, kind), "{kind}: the order of each kind is kept");
        }
        assert_eq!(back.pins, st.pins, "2.11: and the order across kinds");
        // as 2.10.0 wrote them
        let old = crate::json::parse(r#"{"pins": {"song": ["/m/x.flac"], "album": ["k"]}}"#).unwrap();
        assert_eq!(PlayerState::from_json(&old).pins, [("song".to_string(), "/m/x.flac".to_string()), ("album".into(), "k".into())]);
        assert!(st.rename_path("/m/b.flac", "/m/b2.flac"));
        assert_eq!(st.pin_rank("song", "/m/b2.flac"), Some(0));
        assert!(st.forget_song("/m/a.flac"));
        assert!(!st.is_pinned("song", "/m/a.flac"));
        assert!(st.set_pinned("artist", "mira calloway", false));
        assert!(!crate::json::dumps(&PlayerState::default().to_json(), crate::json::Style::COMPACT).contains("pins"), "written only when there is one");
    }

    use super::*;

    #[test]
    fn round_trip() {
        let dir = std::env::temp_dir().join(format!("rhr-player-{}", std::process::id()));
        let path = dir.join("player.json");
        let mut st = load(Some(&path));
        assert_eq!(st, PlayerState::default());
        st.set_liked("/m/b.flac", true);
        st.set_liked("/m/a.flac", true);
        st.set_liked("/m/b.flac", false);
        st.repeat = "stop".into();
        st.shuffle = "genre".into();
        st.volume = 0.5;
        st.eq.apply_preset("Jazz");
        save(&st, Some(&path)).unwrap();
        let again = load(Some(&path));
        assert_eq!(again.liked, vec!["/m/a.flac".to_string()]);
        assert_eq!((again.shuffle.as_str(), again.repeat.as_str(), again.volume), ("genre", "off", 0.5));
        assert_eq!(again.eq.preset, "Jazz");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn song_eq_kept_resolved_and_following_renames() {
        // 2.6 (1e): a song's own equalizer
        let mut st = PlayerState::default();
        assert!(st.to_json().get("song_eq").is_none(), "nothing written while no song has one");
        let (a, b, c) = ("/m/a.flac".to_string(), "/m/b.flac".to_string(), "/m/c.flac".to_string());
        assert!(st.set_song_eq(&[a.clone()], "builtin:Rock"));
        assert!(!st.set_song_eq(&[a.clone()], "builtin:Rock"), "the same again changes nothing");
        assert!(st.set_song_eq(&[b.clone()], "off"));
        assert!(!st.set_song_eq(&[c.clone()], "builtin:No such preset"), "an unknown built-in is the player's");
        st.save_eq_preset("Quiet Room", &EqState { gains: [1.0; 10], ..EqState::default() }, false).unwrap();
        assert!(st.set_song_eq(&[c.clone()], "mine:Quiet Room"));
        let rock = st.song_eq_state(&a).unwrap().unwrap();
        assert!(rock.enabled && rock.preset == "Rock" && rock.graphic_enabled && !rock.parametric_enabled);
        assert_eq!(st.song_eq_state(&b), Some(None));
        assert_eq!(st.song_eq_state(&c).unwrap().unwrap().gains, [1.0; 10]);
        assert!(st.song_eq_state(&c).unwrap().unwrap().enabled, "a preset of one's own is switched on");
        assert_eq!(st.song_eq_state("/m/other.flac"), None);
        assert_eq!(st.song_eq_states().len(), 3);
        // saved and read back; nonsense in the file is dropped
        let again = PlayerState::from_json(&st.to_json());
        assert_eq!(again.song_eq, st.song_eq);
        let raw = json::parse(r#"{"song_eq": {"/x.flac": "builtin:Rock", "/y.flac": "loud", "/z.flac": 3, "": "off"}}"#).unwrap();
        assert_eq!(PlayerState::from_json(&raw).song_eq.len(), 1);
        // renaming the preset keeps it; renaming or deleting the song follows it
        st.rename_eq_preset("Quiet Room", "Evening").unwrap();
        assert_eq!(st.song_eq_of(&c), "mine:Evening");
        assert!(st.rename_path(&a, "/m/a2.flac"));
        assert_eq!(st.song_eq_of("/m/a2.flac"), "builtin:Rock");
        assert_eq!(st.song_eq_of(&a), "");
        assert!(st.forget_song(&b));
        assert_eq!(st.song_eq_of(&b), "");
        // deleting the preset gives the song the player's equalizer again
        st.delete_eq_preset("Evening");
        assert_eq!(st.song_eq_of(&c), "");
        // the player's equalizer again ("" or anything unknown)
        assert!(st.set_song_eq(&["/m/a2.flac".to_string()], ""));
        assert!(st.song_eq.is_empty());
    }

    #[test]
    fn own_moods_are_kept_renamed_and_deleted_with_their_songs() {
        let mut st = PlayerState::default();
        assert_eq!(st.save_own_mood(None, " Night  Drive ", true).as_deref(), Ok("Night Drive"));
        assert_eq!(st.save_own_mood(None, "Focus", false).as_deref(), Ok("Focus"));
        assert!(st.save_own_mood(None, "focus", false).is_err() && st.save_own_mood(Some("Focus"), "night drive", false).is_err());
        let (a, b) = ("/m/a.flac".to_string(), "/m/b.flac".to_string());
        assert!(st.set_song_mood(&[a.clone(), b.clone()], "Night Drive"));
        assert!(st.set_song_mood(&[b.clone()], "not:Sad"));
        assert!(st.keep_song_moods(&[a.clone(), b.clone()], &Default::default()));
        let back = PlayerState::from_json(&st.to_json());
        assert_eq!((&back.own_moods, &back.song_moods), (&st.own_moods, &st.song_moods));
        // another name, and the songs stay in it; the same name with another case is no clash
        assert_eq!(st.save_own_mood(Some("Night Drive"), "NIGHT DRIVE", false).as_deref(), Ok("NIGHT DRIVE"));
        assert_eq!(st.song_moods_of(&a)[0], "NIGHT DRIVE");
        assert_eq!(st.own_moods.iter().map(|o| (o.name.as_str(), o.auto)).collect::<Vec<_>>(), [("NIGHT DRIVE", false), ("Focus", false)]);
        // deleted: a was edited for it alone, b for Sad too
        st.delete_own_mood("NIGHT DRIVE");
        assert!(st.song_moods_of(&a).is_empty());
        assert_eq!(st.song_moods_of(&b)[0], "not:Sad");
        assert!(!st.set_song_mood(&[a.clone()], "NIGHT DRIVE"), "no such mood");
    }

    #[test]
    fn song_moods_kept_cleaned_and_following_renames() {
        // 2.6 (1am): the user's moods for songs, in player.json only once there is one
        let mut st = PlayerState::default();
        assert!(st.to_json().get("song_moods").is_none());
        let (a, b, c) = ("/m/a.flac".to_string(), "/m/b.flac".to_string(), "/m/c.flac".to_string());
        assert!(st.set_song_mood(&[a.clone(), b.clone()], "Happy"));
        assert!(!st.set_song_mood(&[a.clone()], "Happy"), "the same again changes nothing");
        assert!(st.set_song_mood(&[c.clone()], "not:Sad"));
        assert!(!st.set_song_mood(&["/m/d.flac".to_string()], "Gloomy"), "an unknown mood is no choice");
        assert!(!st.set_song_mood(&["/m/d.flac".to_string()], "not:Up-tempo"), "only the four moods");
        assert_eq!(st.song_moods_of(&c), ["not:Sad"]);
        assert_eq!((st.song_moods_of(&a), st.song_moods_of("/m/other.flac")), (&["Happy".to_string()][..], &[][..]));
        // 2.6.1 (1bd): several moods; a choice about the same mood replaces the earlier one
        assert!(st.set_song_mood(&[a.clone()], "Chill"));
        assert!(st.set_song_mood(&[a.clone()], "not:Happy"));
        assert_eq!(st.song_moods_of(&a), ["Chill", "not:Happy"]);
        // one as a string (2.6.0 reads it), several as a list
        let j = st.to_json();
        assert_eq!(j.get("song_moods").and_then(|m| m.get(&b)).and_then(Value::as_str), Some("Happy"));
        assert_eq!(j.get("song_moods").and_then(|m| m.get(&a)).and_then(Value::as_array).map(Vec::len), Some(2));
        assert_eq!(PlayerState::from_json(&j).song_moods, st.song_moods);
        let raw = json::parse(r#"{"song_moods": {"/x.flac": "Chill", "/y.flac": "not:Intense", "/z.flac": "Up-tempo", "/w.flac": 1, "": "Sad", "/v.flac": ["Sad", "Slow", "Happy", "not:Sad"], "/u.flac": ["Slow"]}}"#).unwrap();
        let read = PlayerState::from_json(&raw);
        assert_eq!(read.song_moods.len(), 3);
        assert_eq!(read.song_moods_of("/v.flac"), ["Happy", "not:Sad"]);
        // renaming or forgetting the song follows it; "" leaves it to the analysis again
        assert!(st.rename_path(&a, "/m/a2.flac"));
        assert_eq!((st.song_moods_of("/m/a2.flac").len(), st.song_moods_of(&a).len()), (2, 0));
        assert!(st.forget_song(&b));
        assert!(st.song_moods_of(&b).is_empty());
        assert!(st.set_song_mood(&[c.clone(), "/m/a2.flac".to_string()], ""));
        assert!(st.song_moods.is_empty());
    }

    #[test]
    fn shuffle_options_kept_and_cleaned() {
        // 2.6 (1ar)
        let mut st = PlayerState::default();
        let j = st.to_json();
        assert!(j.get("shuffle_keep").is_none() && j.get("shuffle_gap").is_none(), "nothing written while unset");
        st.shuffle_keep = vec!["era".into(), "mood".into()];
        st.shuffle_gap = 25;
        let back = PlayerState::from_json(&st.to_json());
        assert_eq!((back.shuffle_keep.clone(), back.shuffle_gap), (vec!["mood".to_string(), "era".to_string()], 25));
        // 2.6.1: genre and artist (2.6.0's options) are dropped
        let raw = json::parse(r#"{"shuffle_keep": ["era", "colour", 3, "mood", "genre", "artist"], "shuffle_gap": 33}"#).unwrap();
        let st = PlayerState::from_json(&raw);
        assert_eq!((st.shuffle_keep, st.shuffle_gap), (vec!["mood".to_string(), "era".to_string()], 0));
    }

    #[test]
    fn column_widths_kept_cleaned_and_reset() {
        let dir = std::env::temp_dir().join(format!("rhr-player-widths-{}", std::process::id()));
        let path = dir.join("player.json");
        let mut st = PlayerState::default();
        // none set: no "column_widths" at all, as the Python app writes it
        assert!(st.to_json().get("column_widths").is_none());
        st.set_column_width("songs", "title", Some(321.4));
        st.set_column_width("songs", "artist", Some(3.0)); // up to the smallest width
        st.set_column_width("album", "time", Some(1e9)); // down to the largest
        st.set_column_width("songs", "album", Some(f64::NAN)); // no width: ignored
        st.set_column_width("songs", "nonsense", Some(100.0));
        st.set_column_width("other", "title", Some(100.0));
        assert_eq!(st.column_width("songs", "title"), Some(321.0));
        assert_eq!(st.column_width("songs", "artist"), Some(COLUMN_WIDTH_MIN));
        assert_eq!(st.column_width("album", "time"), Some(COLUMN_WIDTH_MAX));
        assert_eq!(st.column_widths.len(), 3);
        save(&st, Some(&path)).unwrap();
        let again = load(Some(&path));
        assert_eq!(again.column_widths, st.column_widths);
        // what a hand-edited file may hold
        let raw = json::parse(r#"{"column_widths": {"songs": {"title": 250, "artist": "wide", "genre": -5, "year": true}, "x": {"title": 9}}}"#).unwrap();
        let read = PlayerState::from_json(&raw);
        assert_eq!(read.column_widths.len(), 1);
        assert_eq!(read.column_width("songs", "title"), Some(250.0));
        // None lets the column share again; Reset columns forgets the kind's widths only
        st.set_column_width("songs", "artist", None);
        assert_eq!(st.column_width("songs", "artist"), None);
        st.reset_columns("songs");
        assert_eq!(st.column_width("songs", "title"), None);
        assert_eq!(st.column_width("album", "time"), Some(COLUMN_WIDTH_MAX));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_preset_saved_with_the_equalizer_off_is_found_once_it_is_on() {
        let mut st = PlayerState::default();
        st.eq.apply_preset("Rock");
        st.eq.enabled = false;
        let saved = st.eq.clone();
        st.save_eq_preset("Quiet", &saved, false).unwrap();
        st.eq.enabled = true; // choosing a preset keeps the equalizer on
        assert_eq!(st.matching_eq_preset(), "Quiet");
        st.eq.gains[0] += 0.5; // changed since: no preset any more
        assert_eq!(st.matching_eq_preset(), "");
        st.eq = saved;
        st.delete_eq_preset("Quiet");
        assert!(st.eq_presets.is_empty() && st.matching_eq_preset().is_empty());
    }

    /// 2.30 (issue #13 item 31): a song's music video address is kept in player.json, follows
    /// a renamed file, goes with a forgotten song, and only web addresses are taken.
    #[test]
    fn music_video_addresses_230() {
        assert_eq!(clean_video_url("  https://www.youtube.com/watch?v=abc123 "), Some("https://www.youtube.com/watch?v=abc123".into()));
        assert_eq!(clean_video_url("HTTP://example.com/v.mp4"), Some("HTTP://example.com/v.mp4".into()));
        // 2.54: a site's embed code gives the address in it
        let code = r#"<iframe width="560" height="315" src="https://www.youtube.com/embed/dQw4w9WgXcQ?si=a&amp;start=4" allowfullscreen></iframe>"#;
        assert_eq!(clean_video_url(code), Some("https://www.youtube.com/embed/dQw4w9WgXcQ?si=a&start=4".into()));
        for bad in ["", "youtube.com/watch?v=1", "https://", "ftp://x/y", "https://a b", "javascript:alert(1)", "<iframe src=\"javascript:alert(1)\">", "<iframe></iframe>"] {
            assert_eq!(clean_video_url(bad), None, "{bad:?}");
        }
        let mut st = PlayerState::default();
        assert!(!st.to_json().as_object().unwrap().iter().any(|(k, _)| k == "video_urls"), "written only once used");
        st.video_urls.insert("/m/a.flac".into(), "https://youtu.be/abc".into());
        let back = PlayerState::from_json(&st.to_json());
        assert_eq!(back.video_urls.get("/m/a.flac").map(String::as_str), Some("https://youtu.be/abc"));
        assert!(st.rename_path("/m/a.flac", "/m/b.flac"));
        assert_eq!(st.video_urls.get("/m/b.flac").map(String::as_str), Some("https://youtu.be/abc"));
        assert!(st.forget_song("/m/b.flac"));
        assert!(st.video_urls.is_empty());
    }

    /// 2.57: a song's video file is kept in player.json beside its address, follows a renamed
    /// song and goes with a forgotten one; an address is no file and a file no address.
    #[test]
    fn music_video_files_257() {
        let mut st = PlayerState::default();
        assert!(!st.to_json().as_object().unwrap().iter().any(|(k, _)| k == "video_files"), "written only once used");
        st.video_urls.insert("/m/a.flac".into(), "https://youtu.be/abc".into());
        st.video_files.insert("/m/a.flac".into(), "/v/曲 (4K).mkv".into());
        let json = st.to_json();
        assert_eq!(json.as_object().unwrap().iter().filter(|(k, _)| k.starts_with("video_")).count(), 2);
        let mut back = PlayerState::from_json(&json);
        assert_eq!(back.video_files.get("/m/a.flac").map(String::as_str), Some("/v/曲 (4K).mkv"));
        assert_eq!(back.video_urls.get("/m/a.flac").map(String::as_str), Some("https://youtu.be/abc"));
        assert!(back.rename_path("/m/a.flac", "/m/b.flac"));
        assert_eq!(back.video_files.keys().collect::<Vec<_>>(), ["/m/b.flac"]);
        assert!(back.forget_song("/m/b.flac"));
        assert!(back.video_files.is_empty() && back.video_urls.is_empty());
    }

    /// 2.42: albums hidden from an artist's page: per artist in any case, kept in player.json,
    /// following an album to its new name.
    #[test]
    fn albums_hidden_from_an_artists_page_242() {
        let mut st = PlayerState::default();
        let (a, b) = ("echo\u{0}nova", "tides\u{0}nova");
        assert!(!st.to_json().as_object().unwrap().iter().any(|(k, _)| k == "hidden_albums"), "written only once used");
        assert!(st.set_album_hidden("Nova", b, true) && st.set_album_hidden("NOVA ", a, true));
        assert!(!st.set_album_hidden("nova", a, true) && !st.set_album_hidden("", a, true) && !st.set_album_hidden("Nova", "", true));
        assert!(st.is_album_hidden("nova", a) && st.is_album_hidden("Nova", b) && !st.is_album_hidden("Mira", a));
        let back = PlayerState::from_json(&crate::json::parse(&crate::json::dumps(&st.to_json(), crate::json::Style::PRETTY)).unwrap());
        assert_eq!(back.hidden_albums, st.hidden_albums);
        assert_eq!(back.hidden_albums.get("nova").unwrap(), &[a.to_string(), b.to_string()]);
        // the album was renamed; one never hidden changes nothing
        assert!(st.hidden_album_renamed(a, "echoes\u{0}nova") && !st.hidden_album_renamed("x", "y"));
        assert!(st.is_album_hidden("Nova", "echoes\u{0}nova") && !st.is_album_hidden("Nova", a));
        // shown again: no empty entry is left
        assert!(st.set_album_hidden("Nova", b, false) && !st.set_album_hidden("Nova", b, false));
        assert!(st.show_albums_of("NOVA") && !st.show_albums_of("Nova"));
        assert!(st.hidden_albums.is_empty());
        let bad = crate::json::parse(r#"{"hidden_albums": {"nova": "x", "": ["y"], "mira": [1, "z", "z"]}}"#).unwrap();
        let st = PlayerState::from_json(&bad);
        assert_eq!(st.hidden_albums.len(), 1);
        assert_eq!(st.hidden_albums.get("mira").unwrap(), &["z".to_string()]);
    }

    /// 2.62: artists with the same name: per album, kept in player.json, with what is kept by
    /// their name when it is changed, and following an album to its new name.
    #[test]
    fn artists_with_the_same_name_262() {
        let mut st = PlayerState::default();
        let (a, b) = ("planet\u{0}marrow", "tides\u{0}nova");
        assert!(!st.to_json().as_object().unwrap().iter().any(|(k, _)| k == "same_names"), "written only once used");
        assert_eq!(st.free_same_name("Nova", |n| n == "Nova (2)"), "Nova (3)");
        assert!(st.set_same_name("Nova", "Nova (2)", a) && st.set_same_name(" NOVA", "nova (2)", b));
        assert!(!st.set_same_name("Nova", "Nova (2)", a) && !st.set_same_name("Nova", "Nova", "x") && !st.set_same_name("Nova", "", a));
        assert!(!st.set_same_name("Mira", "Nova (2)", "x"), "the name is another artist's");
        assert_eq!(st.free_same_name("Nova", |_| false), "Nova (3)");
        let both = SameName { artist: "Nova".into(), name: "Nova (2)".into(), albums: vec![a.into(), b.into()] };
        assert_eq!((&st.same_names, st.same_name("NOVA (2)"), st.same_name("Nova")), (&vec![both.clone()], Some(&both), None));
        let back = PlayerState::from_json(&crate::json::parse(&crate::json::dumps(&st.to_json(), crate::json::Style::PRETTY)).unwrap());
        assert_eq!(back.same_names, st.same_names);
        // a third one takes an album, and a name of its own
        assert!(st.set_same_name("Nova", "Nova (UK)", b));
        assert_eq!(st.same_names_of("nova"), ["Nova (2)", "Nova (UK)"]);
        // another name: what is kept by the name follows
        st.set_album_hidden("Nova (2)", a, true);
        st.set_pinned("artist", "Nova (2)", true);
        st.set_label("album_artist", "Nova (2)", Some("#ff3b30"));
        st.set_own_picture("Nova (2)", Some(PICTURE_COVER));
        assert!(!st.rename_same_name("Nova (2)", "Nova (UK)") && !st.rename_same_name("Nova (2)", "nova") && !st.rename_same_name("Mira", "x"));
        assert!(st.rename_same_name("Nova (2)", "Nova (band)"));
        assert!(st.is_album_hidden("Nova (band)", a) && st.is_pinned("artist", "Nova (band)") && !st.is_pinned("artist", "Nova (2)"));
        assert_eq!(st.label_of("album_artist", "Nova (band)"), Some("#ff3b30"));
        assert_eq!((st.own_picture("Nova (band)"), st.own_picture("Nova (2)")), (Some(PICTURE_COVER), None));
        assert!(st.rename_same_name("Nova (band)", "NOVA (band)"), "its letters only");
        // the album was renamed; one of nobody changes nothing
        assert!(st.same_name_album_renamed(a, "planets\u{0}marrow") && !st.same_name_album_renamed("x", "y"));
        assert_eq!(st.same_name("Nova (band)").unwrap().albums, ["planets\u{0}marrow"]);
        // the first Nova's again: no artist without an album is left
        assert!(st.set_same_name("Nova", "Nova", "planets\u{0}marrow") && !st.set_same_name("Nova", "Nova", "planets\u{0}marrow"));
        assert!(st.forget_same_name("nova (uk)") && !st.forget_same_name("Nova (UK)"));
        assert!(st.same_names.is_empty());
        let bad = crate::json::parse(r#"{"same_names": [1, {"artist": "", "name": "x", "albums": ["y"]}, {"artist": "Nova", "name": "Nova", "albums": ["y"]}, {"artist": "Nova", "name": "N", "albums": [2, "z"]}]}"#).unwrap();
        let st = PlayerState::from_json(&bad);
        assert_eq!(st.same_names, [SameName { artist: "Nova".into(), name: "N".into(), albums: vec!["z".into()] }]);
    }

    /// 2.61: photos first on every page until covers are chosen; an artist's own choice comes
    /// before its page's, in any case of its name; both are kept, and nothing before a choice.
    #[test]
    fn pictures_of_artists_and_composers_261() {
        let again = |st: &PlayerState| PlayerState::from_json(&crate::json::parse(&crate::json::dumps(&st.to_json(), crate::json::Style::PRETTY)).unwrap());
        let keys = |st: &PlayerState| st.to_json().as_object().unwrap().iter().filter(|(k, _)| k.ends_with("_pictures")).count();
        let mut st = PlayerState::default();
        assert_eq!((st.page_picture("artists"), st.page_picture("composers"), keys(&st)), (PICTURE_PHOTO, PICTURE_PHOTO, 0));
        assert!(!st.set_page_picture("artists", PICTURE_PHOTO) && !st.set_page_picture("genres", PICTURE_COVER) && !st.set_page_picture("artists", "x"));
        assert!(st.set_page_picture("artists", PICTURE_COVER) && !st.set_page_picture("artists", PICTURE_COVER));
        assert!(st.set_own_picture("Nova", Some(PICTURE_PHOTO)) && !st.set_own_picture("NOVA ", Some(PICTURE_PHOTO)));
        assert!(st.set_own_picture("Mira", Some(PICTURE_COVER)) && !st.set_own_picture("", Some(PICTURE_COVER)) && !st.set_own_picture("Mira", Some("x")));
        let mut st = again(&st);
        assert_eq!((st.page_picture("artists"), st.page_picture("composers")), (PICTURE_COVER, PICTURE_PHOTO));
        assert_eq!((st.own_picture("nova"), st.own_picture("Mira"), st.own_picture("Zed")), (Some(PICTURE_PHOTO), Some(PICTURE_COVER), None));
        // back to the photos, and to what the page shows: nothing is left in the file
        assert!(st.set_page_picture("artists", PICTURE_PHOTO));
        assert!(st.set_own_picture("Nova", None) && st.set_own_picture("Mira", None) && !st.set_own_picture("Mira", None));
        assert_eq!((keys(&st), st.own_picture("Nova")), (0, None));
        let bad = crate::json::parse(r#"{"card_pictures": {"artists": "x", "songs": "cover"}, "own_pictures": {"nova": 1, "": "cover", "mira": "cover"}}"#).unwrap();
        let st = PlayerState::from_json(&bad);
        assert!(st.card_pictures.is_empty());
        assert_eq!(st.own_pictures.keys().collect::<Vec<_>>(), ["mira"]);
    }

    /// 2.48: a phone's page keeps its view and "songs only"; nothing is written before a change,
    /// and a view that is none is not taken.
    #[test]
    fn the_phone_page_248() {
        let mut st = PlayerState::default();
        assert_eq!((st.phone_view.as_str(), st.phone_songs_only), ("artists", false));
        assert!(!st.to_json().as_object().unwrap().iter().any(|(k, _)| k.starts_with("phone_")));
        (st.phone_view, st.phone_songs_only) = ("albums".into(), true);
        let back = PlayerState::from_json(&st.to_json());
        assert_eq!((back.phone_view.as_str(), back.phone_songs_only), ("albums", true));
        let bad = crate::json::parse(r#"{"phone_view": "genres", "phone_songs_only": 1}"#).unwrap();
        let st = PlayerState::from_json(&bad);
        assert_eq!((st.phone_view.as_str(), st.phone_songs_only), ("artists", false));
    }

    /// 2.35: the Albums and Artists pages' card orders are kept in player.json, only orders
    /// of the page are taken, and nothing is written before one was chosen.
    #[test]
    fn card_orders_235() {
        assert_eq!(clean_card_order("albums", "year:desc"), Some("year:desc".into()));
        assert_eq!(clean_card_order("albums", " songs "), Some("songs".into()));
        assert_eq!(clean_card_order("artists", "albums"), Some("albums".into()));
        assert_eq!(clean_card_order("composers", "plays:desc"), Some("plays:desc".into())); // 2.61
        for (page, bad) in [("albums", "name"), ("artists", "year"), ("genres", "songs"), ("albums", "desc"), ("albums", "")] {
            assert_eq!(clean_card_order(page, bad), None, "{page} {bad}");
        }
        let mut st = PlayerState::default();
        assert!(!st.to_json().as_object().unwrap().iter().any(|(k, _)| k == "card_order"), "written only once chosen");
        st.card_order.insert("albums".into(), "year:desc".into());
        st.card_order.insert("artists".into(), "songs:desc".into());
        let back = PlayerState::from_json(&st.to_json());
        assert_eq!(back.card_order, st.card_order);
        let data = crate::json::parse(r#"{"card_order": {"albums": "plays", "artists": "year", "genres": "songs"}}"#).unwrap();
        let st = PlayerState::from_json(&data);
        assert_eq!(st.card_order.len(), 1);
        assert_eq!(st.card_order.get("albums").map(String::as_str), Some("plays"));
    }
}
