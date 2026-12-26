//! Songs, playlists, lyrics files, likes and dislikes copied from a computer to a phone (2.43,
//! the user's asks of 2026-12-22: "seamless file transfer via app to apk (as an example, what
//! songs are not transferred, only transfer songs that aren't there, transfer playlist etc)",
//! the lyrics files, and "likes and dislikes too, so like merge the ones on pc to apk").
//!
//! * The phone receives.  It runs `remote::Server` (the paired remote's: TCP 52101, the local
//!   network only, six-digit pairing, a bearer token) and, while its setting `receive_songs` is
//!   on, its hub's [`Inbox`] is open: `/transfer` says what the phone has ([`Inventory`]),
//!   `/transfer/song` and `/transfer/lyrics` take files, `/transfer/playlist` and
//!   `/transfer/marks` take playlists, likes and dislikes for the app to add ([`Arrival`]).
//! * The computer sends.  It finds the phone (`remote::find_players()`, asking
//!   the [`gateway_places`] too), compares its library with the
//!   phone's ([`compare`]: the same file name and size, or the same title, artist, album and
//!   length) and copies what the user chose ([`send`]).
//!
//! The computer connects to the phone, never the other way round, because a computer's firewall
//! refuses connections from outside and a phone has none.  A phone whose hotspot or USB
//! tethering the computer uses is that network's router, so it is found by asking the default
//! routes (`netshare::gateways()`), also on networks that keep devices apart.
//!
//! The rules: only new files are written (never over one, never a deletion), each through a
//! temporary file whose SHA-256 must be the one the computer read; a path comes only from
//! cleaned names below the receiving folder; a playlist only gains songs; and a mark the phone
//! has already stays.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

use crate::json::{self, Obj, Value};
use crate::musiclib::Track;
use crate::netshare::song_hash;
use crate::remote;
use crate::{lyrics, paths, tagformat, upnp};

pub const FORMAT: &str = "universal-music-player-transfer";
pub const VERSION: i64 = 1;
/// The bytes of a SHA-256, which follow a song's own.
const DIGEST: u64 = 32;
/// A lyrics file is a text of a few kilobytes; more than this is not one.
pub const MAX_LYRICS: u64 = 2 * 1024 * 1024;
/// Room left on the phone after a song.
pub(crate) const KEEP_FREE: u64 = 200 * 1024 * 1024;
/// The start of the name of a song that is still arriving (the library's folders skip it).
const PART: &str = ".realhires-recv-";
/// How far two lengths of the same song may differ, in seconds.
const SAME_LENGTH: f64 = 2.0;
/// Folders kept below the receiving folder.
const MAX_DEPTH: usize = 8;

pub const NOT_RECEIVING: &str =
    "The phone does not receive songs now. On it, open Network and turn on Receive songs over Wi-Fi.";
pub const NO_FOLDER: &str = "The phone could not save songs in its music folder. On it, allow the app to manage all files.";
pub const FULL: &str = "The phone has no room left for more songs.";
pub const DAMAGED: &str = "The song did not arrive as it was sent.";
pub const NOT_A_SONG: &str = "The phone's library does not hold this kind of file.";
pub const NO_SUCH_SONG: &str = "That song is not on the phone.";
pub const CHANGED: &str = "The file could not be read to its end.";
pub const BAD_ANSWER: &str = "The phone sent an answer this app could not read.";
pub const STOPPED: &str = "Stopped.";
pub const LOST: &str = "The connection to the phone was lost.";
pub const SENTENCES: [&str; 10] = [NOT_RECEIVING, NO_FOLDER, FULL, DAMAGED, NOT_A_SONG, NO_SUCH_SONG, CHANGED, BAD_ANSWER, STOPPED, LOST];

// ------------------------------------------------------------ what a phone has ---

/// A song on the phone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Have {
    /// `song_hash()` of its path there
    pub code: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub disc: i64,
    pub track: i64,
    pub duration: f64,
    pub size: i64,
    /// its file name
    pub file: String,
    /// whether a lyrics file (.lrc or .txt) lies beside it
    pub lyrics: bool,
    /// its path there, only over USB (`phoneusb.rs`), where the computer writes beside it itself
    pub path: String,
}

impl Have {
    pub fn of(t: &Track) -> Have {
        let (lrc, txt) = lyrics::existing_lyrics(&t.path);
        Have { lyrics: lrc.is_some() || txt.is_some(), path: String::new(), ..Have::named(t) }
    }

    /// Its names, numbers and path only: no file is looked for.
    pub(crate) fn named(t: &Track) -> Have {
        Have {
            code: song_hash(&t.path),
            title: t.title.clone(),
            artist: artist_of(t).to_string(),
            album: t.album.clone(),
            disc: t.disc,
            track: t.track,
            duration: t.duration,
            size: t.size,
            file: paths::file_name(&t.path),
            lyrics: false,
            path: t.path.clone(),
        }
    }

    pub(crate) fn to_json(&self) -> Value {
        let o = Obj::new()
            .put("code", self.code.as_str())
            .put("title", self.title.as_str())
            .put("artist", self.artist.as_str())
            .put("album", self.album.as_str())
            .put("disc", self.disc)
            .put("track", self.track)
            .put("duration", self.duration)
            .put("size", self.size)
            .put("file", self.file.as_str())
            .put("lyrics", self.lyrics);
        if self.path.is_empty() { o } else { o.put("path", self.path.as_str()) }.build()
    }

    pub(crate) fn from_json(v: &Value) -> Option<Have> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let n = |k: &str| v.get(k).and_then(Value::as_i64).unwrap_or(0);
        let code = s("code");
        remote::is_code(&code).then(|| Have {
            code,
            title: s("title"),
            artist: s("artist"),
            album: s("album"),
            disc: n("disc"),
            track: n("track"),
            duration: v.get("duration").and_then(Value::as_f64).filter(|d| d.is_finite()).unwrap_or(0.0),
            size: n("size"),
            file: s("file"),
            lyrics: v.get("lyrics").and_then(Value::as_bool).unwrap_or(false),
            path: s("path"),
        })
    }
}

