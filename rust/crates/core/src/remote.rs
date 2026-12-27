//! A paired remote between copies of this app on the local network (2.13, issue #13 item 10,
//! the third batch): one copy controls what another one plays, as foobar2000 lets a copy be
//! controlled from elsewhere.
//!
//! * The player that is controlled runs [`Server`] while its setting `remote_control` is on:
//!   a small HTTP server on TCP 52101 (any free port when that one is taken) that answers the
//!   local network only and is found by SSDP as a [`REMOTE_PLAYER`] device.  A [`Hub`] sits
//!   between the server and the app: the app tells it what it plays ([`Hub::set_status`]) and
//!   which songs its library holds ([`Hub::set_songs`]), and takes the commands the server
//!   received ([`Hub::take_commands`]).
//! * Pairing: the controlled player shows a six-digit code ([`Hub::new_code`]), valid for ten
//!   minutes and dropped after five wrong tries.  The other copy sends it with [`pair`] and
//!   gets a token of 32 random bytes, which every later request carries
//!   (`Authorization: Bearer …`).  The controlled player keeps only the token's SHA-256
//!   ([`Paired`]), so a copy of its files cannot be used to control it.
//! * Songs are named by `netshare::song_hash()` of their path, never by a path or a file name.
//! * The controlling copy uses [`find_players`], [`describe`], [`pair`], [`status`],
//!   [`command`], [`search`] and [`cover`].  Nothing here leaves the local network, and no
//!   proxy is used.
//! * 2.29 (issue #13 item 26, a phone as a remote): the server also answers `/` with a page
//!   for a phone's browser ([`page_html`], `remote_page.html`), which pairs with the same code
//!   and then uses the same requests as another copy: `/status`, `/command`, `/search` and
//!   `/cover/`.  Its texts are the app's, in the app's language ([`Hub::set_page_texts`]); the
//!   page loads nothing from anywhere else.
//! * 2.53: `/play-on` takes the songs of a paired copy that plays them here (`playthere`): the
//!   hub keeps the orders for the app ([`Hub::take_play_on`]) and what the app says about them
//!   ([`Hub::set_report`]); [`play_on`] and [`play_on_report`] are the other copy's side.
//! * 2.55.1: `/lyrics/<code>` gives a song's lyrics to a paired copy ([`lyrics`]), which plays
//!   the song but cannot read the files next to it.
//! * 2.60: `/addon/<id>` is the remote of an add-on that runs here (`addonremote`): the add-on
//!   draws it for the device that asks ([`addon`]).  `/status` names those there are.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::addonremote::{self, Ask, Offered, Reply};
use crate::json::{self, Obj, Value};
use crate::musiclib::Track;
use crate::netshare::{self, Request};
use crate::playerstate::PlayerState;
use crate::playthere::Trouble;
use crate::textmatch;
use crate::upnp::{self, SSDP_ADDR, SSDP_PORT};

/// The device type the controlled player is found by.
pub const REMOTE_PLAYER: &str = "urn:schemas-su2h1:device:RemotePlayer:1";
/// 2.43: the words of the description's `modelDescription`: whether paired computers may control
/// the player or use its library now, and whether it receives songs from them (`transfer`).
const CONTROLLED: &str = "controlled";
const RECEIVES: &str = "receives-songs";
/// The TCP port asked for first (the library is shared on `netshare::DEFAULT_PORT`, one lower).
pub const DEFAULT_PORT: u16 = 52101;
/// How long a pairing code can be typed.
pub const CODE_VALID: Duration = Duration::from_secs(600);
/// Wrong codes before the code is dropped.
pub const MAX_TRIES: u32 = 5;
/// At most this many songs and albums answer a search, and songs of Up Next are sent.
pub const MAX_SONGS: usize = 50;
pub const MAX_ALBUMS: usize = 20;
pub const MAX_UP_NEXT: usize = 50;
/// At most this many songs in one Play, Play Next or Add to Queue.
pub const MAX_CODES: usize = 2000;
const MAX_CONNECTIONS: usize = 8;
/// 2.60: the side of a cover in a list (pixels), which many of them are loaded for.
pub const SMALL_COVER: u32 = 128;
const TIMEOUT: Duration = Duration::from_secs(5);
/// ... and by one behind a door of `link`: the connection to it may have to be made first.
const TIMEOUT_LINK: Duration = Duration::from_secs(45);
/// A library is never longer than this (unpacked).
const MAX_LIBRARY: u64 = 1 << 30;

/// The sentences of this module that the app shows (each has its Japanese).
pub const NOT_PAIRED: &str = "This computer is not paired with that player, or the pairing was removed there.";
pub const NO_CODE: &str = "That player shows no pairing code now. On it, choose Pair a Computer… in Settings → Network, then type the code it shows.";
pub const WRONG_CODE: &str = "The code is not right. Type the six digits the other player shows.";
pub const NOT_A_PLAYER: &str = "That address is not a player that can be controlled.";
pub const NO_SUCH_SONG: &str = "That song is no longer in the other player's library.";
pub const BAD_REQUEST: &str = "The other player did not understand the request.";
/// 2.16: the server also runs while only the library is offered to paired computers.
pub const NOT_CONTROLLED: &str = "That player does not let paired computers control it now. On it, turn on Settings → Network → Let paired computers control this player.";
pub const SENTENCES: [&str; 9] =
    [NOT_PAIRED, NO_CODE, WRONG_CODE, NOT_A_PLAYER, NO_SUCH_SONG, BAD_REQUEST, NOT_CONTROLLED, addonremote::NOT_THERE, addonremote::SILENT];

/// 2.29: the page for a phone's browser (`/`); `__LANG__` and `__TEXTS__` are filled in by
/// [`page_html`].
const PAGE: &str = include_str!("remote_page.html");
/// 2.29: every text the phone's page shows (besides [`SENTENCES`], which the server answers
/// with): the app translates each one ([`Hub::set_page_texts`]).
pub const PAGE_TEXTS: [&str; 32] = [
    "Pair this phone",
    "On the computer, open Settings → Network, choose Pair a Computer… and type the six digits it shows here.",
    "Pairing code",
    "Pair",
    "Forget This Player",
    "Android phone",
    "Phone",
    "Nothing is playing.",
    "Play",
    "Pause",
    "Previous",
    "Next",
    "Position",
    "Volume",
    "The volume is set on the amplifier or DAC there (bit-perfect playback).",
    "Up Next",
    "Nothing comes next.",
    "And {n} more",
    "Search",
    "Search the library",
    "No song or album matches.",
    "Albums",
    "Songs",
    "Play Next",
    "Add to Queue",
    "Playing.",
    "Plays next.",
    "Added to the queue.",
    "Not connected to the player. Trying again…",
    "This phone is no longer paired with the player. Pair it again.",
    "Universal Music Player",
    "Player", // 2.60: beside the add-ons with a remote
];

/// 2.29: the phone's page with `texts` (English text → the text shown) in the language `lang`
/// ("en", "ja").
pub fn page_html(lang: &str, texts: &[(String, String)]) -> String {
    let mut o = Obj::new();
    for (en, shown) in texts {
        o = o.put(en.as_str(), shown.as_str());
    }
    // (inside a <script>: "</" must not end it)
    let json = json::dumps(&o.build(), json::Style::COMPACT).replace("</", "<\\/");
    let lang: String = lang.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(16).collect();
    PAGE.replace("__LANG__", if lang.is_empty() { "en" } else { &lang }).replace("__TEXTS__", &json)
}

// ------------------------------------------------------------------ the data ---

/// A song as the other copy sees it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub code: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub length: f64,
}

impl Song {
    pub fn of(t: &Track) -> Song {
        Song {
            code: netshare::song_hash(&t.path),
            title: t.display_title(),
            artist: if t.artist.is_empty() { t.album_artist.clone() } else { t.artist.clone() },
            album: t.album.clone(),
            length: t.duration,
        }
    }

    fn to_json(&self) -> Value {
        Obj::new()
            .put("code", self.code.as_str())
            .put("title", self.title.as_str())
            .put("artist", self.artist.as_str())
            .put("album", self.album.as_str())
            .put("length", self.length)
            .build()
    }

    fn from_json(v: &Value) -> Option<Song> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let code = s("code");
        if code.is_empty() {
            return None;
        }
        Some(Song { code, title: s("title"), artist: s("artist"), album: s("album"), length: v.get("length").and_then(Value::as_f64).unwrap_or(0.0) })
    }
}

/// What the controlled player is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// the player's name (as other devices show it)
    pub name: String,
    pub song: Option<Song>,
    pub playing: bool,
    /// seconds into the song
    pub position: f64,
    /// 0..1
    pub volume: f64,
    /// the volume is set on the amplifier or DAC there (bit-perfect playback)
    pub volume_fixed: bool,
    /// the songs to come, at most `MAX_UP_NEXT`
    pub up_next: Vec<Song>,
    /// how many songs come in all
    pub up_next_count: usize,
    /// 2.60: the add-ons there that have a remote
    pub addons: Vec<Offered>,
}

impl Status {
    pub fn to_json(&self) -> String {
        let v = Obj::new()
            .put("name", self.name.as_str())
            .put("song", self.song.as_ref().map(Song::to_json).unwrap_or(Value::Null))
            .put("playing", self.playing)
            .put("position", self.position)
            .put("volume", self.volume)
            .put("volume_fixed", self.volume_fixed)
            .put("up_next", Value::Array(self.up_next.iter().map(Song::to_json).collect()))
            .put("up_next_count", self.up_next_count as i64)
            .put_if("addons", !self.addons.is_empty(), || Value::Array(self.addons.iter().map(Offered::to_json).collect()))
            .build();
        json::dumps(&v, json::Style::COMPACT)
    }

    pub fn from_json(text: &str) -> Option<Status> {
        let v = json::parse(text).ok()?;
        v.as_object()?;
        let f = |k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        let b = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
        let up_next: Vec<Song> = v.get("up_next").and_then(Value::as_array).map(|a| a.iter().filter_map(Song::from_json).collect()).unwrap_or_default();
        Some(Status {
            name: v.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            song: v.get("song").and_then(Song::from_json),
            playing: b("playing"),
            position: f("position").max(0.0),
            volume: f("volume").clamp(0.0, 1.0),
            volume_fixed: b("volume_fixed"),
            up_next_count: v.get("up_next_count").and_then(Value::as_i64).map(|n| n.max(0) as usize).unwrap_or(up_next.len()),
            up_next,
            addons: Offered::list(v.get("addons")),
        })
    }
}

/// What the other copy asks the controlled player to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    PlayPause,
    Next,
    Previous,
    /// to this many seconds into the song
    Seek(f64),
    /// 0..1
    Volume(f64),
    /// play song `index` of Up Next now
    Jump(usize),
    /// take song `index` out of Up Next
    Remove(usize),
    /// play these songs (codes) from song `start`, as "Playing from `name`"
    Play { codes: Vec<String>, start: usize, name: String },
    PlayNext(Vec<String>),
    AddToQueue(Vec<String>),
}

