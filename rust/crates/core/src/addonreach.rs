//! 2.56: what add-ons can reach of the whole player (the user's ask of 2026-12-25: a new add-on
//! should rarely need an update of the app).  The calls of `ASKS` are answered by the app itself
//! (`gui/src/addoncalls.rs`), while the add-on that made them waits: `Desk` hands them over and
//! gives up on an app that does not answer.  Here is also what does not need the app: the
//! library's songs as JSON and in the order asked for (`Query`), the pictures an add-on hands
//! over (`Pictures`), and the sound that is heard, for add-ons that show it (`Heard`).
//! `docs/components.md` ("The rest of the player") describes all of it for authors.
//!
//! What an add-on asks for goes the way the user's own clicks go, so the app's rules hold: a
//! change of tags or lyrics and the deletion of songs are asked about in the app's own words,
//! and lyrics are downloaded by the app's one queue.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::json::{Obj, Value};
use crate::musiclib::Track;
use crate::pyunicode::casefold;
use crate::textmatch;

/// The calls the app answers.
pub const ASKS: [&str; 20] = [
    "library",
    "songs",
    "history",
    "queue",
    "player",
    "play_songs",
    "queue_songs",
    "change_queue",
    "set_player",
    "rate",
    "playlist",
    "go_to",
    "play_address",
    "address_info",
    "show",
    "ask",
    "change_tags",
    "save_lyrics",
    "get_lyrics",
    "delete_songs",
];
/// What an add-on can follow (its description's `follows`): it is told when one of them changes.
pub const TOPICS: [&str; 9] = ["library", "queue", "likes", "playlists", "history", "player", "theme", "page", "seek"];
/// Where a command can be offered (its `for`).
pub const PLACES: [&str; 10] = ["songs", "albums", "artists", "album_artists", "genres", "years", "composers", "playlists", "moods", "player"];
/// What the library can be asked for (`Query::of`).
pub const KINDS: [&str; 9] = ["songs", "albums", "artists", "album_artists", "genres", "years", "composers", "playlists", "moods"];
/// The orders songs can be asked for in ("": the library's own, by artist and album).
pub const SORTS: [&str; 9] = ["", "title", "artist", "album", "year", "added", "plays", "duration", "path"];
/// The most songs, albums and so on one answer holds.
pub const MAX_ANSWER: usize = 1_000;
/// The most songs one request may name.
pub const MAX_SONGS: usize = 100_000;

/// How long an add-on waits for the app to take its request on, and then for the answer.
const PATIENCE: Duration = Duration::from_secs(5);
const WORKING: Duration = Duration::from_secs(30);
const MAX_WAITING: usize = 100;

pub const IN_PROCESS: &str = "This call waits for the player, so it cannot be made while the add-on processes the sound.";
pub const NOT_RUNNING: &str = "The player is not running yet.";
pub const CLOSING: &str = "The add-on is being closed.";
pub const LATE: &str = "The player did not answer in time.";
pub const TOO_MANY: &str = "Too many requests are waiting for the player.";

/// The answer to a request that could not be carried out.
pub fn error(why: impl Into<String>) -> Value {
    Obj::new().put("error", why.into()).build()
}

pub fn done() -> Value {
    Obj::new().put("ok", true).build()
}

// --------------------------------------------------------------------- the desk ---
const WAITING: u8 = 0;
const TAKEN: u8 = 1;
const GIVEN_UP: u8 = 2;

thread_local! {
    /// the add-on processes the sound on this thread now
    static IN_SOUND: Cell<bool> = const { Cell::new(false) };
}

/// Runs an add-on's `process`: the calls it makes meanwhile must not wait for the app.
pub(crate) fn in_sound<R>(f: impl FnOnce() -> R) -> R {
    IN_SOUND.set(true);
    let out = f();
    IN_SOUND.set(false);
    out
}

/// A request an add-on waits on.
pub struct Ask {
    pub addon: String,
    pub call: String,
    pub data: Value,
    reply: SyncSender<Value>,
    state: Arc<AtomicU8>,
}