/// What the phone has, as it answers `/transfer`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inventory {
    pub name: String,
    /// the bytes free where songs are saved (None: the phone could not tell)
    pub free: Option<u64>,
    pub songs: Vec<Have>,
    /// its playlists: names, and their songs' codes
    pub playlists: Vec<(String, Vec<String>)>,
    pub liked: Vec<String>,
    pub disliked: Vec<String>,
}

pub(crate) fn codes_json(codes: &[String]) -> Value {
    Value::Array(codes.iter().map(|c| Value::Str(c.clone())).collect())
}

pub(crate) fn codes_of(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).filter(|c| remote::is_code(c)).map(str::to_string).collect())
        .unwrap_or_default()
}

pub(crate) fn playlist_json(name: &str, codes: &[String]) -> Value {
    Obj::new().put("name", name).put("songs", codes_json(codes)).build()
}

impl Inventory {
    pub fn to_json(&self) -> String {
        json::dumps(&self.value(), json::Style::COMPACT)
    }

    pub(crate) fn value(&self) -> Value {
        Obj::new()
            .put("format", FORMAT)
            .put("version", VERSION)
            .put("name", self.name.as_str())
            .put("free", self.free.map(|f| f.min(i64::MAX as u64) as i64))
            .put("songs", Value::Array(self.songs.iter().map(Have::to_json).collect()))
            .put("playlists", Value::Array(self.playlists.iter().map(|(n, c)| playlist_json(n, c)).collect()))
            .put("liked", codes_json(&self.liked))
            .put("disliked", codes_json(&self.disliked))
            .build()
    }

    pub fn from_json(text: &str) -> Option<Inventory> {
        Inventory::from_value(&json::parse(text).ok()?)
    }

    pub(crate) fn from_value(v: &Value) -> Option<Inventory> {
        if v.get("format").and_then(Value::as_str) != Some(FORMAT) {
            return None;
        }
        let list = |k: &str| v.get(k).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
        Some(Inventory {
            name: v.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            free: v.get("free").and_then(Value::as_i64).and_then(|f| u64::try_from(f).ok()),
            songs: list("songs").iter().filter_map(Have::from_json).collect(),
            playlists: list("playlists")
                .iter()
                .map(|p| (p.get("name").and_then(Value::as_str).unwrap_or("").to_string(), codes_of(p.get("songs"))))
                .collect(),
            liked: codes_of(v.get("liked")),
            disliked: codes_of(v.get("disliked")),
        })
    }
}

// ------------------------------------------------------------------ comparing ---

/// The artist a song is compared and filed by.
pub(crate) fn artist_of(t: &Track) -> &str {
    if t.artist.trim().is_empty() {
        &t.album_artist
    } else {
        &t.artist
    }
}

/// A name as it is compared: compatibility forms joined, case folded, white space as one space.
/// (Brackets stay: "Song (Remix)" is another song than "Song".)
pub(crate) fn folded(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let t: String = text.nfkc().collect();
    crate::pyunicode::casefold(&t).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Songs by what tells the same one again.  The same song is the same file name and size, or the
/// same title, artist, album and length (and disc and track number, where both have them), so a
/// song whose tags were edited, that lies in another folder or that is in another format there
/// is not copied twice.
pub(crate) struct Known<'a> {
    songs: &'a [Have],
    by_file: HashMap<(String, i64), usize>,
    by_name: HashMap<[String; 3], Vec<usize>>,
}

impl<'a> Known<'a> {
    pub fn of(songs: &'a [Have]) -> Known<'a> {
        let mut by_file: HashMap<(String, i64), usize> = HashMap::with_capacity(songs.len());
        let mut by_name: HashMap<[String; 3], Vec<usize>> = HashMap::with_capacity(songs.len());
        for (i, h) in songs.iter().enumerate() {
            if h.size > 0 {
                by_file.entry((folded(&h.file), h.size)).or_insert(i);
            }
            if !h.title.trim().is_empty() {
                by_name.entry([folded(&h.title), folded(&h.artist), folded(&h.album)]).or_default().push(i);
            }
        }
        Known { songs, by_file, by_name }
    }

    /// The song `t`, whose file is called `name` ("" when that is not known).
    pub fn find(&self, name: &str, t: &Track) -> Option<&'a Have> {
        // (a name the phone cannot keep was changed when the song was sent)
        let file = |n: &str| self.by_file.get(&(folded(n), t.size)).copied();
        if let Some(i) = Some(name).filter(|n| !n.is_empty()).and_then(|n| file(n).or_else(|| file(&clean_file(n)))) {
            return Some(&self.songs[i]);
        }
        if t.title.trim().is_empty() {
            return None;
        }
        let numbers = |a: i64, b: i64| a == 0 || b == 0 || a == b;
        self.by_name.get(&[folded(&t.title), folded(artist_of(t)), folded(&t.album)])?.iter().map(|i| &self.songs[*i]).find(|h| {
            (h.duration <= 0.0 || t.duration <= 0.0 || (h.duration - t.duration).abs() <= SAME_LENGTH) && numbers(h.disc, t.disc) && numbers(h.track, t.track)
        })
    }
}

/// Which of `mine` (this computer's songs) the phone has already: path → its code there.
pub fn compare(mine: &[Track], phone: &[Have]) -> HashMap<String, String> {
    let known = Known::of(phone);
    mine.iter()
        .filter(|t| !upnp::is_network_path(&t.path))
        .filter_map(|t| Some((t.path.clone(), known.find(&paths::file_name(&t.path), t)?.code.clone())))
        .collect()
}

/// A playlist of the phone after `wanted` (the computer's list of the same name) is added to it:
/// nothing is taken out.  When every song it has is in the computer's list, it takes that list's
/// order; else the missing songs follow its own.
pub fn merged_playlist(has: &[String], wanted: &[String]) -> Vec<String> {
    let in_wanted: HashSet<&String> = wanted.iter().collect();
    if has.iter().all(|s| in_wanted.contains(s)) && has.len() <= wanted.len() {
        return wanted.to_vec();
    }
    let in_has: HashSet<&String> = has.iter().collect();
    let mut out = has.to_vec();
    out.extend(wanted.iter().filter(|s| !in_has.contains(s)).cloned());
    out
}