impl Command {
    pub fn to_json(&self) -> String {
        let codes = |c: &[String]| Value::Array(c.iter().cloned().map(Value::Str).collect());
        let v = match self {
            Command::PlayPause => Obj::new().put("do", "play_pause"),
            Command::Next => Obj::new().put("do", "next"),
            Command::Previous => Obj::new().put("do", "previous"),
            Command::Seek(s) => Obj::new().put("do", "seek").put("seconds", *s),
            Command::Volume(v) => Obj::new().put("do", "volume").put("value", *v),
            Command::Jump(i) => Obj::new().put("do", "jump").put("index", *i as i64),
            Command::Remove(i) => Obj::new().put("do", "remove").put("index", *i as i64),
            Command::Play { codes: c, start, name } => {
                Obj::new().put("do", "play").put("codes", codes(c)).put("start", *start as i64).put("name", name.as_str())
            }
            Command::PlayNext(c) => Obj::new().put("do", "play_next").put("codes", codes(c)),
            Command::AddToQueue(c) => Obj::new().put("do", "add").put("codes", codes(c)),
        };
        json::dumps(&v.build(), json::Style::COMPACT)
    }

    /// A command as the server received it; None for anything it does not know.
    pub fn from_json(text: &str) -> Option<Command> {
        let v = json::parse(text).ok()?;
        let num = |k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite());
        let index = |k: &str| v.get(k).and_then(Value::as_i64).filter(|i| *i >= 0).map(|i| i as usize);
        let codes = || -> Option<Vec<String>> {
            let list: Vec<String> = v.get("codes")?.as_array()?.iter().filter_map(|c| c.as_str()).filter(|c| is_code(c)).map(str::to_string).collect();
            (!list.is_empty() && list.len() <= MAX_CODES).then_some(list)
        };
        Some(match v.get("do")?.as_str()? {
            "play_pause" => Command::PlayPause,
            "next" => Command::Next,
            "previous" => Command::Previous,
            "seek" => Command::Seek(num("seconds")?.max(0.0)),
            "volume" => Command::Volume(num("value")?.clamp(0.0, 1.0)),
            "jump" => Command::Jump(index("index")?),
            "remove" => Command::Remove(index("index")?),
            "play" => {
                let codes = codes()?;
                let start = index("start").unwrap_or(0).min(codes.len() - 1);
                let name: String = v.get("name").and_then(Value::as_str).unwrap_or("").chars().take(200).collect();
                Command::Play { codes, start, name }
            }
            "play_next" => Command::PlayNext(codes()?),
            "add" => Command::AddToQueue(codes()?),
            _ => return None,
        })
    }

    /// The song codes the command names.
    pub fn codes(&self) -> &[String] {
        match self {
            Command::Play { codes, .. } | Command::PlayNext(codes) | Command::AddToQueue(codes) => codes,
            _ => &[],
        }
    }
}

/// Whether `c` looks like a song code (`song_hash()`: hexadecimal digits).
pub(crate) fn is_code(c: &str) -> bool {
    !c.is_empty() && c.len() <= 64 && c.bytes().all(|b| b.is_ascii_hexdigit())
}

/// An album found by a search: its songs in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Album {
    pub title: String,
    pub artist: String,
    pub codes: Vec<String>,
}

/// What a search found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub songs: Vec<Song>,
    pub albums: Vec<Album>,
}

impl Found {
    fn to_json(&self) -> String {
        let albums = self
            .albums
            .iter()
            .map(|a| {
                Obj::new()
                    .put("title", a.title.as_str())
                    .put("artist", a.artist.as_str())
                    .put("codes", Value::Array(a.codes.iter().cloned().map(Value::Str).collect()))
                    .build()
            })
            .collect();
        let v = Obj::new().put("songs", Value::Array(self.songs.iter().map(Song::to_json).collect())).put("albums", Value::Array(albums)).build();
        json::dumps(&v, json::Style::COMPACT)
    }

    fn from_json(text: &str) -> Option<Found> {
        let v = json::parse(text).ok()?;
        let songs = v.get("songs")?.as_array()?.iter().filter_map(Song::from_json).collect();
        let albums = v
            .get("albums")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|x| Album {
                        title: x.get("title").and_then(Value::as_str).unwrap_or("").to_string(),
                        artist: x.get("artist").and_then(Value::as_str).unwrap_or("").to_string(),
                        codes: x.get("codes").and_then(Value::as_array).map(|c| c.iter().filter_map(|c| c.as_str()).map(str::to_string).collect()).unwrap_or_default(),
                    })
                    .filter(|a| !a.codes.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        Some(Found { songs, albums })
    }
}

/// The songs of the controlled player's library, for searches and to turn codes into paths
/// (made in a thread after the library changed).
#[derive(Default)]
pub struct Songs {
    songs: Vec<(Song, String, String)>,
    /// 2.16: the library's songs themselves, for the connected library
    tracks: Vec<Track>,
    by_code: HashMap<String, usize>,
    albums: Vec<(Album, String)>,
    /// 2.60: the songs by title (their places among `tracks`), each with what a search compares,
    /// and those found last (`find()`)
    titles: Vec<(usize, String)>,
    found: Mutex<Option<(String, Arc<Vec<usize>>)>>,
}

/// What a search compares: lower case, without the differences of width (NFKC).
fn folded(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    text.nfkc().collect::<String>().to_lowercase()
}

impl Songs {
    pub fn new(tracks: &[Track]) -> Songs {
        let mut songs = Vec::with_capacity(tracks.len());
        let mut by_code = HashMap::with_capacity(tracks.len());
        // per song: its place on its album, and its album's artist
        let mut keys: Vec<(i64, i64, String)> = Vec::with_capacity(tracks.len());
        let mut artists: Vec<String> = Vec::with_capacity(tracks.len());
        let mut groups: HashMap<(String, String), Vec<usize>> = HashMap::new();
        let mut order: Vec<(String, String)> = vec![];
        let mut titles: Vec<(String, usize, String)> = Vec::with_capacity(tracks.len());
        for (at, t) in tracks.iter().enumerate() {
            let song = Song::of(t);
            if by_code.contains_key(&song.code) {
                continue;
            }
            let title = t.display_title();
            let text = textmatch::fold_fields(&[&title, &t.artist, &t.album, &t.album_artist]);
            titles.push((title.to_lowercase(), at, text));
            let i = songs.len();
            by_code.insert(song.code.clone(), i);
            let artist = if t.album_artist.is_empty() { t.artist.clone() } else { t.album_artist.clone() };
            if !t.album.is_empty() {
                let key = (folded(&artist), folded(&t.album));
                let list = groups.entry(key.clone()).or_default();
                if list.is_empty() {
                    order.push(key);
                }
                list.push(i);
            }
            keys.push((t.disc, t.track, song.title.to_lowercase()));
            artists.push(artist);
            let text = folded(&format!("{} {} {}", song.title, song.artist, song.album));
            songs.push((song, t.path.clone(), text));
        }
        let mut albums = Vec::with_capacity(order.len());
        for key in order {
            let mut list = groups.remove(&key).unwrap_or_default();
            list.sort_by(|a, b| keys[*a].cmp(&keys[*b]));
            let first = list[0];
            let album = Album { title: songs[first].0.album.clone(), artist: artists[first].clone(), codes: list.iter().map(|i| songs[*i].0.code.clone()).collect() };
            let text = folded(&format!("{} {}", album.title, album.artist));
            albums.push((album, text));
        }
        titles.sort_by(|a, b| (&a.0, &tracks[a.1].path).cmp(&(&b.0, &tracks[b.1].path)));
        let titles = titles.into_iter().map(|(_, at, text)| (at, text)).collect();
        Songs { songs, by_code, albums, tracks: tracks.to_vec(), titles, found: Mutex::new(None) }
    }

    /// 2.60: the songs that hold every word of `query`, by title, as the player's own list of songs
    /// has them: how many there are, and `count` of them from the one at `from` on.
    pub fn find(&self, query: &str, from: usize, count: usize) -> (usize, Vec<&Track>) {
        let mut last = self.found.lock().unwrap_or_else(|e| e.into_inner());
        let found = match last.as_ref().filter(|(q, _)| q == query) {
            Some((_, found)) => found.clone(),
            None => {
                let q = textmatch::Query::new(query);
                let found: Arc<Vec<usize>> = Arc::new(self.titles.iter().filter(|(_, text)| q.matches_folded(text)).map(|(at, _)| *at).collect());
                *last = Some((query.to_string(), found.clone()));
                found
            }
        };
        (found.len(), found.iter().skip(from).take(count).map(|at| &self.tracks[*at]).collect())
    }

    /// The library's songs (2.16, the connected library).
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    pub fn len(&self) -> usize {
        self.songs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.songs.is_empty()
    }

    /// The path of the song with code `code`.
    pub fn path_of(&self, code: &str) -> Option<&str> {
        self.by_code.get(code).map(|i| self.songs[*i].1.as_str())
    }

    /// The songs and albums whose names hold every word of `query` (case and width ignored).
    pub fn search(&self, query: &str) -> Found {
        let words: Vec<String> = folded(query).split_whitespace().map(str::to_string).collect();
        if words.is_empty() {
            return Found::default();
        }
        let hit = |text: &str| words.iter().all(|w| text.contains(w.as_str()));
        Found {
            songs: self.songs.iter().filter(|(_, _, t)| hit(t)).take(MAX_SONGS).map(|(s, _, _)| s.clone()).collect(),
            albums: self.albums.iter().filter(|(_, t)| hit(t)).take(MAX_ALBUMS).map(|(a, _)| a.clone()).collect(),
        }
    }
}

/// A device paired with the controlled player.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paired {
    /// the name it gave
    pub name: String,
    /// its id (its device id), so that pairing again replaces the old pairing
    pub id: String,
    /// SHA-256 (hex) of its token
    pub token_hash: String,
    /// the day it was paired (YYYY-MM-DD)
    pub since: String,
    /// its public key (`link`), when it comes in from any network ("": only the local one)
    pub key: String,
}

impl Paired {
    pub fn to_json(&self) -> Value {
        Obj::new()
            .put("name", self.name.as_str())
            .put("id", self.id.as_str())
            .put("token_hash", self.token_hash.as_str())
            .put("since", self.since.as_str())
            .put_if("key", !self.key.is_empty(), || self.key.as_str().into())
            .build()
    }

    pub fn from_json(v: &Value) -> Option<Paired> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let p = Paired { name: s("name"), id: s("id"), token_hash: s("token_hash"), since: s("since"), key: link_key(v) };
        (p.token_hash.len() == 64 && p.token_hash.bytes().all(|b| b.is_ascii_hexdigit()) && !p.id.is_empty()).then_some(p)
    }
}

/// A player this copy is paired with (the controlling side).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    /// its name when it was last seen
    pub name: String,
    /// where its description is
    pub location: String,
    pub udn: String,
    pub token: String,
    /// 2.43: a phone that receives songs (listed under Phones on the Network page)
    pub phone: bool,
    /// its public key (`link`), when it is reached from any network: `location` is then the door
    /// to it on this device ("": it is reached on the local network)
    pub key: String,
    /// 2.58: the profile of that computer chosen on this device ("": the one in use there)
    pub profile: String,
    /// Android 1.12: what a phone has pinned to Home, and taken off it, while it uses that
    /// computer's library
    pub home: Home,
    /// Android 1.13: the song of that computer (its code) that was paused when a phone left its
    /// library by itself, and at which second
    pub paused: Option<(String, f64)>,
    /// Android 1.14: its library was the last one used
    pub last: bool,
    /// 2.60: its add-ons with a remote (`addonremote`), as it named them last (`open` is not kept)
    pub addons: Vec<Offered>,
}