impl Ask {
    /// The app takes it on (false: the add-on no longer waits, so nothing may be done).
    pub fn take(&self) -> bool {
        self.state.compare_exchange(WAITING, TAKEN, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }

    pub fn answer(self, answer: Value) {
        let _ = self.reply.send(answer);
    }
}

/// Where the add-ons' requests wait for the app.
#[derive(Default)]
pub struct Desk {
    open: AtomicBool,
    asks: Mutex<Vec<Ask>>,
    closing: Mutex<HashSet<String>>,
}

impl Desk {
    /// The app answers from now on (it does not while an add-on is only being checked).
    pub fn open(&self) {
        self.open.store(true, Ordering::Release);
    }

    pub fn ask(&self, addon: &str, call: &str, data: &Value, wake: impl Fn()) -> Value {
        if IN_SOUND.get() {
            return error(IN_PROCESS);
        }
        if !self.open.load(Ordering::Acquire) {
            return error(NOT_RUNNING);
        }
        let (reply, answer) = sync_channel(1);
        let state = Arc::new(AtomicU8::new(WAITING));
        {
            let (Ok(closing), Ok(mut asks)) = (self.closing.lock(), self.asks.lock()) else { return error(LATE) };
            if closing.contains(addon) {
                return error(CLOSING);
            }
            if asks.len() >= MAX_WAITING {
                return error(TOO_MANY);
            }
            asks.push(Ask { addon: addon.to_string(), call: call.to_string(), data: data.clone(), reply, state: state.clone() });
        }
        wake();
        match answer.recv_timeout(PATIENCE) {
            Ok(v) => v,
            Err(RecvTimeoutError::Disconnected) => error(CLOSING),
            Err(RecvTimeoutError::Timeout) => {
                if state.compare_exchange(WAITING, GIVEN_UP, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                    error(LATE)
                } else {
                    answer.recv_timeout(WORKING).unwrap_or_else(|_| error(LATE))
                }
            }
        }
    }

    pub fn take(&self) -> Vec<Ask> {
        self.asks.lock().map(|mut a| std::mem::take(&mut *a)).unwrap_or_default()
    }

    /// The add-on is being closed: nothing it asks is answered any more, so that it can end.
    pub fn close(&self, addon: &str) {
        if let (Ok(mut closing), Ok(mut asks)) = (self.closing.lock(), self.asks.lock()) {
            closing.insert(addon.to_string());
            asks.retain(|a| a.addon != addon);
        }
    }

    /// The add-on starts (again).
    pub fn reopen(&self, addon: &str) {
        if let Ok(mut closing) = self.closing.lock() {
            closing.remove(addon);
        }
    }
}

// ------------------------------------------------------------------- the library ---
/// What the player knows of a song besides its tags.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    pub liked: bool,
    pub disliked: bool,
    pub plays: i64,
    pub moods: Vec<String>,
    /// the album's id (`Query::within`)
    pub album: String,
}

/// A song with all the library knows of it (`addons::song_json()` and more).
pub fn details_json(t: &Track, k: &Known) -> Value {
    let Value::Object(mut song) = crate::addons::song_json(t) else { return Value::Null };
    let more = Obj::new()
        .put("codec", t.codec.as_str())
        .put("sample_rate", t.sample_rate)
        .put("bits", t.bits)
        .put("channels", t.channels)
        .put("bit_rate", t.bit_rate)
        .put("lossy", t.is_lossy)
        .put("size", t.size)
        .put("added", t.added as f64 / 1e9)
        .put("album_id", k.album.as_str())
        .put("liked", k.liked)
        .put("disliked", k.disliked)
        .put("plays", k.plays)
        .put("moods", Value::Array(k.moods.iter().map(|m| m.as_str().into()).collect()));
    if let Value::Object(more) = more.build() {
        song.extend(more);
    }
    Value::Object(song)
}

/// A request for a part of the library.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    /// one of `KINDS`
    pub of: String,
    /// the words that must occur in a song's or an album's names
    pub words: String,
    /// only the songs of this album, genre, playlist and so on: (one of `KINDS`, `liked` or
    /// `disliked`; its id)
    pub within: Option<(String, String)>,
    /// one of `SORTS` (songs only)
    pub sort: String,
    pub down: bool,
    pub from: usize,
    pub count: usize,
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn whole(v: &Value, key: &str, fallback: usize) -> usize {
    v.get(key).and_then(Value::as_f64).filter(|n| n.is_finite() && *n >= 0.0).map_or(fallback, |n| n as usize)
}