/// Which of the computer's likes and dislikes the phone gains: those of songs without a mark
/// there.  A song marked on the phone keeps its mark, also the opposite one.
pub fn new_marks(liked: &[String], disliked: &[String], phone_liked: &[String], phone_disliked: &[String]) -> (Vec<String>, Vec<String>) {
    let mut marked: HashSet<String> = phone_liked.iter().chain(phone_disliked).cloned().collect();
    let mut gain = |list: &[String]| -> Vec<String> { list.iter().filter(|c| marked.insert((*c).clone())).cloned().collect() };
    let l = gain(liked);
    let d = gain(disliked);
    (l, d)
}

// ------------------------------------------------------------------ the phone ---

/// How the phone receives (`receive_songs` on).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Receive {
    /// where songs are saved: a folder of the library
    pub folder: PathBuf,
    /// the kinds of files the library reads (".flac"…)
    pub extensions: BTreeSet<String>,
    /// its playlists, likes and dislikes, by path
    pub playlists: Vec<(String, Vec<String>)>,
    pub liked: Vec<String>,
    pub disliked: Vec<String>,
}

/// What the app must add to its own state.
#[derive(Clone, Debug, PartialEq)]
pub enum Arrival {
    /// a playlist: its name and its songs' paths here
    Playlist(String, Vec<String>),
    /// likes and dislikes, by path here
    Marks(Vec<String>, Vec<String>),
}

/// How receiving is going, for the phone's Network page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    /// the computer that sends
    pub from: String,
    /// which song of how many arrives now (from 1), as the computer says
    pub song: usize,
    pub of: usize,
    /// the file's name
    pub file: String,
    /// songs saved since the computer began
    pub saved: usize,
    /// why the last one failed ("" when it did not)
    pub error: String,
    /// a song's bytes arrive now
    pub arriving: bool,
}

impl Progress {
    /// Whether songs are being copied now: one arrives, or the next one is due (`idle`: the time
    /// since the computer last wrote).
    pub fn running(&self, idle: Option<Duration>) -> bool {
        self.arriving || (self.song < self.of && idle.is_some_and(|i| i < Duration::from_secs(20)))
    }
}