/// Android 1.12: the part of a phone's state that is Home's (`PlayerState::home_pins` and
/// `home_removed`).  The songs of a paired computer are named by their code there, because their
/// addresses change.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Home {
    pub pins: Vec<String>,
    pub removed: Vec<(String, f64)>,
}

impl Home {
    pub fn of(state: &PlayerState) -> Home {
        Home { pins: state.home_pins.clone(), removed: state.home_removed.clone() }
    }

    /// Puts it into `state` in place of its own.
    pub fn put_into(&self, state: &mut PlayerState) {
        state.home_pins = self.pins.clone();
        state.home_removed = self.removed.clone();
    }

    /// With every song's name turned into another one by `name` (None: it stays as it is, for a
    /// song that is not there now).
    fn renamed(&self, name: impl Fn(&str) -> Option<String>) -> Home {
        let item = |i: &String| i.strip_prefix("song:").and_then(&name).map_or_else(|| i.clone(), |n| format!("song:{n}"));
        Home { pins: self.pins.iter().map(item).collect(), removed: self.removed.iter().map(|(i, t)| (item(i), *t)).collect() }
    }

    /// Its songs by code, as it is kept.
    pub fn by_code(&self) -> Home {
        self.renamed(crate::connlib::code_of_url)
    }

    /// Its songs by the address each has among `tracks` now.
    pub fn by_address(&self, tracks: &[Track]) -> Home {
        if self.pins.is_empty() && self.removed.is_empty() {
            return Home::default();
        }
        let at: HashMap<String, &str> = tracks.iter().filter_map(|t| Some((crate::connlib::code_of_url(&t.path)?, t.path.as_str()))).collect();
        self.by_code().renamed(|code| at.get(code).map(|p| p.to_string()))
    }

    fn to_json(&self) -> Value {
        // (as player.json has a phone's own)
        let mut st = PlayerState::default();
        self.put_into(&mut st);
        Obj::new().put("home_pins", st.home_pins_json()).put("home_removed", st.home_removed_json()).build()
    }

    fn from_json(v: Option<&Value>) -> Home {
        let mut st = PlayerState::default();
        if let Some(v) = v {
            st.home_from(v);
        }
        Home::of(&st)
    }
}

/// The key of a pairing, when it has one that can be used.
fn link_key(v: &Value) -> String {
    v.get("key").and_then(Value::as_str).filter(|k| crate::link::is_key(k)).unwrap_or("").to_string()
}

impl Link {
    /// "http://host:port", where its requests go.
    pub fn base(&self) -> String {
        match upnp::split_url(&self.location) {
            Some((host, port, _)) if host.contains(':') => format!("http://[{host}]:{port}"),
            Some((host, port, _)) => format!("http://{host}:{port}"),
            None => String::new(),
        }
    }

    pub fn to_json(&self) -> Value {
        Obj::new()
            .put("name", self.name.as_str())
            .put("location", self.location.as_str())
            .put("udn", self.udn.as_str())
            .put("token", self.token.as_str())
            .put_if("phone", self.phone, || Value::Bool(true))
            .put_if("key", !self.key.is_empty(), || self.key.as_str().into())
            .put_if("profile", !self.profile.is_empty(), || self.profile.as_str().into())
            .put_if("home", self.home != Home::default(), || self.home.to_json())
            .put_if("last", self.last, || Value::Bool(true))
            .put_if("addons", !self.addons.is_empty(), || Value::Array(self.addons.iter().map(|a| Offered { open: false, ..a.clone() }.to_json()).collect()))
            .put_if("paused", self.paused.is_some(), || {
                let (song, at) = self.paused.clone().unwrap_or_default();
                Obj::new().put("song", song).put("position", at).build()
            })
            .build()
    }

    pub fn from_json(v: &Value) -> Option<Link> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let phone = v.get("phone").and_then(Value::as_bool).unwrap_or(false);
        let l = Link { name: s("name"), location: s("location"), udn: s("udn"), token: s("token"), phone, key: link_key(v), profile: s("profile"), home: Home::from_json(v.get("home")), paused: paused_of(v.get("paused")), last: v.get("last").and_then(Value::as_bool).unwrap_or(false), addons: Offered::list(v.get("addons")) };
        (upnp::is_local_url(&l.location) && l.token.len() == 64).then_some(l)
    }
}

/// `Link::paused` in player.json.
fn paused_of(v: Option<&Value>) -> Option<(String, f64)> {
    let song = v?.get("song")?.as_str().filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric()))?;
    let at = v?.get("position").and_then(Value::as_f64).filter(|p| p.is_finite()).unwrap_or(0.0).max(0.0);
    Some((song.to_string(), at))
}

/// What happened on the server that the app shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// a device was paired (the app saves the list)
    Paired(Paired),
    /// too many wrong codes were typed: the code was dropped
    CodeDropped,
}

struct Code {
    digits: String,
    until: Instant,
    tries: u32,
}

/// Between the server and the app of the controlled player.
pub struct Hub {
    name: RwLock<String>,
    status: RwLock<Status>,
    commands: Mutex<Vec<Command>>,
    songs: RwLock<Arc<Songs>>,
    code: Mutex<Option<Code>>,
    paired: RwLock<Vec<Paired>>,
    events: Mutex<Vec<Event>>,
    waker: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    /// 2.16: whether paired computers may control the player (`remote_control`)
    control: AtomicBool,
    /// 2.53: the library is shared, but not read yet
    opening: AtomicBool,
    /// 2.16: the library offered to paired computers (None: not offered)
    offer: RwLock<Option<Offer>>,
    /// 2.55: ... only to those that come in through `link`
    linked_only: AtomicBool,
    /// 2.16: the changes paired computers made to the library, and (2.58) to whose lists
    changes: Mutex<Vec<(String, Vec<crate::connlib::Change>)>>,
    /// 2.29: the phone's page, made by `page_html()` with the app's texts
    page: RwLock<String>,
    /// 2.43: songs, playlists and marks a paired computer sends (`receive_songs`)
    inbox: crate::transfer::Inbox,
    /// 2.53: songs of a paired copy to play here, and what the app says about them (`playthere`)
    play_on: Mutex<Vec<crate::playthere::Received>>,
    report: RwLock<(crate::playthere::Report, Option<Instant>)>,
    /// 2.53: when that copy last asked or ordered something
    heard: Mutex<Option<Instant>>,
    /// 2.60: the add-ons, for the remotes of those that have one
    addons: RwLock<Option<Arc<crate::addons::Bridge>>>,
    /// 2.59.1: a paired device asked for the library
    library_asked: AtomicBool,
}

/// 2.16: what the player offers paired computers of its library (`share_library` on).
#[derive(Clone, Debug, Default)]
pub struct Offer {
    /// changes whenever the songs, the data or the history change
    pub generation: u64,
    /// the port the songs are streamed from (`netshare`)
    pub media_port: u16,
    pub data: crate::connlib::Data,
    /// the play history's database (None: the app's)
    pub history: Option<std::path::PathBuf>,
    /// 2.58: each song's mood as this player shows it, and as the analysis found it (None: they
    /// are not told)
    pub moods: Option<[Arc<HashMap<String, crate::moods::Mood>>; 2]>,
    /// 2.58: this computer's profiles (none: they are off), and the one in use, whose `data` this is
    pub profiles: Vec<crate::profiles::Profile>,
    pub profile: String,
    /// 2.59.1: the songs marked instrumental (None: they are still being read)
    pub instrumental: Option<Arc<HashSet<String>>>,
    /// 2.58: changes whenever the songs, their analysis or their instrumental marks change
    pub songs_generation: u64,
}

impl PartialEq for Offer {
    fn eq(&self, o: &Offer) -> bool {
        let moods = match (&self.moods, &o.moods) {
            (Some(a), Some(b)) => a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b)),
            (a, b) => a.is_none() && b.is_none(),
        };
        moods
            && (self.generation, self.songs_generation, self.media_port) == (o.generation, o.songs_generation, o.media_port)
            && (&self.data, &self.history, &self.profiles, &self.profile) == (&o.data, &o.history, &o.profiles, &o.profile)
    }
}

/// A generation as JSON readers of every kind keep it exactly (below 2^53).
pub fn generation(h: impl std::hash::Hasher) -> u64 {
    h.finish() & ((1 << 53) - 1)
}

impl Hub {
    pub fn new(name: &str, paired: Vec<Paired>) -> Arc<Hub> {
        Arc::new(Hub {
            name: RwLock::new(name.to_string()),
            status: RwLock::new(Status::default()),
            commands: Mutex::new(vec![]),
            songs: RwLock::new(Arc::new(Songs::default())),
            code: Mutex::new(None),
            paired: RwLock::new(paired),
            events: Mutex::new(vec![]),
            waker: Mutex::new(None),
            control: AtomicBool::new(true),
            opening: AtomicBool::new(false),
            offer: RwLock::new(None),
            linked_only: AtomicBool::new(false),
            changes: Mutex::new(vec![]),
            page: RwLock::new(page_html("en", &[])),
            inbox: Default::default(),
            play_on: Mutex::new(vec![]),
            report: RwLock::new((Default::default(), None)),
            heard: Mutex::new(None),
            addons: RwLock::new(None),
            library_asked: AtomicBool::new(false),
        })
    }

    /// 2.60: the add-ons whose remotes paired devices can open.
    pub fn set_addons(&self, addons: Arc<crate::addons::Bridge>) {
        *self.addons.write().unwrap_or_else(|e| e.into_inner()) = Some(addons);
    }