impl Query {
    pub fn read(v: &Value) -> Result<Query, String> {
        let of = v.get("of").and_then(Value::as_str).unwrap_or("songs").to_string();
        if !KINDS.contains(&of.as_str()) {
            return Err(format!("library has no {of:?}: ask for one of {}.", KINDS.join(", ")));
        }
        let within = match v.get("in").filter(|w| w.as_object().is_some()) {
            None => None,
            Some(w) => {
                let kind = text(w, "of");
                if !KINDS[1..].contains(&kind.as_str()) && !matches!(kind.as_str(), "liked" | "disliked") {
                    return Err(format!("There are no songs in {kind:?}."));
                }
                Some((kind, text(w, "id")))
            }
        };
        let sort = text(v, "sort");
        if !SORTS.contains(&sort.as_str()) {
            return Err(format!("Songs cannot be sorted by {sort:?}: choose one of {}.", SORTS[1..].join(", ")));
        }
        Ok(Query {
            of,
            words: text(v, "query"),
            within,
            sort,
            down: v.get("down").and_then(Value::as_bool).unwrap_or(false),
            from: whole(v, "from", 0),
            count: whole(v, "count", 100).min(MAX_ANSWER),
        })
    }

    /// The part of `all` asked for.
    pub fn part<'a, T>(&self, all: &'a [T]) -> &'a [T] {
        let from = self.from.min(all.len());
        &all[from..(from + self.count).min(all.len())]
    }
}

/// The songs of `songs` that hold the words, in the order asked for.
pub fn chosen<'a>(songs: impl IntoIterator<Item = &'a Track>, q: &Query, plays: &HashMap<String, i64>) -> Vec<&'a Track> {
    let words = textmatch::Query::new(&q.words);
    let mut out: Vec<&Track> =
        songs.into_iter().filter(|t| words.matches(&[&t.display_title(), &t.artist, &t.album, &t.album_artist, &t.composer, &t.genre_field()])).collect();
    let name = |s: &str| casefold(s.trim());
    match q.sort.as_str() {
        "title" => out.sort_by_cached_key(|t| name(&t.display_title())),
        "artist" => out.sort_by_cached_key(|t| (name(&t.display_artist()), name(&t.album), t.disc, t.track)),
        "album" => out.sort_by_cached_key(|t| (name(&t.album), t.disc, t.track)),
        "year" => out.sort_by_cached_key(|t| (t.year.clone(), name(&t.album), t.disc, t.track)),
        "added" => out.sort_by_key(|t| t.added),
        "plays" => out.sort_by_key(|t| plays.get(&t.path).copied().unwrap_or(0)),
        "duration" => out.sort_by(|a, b| a.duration.total_cmp(&b.duration)),
        "path" => out.sort_by(|a, b| a.path.cmp(&b.path)),
        _ => {}
    }
    if q.down {
        out.reverse();
    }
    out
}

/// The answer to `library`: `items` of `total`, from the one at `from` on.
pub fn part_json(q: &Query, total: usize, items: Vec<Value>, revision: u64) -> Value {
    Obj::new()
        .put("of", q.of.as_str())
        .put("total", total as i64)
        .put("from", q.from.min(total) as i64)
        .put("items", Value::Array(items))
        .put("revision", revision as i64)
        .build()
}

/// The paths a request names under `key` (texts, or songs with a `path`).
pub fn paths(v: &Value, key: &str) -> Vec<String> {
    let one = |v: &Value| v.as_str().or_else(|| v.get("path").and_then(Value::as_str)).filter(|p| !p.is_empty()).map(str::to_string);
    v.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(one).take(MAX_SONGS).collect()).unwrap_or_default()
}

/// A play of the history, without where it was heard.
pub fn play_json(p: &crate::stats::Play) -> Value {
    Obj::new()
        .put("path", p.path.as_str())
        .put("title", p.title.as_str())
        .put("artist", p.artist.as_str())
        .put("album", p.album.as_str())
        .put("started", p.started)
        .put("seconds", p.seconds)
        .put("duration", p.duration)
        .put("counted", crate::stats::counted(p))
        .build()
}