/// The phone's side, held by `remote::Hub`: the server's threads fill it, the app empties it.
#[derive(Default)]
pub struct Inbox {
    receive: RwLock<Option<Receive>>,
    /// songs saved that the library may not list yet
    got: Mutex<Vec<Have>>,
    got_paths: Mutex<HashMap<String, String>>,
    arrivals: Mutex<Vec<Arrival>>,
    progress: Mutex<Progress>,
    /// when a computer last asked for anything
    active: Mutex<Option<Instant>>,
    /// songs saved since the app last looked
    fresh: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A refusal: the HTTP status and the sentence.
pub(crate) type Refused = (u16, &'static str);

impl Inbox {
    /// Opens the inbox, tells it what changed in the app, or closes it (None).
    pub fn set(&self, receive: Option<Receive>) {
        let mut now = self.receive.write().unwrap_or_else(|e| e.into_inner());
        if now.is_none() {
            if let Some(folder) = receive.as_ref().map(|r| r.folder.clone()) {
                let _ = std::thread::Builder::new().name("transfer-sweep".into()).spawn(move || sweep(&folder));
            }
        }
        *now = receive;
    }

    pub fn is_open(&self) -> bool {
        self.receive.read().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    fn receive(&self) -> Result<Receive, Refused> {
        self.receive.read().unwrap_or_else(|e| e.into_inner()).clone().ok_or((403, NOT_RECEIVING))
    }

    pub fn progress(&self) -> Progress {
        lock(&self.progress).clone()
    }

    /// How long ago a computer last asked for anything (None: never).
    pub fn idle(&self) -> Option<Duration> {
        lock(&self.active).map(|t| t.elapsed())
    }

    fn touch(&self) {
        *lock(&self.active) = Some(Instant::now());
    }

    /// The songs saved since the last call: more than 0 asks for a library update.
    pub fn take_fresh(&self) -> u64 {
        self.fresh.swap(0, Ordering::SeqCst)
    }

    pub fn take_arrivals(&self) -> Vec<Arrival> {
        std::mem::take(&mut *lock(&self.arrivals))
    }

    /// The path here of a song by its code, when it arrived in this run.
    pub fn path_of(&self, code: &str) -> Option<String> {
        lock(&self.got_paths).get(code).cloned()
    }

    /// The answer to `/transfer`; `library`: the songs the library lists.
    pub(crate) fn inventory(&self, name: &str, from: &str, library: &[Track]) -> Result<Inventory, Refused> {
        self.touch();
        let r = self.receive()?;
        if !can_write(&r.folder) {
            return Err((507, NO_FOLDER));
        }
        // (how the last copying ended stays: the computer compares again right after it)
        lock(&self.progress).from = from.to_string();
        let mut songs: Vec<Have> = library.iter().filter(|t| !upnp::is_network_path(&t.path)).map(Have::of).collect();
        let listed: HashSet<String> = songs.iter().map(|h| h.code.clone()).collect();
        songs.extend(lock(&self.got).iter().filter(|h| !listed.contains(&h.code)).cloned());
        let codes = |v: &[String]| v.iter().filter(|p| !upnp::is_network_path(p)).map(|p| song_hash(p)).collect::<Vec<_>>();
        Ok(Inventory {
            name: name.to_string(),
            free: free_space(&r.folder),
            songs,
            playlists: r.playlists.iter().map(|(n, p)| (n.clone(), codes(p))).collect(),
            liked: codes(&r.liked),
            disliked: codes(&r.disliked),
        })
    }

    /// Takes a song: `len` bytes of `body`, the last 32 its SHA-256, saved as `asked.place`
    /// below the receiving folder.  Ok(its code here).
    pub(crate) fn take_song(&self, asked: &Asked, from: &str, body: &mut dyn Read, len: u64) -> Result<String, Refused> {
        self.touch();
        {
            let mut p = lock(&self.progress);
            p.from = from.to_string();
            if asked.song <= 1 {
                p.saved = 0; // (another run)
            }
            (p.song, p.of) = (asked.song, asked.of);
            p.file = paths::file_name(&asked.have.file);
            p.error.clear();
            p.arriving = true;
        }
        let mut body = body.take(len);
        let result = self.receive().and_then(|r| self.save_song(&r, asked, &mut body));
        // what is left is read, or the refusal would never reach the computer (it is still
        // writing, and a closed connection drops what it has not read)
        let _ = std::io::copy(&mut body, &mut std::io::sink());
        let mut p = lock(&self.progress);
        p.arriving = false;
        match &result {
            Ok(_) => p.saved += 1,
            Err((_, why)) => {
                p.error = why.to_string();
                crate::applog::warning("Transfer", &format!("{:?} from {from} was not saved: {why}", asked.have.file));
            }
        }
        drop(p);
        self.touch();
        result
    }

    fn save_song(&self, r: &Receive, asked: &Asked, body: &mut std::io::Take<&mut dyn Read>) -> Result<String, Refused> {
        let size = body.limit().checked_sub(DIGEST).filter(|s| *s > 0).ok_or((400, NOT_A_SONG))?;
        let place = clean_place(&asked.place, &r.extensions).ok_or((400, NOT_A_SONG))?;
        if free_space(&r.folder).is_some_and(|f| f < size + KEEP_FREE) {
            return Err((507, FULL));
        }
        let target = r.folder.join(&place);
        let dir = target.parent().map(Path::to_path_buf).unwrap_or_else(|| r.folder.clone());
        std::fs::create_dir_all(&dir).map_err(|e| refusal(&e))?;
        let tmp = Part::new(&dir)?;
        let digest = tmp.fill(body, size, || self.touch())?;
        let mut sent = [0u8; DIGEST as usize];
        body.read_exact(&mut sent).map_err(|_| (400, DAMAGED))?;
        if sent != digest {
            return Err((400, DAMAGED));
        }
        let path = tmp.keep(&target, size, &digest)?;
        let path = path.to_string_lossy().into_owned();
        let mut have = asked.have.clone();
        have.code = song_hash(&path);
        have.file = paths::file_name(&path);
        have.size = size as i64;
        have.lyrics = false;
        let code = have.code.clone();
        lock(&self.got_paths).insert(code.clone(), path);
        let mut got = lock(&self.got);
        got.retain(|h| h.code != code);
        got.push(have);
        drop(got);
        self.fresh.fetch_add(1, Ordering::SeqCst);
        Ok(code)
    }

    /// Takes a lyrics file (`ext` ".lrc" or ".txt") for the song at `path`, unless there is one.
    pub(crate) fn take_lyrics(&self, path: &str, ext: &str, data: &[u8]) -> Result<(), Refused> {
        self.touch();
        self.receive()?;
        if !matches!(ext, ".lrc" | ".txt") || data.len() as u64 > MAX_LYRICS {
            return Err((400, NOT_A_SONG));
        }
        let file = PathBuf::from(lyrics::sidecar(path, ext));
        match crate::keepfile::create(&file, data) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                let _ = std::fs::remove_file(&file); // (made here: `create()` makes only new files)
                return Err(refusal(&e));
            }
            Ok(()) => {}
        }
        let code = song_hash(path);
        lock(&self.got).iter_mut().filter(|h| h.code == code).for_each(|h| h.lyrics = true);
        Ok(())
    }

    /// Takes a playlist or marks for the app.  What the phone has (`/transfer`) says so at once,
    /// not only when the app has added them.
    pub(crate) fn push(&self, a: Arrival) -> Result<(), Refused> {
        self.touch();
        let mut now = self.receive.write().unwrap_or_else(|e| e.into_inner());
        let r = now.as_mut().ok_or((403, NOT_RECEIVING))?;
        match &a {
            Arrival::Playlist(name, songs) => match r.playlists.iter_mut().find(|(n, _)| same_name(n, name)) {
                Some((_, has)) => *has = merged_playlist(has, songs),
                None => r.playlists.push((name.clone(), songs.clone())),
            },
            Arrival::Marks(liked, disliked) => {
                let (l, d) = new_marks(liked, disliked, &r.liked, &r.disliked);
                r.liked.extend(l);
                r.disliked.extend(d);
            }
        }
        lock(&self.arrivals).push(a);
        Ok(())
    }
}

/// Whether two playlists are the same one: the same name, whatever its case.
pub fn same_name(a: &str, b: &str) -> bool {
    folded(a) == folded(b)
}

/// Which song a `/transfer/song` request brings.
#[derive(Clone, Debug, Default)]
pub(crate) struct Asked {
    /// where it lies below the computer's library folder, with "/" between folders
    pub place: String,
    pub have: Have,
    pub song: usize,
    pub of: usize,
}

impl Asked {
    pub fn of(target: &str) -> Asked {
        let q = |k: &str| remote::query_value(target, k);
        let n = |k: &str| q(k).parse::<i64>().unwrap_or(0);
        let place = q("place");
        Asked {
            have: Have {
                title: q("title"),
                artist: q("artist"),
                album: q("album"),
                disc: n("disc"),
                track: n("track"),
                duration: q("duration").parse().ok().filter(|d: &f64| d.is_finite()).unwrap_or(0.0),
                file: place.rsplit('/').next().unwrap_or("").to_string(),
                ..Default::default()
            },
            place,
            song: n("song").max(0) as usize,
            of: n("of").max(0) as usize,
        }
    }
}

pub(crate) fn refusal(e: &std::io::Error) -> Refused {
    match e.kind() {
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => (507, FULL),
        _ => {
            crate::applog::warning("Transfer", &format!("A received file could not be saved: {e}"));
            (507, NO_FOLDER)
        }
    }
}

/// A file name a phone's storage takes, its extension kept.
pub(crate) fn clean_file(name: &str) -> String {
    let ext = paths::extension(name);
    let stem = tagformat::safe_file_name(&name[..name.len() - ext.len()]);
    format!("{}{ext}", if stem.is_empty() { "Song" } else { &stem })
}

/// `place` ("Artist/Album/01 Song.flac", as another computer named it) as a path below the
/// receiving folder: every part cleaned, none of them "..", at most `MAX_DEPTH` folders.  None
/// when the library does not read such files.
pub(crate) fn clean_place(place: &str, extensions: &BTreeSet<String>) -> Option<PathBuf> {
    let mut parts: Vec<&str> = place.split(['/', '\\']).filter(|p| !p.trim().is_empty() && !matches!(*p, "." | "..")).collect();
    let file = parts.pop()?;
    let ext = paths::extension(file);
    if !extensions.contains(&ext.to_lowercase()) || !ext[1..].chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let skip = parts.len().saturating_sub(MAX_DEPTH);
    let mut out: PathBuf = parts[skip..].iter().map(|p| tagformat::safe_file_name(p)).filter(|p| !p.is_empty()).collect();
    out.push(clean_file(file));
    Some(out)
}

/// A song that is arriving: a temporary file, removed when it is dropped before `keep()`.
pub(crate) struct Part(PathBuf);

impl Part {
    pub fn new(dir: &Path) -> Result<Part, Refused> {
        static N: AtomicU64 = AtomicU64::new(0);
        let name = format!("{PART}{}-{}-{}.part", std::process::id(), chrono::Utc::now().timestamp_micros(), N.fetch_add(1, Ordering::Relaxed));
        let path = dir.join(name);
        std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| refusal(&e))?;
        Ok(Part(path))
    }