    fn addons(&self) -> Option<Arc<crate::addons::Bridge>> {
        self.addons.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// 2.53: what a paired copy that plays here asked for since the last call, in order.
    pub fn take_play_on(&self) -> Vec<crate::playthere::Received> {
        std::mem::take(&mut *self.play_on.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// 2.53: how the songs a paired copy sent are doing, for its next question.
    pub fn set_report(&self, report: crate::playthere::Report) {
        *self.report.write().unwrap_or_else(|e| e.into_inner()) = (report, Some(Instant::now()));
    }

    /// The last report, its position moved on by the time since while a song plays (the window
    /// tells it a few times a second at most).
    pub fn report(&self) -> crate::playthere::Report {
        let (mut r, at) = self.report.read().unwrap_or_else(|e| e.into_inner()).clone();
        if let (crate::playthere::Doing::Playing, Some(at)) = (r.doing, at) {
            r.position += at.elapsed().as_secs_f64();
        }
        r
    }

    /// 2.53: how long ago the paired copy that plays here was heard (None: never).
    pub fn heard(&self) -> Option<Duration> {
        self.heard.lock().unwrap_or_else(|e| e.into_inner()).map(|t| t.elapsed())
    }

    /// 2.43: what paired computers send to this device.
    pub fn inbox(&self) -> &crate::transfer::Inbox {
        &self.inbox
    }

    /// 2.29: the texts of the phone's page in the app's language (`lang` as "en" or "ja"):
    /// each text of `PAGE_TEXTS` and `SENTENCES` with what the app shows for it.
    pub fn set_page_texts(&self, lang: &str, texts: Vec<(String, String)>) {
        *self.page.write().unwrap_or_else(|e| e.into_inner()) = page_html(lang, &texts);
    }

    /// 2.29: the phone's page as it is served.
    pub fn page(&self) -> String {
        self.page.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// 2.16: whether paired computers may control the player.
    pub fn set_control(&self, on: bool) {
        self.control.store(on, Ordering::Relaxed);
    }

    pub fn control(&self) -> bool {
        self.control.load(Ordering::Relaxed)
    }

    /// 2.53: whether the library, not offered yet, is about to be (the app has just started):
    /// a paired phone then asks again soon instead of saying that it is not shared.
    pub fn set_opening(&self, on: bool) {
        self.opening.store(on, Ordering::Relaxed);
    }

    /// Why no library is given to a paired computer now: its status and sentence.
    fn no_library(&self) -> (u16, &'static str) {
        if self.opening.load(Ordering::Relaxed) {
            (503, crate::connlib::OPENING)
        } else {
            (403, crate::connlib::NOT_SHARED)
        }
    }

    /// 2.16: the library offered to paired computers (None: not offered).
    pub fn set_offer(&self, offer: Option<Offer>) {
        *self.offer.write().unwrap_or_else(|e| e.into_inner()) = offer;
    }

    pub fn offer(&self) -> Option<Offer> {
        self.offer.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// 2.16: the library's changes paired computers sent since the last call, in order, and (2.58)
    /// the id of the profile whose lists they change ("": the one in use).
    pub fn take_changes(&self) -> Vec<(String, Vec<crate::connlib::Change>)> {
        std::mem::take(&mut *self.changes.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// 2.55: the library is offered only to the devices paired by a code of `link` (it is not
    /// shared on the local network).
    pub fn set_linked_only(&self, on: bool) {
        self.linked_only.store(on, Ordering::Relaxed);
    }

    /// 2.59.1: whether a paired device asked for the library since the app was started: only then
    /// are the songs' instrumental marks read for it.
    pub fn library_asked(&self) -> bool {
        self.library_asked.load(Ordering::Relaxed)
    }

    /// The library offered to the paired device `to`.
    fn offer_to(&self, to: Option<&Paired>) -> Option<Offer> {
        let its = !self.linked_only.load(Ordering::Relaxed) || to.is_some_and(|p| !p.key.is_empty());
        self.offer().filter(|_| its)
    }

    /// 2.16: the snapshot of the library for a paired computer; None when nothing is offered;
    /// `Ok(None)` when it has generation `since` already.  2.58: with the lists of the profile
    /// `whose` of this computer ("", or one that is not there: of the one in use).
    fn library(&self, to: Option<&Paired>, since: Option<u64>, whose: &str, have: &crate::connlib::Have) -> Option<Option<String>> {
        use crate::{connlib, moods, musiclib, profiles};
        let mut offer = self.offer_to(to)?;
        if !self.library_asked.swap(true, Ordering::Relaxed) {
            self.wake();
        }
        let file = offer.history.clone();
        let history = || musiclib::Library::open(file.as_deref()).ok();
        let other = offer.profiles.iter().find(|p| p.id == whose && p.id != offer.profile).map(|p| p.id.clone());
        let plays = if let Some(id) = other {
            let (lib, key) = (history(), profiles::plays_key(&id));
            let state = match profiles::peek_state(&id) {
                Err(()) if since.is_some() => return Some(None), // (its file is being written: later)
                state => state.unwrap_or_default(),
            };
            // (2.59: a song is an audiobook for every profile, as it is for the one in use)
            offer.data = connlib::Data { audiobooks: offer.data.audiobooks, ..connlib::Data::of(&state) };
            let mut h = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(&(offer.songs_generation, &id, lib.as_ref().map(|l| l.plays_mark(&key))), &mut h);
            offer.data.hash_into(&mut h);
            offer.generation = generation(h);
            if since == Some(offer.generation) {
                return Some(None);
            }
            if let Some([shown, analysed]) = &mut offer.moods {
                *shown = if state.song_moods.is_empty() { analysed.clone() } else { Arc::new(moods::with_choices(analysed, &state.song_moods, &state.own_moods)) };
            }
            offer.profile = id;
            lib.map(|l| l.plays_of(&key, 0.0, None))
        } else if since == Some(offer.generation) {
            return Some(None);
        } else {
            let whose = if offer.profile.is_empty() { profiles::plays_profile() } else { profiles::plays_key(&offer.profile) };
            history().map(|l| l.plays_of(&whose, 0.0, None))
        };
        let songs = self.songs();
        let mut snap = connlib::Snapshot::of(&self.name(), offer.generation, offer.media_port, songs.tracks(), &offer.data, &plays.unwrap_or_default());
        if let Some([shown, _]) = &offer.moods {
            snap = snap.with_moods(songs.tracks(), &offer.data, shown);
        }
        snap = snap.with_instrumental(songs.tracks(), offer.instrumental.as_deref());
        (snap.profiles, snap.profile) = (offer.profiles, offer.profile);
        Some(Some(snap.to_json_without(have)))
    }

    /// Called when a command or an event arrives (the app asks for a frame).
    pub fn set_waker(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
    }

    fn wake(&self) {
        if let Some(f) = self.waker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            f();
        }
    }

    pub fn set_name(&self, name: &str) {
        *self.name.write().unwrap_or_else(|e| e.into_inner()) = name.to_string();
    }

    pub fn name(&self) -> String {
        self.name.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_status(&self, status: Status) {
        *self.status.write().unwrap_or_else(|e| e.into_inner()) = status;
    }

    pub fn status(&self) -> Status {
        let mut s = self.status.read().unwrap_or_else(|e| e.into_inner()).clone();
        s.name = self.name();
        s.addons = self.addons().map(|a| a.remotes.offered()).unwrap_or_default();
        s
    }

    pub fn set_songs(&self, songs: Songs) {
        *self.songs.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(songs);
    }

    pub fn songs(&self) -> Arc<Songs> {
        self.songs.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The paths of `codes` (the songs of the library; the others are left out).
    pub fn paths_of(&self, codes: &[String]) -> Vec<String> {
        let songs = self.songs();
        codes.iter().filter_map(|c| songs.path_of(c).map(str::to_string)).collect()
    }

    fn push(&self, c: Command) {
        self.commands.lock().unwrap_or_else(|e| e.into_inner()).push(c);
        self.wake();
    }

    /// The commands received since the last call, in order.
    pub fn take_commands(&self) -> Vec<Command> {
        std::mem::take(&mut *self.commands.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn take_events(&self) -> Vec<Event> {
        std::mem::take(&mut *self.events.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Makes a new pairing code (six digits, for `CODE_VALID`) and returns it.
    pub fn new_code(&self) -> String {
        let n = u32::from_le_bytes(random::<4>()) % 1_000_000;
        let digits = format!("{n:06}");
        *self.code.lock().unwrap_or_else(|e| e.into_inner()) = Some(Code { digits: digits.clone(), until: Instant::now() + CODE_VALID, tries: 0 });
        digits
    }

    /// The code shown now and how long it is still valid (None: there is none).
    pub fn code(&self) -> Option<(String, Duration)> {
        let mut code = self.code.lock().unwrap_or_else(|e| e.into_inner());
        let left = code.as_ref().map(|c| c.until.saturating_duration_since(Instant::now()));
        match (code.as_ref(), left) {
            (Some(c), Some(l)) if !l.is_zero() => Some((c.digits.clone(), l)),
            _ => {
                *code = None;
                None
            }
        }
    }

    pub fn cancel_code(&self) {
        *self.code.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn paired(&self) -> Vec<Paired> {
        self.paired.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Removes the pairing with the device `id`: its token no longer works.
    pub fn forget(&self, id: &str) {
        self.paired.write().unwrap_or_else(|e| e.into_inner()).retain(|p| p.id != id);
    }

    /// A pairing request: the code typed, the device's name and id.  Ok(token) or the
    /// sentence it is refused with.
    fn pair(&self, typed: &str, name: &str, id: &str) -> Result<String, &'static str> {
        let mut code = self.code.lock().unwrap_or_else(|e| e.into_inner());
        let Some(c) = code.as_mut().filter(|c| Instant::now() < c.until) else {
            *code = None;
            return Err(NO_CODE);
        };
        let typed: String = typed.chars().filter(|ch| ch.is_ascii_digit()).collect();
        if typed != c.digits {
            c.tries += 1;
            if c.tries >= MAX_TRIES {
                *code = None;
                drop(code);
                self.events.lock().unwrap_or_else(|e| e.into_inner()).push(Event::CodeDropped);
                self.wake();
            }
            return Err(WRONG_CODE);
        }
        *code = None;
        drop(code);
        Ok(self.admit(name, id, ""))
    }

    /// Pairs the device with this name and id and returns its token.  `key`: its public key when
    /// it was paired by a code of `link` ("" on the local network).
    pub fn admit(&self, name: &str, id: &str, key: &str) -> String {
        let token = hex(&random::<32>());
        let name: String = name.trim().chars().filter(|c| !c.is_control()).take(80).collect();
        let id: String = id.trim().chars().filter(|c| !c.is_control()).take(120).collect();
        let id = if id.is_empty() { token_hash(&token)[..16].to_string() } else { id };
        let p = Paired { name: if name.is_empty() { "?".into() } else { name }, id, token_hash: token_hash(&token), since: chrono::Local::now().format("%Y-%m-%d").to_string(), key: key.to_string() };
        {
            let mut list = self.paired.write().unwrap_or_else(|e| e.into_inner());
            list.retain(|x| x.id != p.id);
            list.push(p.clone());
        }
        self.events.lock().unwrap_or_else(|e| e.into_inner()).push(Event::Paired(p));
        self.wake();
        token
    }

    /// The paired device a request comes from (its token), or None.
    fn sender(&self, req: &Request) -> Option<Paired> {
        let token = req.headers.get("authorization").and_then(|a| a.strip_prefix("Bearer ")).map(str::trim)?;
        if token.len() != 64 {
            return None;
        }
        let h = token_hash(token);
        self.paired.read().unwrap_or_else(|e| e.into_inner()).iter().find(|p| p.token_hash == h).cloned()
    }

    /// 2.43: the path of a song named by its code: one of the library, or one that arrived in
    /// this run and is not in the library yet.
    fn path_here(&self, code: &str) -> Option<String> {
        self.songs().path_of(code).map(str::to_string).or_else(|| self.inbox.path_of(code))
    }
}

pub(crate) fn random<const N: usize>() -> [u8; N] {
    use ring::rand::SecureRandom;
    let mut b = [0u8; N];
    if ring::rand::SystemRandom::new().fill(&mut b).is_err() {
        // no system randomness (never seen): the time and the process at least differ
        let d = ring::digest::digest(&ring::digest::SHA256, format!("{:?}|{}", Instant::now(), std::process::id()).as_bytes());
        for (i, x) in b.iter_mut().enumerate() {
            *x = d.as_ref()[i % 32];
        }
    }
    b
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 2.53: the name of a new Play On a paired computer (`playthere`).
pub fn new_session() -> String {
    hex(&random::<12>())
}

/// SHA-256 (hex) of a token: what the controlled player keeps.
pub fn token_hash(token: &str) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, token.as_bytes()).as_ref())
}

// ---------------------------------------------------------------- the server ---

/// How the server is started.
#[derive(Clone, Debug)]
pub struct Config {
    pub port: u16,
    pub ssdp_port: u16,
    pub announce: bool,
    pub udn: String,
    /// the folder covers are kept in (None: `covers::cache_dir()`)
    pub covers: Option<std::path::PathBuf>,
}

impl Default for Config {
    fn default() -> Config {
        let seed = format!("remote|{}|{}", netshare::computer_name(), crate::store::data_dir().display());
        Config { port: DEFAULT_PORT, ssdp_port: SSDP_PORT, announce: true, udn: netshare::udn_for(&seed), covers: None }
    }
}

struct Shared {
    hub: Arc<Hub>,
    udn: String,
    covers: Option<std::path::PathBuf>,
    stop: AtomicBool,
    active: AtomicUsize,
}

/// The controlled player's server; dropping it (or `stop()`) says goodbye and ends its threads.
pub struct Server {
    shared: Arc<Shared>,
    pub port: u16,
    /// whether other copies find it by themselves (false: UDP 1900 could not be opened)
    pub discoverable: bool,
    private: bool,
    ssdp_port: u16,
    announce: bool,
    threads: Vec<JoinHandle<()>>,
}

/// 2.53: where a phone's browser finds the page of the player at `ip`.
pub fn page_address(ip: IpAddr, port: u16) -> String {
    format!("http://{}/", SocketAddr::new(ip, port))
}

fn kinds(udn: &str) -> Vec<String> {
    vec!["upnp:rootdevice".into(), udn.to_string(), REMOTE_PLAYER.into()]
}

impl Server {
    /// Starts the server for `hub`.  An error is a sentence for the user.
    pub fn start(cfg: Config, hub: Arc<Hub>) -> Result<Server, String> {
        Server::start_as(cfg, hub, false)
    }

    /// 2.55: a server that answers only this computer itself and that nothing can find: for the
    /// devices that come in through `link`.
    pub fn start_private(cfg: Config, hub: Arc<Hub>) -> Result<Server, String> {
        Server::start_as(cfg, hub, true)
    }

    fn start_as(cfg: Config, hub: Arc<Hub>, private: bool) -> Result<Server, String> {
        let ip = if private { Ipv4Addr::LOCALHOST } else { Ipv4Addr::UNSPECIFIED };
        let listener = TcpListener::bind((ip, cfg.port))
            .or_else(|_| TcpListener::bind((ip, 0)))
            .map_err(|e| format!("Could not let other computers control this player: no network port could be opened ({e})."))?;
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(cfg.port);
        listener.set_nonblocking(true).map_err(|e| format!("Could not let other computers control this player ({e})."))?;
        let shared = Arc::new(Shared { hub, udn: cfg.udn.clone(), covers: cfg.covers.clone(), stop: AtomicBool::new(false), active: AtomicUsize::new(0) });
        let mut threads = vec![];
        let s = shared.clone();
        threads.push(std::thread::Builder::new().name("remote-http".into()).spawn(move || serve(listener, s)).map_err(|e| e.to_string())?);
        let ssdp = if private { Err(std::io::Error::other("private")) } else { netshare::ssdp_socket(cfg.ssdp_port) };
        let discoverable = ssdp.is_ok();
        match ssdp {
            Ok(sock) => {
                let s = shared.clone();
                let announce = cfg.announce;
                threads.push(
                    std::thread::Builder::new()
                        .name("remote-ssdp".into())
                        .spawn(move || netshare::ssdp_serve(sock, &s.stop, &s.udn, &kinds(&s.udn), port, "/description.xml", announce))
                        .map_err(|e| e.to_string())?,
                );
            }
            Err(_) if private => {}
            Err(e) => {
                crate::applog::warning("Remote", &format!("Other computers cannot find this player by themselves: UDP port {} could not be opened ({e}).", cfg.ssdp_port));
            }
        }
        Ok(Server { shared, port, discoverable, private, ssdp_port: cfg.ssdp_port, announce: cfg.announce, threads })
    }

    pub fn udn(&self) -> &str {
        &self.shared.udn
    }

    /// 2.55: whether only this computer itself is answered ([`Server::start_private`]).
    pub fn is_private(&self) -> bool {
        self.private
    }

    /// The address other computers reach it at, as the user can type it there (the port is
    /// left out when it is the default one).
    pub fn address(&self) -> String {
        let ip = netshare::local_ip_towards(SocketAddr::from((SSDP_ADDR, SSDP_PORT))).unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
        if self.port == DEFAULT_PORT {
            ip.to_string()
        } else {
            format!("{ip}:{}", self.port)
        }
    }

    /// 2.53: the address of the page for a phone's browser.  The port is always in it: a
    /// browser asks port 80 when an address names none (the user's report of 2026-12-25).
    pub fn page_address(&self) -> String {
        let ip = netshare::local_ip_towards(SocketAddr::from((SSDP_ADDR, SSDP_PORT))).unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
        page_address(ip, self.port)
    }

    pub fn stop(mut self) {
        self.halt();
    }

    fn halt(&mut self) {
        if self.shared.stop.swap(true, Ordering::SeqCst) {
            return;
        }
        if self.announce && self.discoverable {
            netshare::notify(&self.shared.udn, &kinds(&self.shared.udn), self.port, "/description.xml", "ssdp:byebye", self.ssdp_port);
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.halt();
    }
}

fn serve(listener: TcpListener, shared: Arc<Shared>) {
    while !shared.stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, peer)) => {
                if !upnp::is_local(peer.ip()) {
                    continue; // only the local network is answered
                }
                let _ = stream.set_nonblocking(false);
                if shared.active.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                    shared.active.fetch_sub(1, Ordering::SeqCst);
                    let mut s = stream;
                    let _ = netshare::respond(&mut s, 503, "Service Unavailable", &[], b"", false);
                    continue;
                }
                let s = shared.clone();
                let spawned = std::thread::Builder::new().name("remote-conn".into()).spawn(move || {
                    let _ = handle(stream, &s);
                    s.active.fetch_sub(1, Ordering::SeqCst);
                });
                if spawned.is_err() {
                    shared.active.fetch_sub(1, Ordering::SeqCst);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

fn send_json(stream: &mut TcpStream, code: u16, body: &str) -> std::io::Result<()> {
    let reason = match code {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        503 => "Service Unavailable",
        404 => "Not Found",
        _ => "Error",
    };
    netshare::respond(stream, code, reason, &[("Content-Type", "application/json; charset=utf-8".into()), ("Cache-Control", "no-store".into())], body.as_bytes(), false)
}

/// A large answer, small enough for a slow connection.
fn gzip(text: &str) -> std::io::Result<Vec<u8>> {
    let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
    z.write_all(text.as_bytes())?;
    z.finish()
}

/// An answer of any size, packed when the other side takes that.
fn send_packed(stream: &mut TcpStream, req: &Request, text: &str) -> std::io::Result<()> {
    if text.len() < 1000 || !req.headers.get("accept-encoding").is_some_and(|a| a.contains("gzip")) {
        return send_json(stream, 200, text);
    }
    let headers = [("Content-Type", "application/json; charset=utf-8".into()), ("Content-Encoding", "gzip".into()), ("Cache-Control", "no-store".into())];
    netshare::respond(stream, 200, "OK", &headers, &gzip(text)?, false)
}

fn error_json(sentence: &str) -> String {
    json::dumps(&Obj::new().put("error", sentence).build(), json::Style::COMPACT)
}

/// The value of `key` in a query string, percent-decoded.
pub fn query_value(target: &str, key: &str) -> String {
    let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if k == key {
            return percent_decode(v);
        }
    }
    String::new()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                Some(x) => {
                    out.push(x);
                    i += 2;
                }
                None => out.push(b'%'),
            },
            x => out.push(x),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn description(shared: &Shared) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<root xmlns=\"urn:schemas-upnp-org:device-1-0\">\
         <specVersion><major>1</major><minor>0</minor></specVersion><device>\
         <deviceType>{REMOTE_PLAYER}</deviceType><friendlyName>{}</friendlyName><manufacturer>SU2H1</manufacturer>\
         <manufacturerURL>{}</manufacturerURL><modelDescription>{}</modelDescription><modelName>{}</modelName><modelNumber>{}</modelNumber><modelURL>{}</modelURL>\
         <UDN>{}</UDN><serviceList></serviceList></device></root>",
        upnp::xml_escape(&shared.hub.name()),
        crate::PROJECT_URL,
        [(shared.hub.control() || shared.hub.offer().is_some(), CONTROLLED), (shared.hub.inbox.is_open(), RECEIVES)].iter().filter(|(on, _)| *on).map(|(_, w)| *w).collect::<Vec<_>>().join(" "),
        upnp::xml_escape(upnp::MODEL_NAME),
        crate::VERSION,
        crate::PROJECT_URL,
        upnp::xml_escape(&shared.udn)
    )
}

fn handle(mut stream: TcpStream, shared: &Shared) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    let Some((mut req, len, mut body)) = netshare::read_head(&stream)? else { return Ok(()) };
    let path = req.target.split('?').next().unwrap_or("").to_string();
    let hub = &shared.hub;
    let needs_token = matches!(path.as_str(), "/status" | "/command" | "/search" | "/library" | "/changes" | "/play-on") || ["/cover/", "/lyrics/", "/addon/"].iter().any(|p| path.starts_with(p));
    let transfer = path == "/transfer" || path.starts_with("/transfer/");
    let sender = if needs_token || transfer { hub.sender(&req) } else { None };
    if (needs_token || transfer) && sender.is_none() {
        return send_json(&mut stream, 401, &error_json(NOT_PAIRED));
    }
    // 2.43: a song is read piece by piece, so it goes on before the body is read
    let sender_name = sender.as_ref().map(|p| p.name.clone()).unwrap_or_default();
    if let Some(from) = sender.as_ref().filter(|_| transfer) {
        return handle_transfer(stream, hub, &from.name, req, len, body);
    }
    if netshare::read_body(&mut req, len, &mut body)?.is_none() {
        return Ok(());
    }
    // 2.16: the control needs `remote_control`; the library is answered on its own
    if (matches!(path.as_str(), "/status" | "/command" | "/search" | "/play-on") || path.starts_with("/addon/")) && !hub.control() {
        return send_json(&mut stream, 403, &error_json(NOT_CONTROLLED));
    }
    match (req.method.as_str(), path.as_str()) {
        // 2.29: the phone's page (no token: it pairs first); it loads nothing from elsewhere
        ("GET" | "HEAD", "/" | "/remote") => {
            let page = hub.page();
            let headers = [
                ("Content-Type", "text/html; charset=utf-8".to_string()),
                ("Cache-Control", "no-store".to_string()),
                ("X-Content-Type-Options", "nosniff".to_string()),
                ("Referrer-Policy", "no-referrer".to_string()),
                (
                    "Content-Security-Policy",
                    "default-src 'none'; connect-src 'self'; img-src 'self' blob:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'".to_string(),
                ),
            ];
            netshare::respond(&mut stream, 200, "OK", &headers, page.as_bytes(), req.method == "HEAD")
        }
        ("GET" | "HEAD", "/description.xml") => {
            netshare::respond(&mut stream, 200, "OK", &[("Content-Type", "text/xml; charset=\"utf-8\"".into())], description(shared).as_bytes(), req.method == "HEAD")
        }
        ("POST", "/pair") => {
            let v = json::parse(&String::from_utf8_lossy(&req.body)).unwrap_or(Value::Null);
            let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            match hub.pair(&s("code"), &s("name"), &s("id")) {
                Ok(token) => {
                    let body = Obj::new().put("token", token).put("name", hub.name()).put("id", shared.udn.as_str()).build();
                    send_json(&mut stream, 200, &json::dumps(&body, json::Style::COMPACT))
                }
                Err(why) => send_json(&mut stream, 403, &error_json(why)),
            }
        }
        ("GET", "/status") => send_json(&mut stream, 200, &hub.status().to_json()),
        ("POST", "/command") => match Command::from_json(&String::from_utf8_lossy(&req.body)) {
            Some(c) => {
                if !c.codes().is_empty() && hub.paths_of(c.codes()).is_empty() {
                    return send_json(&mut stream, 404, &error_json(NO_SUCH_SONG));
                }
                hub.push(c);
                send_json(&mut stream, 200, "{}")
            }
            None => send_json(&mut stream, 400, &error_json(BAD_REQUEST)),
        },
        ("GET", "/search") => {
            let q = query_value(&req.target, "q");
            send_json(&mut stream, 200, &hub.songs().search(&q).to_json())
        }
        // 2.53: the songs of a paired copy that plays them here (`playthere`)
        ("GET", "/play-on") => {
            *hub.heard.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
            send_json(&mut stream, 200, &hub.report().to_json())
        }
        ("POST", "/play-on") => {
            let Some(mut request) = crate::playthere::Request::from_json(&String::from_utf8_lossy(&req.body)) else {
                return send_json(&mut stream, 400, &error_json(BAD_REQUEST));
            };
            // 2.55: its own songs are fetched through the link it came in by
            if let Some(port) = req.headers.get(crate::link::PORT_HEADER).and_then(|p| p.parse::<u16>().ok()) {
                request.fetch_from(port);
            }
            *hub.heard.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
            let first = match &request.order {
                crate::playthere::Order::Load { items, .. } => items.first().map(|i| i.id),
                _ => None,
            };
            let songs = hub.songs();
            let received = crate::playthere::resolve(&sender_name, request, songs.tracks(), &|c| songs.path_of(c).map(str::to_string));
            // (the song to play now has to be playable; one that follows is only left out)
            if first.is_some_and(|id| received.songs.first().map(|s| s.0) != Some(id)) {
                return send_json(&mut stream, 422, &error_json(NO_SUCH_SONG));
            }
            hub.play_on.lock().unwrap_or_else(|e| e.into_inner()).push(received);
            hub.wake();
            send_json(&mut stream, 200, "{}")
        }
        // 2.16: the connected library
        ("GET", "/library") => {
            let since = query_value(&req.target, "since").parse::<u64>().ok();
            // (2.53: an app that stands idle in the background looks at what it offers again)
            hub.wake();
            let have = crate::connlib::Have::from_query(&query_value(&req.target, "have"));
            match hub.library(sender.as_ref(), since, &query_value(&req.target, "profile"), &have) {
                None => {
                    let (status, why) = hub.no_library();
                    send_json(&mut stream, status, &error_json(why))
                }
                Some(None) => send_json(&mut stream, 200, "{\"same\":true}"),
                Some(Some(text)) => send_packed(&mut stream, &req, &text),
            }
        }
        ("POST", "/changes") => {
            if hub.offer_to(sender.as_ref()).is_none() {
                let (status, why) = hub.no_library();
                return send_json(&mut stream, status, &error_json(why));
            }
            match crate::connlib::changes_from_json(&String::from_utf8_lossy(&req.body)) {
                Some((whose, changes)) => {
                    if !changes.is_empty() {
                        hub.changes.lock().unwrap_or_else(|e| e.into_inner()).push((whose, changes));
                        hub.wake();
                    }
                    send_json(&mut stream, 200, "{}")
                }
                None => send_json(&mut stream, 400, &error_json(BAD_REQUEST)),
            }
        }
        // 2.60: the remote of an add-on that runs here
        ("POST", p) if p.starts_with("/addon/") => {
            let (Some(ask), Some(device)) = (Ask::from_json(&String::from_utf8_lossy(&req.body)), &sender) else {
                return send_json(&mut stream, 400, &error_json(BAD_REQUEST));
            };
            let said = match hub.addons() {
                Some(addons) => addonremote::answer(&addons, &hub.songs(), &p["/addon/".len()..], device, ask),
                None => Err((404, addonremote::NOT_THERE)),
            };
            match said {
                Ok(text) => send_packed(&mut stream, &req, &text),
                Err((status, why)) => send_json(&mut stream, status, &error_json(why)),
            }
        }
        ("GET", p) if p.starts_with("/cover/") => {
            let code = p["/cover/".len()..].split('.').next().unwrap_or("").to_string();
            let size = if query_value(&req.target, "small").is_empty() { netshare::COVER_SIZE } else { SMALL_COVER };
            let png = hub.songs().path_of(&code).map(str::to_string).and_then(|f| {
                let paths = [f];
                match &shared.covers {
                    Some(dir) => crate::covers::cached_cover_png_in(dir, &crate::probe::tool("ffmpeg"), &paths, size),
                    None => crate::covers::cached_cover_png(&paths, size),
                }
            });
            match png {
                Some(png) if !png.is_empty() => netshare::respond(&mut stream, 200, "OK", &[("Content-Type", "image/png".into())], &png, false),
                _ => netshare::respond(&mut stream, 404, "Not Found", &[], b"", false),
            }
        }
        // 2.55.1: a song's lyrics, as they are next to it or inside it now, for whoever the
        // library is open to
        ("GET", p) if p.starts_with("/lyrics/") && hub.offer_to(sender.as_ref()).is_none() => {
            let (status, why) = hub.no_library();
            send_json(&mut stream, status, &error_json(why))
        }
        ("GET", p) if p.starts_with("/lyrics/") => match hub.songs().path_of(&p["/lyrics/".len()..]).map(str::to_string) {
            Some(file) => send_json(&mut stream, 200, &lyrics_json(crate::lyrics::read_lyrics_file(&file).map(|(kind, text, _)| (kind, text)))),
            None => send_json(&mut stream, 404, &error_json(NO_SUCH_SONG)),
        },
        ("GET" | "POST" | "HEAD", _) => netshare::respond(&mut stream, 404, "Not Found", &[], b"", req.method == "HEAD"),
        _ => netshare::respond(&mut stream, 405, "Method Not Allowed", &[], b"", false),
    }
}

/// 2.43: what a paired computer sends to this device (`transfer`).
fn handle_transfer(mut stream: TcpStream, hub: &Hub, from: &str, mut req: Request, len: u64, mut body: std::io::BufReader<TcpStream>) -> std::io::Result<()> {
    use crate::transfer::{self, Arrival};
    let inbox = &hub.inbox;
    let refuse = |stream: &mut TcpStream, (code, why): (u16, &'static str)| send_json(stream, code, &error_json(why));
    if (req.method.as_str(), req.target.split('?').next().unwrap_or("")) == ("POST", "/transfer/song") {
        stream.set_read_timeout(Some(Duration::from_secs(30)))?;
        let result = inbox.take_song(&transfer::Asked::of(&req.target), from, &mut body, len);
        hub.wake();
        return match result {
            Ok(code) => send_json(&mut stream, 200, &json::dumps(&Obj::new().put("code", code).build(), json::Style::COMPACT)),
            Err(e) => refuse(&mut stream, e),
        };
    }
    if netshare::read_body(&mut req, len, &mut body)?.is_none() {
        return Ok(());
    }
    let text = || String::from_utf8_lossy(&req.body).into_owned();
    let paths = |codes: Vec<String>| codes.iter().filter_map(|c| hub.path_here(c)).collect::<Vec<_>>();
    let result = match (req.method.as_str(), req.target.split('?').next().unwrap_or("")) {
        ("GET", "/transfer") => {
            let songs = hub.songs();
            let found = inbox.inventory(&hub.name(), from, songs.tracks());
            hub.wake();
            return match found {
                Ok(i) => send_json(&mut stream, 200, &i.to_json()),
                Err(e) => refuse(&mut stream, e),
            };
        }
        ("POST", "/transfer/lyrics") => match hub.path_here(&query_value(&req.target, "song")) {
            Some(path) => inbox.take_lyrics(&path, &query_value(&req.target, "ext"), &req.body),
            None => Err((404, transfer::NO_SUCH_SONG)),
        },
        ("POST", "/transfer/playlist") => match transfer::playlist_from_json(&text()) {
            Some((name, codes)) => inbox.push(Arrival::Playlist(name, paths(codes))),
            None => Err((400, BAD_REQUEST)),
        },
        ("POST", "/transfer/marks") => match transfer::marks_from_json(&text()) {
            Some((liked, disliked)) => inbox.push(Arrival::Marks(paths(liked), paths(disliked))),
            None => Err((400, BAD_REQUEST)),
        },
        _ => return netshare::respond(&mut stream, 404, "Not Found", &[], b"", false),
    };
    hub.wake();
    match result {
        Ok(()) => send_json(&mut stream, 200, "{}"),
        Err(e) => refuse(&mut stream, e),
    }
}

// ---------------------------------------------------------------- the client ---

/// A player that can be controlled, as found on the network.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Player {
    /// where its description is
    pub location: String,
    /// "http://host:port", where its requests go
    pub base: String,
    pub name: String,
    pub udn: String,
    /// 2.43: whether it receives songs from paired computers now (a phone)
    pub receives: bool,
    /// 2.43: whether it can be controlled or its library used (false: it only receives songs)
    pub plays: bool,
}

/// A description document read, if it is a controllable player's.
pub fn parse_player(location: &str, xml: &str) -> Option<Player> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let dev = doc.descendants().find(|n| n.is_element() && n.tag_name().name() == "device")?;
    let text = |name: &str| dev.children().find(|c| c.is_element() && c.tag_name().name() == name).and_then(|c| c.text()).unwrap_or("").trim().to_string();
    if text("deviceType") != REMOTE_PLAYER {
        return None;
    }
    let words = text("modelDescription");
    let receives = words.split_whitespace().any(|w| w == RECEIVES);
    // (a version before 2.43 says nothing: it runs only to be controlled or for its library)
    let plays = !receives || words.split_whitespace().any(|w| w == CONTROLLED);
    let (host, port, _) = upnp::split_url(location)?;
    let host = if host.contains(':') { format!("[{host}]") } else { host };
    Some(Player { location: location.to_string(), base: format!("http://{host}:{port}"), name: text("friendlyName"), udn: text("UDN"), receives, plays })
}

/// Reads the description at `location` (an address on the local network).
pub fn describe(location: &str) -> Result<Player, String> {
    let xml = upnp::get_text(location)?;
    parse_player(location, &xml).ok_or_else(|| NOT_A_PLAYER.to_string())
}

/// Where the player of the computer whose shared library is at `place` would be (the same
/// host, on `DEFAULT_PORT`), when the library is on its default port.
pub fn player_location_of(place: &str) -> Option<String> {
    let (host, port, _) = upnp::split_url(place)?;
    let host = if host.contains(':') { format!("[{host}]") } else { host };
    match port {
        netshare::DEFAULT_PORT => Some(format!("http://{host}:{DEFAULT_PORT}/description.xml")),
        DEFAULT_PORT => Some(format!("http://{host}:{DEFAULT_PORT}/description.xml")),
        _ => Some(place.to_string()),
    }
}

/// The players found on the network within `wait` (or at `target`, for the tests), and at
/// the addresses the user added (`places`): (players, the places that answered as a player).
pub fn find_players(places: &[String], wait: Duration, target: Option<SocketAddr>) -> (Vec<Player>, Vec<String>) {
    let mut locations: Vec<(String, Option<String>)> =
        upnp::discover(REMOTE_PLAYER, wait, target).unwrap_or_default().into_iter().map(|f| (f.location, None)).collect();
    for p in places {
        if let Some(l) = player_location_of(p) {
            if !locations.iter().any(|(x, _)| *x == l) {
                locations.push((l, Some(p.clone())));
            }
        }
    }
    let asks: Vec<(Option<String>, JoinHandle<Result<Player, String>>)> = locations
        .into_iter()
        .map(|(l, place)| (place, std::thread::spawn(move || describe(&l))))
        .collect();
    let mut players: Vec<Player> = vec![];
    let mut answered = vec![];
    for (place, h) in asks {
        if let Ok(Ok(p)) = h.join() {
            if let Some(place) = place {
                answered.push(place);
            }
            if !players.iter().any(|x| x.udn == p.udn && !p.udn.is_empty()) {
                players.push(p);
            }
        }
    }
    players.sort_by_key(|p| p.name.to_lowercase());
    (players, answered)
}

/// For the requests to `base`.
fn agent(base: &str) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .timeout_connect(Duration::from_secs(3))
        .timeout(if base.starts_with("http://127.0.0.1:") { TIMEOUT_LINK } else { TIMEOUT })
        .redirects(0)
        .user_agent(&upnp::server_header())
        .build()
}

pub(crate) fn local(base: &str) -> Result<(), String> {
    if upnp::is_local_url(base) {
        Ok(())
    } else {
        Err(format!("{base} is not an address on the local network."))
    }
}

/// An answer's body, or the sentence of its failure (`NOT_PAIRED` for 401).
pub(crate) fn answer(resp: Result<ureq::Response, ureq::Error>) -> Result<String, String> {
    match resp {
        Ok(r) => r.into_string().map_err(|e| format!("The other device's answer could not be read ({e}).")),
        Err(ureq::Error::Status(401, _)) => Err(NOT_PAIRED.to_string()),
        Err(ureq::Error::Status(code, r)) => {
            let text = r.into_string().unwrap_or_default();
            let why = json::parse(&text).ok().and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
            Err(if why.is_empty() { format!("The other device refused the request (HTTP {code}).") } else { why })
        }
        Err(ureq::Error::Transport(t)) => Err(format!("{NO_ANSWER} ({t}).")),
    }
}

/// The start of the error of a device that could not be reached at all.
const NO_ANSWER: &str = "The other device did not answer";

/// 2.53: whether `error` says that the other device could not be reached (it is off, the app is
/// not open there, another network), not that it answered and refused. The app then says what to
/// check instead of the error, which names an address and goes to the log.
pub fn unreachable(error: &str) -> bool {
    error.starts_with(NO_ANSWER) || error == crate::link::NO_INTERNET
}

/// Pairs with the player at `base` with the code it shows: Ok((token, its name, its id)).
pub fn pair(base: &str, code: &str, my_name: &str, my_id: &str) -> Result<(String, String, String), String> {
    local(base)?;
    let body = json::dumps(&Obj::new().put("code", code).put("name", my_name).put("id", my_id).build(), json::Style::COMPACT);
    let text = answer(agent(base).post(&format!("{base}/pair")).set("Content-Type", "application/json").send_string(&body))?;
    let v = json::parse(&text).map_err(|_| "The other device's answer could not be read.".to_string())?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let token = s("token");
    if token.len() != 64 {
        return Err("The other device's answer could not be read.".into());
    }
    Ok((token, s("name"), s("id")))
}

fn get(base: &str, token: &str, path: &str) -> ureq::Request {
    agent(base).get(&format!("{base}{path}")).set("Authorization", &format!("Bearer {token}"))
}

/// What the player at `base` is doing.
pub fn status(base: &str, token: &str) -> Result<Status, String> {
    local(base)?;
    let text = answer(get(base, token, "/status").call())?;
    Status::from_json(&text).ok_or_else(|| "The other device's answer could not be read.".to_string())
}

/// Asks the player at `base` to do `c`.
pub fn command(base: &str, token: &str, c: &Command) -> Result<(), String> {
    local(base)?;
    let req = agent(base).post(&format!("{base}/command")).set("Authorization", &format!("Bearer {token}")).set("Content-Type", "application/json");
    answer(req.send_string(&c.to_json())).map(|_| ())
}

/// 2.53: an answer about `/play-on`: a version before it does not know the address, and a
/// computer that cannot be reached now may answer in a moment.
fn play_on_answer(resp: Result<ureq::Response, ureq::Error>) -> Result<String, Trouble> {
    match resp {
        Err(ureq::Error::Status(404, _)) => Err(Trouble::Refused(crate::playthere::TOO_OLD.to_string())),
        // (2.55: the door of `link` to it, whose sentence says why it is not reached now)
        Err(ureq::Error::Status(502, _)) => answer(resp).map_err(|e| Trouble::Away(e, false)),
        Err(ureq::Error::Status(..)) => answer(resp).map_err(Trouble::Refused),
        Err(ureq::Error::Transport(ref e)) => {
            // (nothing listens there: the app was closed, and the computer says so at once)
            let mut cause = std::error::Error::source(e);
            let mut closed = false;
            while let Some(c) = cause {
                closed |= c.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::ConnectionRefused);
                cause = c.source();
            }
            answer(resp).map_err(|e| Trouble::Away(e, closed))
        }
        Ok(_) => answer(resp).map_err(|e| Trouble::Away(e, false)),
    }
}

/// 2.53: asks the player at `base` to play songs of this copy, or what to do with them.
pub fn play_on(base: &str, token: &str, request: &crate::playthere::Request) -> Result<(), Trouble> {
    local(base).map_err(Trouble::Refused)?;
    let req = agent(base).post(&format!("{base}/play-on")).set("Authorization", &format!("Bearer {token}")).set("Content-Type", "application/json");
    play_on_answer(req.send_string(&request.to_json())).map(|_| ())
}

/// 2.53: how the songs sent to the player at `base` are doing.
pub fn play_on_report(base: &str, token: &str) -> Result<crate::playthere::Report, Trouble> {
    local(base).map_err(Trouble::Refused)?;
    let text = play_on_answer(get(base, token, "/play-on").call())?;
    crate::playthere::Report::from_json(&text).ok_or_else(|| Trouble::Refused("The other device's answer could not be read.".to_string()))
}

/// 2.16: the library of the player at `base` (the connected library); `Ok(None)` when it
/// still has generation `since`.  A whole library can be large, so this may take a minute.
/// `profile` (2.58): whose lists ("": of the profile in use there).
pub fn library(base: &str, token: &str, since: Option<u64>, profile: &str) -> Result<Option<crate::connlib::Snapshot>, String> {
    Ok(ask_library(base, token, since, profile, None)?.map(|(snap, _)| snap))
}

/// 2.58: the answer before, kept by a device that asks again and again.
pub type Known = Option<(crate::connlib::Snapshot, crate::connlib::Have)>;

/// 2.58: ... again: what is `known` from the answer before is not sent once more (from version
/// 2.58.0 on).
pub fn library_again(base: &str, token: &str, since: Option<u64>, profile: &str, known: &mut Known) -> Result<Option<crate::connlib::Snapshot>, String> {
    let Some((snap, have)) = ask_library(base, token, since, profile, known.as_ref())? else { return Ok(None) };
    *known = have.is_told().then(|| (snap.clone(), have));
    Ok(Some(snap))
}

fn ask_library(base: &str, token: &str, since: Option<u64>, profile: &str, known: Option<&(crate::connlib::Snapshot, crate::connlib::Have)>) -> Result<Known, String> {
    local(base)?;
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .timeout_connect(Duration::from_secs(3))
        .timeout(Duration::from_secs(120))
        .redirects(0)
        .user_agent(&upnp::server_header())
        .build();
    let mut req = agent.get(&format!("{base}/library")).set("Authorization", &format!("Bearer {token}")).set("Accept-Encoding", "gzip");
    if let Some(g) = since {
        req = req.query("since", &g.to_string());
    }
    if !profile.is_empty() {
        req = req.query("profile", profile);
    }
    if let Some((_, have)) = known {
        req = req.query("have", &have.to_query());
    }
    let text = unpacked(req.call())?;
    if json::parse(&text).ok().is_some_and(|v| v.get("same").is_some_and(Value::truthy)) {
        return Ok(None);
    }
    crate::connlib::Snapshot::from_answer(&text, known.map(|(snap, _)| snap)).map(Some)
}

/// The text of an answer that may have come packed.
fn unpacked(resp: Result<ureq::Response, ureq::Error>) -> Result<String, String> {
    match resp {
        Ok(r) if r.header("content-encoding") == Some("gzip") => {
            let mut text = String::new();
            let read = flate2::read::GzDecoder::new(r.into_reader()).take(MAX_LIBRARY).read_to_string(&mut text);
            read.map_err(|e| format!("The other device's answer could not be read ({e})."))?;
            Ok(text)
        }
        other => answer(other),
    }
}

/// 2.60: asks the player at `base` for the remote of its add-on `addon`, and tells it what the user
/// did there.
pub fn addon(base: &str, token: &str, addon: &str, ask: &Ask) -> Result<Reply, String> {
    local(base)?;
    let req = agent(base).post(&format!("{base}/addon/{addon}")).set("Authorization", &format!("Bearer {token}")).set("Content-Type", "application/json").set("Accept-Encoding", "gzip");
    Reply::from_json(&unpacked(req.send_string(&ask.to_json()))?).ok_or_else(|| "The other device's answer could not be read.".to_string())
}

/// 2.16: sends changes made to the connected library to the player at `base` (2.58: to the
/// lists of its profile `profile`, "": of the one in use there).
pub fn send_changes(base: &str, token: &str, changes: &[crate::connlib::Change], profile: &str) -> Result<(), String> {
    local(base)?;
    for chunk in changes.chunks(500) {
        let req = agent(base).post(&format!("{base}/changes")).set("Authorization", &format!("Bearer {token}")).set("Content-Type", "application/json");
        answer(req.send_string(&crate::connlib::changes_to_json(chunk, profile)))?;
    }
    Ok(())
}

/// The songs and albums of the player's library at `base` that match `query`.
pub fn search(base: &str, token: &str, query: &str) -> Result<Found, String> {
    local(base)?;
    let text = answer(get(base, token, "/search").query("q", query).call())?;
    Found::from_json(&text).ok_or_else(|| "The other device's answer could not be read.".to_string())
}

/// The cover (PNG) of song `code` of the player at `base` (an empty Vec: it has none).
pub fn cover(base: &str, token: &str, code: &str) -> Result<Vec<u8>, String> {
    cover_at(base, token, code, "")
}

/// 2.60: ... small, for a list.
pub fn small_cover(base: &str, token: &str, code: &str) -> Result<Vec<u8>, String> {
    cover_at(base, token, code, "?small=1")
}

fn cover_at(base: &str, token: &str, code: &str, size: &str) -> Result<Vec<u8>, String> {
    local(base)?;
    if !is_code(code) {
        return Ok(vec![]);
    }
    match get(base, token, &format!("/cover/{code}.png{size}")).call() {
        Ok(r) => {
            let mut png = vec![];
            r.into_reader().take(4 << 20).read_to_end(&mut png).map_err(|e| format!("The other device's answer could not be read ({e})."))?;
            Ok(png)
        }
        Err(ureq::Error::Status(404, _)) => Ok(vec![]),
        Err(e) => answer(Err(e)).map(|_| vec![]),
    }
}

/// The kinds of lyrics in the answer to `/lyrics/<code>`.
const LYRICS_KINDS: [(crate::lyrics::Status, &str); 3] =
    [(crate::lyrics::Status::Synced, "synced"), (crate::lyrics::Status::Plain, "plain"), (crate::lyrics::Status::Instrumental, "instrumental")];

/// A song's lyrics for the other copy ({}: it has none).
fn lyrics_json(found: Option<(crate::lyrics::Status, String)>) -> String {
    let kind = |k| LYRICS_KINDS.iter().find(|(s, _)| *s == k).map(|(_, name)| *name);
    let body = match found.and_then(|(k, text)| Some((kind(k)?, text))) {
        Some((kind, text)) => Obj::new().put("kind", kind).put("text", text).build(),
        None => Obj::new().build(),
    };
    json::dumps(&body, json::Style::COMPACT)
}

/// 2.55.1: the error of a player older than 2.55.1, which sends no lyrics.
pub const SENDS_NO_LYRICS: &str = "The other device's version sends no lyrics: 2.55.1 or later does.";

/// 2.55.1: the lyrics of song `code` of the player at `base` (None: it has none).
pub fn lyrics(base: &str, token: &str, code: &str) -> Result<Option<(crate::lyrics::Status, String)>, String> {
    local(base)?;
    if !is_code(code) {
        return Ok(None);
    }
    let text = match get(base, token, &format!("/lyrics/{code}")).call() {
        // (an older one does not know the address, nor does its side of `link` carry it)
        r @ Err(ureq::Error::Status(404, _)) => return if answer(r).is_err_and(|e| e == NO_SUCH_SONG) { Ok(None) } else { Err(SENDS_NO_LYRICS.to_string()) },
        r => answer(r)?,
    };
    let v = json::parse(&text).map_err(|_| "The other device's answer could not be read.".to_string())?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
    Ok(LYRICS_KINDS.iter().find(|(_, name)| *name == s("kind")).map(|(kind, _)| (*kind, s("text").to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2.53: an address nobody answers at is told from a refusal.
    /// Android 1.12: what a phone pinned to Home of a computer's library, kept by code.
    #[test]
    fn home_is_kept_with_the_pairing() {
        let at = |port: u16| crate::connlib::media_url("h", port, "ab12", "flac");
        let mut st = PlayerState::default();
        st.set_home_pinned(&format!("song:{}", at(7)), true);
        st.set_home_pinned("album:k", true);
        st.set_home_pinned("song:gone", true);
        st.remove_from_home("album:k2", 5.0);
        let kept = Home::of(&st).by_code();
        assert_eq!(kept.pins, ["song:ab12", "album:k", "song:gone"]);
        let link = Link { location: "http://127.0.0.1:9/d.xml".into(), token: "a".repeat(64), home: kept.clone(), ..Default::default() };
        assert_eq!(Link::from_json(&link.to_json()), Some(link.clone()));
        let now = kept.by_address(&[Track { path: at(8), ..Default::default() }]);
        assert_eq!((now.pins.clone(), now.removed), (vec![format!("song:{}", at(8)), "album:k".into(), "song:gone".into()], vec![("album:k2".to_string(), 5.0)]));
        // (without any, nothing is written)
        assert!(Link { home: Home::default(), ..link.clone() }.to_json().get("home").is_none());
        // Android 1.13: the song that was paused when the phone left the library by itself
        assert!(link.paused.is_none() && link.to_json().get("paused").is_none());
        assert!(!link.last && link.to_json().get("last").is_none());
        let link = Link { paused: Some(("0123456789abcdef".into(), 62.5)), last: true, ..link };
        assert_eq!(Link::from_json(&link.to_json()), Some(link.clone()));
        // 2.60: its add-ons with a remote, but not which of them was open
        assert!(link.to_json().get("addons").is_none());
        let karaoke = |open| Offered { id: "ump.karaoke".into(), name: "Karaoke".into(), icon: "microphone".into(), open };
        let named = Link { addons: vec![karaoke(true)], ..link };
        assert_eq!(Link::from_json(&named.to_json()), Some(Link { addons: vec![karaoke(false)], ..named }));
        let odd = |v: &str| paused_of(json::parse(v).ok().as_ref());
        assert_eq!(odd(r#"{"song": "ab12", "position": -3}"#), Some(("ab12".into(), 0.0)));
        assert!(odd(r#"{"song": "../x", "position": 3}"#).is_none() && odd(r#"{"position": 3}"#).is_none() && odd("7").is_none());
    }

    #[test]
    fn a_device_that_is_not_there_is_unreachable_253() {
        let port = {
            let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            free.local_addr().unwrap().port()
        };
        let e = status(&format!("http://127.0.0.1:{port}"), &"a".repeat(64)).unwrap_err();
        assert!(unreachable(&e), "{e}");
        assert!(SENTENCES.iter().all(|s| !unreachable(s)) && crate::connlib::SENTENCES.iter().all(|s| !unreachable(s)));
    }

    /// 2.53 (the user's report of 2026-12-25): the page's address was shown without its port,
    /// which a browser cannot open.
    #[test]
    fn the_phones_page_address_names_its_port_253() {
        assert_eq!(page_address(IpAddr::from([10, 1, 2, 3]), DEFAULT_PORT), "http://10.1.2.3:52101/");
        assert_eq!(page_address(IpAddr::from([10, 1, 2, 3]), 40000), "http://10.1.2.3:40000/");
        assert_eq!(page_address("fd00::1".parse().unwrap(), DEFAULT_PORT), "http://[fd00::1]:52101/");
    }

    #[test]
    fn commands_and_status_go_through_json() {
        let cs = [
            Command::PlayPause,
            Command::Next,
            Command::Previous,
            Command::Seek(12.5),
            Command::Volume(0.25),
            Command::Jump(3),
            Command::Remove(0),
            Command::Play { codes: vec!["ab12".into(), "cd34".into()], start: 1, name: "Desk Album".into() },
            Command::PlayNext(vec!["ef56".into()]),
            Command::AddToQueue(vec!["0a".into()]),
        ];
        for c in cs {
            assert_eq!(Command::from_json(&c.to_json()), Some(c.clone()), "{c:?}");
        }
        // what the server refuses: unknown, no songs, paths instead of codes, a negative index
        for bad in [r#"{"do":"format"}"#, r#"{"do":"play","codes":[]}"#, r#"{"do":"play","codes":["C:\\Music\\a.flac"]}"#, r#"{"do":"jump","index":-1}"#, "nonsense"] {
            assert_eq!(Command::from_json(bad), None, "{bad}");
        }
        assert_eq!(Command::from_json(r#"{"do":"volume","value":7}"#), Some(Command::Volume(1.0)));
        let s = Status {
            name: "Office PC".into(),
            song: Some(Song { code: "ab".into(), title: "Two".into(), artist: "Desk Band".into(), album: "Desk Album".into(), length: 1.5 }),
            playing: true,
            position: 0.75,
            volume: 0.5,
            volume_fixed: false,
            up_next: vec![Song { code: "cd".into(), title: "Three".into(), ..Default::default() }],
            up_next_count: 1,
            addons: vec![Offered { id: "ump.karaoke".into(), name: "Karaoke".into(), icon: String::new(), open: true }],
        };
        assert_eq!(Status::from_json(&s.to_json()), Some(s));
        // (a copy older than 2.60 names no add-ons)
        assert!(!Status::default().to_json().contains("addons") && Status::from_json(&Status::default().to_json()).unwrap().addons.is_empty());
        assert_eq!(query_value("/search?q=desk%20b%C3%A4nd+two&x=1", "q"), "desk bänd two");
        assert_eq!(query_value("/search?q=100%", "q"), "100%");
    }

    #[test]
    fn a_search_finds_songs_and_albums_by_every_word() {
        let t = |path: &str, title: &str, album: &str, n: i64| Track {
            path: path.into(),
            title: title.into(),
            artist: "Desk Band".into(),
            album: album.into(),
            track: n,
            duration: 2.0,
            ..Default::default()
        };
        let songs = Songs::new(&[t("/m/b.flac", "Two", "Desk Album", 2), t("/m/a.flac", "One", "Desk Album", 1), t("/m/c.flac", "Ｆｕｌｌ Width", "Other", 1)]);
        assert_eq!(songs.len(), 3);
        let f = songs.search("desk two");
        assert_eq!(f.songs.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["Two"]);
        let f = songs.search("DESK album");
        assert_eq!(f.albums.len(), 1);
        assert_eq!(f.albums[0].codes, [netshare::song_hash("/m/a.flac"), netshare::song_hash("/m/b.flac")], "in track order");
        assert_eq!(songs.search("full width").songs.len(), 1, "width ignored");
        assert!(songs.search("  ").songs.is_empty());
        assert_eq!(songs.path_of(&netshare::song_hash("/m/c.flac")), Some("/m/c.flac"));
        assert!(f.songs.iter().all(|s| !s.code.contains('/')), "codes, never paths");
        // 2.60: ... and a page of them by title, as an add-on's remote shows them
        let titles = |q: &str, from: usize, count: usize| {
            let (total, found) = songs.find(q, from, count);
            (total, found.iter().map(|t| t.title.clone()).collect::<Vec<_>>())
        };
        assert_eq!(titles("", 0, 2), (3, vec!["One".to_string(), "Two".into()]));
        assert_eq!(titles("", 2, 2), (3, vec!["Ｆｕｌｌ Width".to_string()]));
        assert_eq!(titles("desk album", 1, 9), (2, vec!["Two".to_string()]));
        assert_eq!(titles("FULL", 0, 9).0, 1);
        assert_eq!(titles("nothing like it", 0, 9), (0, vec![]));
    }

    #[test]
    fn a_code_pairs_once_and_wrong_codes_drop_it() {
        let hub = Hub::new("Office PC", vec![]);
        assert_eq!(hub.pair("123456", "Mac", "uuid:mac"), Err(NO_CODE));
        let code = hub.new_code();
        assert_eq!(code.len(), 6);
        let wrong = if code == "000000" { "111111" } else { "000000" };
        assert_eq!(hub.pair(wrong, "Mac", "uuid:mac"), Err(WRONG_CODE));
        let token = hub.pair(&format!("{} {}", &code[..3], &code[3..]), "Mac", "uuid:mac").unwrap();
        assert_eq!(token.len(), 64);
        assert!(hub.code().is_none(), "a code pairs once");
        assert_eq!(hub.paired().len(), 1);
        assert_eq!(hub.paired()[0].token_hash, token_hash(&token));
        assert_ne!(hub.paired()[0].token_hash, token, "only the hash is kept");
        assert!(matches!(hub.take_events().as_slice(), [Event::Paired(p)] if p.name == "Mac"));
        // pairing again replaces the old pairing
        let code = hub.new_code();
        let again = hub.pair(&code, "Mac", "uuid:mac").unwrap();
        assert_ne!(again, token);
        assert_eq!(hub.paired().len(), 1);
        // five wrong codes drop the code
        let code = hub.new_code();
        let wrong = if code == "000000" { "111111" } else { "000000" };
        for _ in 0..MAX_TRIES {
            assert_eq!(hub.pair(wrong, "Laptop", "uuid:laptop"), Err(WRONG_CODE));
        }
        assert!(hub.code().is_none());
        assert_eq!(hub.pair(&code, "Laptop", "uuid:laptop"), Err(NO_CODE), "the right code no longer works");
        assert!(hub.take_events().contains(&Event::CodeDropped));
        hub.forget("uuid:mac");
        assert!(hub.paired().is_empty());
    }
}