/// A song of an address or of a file outside the library (`play_address`).  Err: why not.
pub fn address_track(v: &Value) -> Result<(Track, String), String> {
    let address = text(v, "address");
    if !crate::upnp::is_network_path(&address) && !std::path::Path::new(&address).is_file() {
        return Err("play_address needs an address (http:// or https://) or a file.".into());
    }
    let or = |key: &str, other: &str| Some(text(v, key)).filter(|t| !t.is_empty()).unwrap_or_else(|| other.to_string());
    let title = or("title", &address);
    let track = Track {
        artist: text(v, "artist"),
        // (the covers shown are kept by album: without one, two addresses would share a cover)
        album: or("album", &title),
        title,
        duration: v.get("duration").and_then(Value::as_f64).filter(|d| d.is_finite() && *d > 0.0).unwrap_or(0.0),
        channels: 2,
        path: address,
        ..Default::default()
    };
    Ok((track, text(v, "cover")))
}

// ----------------------------------------------------------------- the messages ---
/// What changed of what the add-on follows (`TOPICS`).
pub fn changed_json(what: &[&str]) -> Value {
    Obj::new().put("type", "changed").put("what", Value::Array(what.iter().map(|w| (*w).into()).collect())).build()
}

/// What the player did after the user said yes or no to it (`change_tags`, `save_lyrics`).
pub fn done_json(call: &str, saved: usize, failed: usize) -> Value {
    Obj::new().put("type", "done").put("call", call).put("saved", saved as i64).put("failed", failed as i64).build()
}

/// A key of the ones a stage or a page asked for (`keys`).
pub fn key_json(place: &str, key: &str, down: bool, again: bool) -> Value {
    Obj::new().put("type", "key").put("in", place).put("key", key).put("down", down).put("again", again).build()
}

// ----------------------------------------------------------------- the pictures ---
/// The largest side of a picture an add-on hands over, and how many it may have.
pub const MAX_SIDE: usize = 4096;
pub const MAX_PICTURES: usize = 32;

/// A picture an add-on handed over (`pixels`): four bytes a pixel, red, green, blue, opacity.
#[derive(Clone)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Arc<Vec<u8>>,
    /// another number for each picture handed over
    pub version: u64,
}

static NEXT_VERSION: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
pub struct Pictures {
    all: Mutex<HashMap<(String, String), Picture>>,
}

impl Pictures {
    /// The request `pixels`: copies `width` × `height` pixels from the add-on's memory.
    ///
    /// # Safety
    /// `address` must point to that many pixels, which the add-on leaves alone until the call
    /// has returned.  (An add-on is a program in the player's own process: it promises this as
    /// it promises that its functions are functions.)
    pub(crate) unsafe fn take(&self, addon: &str, v: &Value) -> Result<(), String> {
        let (name, w, h) = (text(v, "name"), whole(v, "width", 0), whole(v, "height", 0));
        let Ok(mut all) = self.all.lock() else { return Err(LATE.into()) };
        let key = (addon.to_string(), name.clone());
        if w == 0 || h == 0 {
            all.remove(&key);
            return Ok(());
        }
        let address = v.get("address").and_then(Value::as_i64).unwrap_or(0) as usize;
        if name.is_empty() || w > MAX_SIDE || h > MAX_SIDE || address == 0 {
            return Err(format!("pixels needs a name, a width and a height of at most {MAX_SIDE}, and an address."));
        }
        if !all.contains_key(&key) && all.keys().filter(|k| k.0 == addon).count() >= MAX_PICTURES {
            return Err(format!("An add-on can hand over at most {MAX_PICTURES} pictures; one with the width 0 is taken back."));
        }
        let rgba = Arc::new(std::slice::from_raw_parts(address as *const u8, w * h * 4).to_vec());
        let version = NEXT_VERSION.fetch_add(1, Ordering::Relaxed);
        all.insert(key, Picture { width: w, height: h, rgba, version });
        Ok(())
    }

    pub fn get(&self, addon: &str, name: &str) -> Option<Picture> {
        self.all.lock().ok()?.get(&(addon.to_string(), name.to_string())).cloned()
    }