    /// The file, to write into.
    pub fn open(&self) -> Result<std::fs::File, Refused> {
        std::fs::OpenOptions::new().write(true).open(&self.0).map_err(|e| refusal(&e))
    }

    /// Writes `size` bytes of `body`; the SHA-256 of what is on the disk now.
    fn fill(&self, body: &mut dyn Read, size: u64, mut each: impl FnMut()) -> Result<[u8; 32], Refused> {
        let mut f = self.open()?;
        let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
        let mut buf = vec![0u8; 256 * 1024];
        let mut left = size;
        while left > 0 {
            let want = buf.len().min(left as usize);
            let n = match body.read(&mut buf[..want]) {
                Ok(0) => return Err((400, DAMAGED)),
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return Err((400, DAMAGED)),
            };
            hash.update(&buf[..n]);
            f.write_all(&buf[..n]).map_err(|e| refusal(&e))?;
            left -= n as u64;
            each();
        }
        crate::keepfile::sync(&f).map_err(|e| refusal(&e))?;
        Ok(digest_of(hash))
    }

    /// Gives the file its name, or " (2)" and so on when another file has it.  The very same
    /// file already there (an answer that was lost on its way) is kept instead.
    pub fn keep(self, target: &Path, size: u64, digest: &[u8; 32]) -> Result<PathBuf, Refused> {
        let name = paths::file_name(&target.to_string_lossy());
        let ext = paths::extension(&name);
        let stem = &name[..name.len() - ext.len()];
        for n in 1..1000 {
            let path = if n == 1 { target.to_path_buf() } else { target.with_file_name(format!("{stem} ({n}){ext}")) };
            if path.symlink_metadata().is_ok() {
                if path.metadata().is_ok_and(|m| m.is_file() && m.len() == size) && file_digest(&path).as_ref() == Some(digest) {
                    return Ok(path);
                }
                continue;
            }
            return std::fs::rename(&self.0, &path).map(|_| path).map_err(|e| refusal(&e));
        }
        Err((507, NO_FOLDER))
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0); // (gone already after `keep()`)
    }
}

pub(crate) fn digest_of(hash: ring::digest::Context) -> [u8; 32] {
    let mut d = [0u8; 32];
    d.copy_from_slice(hash.finish().as_ref());
    d
}

fn file_digest(path: &Path) -> Option<[u8; 32]> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        match f.read(&mut buf).ok()? {
            0 => return Some(digest_of(hash)),
            n => hash.update(&buf[..n]),
        }
    }
}

/// Removes what a transfer that was cut off (the app closed, the phone turned off) left behind:
/// only this module's temporary files, and none of this run.
pub(crate) fn sweep(folder: &Path) {
    let own = format!("{PART}{}-", std::process::id());
    let mut dirs = vec![(folder.to_path_buf(), 0)];
    while let Some((dir, depth)) = dirs.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            if kind.is_dir() && depth < MAX_DEPTH && !name.starts_with('.') {
                dirs.push((e.path(), depth + 1));
            } else if kind.is_file() && name.starts_with(PART) && name.ends_with(".part") && !name.starts_with(&own) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Whether a file can be made in `folder` (which is made when it is missing).
pub fn can_write(folder: &Path) -> bool {
    !folder.as_os_str().is_empty() && std::fs::create_dir_all(folder).is_ok() && Part::new(folder).is_ok()
}

/// The bytes this user can still write in `folder` (None: not known).
pub fn free_space(folder: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(folder.as_os_str().as_bytes()).ok()?;
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(path.as_ptr(), &mut s) } != 0 {
            return None;
        }
        #[allow(clippy::unnecessary_cast)] // (32 bits wide on macOS)
        Some(s.f_bavail as u64 * s.f_frsize as u64)
    }
    #[cfg(not(unix))]
    {
        let _ = folder;
        None
    }
}

// --------------------------------------------------------------- the computer ---

/// Where a phone is asked for besides the addresses a search finds: the router of each network
/// this computer is on (the phone, when the computer uses its hotspot or USB tethering).
pub fn gateway_places() -> Vec<String> {
    crate::netshare::gateways().iter().map(|ip| format!("http://{ip}:{}/description.xml", remote::DEFAULT_PORT)).collect()
}

/// What the phone at `base` has.  A long list may take a while.
pub fn inventory(base: &str, token: &str) -> Result<Inventory, String> {
    remote::local(base)?;
    let req = agent(Duration::from_secs(120)).get(&format!("{base}/transfer")).set("Authorization", &format!("Bearer {token}"));
    let resp = req.call().map_err(|e| remote::answer(Err(e)).err().unwrap_or_default())?;
    // (`into_string()` stops at 10 MB, which a library of 40,000 songs passes)
    let mut text = String::new();
    resp.into_reader().take(256 << 20).read_to_string(&mut text).map_err(|_| BAD_ANSWER.to_string())?;
    Inventory::from_json(&text).ok_or_else(|| BAD_ANSWER.to_string())
}

pub(crate) fn agent(read: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .timeout_connect(Duration::from_secs(5))
        .timeout_read(read)
        .timeout_write(Duration::from_secs(30))
        .redirects(0)
        .user_agent(&upnp::server_header())
        .build()
}

/// Where a song lies below the library folder that holds it ("Artist/Album/01 Song.flac"), so
/// the phone gets the computer's own folders; a song outside them all is filed by its artist
/// and album.
pub fn place_of(t: &Track, folders: &[String]) -> String {
    let norm = |p: &str| if cfg!(windows) { p.replace('\\', "/") } else { p.to_string() };
    let same = |s: &str| if cfg!(windows) { s.to_lowercase() } else { s.to_string() };
    let path = norm(&t.path);
    let best = folders
        .iter()
        .map(|f| norm(f).trim_end_matches('/').to_string())
        .filter(|f| {
            let (p, f) = (same(&path), format!("{}/", same(f)));
            p.starts_with(&f) && path.is_char_boundary(f.len().min(path.len()))
        })
        .max_by_key(String::len);
    if let Some(f) = best {
        return path[f.len() + 1..].to_string();
    }
    filed(t, &paths::file_name(&t.path))
}

/// "Artist/Album/`file`", for a song that has no folder of its own.
pub(crate) fn filed(t: &Track, file: &str) -> String {
    let part = |s: &str, none: &str| if s.trim().is_empty() { none.to_string() } else { s.trim().replace(['/', '\\'], "_") };
    let artist = if t.album_artist.trim().is_empty() { &t.artist } else { &t.album_artist };
    format!("{}/{}/{file}", part(artist, "Unknown Artist"), part(&t.album, "Unknown Album"))
}

/// What the user chose to send.
#[derive(Clone, Debug, Default)]
pub struct Order {
    /// the songs to copy, in order
    pub songs: Vec<Track>,
    /// the playlists to add, with their songs' paths here
    pub playlists: Vec<(String, Vec<String>)>,
    /// this computer's likes and dislikes, by path
    pub liked: Vec<String>,
    pub disliked: Vec<String>,
    /// the songs that are on the phone (path here → code there)
    pub there: HashMap<String, String>,
    /// the songs on the phone (codes there) that have no lyrics file yet
    pub no_lyrics: HashSet<String>,
    /// 2.48: the songs only, without the lyrics files beside them
    pub songs_only: bool,
    /// this computer's library folders
    pub folders: Vec<String>,
}

impl Order {
    /// The songs already on the phone whose lyrics file here is missing there: (path here, code
    /// there).
    pub(crate) fn missing_lyrics(&self) -> Vec<(String, String)> {
        if self.songs_only {
            return vec![];
        }
        let mut v: Vec<(String, String)> =
            self.there.iter().filter(|(_, c)| self.no_lyrics.contains(*c)).map(|(p, c)| (p.clone(), c.clone())).collect();
        v.sort();
        v
    }
}

/// News from `send()`.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// song `i` (from 0) of the order began
    Song(usize),
    /// bytes of songs sent so far, those of songs that failed included
    Bytes(u64),
    /// the song at this path is on the phone now, with this code
    Sent(String, String),
    /// the song at this path was left out, and why
    Failed(String, String),
    /// the songs are done; playlists, lyrics, likes and dislikes follow
    Rest,
}

/// How a transfer ended.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub songs: usize,
    /// (path, why)
    pub failed: Vec<(String, String)>,
    pub lyrics: usize,
    pub playlists: usize,
    pub likes: usize,
    pub dislikes: usize,
    /// songs of the playlists that are not on the phone (they failed)
    pub left_out: usize,
}

/// A song read for the network: its bytes, then their SHA-256.
struct Outgoing<'a> {
    file: std::fs::File,
    left: u64,
    hash: Option<ring::digest::Context>,
    tail: Vec<u8>,
    stop: &'a AtomicBool,
    sent: &'a mut dyn FnMut(u64),
    /// the file ended early or could not be read
    broken: &'a AtomicBool,
}

impl Read for Outgoing<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(std::io::Error::other(STOPPED));
        }
        if self.left > 0 {
            let want = buf.len().min(self.left.min(1 << 20) as usize);
            let n = match self.file.read(&mut buf[..want]) {
                Ok(n) if n > 0 || want == 0 => n,
                _ => {
                    self.broken.store(true, Ordering::Relaxed);
                    return Err(std::io::Error::other(CHANGED));
                }
            };
            if let Some(h) = &mut self.hash {
                h.update(&buf[..n]);
            }
            self.left -= n as u64;
            (self.sent)(n as u64);
            return Ok(n);
        }
        if let Some(h) = self.hash.take() {
            self.tail = digest_of(h).to_vec();
        }
        let n = buf.len().min(self.tail.len());
        buf[..n].copy_from_slice(&self.tail[..n]);
        self.tail.drain(..n);
        Ok(n)
    }
}

enum Failure {
    /// this song only
    Song(String),
    /// the whole transfer
    All(String),
    /// the connection: worth another try
    Connection(String),
}

fn failure(e: ureq::Error) -> Failure {
    let code = match &e {
        ureq::Error::Status(code, _) => *code,
        ureq::Error::Transport(_) => 0,
    };
    let why = remote::answer(Err(e)).err().unwrap_or_default();
    match code {
        0 => Failure::Connection(why),
        400 if why == DAMAGED => Failure::Connection(why),
        400 | 404 => Failure::Song(why),
        503 => Failure::Connection(why),
        _ => Failure::All(why),
    }
}