    /// The add-on was closed.
    pub fn forget(&self, addon: &str) {
        if let Ok(mut all) = self.all.lock() {
            all.retain(|k, _| k.0 != addon);
        }
    }
}

// ---------------------------------------------------------------- what is heard ---
/// The last samples heard of a song, before the equalizer and the volume.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    pub path: String,
    /// the second of the song the last sample is at
    pub position: f64,
    pub rate: u32,
    /// left, right, left…
    pub samples: Vec<f32>,
}

/// Gives the last `frames` frames heard (None: nothing is heard, or it is not known yet).
pub type Listen = Arc<dyn Fn(usize) -> Option<Heard> + Send + Sync>;

/// The most samples a side and the most bands `sound_now` gives.
pub const MAX_FRAMES: usize = 8_192;
pub const MAX_BANDS: usize = 256;
/// The quietest a band is said to be.
pub const FLOOR_DB: f64 = -100.0;

/// How loud `n` bands from 30 Hz to 18 kHz are, each as wide to the ear as the others, in dB
/// (0: a sine at full scale).
pub fn bands(heard: &Heard, n: usize) -> Vec<f64> {
    thread_local! {
        static PLANS: std::cell::RefCell<realfft::RealFftPlanner<f32>> = std::cell::RefCell::new(realfft::RealFftPlanner::new());
    }
    let frames = heard.samples.len() / 2;
    let quiet = vec![FLOOR_DB; n];
    if n == 0 || frames < 64 || heard.rate == 0 {
        return quiet;
    }
    let len = if frames.is_power_of_two() { frames } else { frames.next_power_of_two() / 2 };
    let last = &heard.samples[(frames - len) * 2..frames * 2];
    let mut sum = 0.0f32;
    let mut mono: Vec<f32> = last
        .chunks_exact(2)
        .enumerate()
        .map(|(i, s)| {
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / len as f32).cos();
            sum += w;
            (s[0] + s[1]) * 0.5 * w
        })
        .collect();
    let plan = PLANS.with(|p| p.borrow_mut().plan_fft_forward(len));
    let mut out = plan.make_output_vec();
    if plan.process(&mut mono, &mut out).is_err() {
        return quiet;
    }
    let top = 18_000.0f64.min(heard.rate as f64 / 2.0);
    let bin = |k: usize| 30.0 * (top / 30.0).powf(k as f64 / n as f64) * len as f64 / heard.rate as f64;
    (0..n)
        .map(|k| {
            let from = (bin(k).round() as usize).min(out.len() - 1);
            let to = (bin(k + 1).round() as usize).clamp(from + 1, out.len());
            let loudest = out[from..to].iter().map(|c| c.norm()).fold(0.0f32, f32::max);
            (20.0 * (2.0 * loudest as f64 / sum as f64).max(1e-9).log10()).clamp(FLOOR_DB, 0.0)
        })
        .collect()
}

/// The answer to `sound_now`: how loud each side is, and the bands and samples asked for.
pub fn heard_json(heard: Option<&Heard>, v: &Value) -> Value {
    let Some(h) = heard else { return Obj::new().put("path", "").put("position", 0.0).put("rate", 0i64).build() };
    let wanted = whole(v, "samples", 0).min(MAX_FRAMES);
    let round = |x: f64, by: f64| Value::Float((x * by).round() / by);
    let side = |s: usize| h.samples.iter().skip(s).step_by(2);
    let peak = |s: usize| side(s).fold(0.0f32, |a, x| a.max(x.abs())) as f64;
    let rms = |s: usize| (side(s).map(|x| (*x as f64).powi(2)).sum::<f64>() / (h.samples.len() / 2).max(1) as f64).sqrt();
    let last = |s: usize| {
        let frames = h.samples.len() / 2;
        Value::Array(side(s).skip(frames.saturating_sub(wanted)).map(|x| round(*x as f64, 1e5)).collect())
    };
    let n = whole(v, "bands", 0).min(MAX_BANDS);
    Obj::new()
        .put("path", h.path.as_str())
        .put("position", h.position)
        .put("rate", h.rate)
        .put("peak", Value::Array(vec![round(peak(0), 1e5), round(peak(1), 1e5)]))
        .put("rms", Value::Array(vec![round(rms(0), 1e5), round(rms(1), 1e5)]))
        .put_if("bands", n > 0, || Value::Array(bands(h, n).into_iter().map(|b| round(b, 10.0)).collect()))
        .put_if("left", wanted > 0, || last(0))
        .put_if("right", wanted > 0, || last(1))
        .build()
}