/// Waits before the next try of a connection that was lost; false when the user stopped it.
pub(crate) fn pause(seconds: u64, stop: &AtomicBool) -> bool {
    for _ in 0..seconds * 10 {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    !stop.load(Ordering::Relaxed)
}

/// Copies `order` to the phone at `base`: its songs one after another with the lyrics files
/// beside them, then lyrics missing for songs that were there, the playlists, and the likes and
/// dislikes.  A connection that is lost is tried again for about half a minute.  Err: why it
/// ended early (`STOPPED` when the user stopped it), with what was done until then.
pub fn send(base: &str, token: &str, order: &Order, stop: &AtomicBool, report: &mut dyn FnMut(Step)) -> (Summary, Result<(), String>) {
    let mut done = Summary::default();
    let result = send_all(base, token, order, stop, report, &mut done);
    (done, result)
}

fn send_all(base: &str, token: &str, order: &Order, stop: &AtomicBool, report: &mut dyn FnMut(Step), done: &mut Summary) -> Result<(), String> {
    remote::local(base)?;
    let link = Link { agent: agent(Duration::from_secs(90)), base, auth: format!("Bearer {token}"), stop };
    let mut there = order.there.clone();
    let mut bytes = 0u64;
    for (i, t) in order.songs.iter().enumerate() {
        report(Step::Song(i));
        let before = bytes;
        let sent = link.retry(|| {
            bytes = before; // (a song that is sent again counts once)
            let mut count = |n: u64| {
                bytes += n;
                report(Step::Bytes(bytes));
            };
            link.song(t, &place_of(t, &order.folders), i + 1, order.songs.len(), &mut count)
        })?;
        bytes = before + t.size.max(0) as u64;
        report(Step::Bytes(bytes));
        match sent {
            Ok(code) => {
                done.songs += 1;
                if !order.songs_only {
                    done.lyrics += link.lyrics(&t.path, &code)?;
                }
                there.insert(t.path.clone(), code.clone());
                report(Step::Sent(t.path.clone(), code));
            }
            Err(why) => {
                done.failed.push((t.path.clone(), why.clone()));
                report(Step::Failed(t.path.clone(), why));
            }
        }
    }
    report(Step::Rest);
    for (path, code) in order.missing_lyrics() {
        done.lyrics += link.lyrics(&path, &code)?;
    }
    let codes = |v: &[String]| v.iter().filter_map(|p| there.get(p).cloned()).collect::<Vec<_>>();
    for (name, songs) in &order.playlists {
        let known = codes(songs);
        done.left_out += songs.len() - known.len();
        link.post("/transfer/playlist", &json::dumps(&playlist_json(name, &known), json::Style::COMPACT))?;
        done.playlists += 1;
    }
    let (liked, disliked) = (codes(&order.liked), codes(&order.disliked));
    if !liked.is_empty() || !disliked.is_empty() {
        let v = Obj::new().put("liked", codes_json(&liked)).put("disliked", codes_json(&disliked)).build();
        link.post("/transfer/marks", &json::dumps(&v, json::Style::COMPACT))?;
        (done.likes, done.dislikes) = (liked.len(), disliked.len());
    }
    Ok(())
}

struct Link<'a> {
    agent: ureq::Agent,
    base: &'a str,
    auth: String,
    stop: &'a AtomicBool,
}

impl Link<'_> {
    /// Does `f`, again after a lost connection.  Ok(Err(why)): only this one failed.
    fn retry<T>(&self, mut f: impl FnMut() -> Result<T, Failure>) -> Result<Result<T, String>, String> {
        for wait in [2, 5, 10, 15, 0] {
            if self.stop.load(Ordering::Relaxed) {
                return Err(STOPPED.into());
            }
            match f() {
                Ok(x) => return Ok(Ok(x)),
                Err(_) if self.stop.load(Ordering::Relaxed) => return Err(STOPPED.into()),
                Err(Failure::Song(why)) => return Ok(Err(why)),
                Err(Failure::All(why)) => return Err(why),
                Err(Failure::Connection(why)) => {
                    crate::applog::warning("Transfer", &format!("The phone could not be reached: {why}"));
                    if wait == 0 && why == DAMAGED {
                        return Ok(Err(why));
                    }
                    if wait > 0 && !pause(wait, self.stop) {
                        return Err(STOPPED.into());
                    }
                }
            }
        }
        Err(LOST.into())
    }

    fn song(&self, t: &Track, place: &str, i: usize, n: usize, count: &mut dyn FnMut(u64)) -> Result<String, Failure> {
        let file = std::fs::File::open(&t.path).map_err(|e| Failure::Song(format!("{CHANGED} ({e})")))?;
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        if size == 0 {
            return Err(Failure::Song(CHANGED.into()));
        }
        let broken = AtomicBool::new(false);
        let body = Outgoing {
            file,
            left: size,
            hash: Some(ring::digest::Context::new(&ring::digest::SHA256)),
            tail: vec![],
            stop: self.stop,
            sent: count,
            broken: &broken,
        };
        let req = self
            .agent
            .post(&format!("{}/transfer/song", self.base))
            .query("place", place)
            .query("title", &t.title)
            .query("artist", artist_of(t))
            .query("album", &t.album)
            .query("disc", &t.disc.to_string())
            .query("track", &t.track.to_string())
            .query("duration", &t.duration.to_string())
            .query("song", &i.to_string())
            .query("of", &n.to_string())
            .set("Authorization", &self.auth)
            .set("Content-Type", "application/octet-stream")
            .set("Content-Length", &(size + DIGEST).to_string());
        let resp = req.send(body);
        if broken.load(Ordering::Relaxed) {
            return Err(Failure::Song(CHANGED.into()));
        }
        let text = resp.map_err(failure)?.into_string().map_err(|e| Failure::Connection(e.to_string()))?;
        let code = json::parse(&text).ok().and_then(|v| v.get("code").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
        if remote::is_code(&code) {
            Ok(code)
        } else {
            Err(Failure::All(BAD_ANSWER.into()))
        }
    }

    /// Sends the lyrics files beside the song at `path`; how many there were.  A lyrics file
    /// that cannot be read or saved does not end the transfer.
    fn lyrics(&self, path: &str, code: &str) -> Result<usize, String> {
        let (lrc, txt) = lyrics::existing_lyrics(path);
        let mut n = 0;
        for (file, ext) in [(lrc, ".lrc"), (txt, ".txt")] {
            let Some(data) = file.and_then(|f| std::fs::read(f).ok()).filter(|d| d.len() as u64 <= MAX_LYRICS) else { continue };
            let sent = self.retry(|| {
                self.agent
                    .post(&format!("{}/transfer/lyrics", self.base))
                    .query("song", code)
                    .query("ext", ext)
                    .set("Authorization", &self.auth)
                    .set("Content-Type", "text/plain; charset=utf-8")
                    .send_bytes(&data)
                    .map(|_| ())
                    .map_err(failure)
            })?;
            match sent {
                Ok(()) => n += 1,
                Err(why) => {
                    crate::applog::warning("Transfer", &format!("The lyrics of {path:?} were not sent: {why}"));
                }
            }
        }
        Ok(n)
    }

    fn post(&self, path: &str, body: &str) -> Result<(), String> {
        self.retry(|| {
            self.agent
                .post(&format!("{}{path}", self.base))
                .set("Authorization", &self.auth)
                .set("Content-Type", "application/json")
                .send_string(body)
                .map(|_| ())
                .map_err(failure)
        })?
    }
}