/// How many frames `sound_now` needs for what is asked for.
pub fn frames_for(v: &Value) -> usize {
    let bands = if whole(v, "bands", 0) > 0 { 4096 } else { 0 };
    whole(v, "samples", 0).min(MAX_FRAMES).max(bands).max(1024)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    fn track(title: &str, artist: &str, album: &str, added: i64) -> Track {
        Track { path: format!("/m/{title}.flac"), title: title.into(), artist: artist.into(), album: album.into(), added, duration: 100.0 + added as f64, ..Default::default() }
    }

    #[test]
    fn the_app_answers_an_add_on_that_waits() {
        let desk = Arc::new(Desk::default());
        let said = |v: &Value| v.get("error").and_then(Value::as_str).unwrap_or("").to_string();
        assert_eq!(said(&desk.ask("x", "library", &Value::Null, || {})), NOT_RUNNING);
        desk.open();
        assert_eq!(said(&in_sound(|| desk.ask("x", "library", &Value::Null, || {}))), IN_PROCESS);
        let ask = |desk: &Arc<Desk>, addon: &'static str| {
            let desk = desk.clone();
            std::thread::spawn(move || desk.ask(addon, "library", &Value::Int(7), || {}))
        };
        let next = |desk: &Desk| loop {
            if let Some(a) = desk.take().pop() {
                return a;
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        let waits = ask(&desk, "x");
        let a = next(&desk);
        assert_eq!((a.addon.as_str(), a.call.as_str(), &a.data), ("x", "library", &Value::Int(7)));
        assert!(a.take());
        a.answer(done());
        assert_eq!(waits.join().unwrap(), done());
        // an add-on that is being closed is not kept waiting, and asks nothing more
        let waits = ask(&desk, "x");
        while desk.asks.lock().unwrap().is_empty() {
            std::thread::sleep(Duration::from_millis(2));
        }
        desk.close("x");
        assert_eq!(said(&waits.join().unwrap()), CLOSING);
        assert_eq!(said(&desk.ask("x", "library", &Value::Null, || {})), CLOSING);
        desk.reopen("x");
        let waits = ask(&desk, "x");
        let a = next(&desk);
        drop(a);
        assert_eq!(said(&waits.join().unwrap()), CLOSING);
    }

    #[test]
    fn the_library_is_asked_for_in_parts() {
        let of = |t: &str| Query::read(&json::parse(t).unwrap());
        assert!(of(r#"{"of": "planets"}"#).is_err() && of(r#"{"sort": "mood"}"#).is_err() && of(r#"{"in": {"of": "songs"}}"#).is_err());
        let q = of(r#"{"in": {"of": "liked"}, "count": 99999}"#).unwrap();
        assert_eq!((q.of.as_str(), q.within, q.count), ("songs", Some(("liked".into(), String::new())), MAX_ANSWER));
        let songs = [track("Noon", "Ada", "Day", 3), track("dawn", "Ada", "Day", 1), track("Dusk", "Bo", "Day", 2)];
        let plays = HashMap::from([("/m/Dusk.flac".to_string(), 4)]);
        let titles = |t: &str| chosen(&songs, &of(t).unwrap(), &plays).iter().map(|t| t.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(r#"{"sort": "title"}"#), ["dawn", "Dusk", "Noon"]);
        assert_eq!(titles(r#"{"sort": "added", "down": true}"#), ["Noon", "Dusk", "dawn"]);
        assert_eq!(titles(r#"{"sort": "plays", "down": true}"#)[0], "Dusk");
        assert_eq!(titles(r#"{"query": "ada d"}"#), ["Noon", "dawn"], "each word in any of the names");
        assert_eq!(titles("{}"), ["Noon", "dawn", "Dusk"]);
        let part = of(r#"{"from": 2, "count": 5}"#).unwrap();
        assert_eq!((part.part(&songs).len(), of(r#"{"from": 9}"#).unwrap().part(&songs).len()), (1, 0));
        let v = details_json(&songs[0], &Known { liked: true, plays: 2, moods: vec!["Happy".into()], album: "k".into(), ..Default::default() });
        assert_eq!((v.get("title").and_then(Value::as_str), v.get("liked"), v.get("plays")), (Some("Noon"), Some(&Value::Bool(true)), Some(&Value::Int(2))));
        assert_eq!(paths(&json::parse(r#"{"songs": ["/a", {"path": "/b"}, 3, ""]}"#).unwrap(), "songs"), ["/a", "/b"]);
    }

    #[test]
    fn an_address_is_a_song_to_play() {
        let of = |t: &str| address_track(&json::parse(t).unwrap());
        let (t, cover) = of(r#"{"address": "https://radio.example/live", "title": "Radio", "cover": "/c.png"}"#).unwrap();
        assert_eq!((t.title.as_str(), t.path.as_str(), cover.as_str()), ("Radio", "https://radio.example/live", "/c.png"));
        for wrong in ["ftp://x/y", "concat:/a|/b", "/not/there.flac", ""] {
            assert!(of(&format!(r#"{{"address": "{wrong}"}}"#)).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn pictures_are_copied_and_taken_back() {
        let p = Pictures::default();
        let mut pixels = vec![7u8; 2 * 3 * 4];
        let ask = |w: usize, at: *const u8| Obj::new().put("name", "scope").put("width", w as i64).put("height", 3i64).put("address", at as usize as i64).build();
        unsafe { p.take("x", &ask(2, pixels.as_ptr())) }.unwrap();
        pixels.fill(1);
        let one = p.get("x", "scope").unwrap();
        assert_eq!((one.width, one.height, one.rgba.iter().all(|b| *b == 7)), (2, 3, true));
        unsafe { p.take("x", &ask(2, pixels.as_ptr())) }.unwrap();
        assert_ne!(p.get("x", "scope").unwrap().version, one.version);
        assert!(p.get("y", "scope").is_none(), "another add-on's");
        assert!(unsafe { p.take("x", &ask(5000, pixels.as_ptr())) }.is_err() && unsafe { p.take("x", &ask(2, std::ptr::null())) }.is_err());
        unsafe { p.take("x", &ask(0, std::ptr::null())) }.unwrap();
        assert!(p.get("x", "scope").is_none());
    }

    #[test]
    fn the_sound_heard_is_split_into_bands() {
        // a sine of 1 kHz at half of full scale on the left only
        let samples: Vec<f32> = (0..4096).flat_map(|i| [0.5 * (std::f32::consts::TAU * 1000.0 * i as f32 / 48_000.0).sin(), 0.0]).collect();
        let h = Heard { path: "/m/a.flac".into(), position: 3.0, rate: 48_000, samples };
        let b = bands(&h, 32);
        let loudest = (0..32).max_by(|x, y| b[*x].total_cmp(&b[*y])).unwrap();
        let middle = 30.0 * 600.0f64.powf((loudest as f64 + 0.5) / 32.0);
        assert!((800.0..1250.0).contains(&middle), "{middle} Hz");
        assert!((b[loudest] + 12.0).abs() < 1.6, "half on one side of two is -12 dB: {}", b[loudest]);
        assert!(b[0] < -60.0 && b[31] < -60.0);
        let v = heard_json(Some(&h), &json::parse(r#"{"bands": 8, "samples": 100}"#).unwrap());
        let len = |k: &str| v.get(k).and_then(Value::as_array).map(Vec::len);
        assert_eq!((len("bands"), len("left"), len("right")), (Some(8), Some(100), Some(100)));
        let peak: Vec<f64> = v.get("peak").and_then(Value::as_array).unwrap().iter().filter_map(Value::as_f64).collect();
        assert!((peak[0] - 0.5).abs() < 0.01 && peak[1] == 0.0);
        assert_eq!(heard_json(None, &Value::Null).get("path").and_then(Value::as_str), Some(""));
        assert_eq!(bands(&Heard::default(), 3), [FLOOR_DB; 3]);
    }
}