/// A playlist's name and codes, as `/transfer/playlist` brings them.
pub(crate) fn playlist_from_json(text: &str) -> Option<(String, Vec<String>)> {
    let v = json::parse(text).ok()?;
    let name = v.get("name").and_then(Value::as_str)?.trim().to_string();
    (!name.is_empty()).then(|| (name, codes_of(v.get("songs"))))
}

/// Likes and dislikes (codes), as `/transfer/marks` brings them.
pub(crate) fn marks_from_json(text: &str) -> Option<(Vec<String>, Vec<String>)> {
    let v = json::parse(text).ok()?;
    v.as_object()?;
    Some((codes_of(v.get("liked")), codes_of(v.get("disliked"))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(path: &str, title: &str, artist: &str, album: &str, n: i64, duration: f64, size: i64) -> Track {
        Track { path: path.into(), title: title.into(), artist: artist.into(), album: album.into(), track: n, duration, size, ..Default::default() }
    }

    #[test]
    fn songs_the_phone_has_are_found_by_file_or_by_tags() {
        let phone: Vec<Have> = [
            track("/storage/emulated/0/Music/a/01 One.flac", "One", "Band", "Album", 1, 200.0, 1000),
            track("/storage/emulated/0/Music/two.mp3", "Two", "BAND", "album ", 2, 201.0, 300),
            track("/storage/emulated/0/Music/AC_DC.flac", "", "", "", 0, 10.0, 77),
            track("/storage/emulated/0/Music/int1.flac", "Interlude", "Band", "Album", 3, 60.0, 50),
        ]
        .iter()
        .map(Have::of)
        .collect();
        let mine = [
            track("/m/other/01 One.flac", "Uno", "x", "y", 9, 1.0, 1000), // the same file, retagged here
            track("/m/Two.flac", "Two", "Band", "Album", 2, 200.2, 5000), // another format
            track("/m/Two live.flac", "Two", "Band", "Album", 2, 260.0, 5001), // another length
            track("/m/Two (Remix).flac", "Two (Remix)", "Band", "Album", 2, 201.0, 5002),
            track("/m/int2.flac", "Interlude", "Band", "Album", 5, 60.0, 51), // another track number
            track("/m/AC:DC.flac", "", "", "", 0, 10.0, 77),
            track("http://192.168.1.2:52100/media/0123456789abcdef.flac", "One", "Band", "Album", 1, 200.0, 1000),
        ];
        let there = compare(&mine, &phone);
        let mut found: Vec<&str> = there.keys().map(String::as_str).collect();
        found.sort();
        assert_eq!(found, ["/m/AC:DC.flac", "/m/Two.flac", "/m/other/01 One.flac"]);
        assert_eq!(there["/m/Two.flac"], phone[1].code);
    }

    #[test]
    fn playlists_and_marks_only_gain() {
        let v = |s: &str| s.chars().map(|c| c.to_string()).collect::<Vec<_>>();
        assert_eq!(merged_playlist(&v("ca"), &v("abcd")), v("abcd"), "the computer's order");
        assert_eq!(merged_playlist(&v("xa"), &v("abc")), v("xabc"), "x was added on the phone");
        assert_eq!(merged_playlist(&[], &v("ab")), v("ab"));
        assert_eq!(merged_playlist(&v("ab"), &[]), v("ab"));
        assert_eq!(merged_playlist(&v("aab"), &v("ab")), v("aab"), "a song twice there stays twice");
        // b is disliked on the phone, c liked there: they stay so
        assert_eq!(new_marks(&v("abe"), &v("cd"), &v("c"), &v("b")), (v("ae"), v("d")));
    }

    #[test]
    fn places_stay_below_the_folder() {
        let exts: BTreeSet<String> = [".flac".to_string(), ".mp3".into()].into();
        let place = |p: &str| clean_place(p, &exts).map(|p| p.to_string_lossy().replace('\\', "/"));
        assert_eq!(place("Artist/Album/01 曲.flac").as_deref(), Some("Artist/Album/01 曲.flac"));
        assert_eq!(place("../../etc/x.flac").as_deref(), Some("etc/x.flac"));
        assert_eq!(place("/abs/..\\up/x.FLAC").as_deref(), Some("abs/up/x.FLAC"));
        assert_eq!(place("AC:DC/What?/a*b.mp3").as_deref(), Some("AC_DC/What_/a_b.mp3"));
        assert_eq!(place(".hidden/.x.mp3").as_deref(), Some("_hidden/_x.mp3"));
        assert_eq!(place("a/b.apk"), None);
        assert_eq!(place("a/flac"), None);
        assert_eq!(place("a/"), None);
        assert_eq!(place(""), None);
    }

    #[test]
    fn a_song_keeps_its_folders() {
        let t = Track { album_artist: "Va/rious".into(), ..track("/music/Artist/Album/1.flac", "T", "A", "", 1, 1.0, 1) };
        let f = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(place_of(&t, &f(&["/music", "/music/Artist/", "/mus"])), "Album/1.flac");
        assert_eq!(place_of(&t, &f(&["/mus", "/other"])), "Va_rious/Unknown Album/1.flac");
    }
}
