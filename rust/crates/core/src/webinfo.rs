//! 2.32: a photo of each artist and a short description of each album, from MusicBrainz
//! and Wikipedia (the user's ask of 2026-12-13: "use Wikipedia API or MusicBrainz to have
//! artist photo … also … concise info regarding album").
//!
//! An album is found on MusicBrainz as a release group by its title and artist
//! (`find_release_group()`); the group's links (`url-rels`) name a Wikipedia article or its
//! Wikidata item, whose site links name the article in the language wanted, and the
//! article's introduction, cut to its first paragraph (`concise()`), is the description.
//! An artist is found through one of its albums (the credited artist with the same name),
//! else by name when only one artist has it (`find_artist()`); the image (P18) of its
//! Wikidata item is a picture on Wikimedia Commons, downloaded at `THUMB_WIDTH` and made a
//! square PNG (`photo_png()`), kept with its author and licence for the credit shown with it.
//!
//! 2.65: the infobox of an album's article also names its genres (`album_info()`,
//! `article_genres()`; `wikigenres.rs` reads them), kept as entries of their own (`GENRES`).
//!
//! 2.61: a composer is found through one of its songs, a work on MusicBrainz that names it
//! (`find_composer()`), else, as an artist, by name when only one has it; what follows is the
//! same as for an artist.
//!
//! The services get the care the app's other lookups get: MusicBrainz through its client
//! (one request a second across the app), Wikimedia one request at a time across the app
//! (`GATE`, at least `MIN_GAP_S` apart), the app named in the User-Agent, Retry-After
//! honoured, and nothing sent but the artist's and the album's names (never a path).  What is
//! found, and that nothing was, is kept in the table `webinfo` of library.sqlite
//! (`InfoStore`), the photos as PNG files beside it (`PHOTOS_DIR`), so a page is looked up
//! once (and `RETRY_DAYS` later again when nothing was found).  `$REALHIRES_WEBINFO` points
//! every request at one server, for the tests, which must never contact the real ones.
//!
//! Written for Universal Music Player against the services' published APIs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha1::{Digest, Sha1};

use crate::json::{self, Value};
use crate::lyrics::{self, normalize_name, Transport, TransportError};
use crate::musicbrainz::{self, MbError, MusicBrainzClient};
use crate::samename;
use crate::tagedit::clean_value;
use crate::wikigenres::{self, Named};

/// Tests: one server for MusicBrainz (`/ws/2/…`), Wikidata (`/wikidata/w/api.php`),
/// Wikipedia (`/<lang>wiki/w/api.php`) and Commons (`/commons/w/api.php`).
pub const SERVER_ENV: &str = "REALHIRES_WEBINFO";
pub const WIKIDATA_API: &str = "https://www.wikidata.org/w/api.php";
pub const COMMONS_API: &str = "https://commons.wikimedia.org/w/api.php";
/// The width of the picture asked of Commons (one of its standard thumbnail sizes).
pub const THUMB_WIDTH: u32 = 960;
/// The photos are kept as squares of this many pixels (220 points on a 2× screen).
pub const PHOTO_PX: u32 = 480;
/// A picture larger than this is not taken.
pub const MAX_PHOTO_BYTES: usize = 10 * 1024 * 1024;
/// The longest description kept (characters); longer ones end at a sentence before it.
pub const SUMMARY_CHARS: usize = 600;
/// A page about which nothing was found is looked up again after this many days.
pub const RETRY_DAYS: f64 = 30.0;
/// Between the starts of two Wikimedia requests.
pub const MIN_GAP_S: f64 = 0.2;
/// The longest Retry-After waited for; a longer one ends the lookup (asked again later).
pub const MAX_WAIT_S: f64 = 120.0;
pub const TIMEOUT_S: f64 = 20.0;
pub const MAX_ATTEMPTS: usize = 3;
/// MusicBrainz's lowest search score taken.
pub const MIN_SCORE: i64 = 80;
/// The albums tried when an artist is looked for through its albums.
pub const ARTIST_ALBUMS: usize = 2;
/// The songs tried when a composer is looked for through its works.
pub const COMPOSER_SONGS: usize = 2;
/// The photos' folder, beside library.sqlite.
pub const PHOTOS_DIR: &str = "artist-photos";

pub const ALBUM: &str = "album";
pub const ARTIST: &str = "artist";
/// 2.61: a composer who is not an artist of the library (one who is has the artist's entry)
pub const COMPOSER: &str = "composer";
/// 2.65: what an album's article names as its genres (`wikigenres.rs`; the album's key is
/// `genres_key()`)
pub const GENRES: &str = "genres";

#[derive(Clone, Debug, PartialEq)]
pub enum WebError {
    /// A lookup could not be made (a full sentence); it is tried again later.
    Failed(String),
    /// The app is closing.
    Stopped,
}

impl std::fmt::Display for WebError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WebError::Failed(m) => f.write_str(m),
            WebError::Stopped => f.write_str("stopped"),
        }
    }
}

impl From<MbError> for WebError {
    fn from(e: MbError) -> Self {
        match e {
            MbError::Failed(m) => WebError::Failed(m),
            MbError::Stopped => WebError::Stopped,
        }
    }
}

// ------------------------------------------------------------- addresses ---

/// Where each service is asked.
#[derive(Clone, Debug, PartialEq)]
pub struct Sources {
    pub musicbrainz: String,
    pub wikidata: String,
    pub commons: String,
    /// the tests' server, which also answers for Wikipedia
    base: Option<String>,
}

impl Sources {
    /// The real services (MusicBrainz at `musicbrainz_server`, the setting), or every one at
    /// `$REALHIRES_WEBINFO`.
    pub fn new(musicbrainz_server: &str) -> Sources {
        match test_server() {
            Some(base) => Sources {
                musicbrainz: base.clone(),
                wikidata: format!("{base}/wikidata/w/api.php"),
                commons: format!("{base}/commons/w/api.php"),
                base: Some(base),
            },
            None => Sources {
                musicbrainz: musicbrainz::normalize_server(musicbrainz_server),
                wikidata: WIKIDATA_API.into(),
                commons: COMMONS_API.into(),
                base: None,
            },
        }
    }

    /// The API of the Wikipedia in `lang` ("en", "ja").
    pub fn wikipedia(&self, lang: &str) -> String {
        match &self.base {
            Some(b) => format!("{b}/{lang}wiki/w/api.php"),
            None => format!("https://{lang}.wikipedia.org/w/api.php"),
        }
    }
}

/// `$REALHIRES_WEBINFO` without a trailing '/', when set.
pub fn test_server() -> Option<String> {
    std::env::var(SERVER_ENV).ok().map(|s| s.trim().trim_end_matches('/').to_string()).filter(|s| !s.is_empty())
}

/// The Wikipedia languages asked for, in order, for the app's language: its own, then English.
pub fn languages(app_language: &str) -> Vec<&'static str> {
    if app_language == "日本語" {
        vec!["ja", "en"]
    } else {
        vec!["en"]
    }
}

/// A title or file name in an address: spaces as '_', everything else that is not plain
/// ASCII percent-encoded.
fn quote_title(title: &str) -> String {
    let mut out = String::new();
    for b in title.replace(' ', "_").bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' | b'(' | b')' | b',' | b'\'' | b'!' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// An article's address, for its link.
pub fn article_url(lang: &str, title: &str) -> String {
    format!("https://{lang}.wikipedia.org/wiki/{}", quote_title(title))
}

/// Percent-decoding of an address's path (UTF-8; a bad sequence is kept as it is).
fn unquote(s: &str) -> String {
    fn hex(c: u8) -> Option<u8> {
        (c as char).to_digit(16).map(|d| d as u8)
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

// ---------------------------------------------------------------- client ---

/// Wikimedia's pace across the app (one request at a time): when the last request started,
/// the gap in use (0: `WikiClient::min_gap`; 2.33: doubled, up to `MAX_GAP_S`, after
/// Wikimedia asks to slow down, and narrowed by `musicbrainz::RELAX` after each answer), and
/// none before the last Retry-After.
#[derive(Clone, Copy, Debug)]
struct Gate {
    last: Option<f64>,
    gap: f64,
    not_before: f64,
}

static GATE: Mutex<Gate> = Mutex::new(Gate { last: None, gap: 0.0, not_before: 0.0 });

/// 2.33: the widest gap between Wikimedia requests after it asked to slow down.
pub const MAX_GAP_S: f64 = 10.0;

/// Requests to Wikidata, Wikipedia and Commons, one at a time across the app.
pub struct WikiClient {
    transport: Transport,
    stop: Option<Arc<AtomicBool>>,
    pub timeout: f64,
    pub min_gap: f64,
    pub max_bytes: usize,
    pub requests: usize,
}

impl Default for WikiClient {
    fn default() -> Self {
        Self::new()
    }
}

impl WikiClient {
    pub fn new() -> Self {
        WikiClient {
            transport: lyrics::http_transport_limited(MAX_PHOTO_BYTES as u64 + 1),
            stop: None,
            timeout: TIMEOUT_S,
            min_gap: if test_server().is_some() { 0.0 } else { MIN_GAP_S },
            max_bytes: MAX_PHOTO_BYTES,
            requests: 0,
        }
    }

    pub fn with_stop(mut self, stop: Arc<AtomicBool>) -> Self {
        self.stop = Some(stop);
        self
    }

    /// Another way to send requests (the tests).
    pub fn with_transport(mut self, t: Transport) -> Self {
        self.transport = t;
        self
    }

    pub fn with_min_gap(mut self, s: f64) -> Self {
        self.min_gap = s;
        self
    }

    fn stopped(&self) -> bool {
        self.stop.as_ref().is_some_and(|s| s.load(Ordering::Relaxed))
    }

    fn wait(&self, seconds: f64) -> Result<(), WebError> {
        let end = lyrics::monotonic() + seconds;
        loop {
            if self.stopped() {
                return Err(WebError::Stopped);
            }
            let left = end - lyrics::monotonic();
            if left <= 0.0 {
                return Ok(());
            }
            std::thread::sleep(Duration::from_secs_f64(left.min(0.05)));
        }
    }

    /// A JSON answer of a MediaWiki API (`api`: its api.php), or None for 404.
    pub fn get_json(&mut self, api: &str, params: &[(&str, &str)]) -> Result<Option<Value>, WebError> {
        let mut all: Vec<(String, String)> = params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        all.push(("format".into(), "json".into()));
        let url = format!("{api}?{}", lyrics::urlencode(&all));
        let Some(body) = self.fetch(&url, "application/json")? else { return Ok(None) };
        let host = host_of(&url);
        let bad = || WebError::Failed(format!("{host} sent an answer that could not be read."));
        let text = std::str::from_utf8(&body).map_err(|_| bad())?;
        let v = json::parse(text).map_err(|_| bad())?;
        if let Some(e) = v.get("error") {
            let info = e.get("info").and_then(Value::as_str).unwrap_or("");
            return Err(WebError::Failed(format!("{host} refused the request: {info}")));
        }
        Ok(matches!(v, Value::Object(_)).then_some(v))
    }

    /// A picture (or any file) at `url`, or None for 404.
    pub fn get_bytes(&mut self, url: &str) -> Result<Option<Vec<u8>>, WebError> {
        self.fetch(url, "image/*")
    }

    fn fetch(&mut self, url: &str, accept: &str) -> Result<Option<Vec<u8>>, WebError> {
        let got = self.ask(url, accept);
        if let Err(WebError::Failed(m)) = &got {
            crate::applog::error("webinfo", m);
        }
        got
    }

    fn ask(&mut self, url: &str, accept: &str) -> Result<Option<Vec<u8>>, WebError> {
        let ua = musicbrainz::user_agent();
        let headers = [("User-Agent", ua.as_str()), ("Accept", accept)];
        let host = host_of(url);
        let mut backoff = 1.0f64;
        let mut problem = String::new();
        for attempt in 1..=MAX_ATTEMPTS {
            let answer = {
                // one request at a time across the app, `min_gap` (or the gap in use) apart
                let mut gate = GATE.lock().unwrap_or_else(|e| e.into_inner());
                let gap = self.min_gap.max(gate.gap);
                let due = gate.last.map_or(0.0, |s| s + gap).max(gate.not_before);
                self.wait(due - lyrics::monotonic())?;
                gate.last = Some(lyrics::monotonic());
                self.requests += 1;
                (self.transport)(url, &headers, self.timeout)
            };
            let wait;
            match answer {
                Err(TransportError::Invalid(e)) => {
                    return Err(WebError::Failed(format!("The address {} is not valid: {e}.", lyrics::repr(url))))
                }
                Err(TransportError::Certificate(e)) => {
                    return Err(WebError::Failed(format!(
                    "Could not connect to {host} securely: the certificate of the server could not be verified ({e})."
                )))
                }
                Err(TransportError::Network(e)) => {
                    problem = format!("could not reach {host}: {e}");
                    wait = backoff;
                }
                Ok((status, hdrs, body)) => {
                    if status != 429 && status != 503 {
                        let mut gate = GATE.lock().unwrap_or_else(|e| e.into_inner());
                        gate.gap *= musicbrainz::RELAX;
                        if gate.gap <= self.min_gap + 0.01 {
                            gate.gap = 0.0;
                        }
                    }
                    if status == 200 {
                        if body.len() > self.max_bytes {
                            return Err(WebError::Failed(format!(
                                "{host} sent more than {} MB.",
                                self.max_bytes >> 20
                            )));
                        }
                        return Ok(Some(body));
                    }
                    if status == 404 {
                        return Ok(None);
                    }
                    if status == 429 || status == 503 {
                        let ra = hdrs
                            .iter()
                            .find(|(k, _)| k == "retry-after")
                            .and_then(|(_, v)| v.trim().parse::<f64>().ok())
                            .filter(|v| v.is_finite() && *v >= 0.0);
                        let w = ra.unwrap_or(backoff);
                        if w > MAX_WAIT_S {
                            return Err(WebError::Failed(format!(
                                "{host} is busy and asked to wait {w:.0} s; the lookup is tried again later."
                            )));
                        }
                        // 2.33: every request is spaced wider from now on, and none before `w`
                        let mut gate = GATE.lock().unwrap_or_else(|e| e.into_inner());
                        gate.gap = (gate.gap.max(self.min_gap).max(MIN_GAP_S) * 2.0).min(MAX_GAP_S);
                        gate.not_before = gate.not_before.max(lyrics::monotonic() + w.max(gate.gap));
                        problem = format!("{host} asked to slow down (HTTP {status})");
                        wait = 0.0;
                    } else if status >= 500 {
                        problem = format!("server error (HTTP {status})");
                        wait = backoff;
                    } else {
                        return Err(WebError::Failed(format!("{host} refused the request (HTTP {status}).")));
                    }
                }
            }
            if attempt < MAX_ATTEMPTS {
                crate::applog::warning("webinfo", &format!("{host}: {problem}; trying again"));
                self.wait(wait)?;
                backoff *= 2.0;
            }
        }
        Err(WebError::Failed(format!("No answer from {host} after {MAX_ATTEMPTS} attempts ({problem}).")))
    }
}

fn host_of(url: &str) -> String {
    let n = lyrics::netloc(url);
    if n.is_empty() {
        url.to_string()
    } else {
        n.to_string()
    }
}

// ------------------------------------------------------------ MusicBrainz ---

/// Two names of the same artist or album: the same once letter case, accents in width,
/// punctuation, "feat." and bracketed parts are put aside (`lyrics::normalize_name()`).
pub fn same_name(a: &str, b: &str) -> bool {
    let (x, y) = (normalize_name(a), normalize_name(b));
    !x.is_empty() && x == y
}

/// The search for an album's release group.
pub fn release_group_query(album: &str, artist: &str) -> String {
    let mut parts = vec![format!("releasegroup:{}", musicbrainz::phrase(album))];
    if !clean_value(artist).is_empty() {
        parts.push(format!("artist:{}", musicbrainz::phrase(artist)));
    }
    parts.join(" AND ")
}

/// A credited artist: MusicBrainz's id, its name, and the name it is credited with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Credited {
    pub id: String,
    pub name: String,
    pub as_name: String,
}

/// A release group of the search.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub id: String,
    pub title: String,
    pub score: i64,
    /// the credit as printed ("A feat. B")
    pub credit: String,
    pub artists: Vec<Credited>,
}

fn objects(v: Option<&Value>) -> impl Iterator<Item = &Value> {
    v.and_then(Value::as_array).into_iter().flatten().filter(|x| matches!(x, Value::Object(_)))
}

fn text(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).map(str::trim).unwrap_or("").to_string()
}

fn score(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Int(i)) => *i,
        Some(Value::Float(f)) => *f as i64,
        Some(Value::Str(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

/// The release groups of a search's answer, in its order.
pub fn parse_groups(data: &Value) -> Vec<Group> {
    objects(data.get("release-groups"))
        .map(|g| Group {
            id: text(g.get("id")),
            title: text(g.get("title")),
            score: score(g.get("score")),
            credit: musicbrainz::credit(g.get("artist-credit")),
            artists: objects(g.get("artist-credit"))
                .filter_map(|c| {
                    let a = c.get("artist")?;
                    Some(Credited { id: text(a.get("id")), name: text(a.get("name")), as_name: text(c.get("name")) })
                })
                .filter(|c| !c.id.is_empty())
                .collect(),
        })
        .filter(|g| !g.id.is_empty())
        .collect()
}

/// The first group (best scored) that is the album: the same title, the artist credited (or
/// no artist to compare), and a score of at least `MIN_SCORE`.
pub fn pick_group<'a>(groups: &'a [Group], album: &str, artist: &str) -> Option<&'a Group> {
    let artist = clean_value(artist);
    groups.iter().find(|g| {
        g.score >= MIN_SCORE
            && musicbrainz::same_title(&g.title, album)
            && (artist.is_empty()
                || musicbrainz::same_artist(&g.credit, &artist)
                || g.artists.iter().any(|c| same_name(&c.name, &artist) || same_name(&c.as_name, &artist)))
    })
}

/// The album's release group on MusicBrainz, or None when no certain match is found.
pub fn find_release_group(mb: &mut MusicBrainzClient, album: &str, artist: &str) -> Result<Option<Group>, WebError> {
    if clean_value(album).is_empty() {
        return Ok(None);
    }
    let params = [("query".to_string(), release_group_query(album, artist)), ("limit".to_string(), "10".to_string())];
    let Some(data) = mb.request("release-group", &params)? else { return Ok(None) };
    Ok(pick_group(&parse_groups(&data), album, artist).cloned())
}

/// The artists of an artist search with this name (or an alias of it) and a score of at
/// least `MIN_SCORE`: their ids.
pub fn artists_named(data: &Value, name: &str) -> Vec<String> {
    objects(data.get("artists"))
        .filter(|a| score(a.get("score")) >= MIN_SCORE)
        .filter(|a| {
            same_name(&text(a.get("name")), name)
                || objects(a.get("aliases")).any(|x| same_name(&text(x.get("name")), name))
        })
        .map(|a| text(a.get("id")))
        .filter(|id| !id.is_empty())
        .collect()
}

/// The artist called `name` in the credit of the recording that is certainly this song.
fn artist_of_recording(data: &Value, title: &str, name: &str) -> Option<String> {
    objects(data.get("recordings"))
        .filter(|r| score(r.get("score")) >= MIN_SCORE && musicbrainz::same_title(&text(r.get("title")), title))
        .flat_map(|r| objects(r.get("artist-credit")))
        .filter_map(|c| {
            let a = c.get("artist")?;
            let known_as = same_name(&text(a.get("name")), name) || same_name(&text(c.get("name")), name);
            Some(text(a.get("id"))).filter(|id| known_as && !id.is_empty())
        })
        .next()
}

/// The artist's id on MusicBrainz: the artist credited on one of its albums (`albums`, the
/// latest first; up to `ARTIST_ALBUMS` are tried) with this name, else the only artist of
/// that name.  None when that is not certain (two artists of the same name, say).
///
/// `songs` (title, album): given only for one of two artists of the library with this name
/// (2.62, `samename.rs`).  The albums may then be another artist's, who has them as a guest on a
/// song, so the first `ARTIST_ALBUMS` songs find them, and the name alone never does.
pub fn find_artist(
    mb: &mut MusicBrainzClient,
    name: &str,
    albums: &[String],
    songs: &[(String, String)],
) -> Result<Option<String>, WebError> {
    if clean_value(name).is_empty() {
        return Ok(None);
    }
    for album in albums.iter().filter(|a| !clean_value(a).is_empty()).take(ARTIST_ALBUMS) {
        if let Some(g) = find_release_group(mb, album, name)? {
            if let Some(c) = g.artists.iter().find(|c| same_name(&c.name, name) || same_name(&c.as_name, name)) {
                return Ok(Some(c.id.clone()));
            }
        }
    }
    if !songs.is_empty() {
        for (title, album) in songs.iter().filter(|s| !clean_value(&s.0).is_empty()).take(ARTIST_ALBUMS) {
            let query = musicbrainz::recording_query(&lyrics::search_title(title), name, &lyrics::search_title(album));
            let params = [("query".to_string(), query), ("limit".to_string(), "5".to_string())];
            let found = mb.request("recording", &params)?.and_then(|d| artist_of_recording(&d, title, name));
            if found.is_some() {
                return Ok(found);
            }
        }
        return Ok(None);
    }
    only_artist_named(mb, name)
}

/// The only artist of this name on MusicBrainz; None when no artist or several have it.
fn only_artist_named(mb: &mut MusicBrainzClient, name: &str) -> Result<Option<String>, WebError> {
    let params = [
        ("query".to_string(), format!("artist:{}", musicbrainz::phrase(name))),
        ("limit".to_string(), "5".to_string()),
    ];
    let Some(data) = mb.request("artist", &params)? else { return Ok(None) };
    let ids = artists_named(&data, name);
    Ok((ids.len() == 1).then(|| ids[0].clone()))
}

/// 2.61: the search for a composer's work (a song's title).
pub fn work_query(title: &str, composer: &str) -> String {
    format!("work:{} AND artist:{}", musicbrainz::phrase(title), musicbrainz::phrase(composer))
}

/// 2.61: the id of the person called `name` among a work's relations (its composer, lyricist,
/// writer or arranger).
fn writer_of(work: &Value, name: &str) -> Option<String> {
    objects(work.get("relations")).find_map(|r| {
        let a = r.get("artist")?;
        let id = text(a.get("id"));
        let named = same_name(&text(a.get("name")), name) || same_name(&text(r.get("target-credit")), name);
        (named && !id.is_empty()).then_some(id)
    })
}

/// 2.61: the composer's id on MusicBrainz: the person of this name behind a work called as one
/// of its songs (`songs`; up to `COMPOSER_SONGS` are tried), else the only artist of that name.
/// None when that is not certain.  `namesake`: one of two artists with the same name
/// (`samename.rs`), whom the name alone would not find.
pub fn find_composer(mb: &mut MusicBrainzClient, name: &str, songs: &[String], namesake: bool) -> Result<Option<String>, WebError> {
    if clean_value(name).is_empty() {
        return Ok(None);
    }
    for song in songs.iter().filter(|s| !clean_value(s).is_empty()).take(COMPOSER_SONGS) {
        let params = [("query".to_string(), work_query(song, name)), ("limit".to_string(), "5".to_string())];
        let Some(data) = mb.request("work", &params)? else { continue };
        let works: Vec<&Value> = objects(data.get("works"))
            .filter(|w| score(w.get("score")) >= MIN_SCORE && musicbrainz::same_title(&text(w.get("title")), song))
            .collect();
        if let Some(id) = works.iter().find_map(|w| writer_of(w, name)) {
            return Ok(Some(id));
        }
        // a search answer that does not say who wrote the works: the best one is asked for them
        let silent = works.iter().find(|w| objects(w.get("relations")).all(|r| r.get("artist").is_none()));
        if let Some(id) = silent.map(|w| text(w.get("id"))).filter(|id| !id.is_empty()) {
            let path = format!("work/{}", musicbrainz::quote_segment(&id));
            let work = mb.request(&path, &[("inc".to_string(), "artist-rels".to_string())])?;
            if let Some(id) = work.and_then(|w| writer_of(&w, name)) {
                return Ok(Some(id));
            }
        }
    }
    if namesake { Ok(None) } else { only_artist_named(mb, name) }
}

/// Where an entity's links lead: its Wikidata item and the Wikipedia articles (language, title).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Links {
    pub wikidata: Option<String>,
    pub wikipedia: Vec<(String, String)>,
}

/// "Q123" from a Wikidata address (`…/wiki/Q123`, `…/entity/Q123`).
pub fn wikidata_id(url: &str) -> Option<String> {
    let last = url.trim().trim_end_matches('/').rsplit('/').next()?;
    let ok = last.len() > 1 && last.starts_with('Q') && last[1..].bytes().all(|b| b.is_ascii_digit());
    ok.then(|| last.to_string())
}

/// (language, title) from a Wikipedia article's address.
pub fn wikipedia_article(url: &str) -> Option<(String, String)> {
    let rest = url.trim().split("://").nth(1)?;
    let (host, path) = rest.split_once('/')?;
    let lang = host.strip_suffix(".wikipedia.org")?.trim_start_matches("www.");
    let lang = lang.strip_suffix(".m").unwrap_or(lang);
    let title = path.strip_prefix("wiki/")?;
    let title = unquote(title.split(['?', '#']).next().unwrap_or("")).replace('_', " ");
    (!lang.is_empty() && !title.trim().is_empty()).then(|| (lang.to_string(), title.trim().to_string()))
}

/// The links among an entity's relations (MusicBrainz's `inc=url-rels`).
pub fn url_links(entity: &Value) -> Links {
    let mut out = Links::default();
    for r in objects(entity.get("relations")) {
        let url = text(r.get("url").and_then(|u| u.get("resource")));
        match text(r.get("type")).as_str() {
            "wikidata" if out.wikidata.is_none() => out.wikidata = wikidata_id(&url),
            "wikipedia" => out.wikipedia.extend(wikipedia_article(&url)),
            _ => {}
        }
    }
    out
}

fn links_of(mb: &mut MusicBrainzClient, entity: &str, id: &str) -> Result<Links, WebError> {
    let path = format!("{entity}/{}", musicbrainz::quote_segment(id));
    let data = mb.request(&path, &[("inc".to_string(), "url-rels".to_string())])?;
    Ok(data.map(|d| url_links(&d)).unwrap_or_default())
}

// --------------------------------------------------------------- Wikimedia ---

/// The articles about Wikidata item `qid` in those of `langs` that have one, in their order.
pub fn sitelinks(
    wiki: &mut WikiClient,
    src: &Sources,
    qid: &str,
    langs: &[&str],
) -> Result<Vec<(String, String)>, WebError> {
    let filter = langs.iter().map(|l| format!("{l}wiki")).collect::<Vec<_>>().join("|");
    let params = [("action", "wbgetentities"), ("ids", qid), ("props", "sitelinks"), ("sitefilter", filter.as_str())];
    let Some(data) = wiki.get_json(&src.wikidata, &params)? else { return Ok(vec![]) };
    Ok(sitelinks_of(&data, qid, langs))
}

pub fn sitelinks_of(data: &Value, qid: &str, langs: &[&str]) -> Vec<(String, String)> {
    let links = data.get("entities").and_then(|e| e.get(qid)).and_then(|q| q.get("sitelinks"));
    let title = |l: &&str| text(links.and_then(|x| x.get(&format!("{l}wiki"))).and_then(|s| s.get("title")));
    langs.iter().map(|l| (l.to_string(), title(l))).filter(|(_, t)| !t.is_empty()).collect()
}

/// The file name of item `qid`'s image (P18) on Commons: a preferred one, else the first
/// normal one.
pub fn image_name(wiki: &mut WikiClient, src: &Sources, qid: &str) -> Result<Option<String>, WebError> {
    let params = [("action", "wbgetclaims"), ("entity", qid), ("property", "P18")];
    let Some(data) = wiki.get_json(&src.wikidata, &params)? else { return Ok(None) };
    Ok(image_of(&data))
}

pub fn image_of(data: &Value) -> Option<String> {
    let claims: Vec<&Value> = objects(data.get("claims").and_then(|c| c.get("P18"))).collect();
    let value = |c: &Value| -> Option<String> {
        let snak = c.get("mainsnak")?;
        if text(snak.get("snaktype")) != "value" {
            return None;
        }
        let v = text(snak.get("datavalue").and_then(|d| d.get("value")));
        (!v.is_empty()).then_some(v)
    };
    let ranked = |rank: &str| claims.iter().filter(|c| text(c.get("rank")) == rank).find_map(|c| value(c));
    ranked("preferred").or_else(|| ranked("normal"))
}

/// An article: its introduction as plain text, its title (after redirects) and, when asked
/// for (2.65), the wikitext of its lead section, with the infobox.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Article {
    pub title: String,
    pub intro: String,
    pub wikitext: String,
}

/// The article called `title` in the Wikipedia of `lang`; `lead`: with its wikitext.
fn article(wiki: &mut WikiClient, src: &Sources, lang: &str, title: &str, lead: bool) -> Result<Option<Article>, WebError> {
    let mut params = vec![
        ("action", "query"),
        ("formatversion", "2"),
        ("prop", if lead { "extracts|revisions" } else { "extracts" }),
        ("exintro", "1"),
        ("explaintext", "1"),
        ("redirects", "1"),
        ("titles", title),
    ];
    if lead {
        params.extend([("rvprop", "content"), ("rvslots", "main"), ("rvsection", "0")]);
    }
    let Some(data) = wiki.get_json(&src.wikipedia(lang), &params)? else { return Ok(None) };
    Ok(article_of(&data))
}

pub fn article_of(data: &Value) -> Option<Article> {
    let page = objects(data.get("query").and_then(|q| q.get("pages"))).next()?;
    if page.get("missing").is_some_and(Value::truthy) || page.get("invalid").is_some_and(Value::truthy) {
        return None;
    }
    let intro = page.get("extract").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let wikitext = wikigenres::wikitext_of(data).unwrap_or_default();
    (!intro.is_empty() || !wikitext.is_empty()).then(|| Article { title: text(page.get("title")), intro, wikitext })
}

/// A picture on Commons: where to download it, its page, its author and licence.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommonsImage {
    pub url: String,
    pub page: String,
    pub author: String,
    pub licence: String,
}

pub fn commons_image(wiki: &mut WikiClient, src: &Sources, file: &str) -> Result<Option<CommonsImage>, WebError> {
    let title = format!("File:{file}");
    let width = THUMB_WIDTH.to_string();
    let params = [
        ("action", "query"),
        ("formatversion", "2"),
        ("prop", "imageinfo"),
        ("iiprop", "url|extmetadata"),
        ("iiurlwidth", width.as_str()),
        ("iiextmetadatafilter", "Artist|LicenseShortName"),
        ("titles", title.as_str()),
    ];
    let Some(data) = wiki.get_json(&src.commons, &params)? else { return Ok(None) };
    Ok(commons_image_of(&data))
}

pub fn commons_image_of(data: &Value) -> Option<CommonsImage> {
    let page = objects(data.get("query").and_then(|q| q.get("pages"))).next()?;
    let info = objects(page.get("imageinfo")).next()?;
    let url = Some(text(info.get("thumburl"))).filter(|u| !u.is_empty()).unwrap_or_else(|| text(info.get("url")));
    if url.is_empty() {
        return None;
    }
    let meta = |k: &str| strip_html(&text(info.get("extmetadata").and_then(|m| m.get(k)).and_then(|m| m.get("value"))));
    Some(CommonsImage {
        url,
        page: text(info.get("descriptionurl")),
        author: meta("Artist"),
        licence: meta("LicenseShortName"),
    })
}

/// Text without its HTML tags and with the common entities decoded, on one line.
pub fn strip_html(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#039;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// An article's introduction cut to what the album page shows: its first paragraph, and of a
/// paragraph longer than `SUMMARY_CHARS` the sentences that fit (else the words, and "…").
pub fn concise(extract: &str) -> String {
    let para = extract.split('\n').map(str::trim).find(|p| !p.is_empty()).unwrap_or("");
    let text = para.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= SUMMARY_CHARS {
        return text;
    }
    let cut: String = text.chars().take(SUMMARY_CHARS).collect();
    // the end of the last whole sentence ("." "!" "?" before a space, or "。" "！" "？")
    let mut end = 0;
    for (i, c) in cut.char_indices() {
        let next = cut[i + c.len_utf8()..].chars().next();
        let ends = matches!(c, '。' | '！' | '？') || (matches!(c, '.' | '!' | '?') && next == Some(' '));
        if ends {
            end = i + c.len_utf8();
        }
    }
    if end >= cut.len() / 3 {
        return cut[..end].trim_end().to_string();
    }
    match cut.rfind(' ') {
        Some(i) if i > cut.len() / 2 => format!("{}…", cut[..i].trim_end()),
        _ => format!("{}…", cut.trim_end()),
    }
}

// ------------------------------------------------------------------ lookups ---

/// An album's or artist's description and the article it comes from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub text: String,
    pub lang: String,
    pub title: String,
    pub url: String,
}

/// 2.65: what an album's article names as its genres, and the article.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AlbumGenres {
    pub names: Vec<Named>,
    pub lang: String,
    pub title: String,
}

/// The description of `album` by `artist` from Wikipedia, in the first of `langs` that has
/// an article about it, and (2.65, with `genres`) the genres in its article in the first of
/// `wikigenres::LANGS` that names some; None for what is not found.
pub fn album_info(
    mb: &mut MusicBrainzClient,
    wiki: &mut WikiClient,
    src: &Sources,
    album: &str,
    artist: &str,
    langs: &[&str],
    genres: bool,
) -> Result<(Option<About>, Option<AlbumGenres>), WebError> {
    let Some(group) = find_release_group(mb, album, artist)? else { return Ok((None, None)) };
    let links = links_of(mb, "release-group", &group.id)?;
    if !genres {
        return Ok((describe(wiki, src, &links, langs)?, None));
    }
    let mut all = langs.to_vec();
    all.extend(wikigenres::LANGS.iter().filter(|l| !langs.contains(l)));
    let articles = articles_of(wiki, src, &links, &all)?;
    let titled = |l: &&str| articles.iter().find(|(x, _)| x == *l).cloned();
    let wanted: Vec<(String, String)> = wikigenres::LANGS.iter().filter_map(|l| titled(&l)).collect();
    let mut about = None;
    let mut seen: Option<(String, Article)> = None;
    if let Some((lang, title)) = langs.iter().find_map(|l| titled(&l)) {
        // (one request for both where it is the article asked for the genres first)
        let lead = wanted.first().is_some_and(|(l, _)| *l == lang);
        if let Some(a) = article(wiki, src, &lang, &title, lead)? {
            about = about_of(&lang, &a);
            seen = lead.then_some((lang, a));
        }
    }
    for (lang, title) in wanted {
        let a = match seen.take() {
            Some((l, a)) if l == lang => Some(a),
            _ => article(wiki, src, &lang, &title, true)?,
        };
        if let Some(found) = a.map(|a| genres_of(wiki, src, &lang, &a)).transpose()?.flatten() {
            return Ok((about, Some(found)));
        }
    }
    Ok((about, None))
}

/// 2.65: the genres of the album that the article `title` in `lang` is about (its description
/// was found before, so MusicBrainz need not be asked again): the English article's, else its own.
pub fn article_genres(wiki: &mut WikiClient, src: &Sources, lang: &str, title: &str) -> Result<Option<AlbumGenres>, WebError> {
    if lang != "en" {
        if let Some(t) = english_titles(wiki, src, lang, title)?.remove(title) {
            let found = article(wiki, src, "en", &t, true)?.map(|a| genres_of(wiki, src, "en", &a)).transpose()?.flatten();
            if found.is_some() {
                return Ok(found);
            }
        }
    }
    match article(wiki, src, lang, title, true)? {
        Some(a) => genres_of(wiki, src, lang, &a),
        None => Ok(None),
    }
}

/// The titles of the English articles about what the articles `titles` ("a|b") in `lang` are about.
fn english_titles(wiki: &mut WikiClient, src: &Sources, lang: &str, titles: &str) -> Result<HashMap<String, String>, WebError> {
    let params = [
        ("action", "query"),
        ("formatversion", "2"),
        ("prop", "langlinks"),
        ("lllang", "en"),
        ("lllimit", "max"),
        ("redirects", "1"),
        ("titles", titles),
    ];
    Ok(wiki.get_json(&src.wikipedia(lang), &params)?.map(|d| wikigenres::english_titles(&d)).unwrap_or_default())
}

/// The genres in the infobox of an article, None when it names none; what a Japanese article
/// links to gets the title of the English article about it.
fn genres_of(wiki: &mut WikiClient, src: &Sources, lang: &str, a: &Article) -> Result<Option<AlbumGenres>, WebError> {
    let mut names = wikigenres::infobox_genres(&a.wikitext);
    if names.is_empty() {
        return Ok(None);
    }
    if lang != "en" {
        let mut ask: Vec<&str> = vec![];
        for g in names.iter().filter(|g| !g.english && !g.target.is_empty()) {
            if !ask.contains(&g.target.as_str()) {
                ask.push(&g.target);
            }
        }
        if !ask.is_empty() {
            let english = english_titles(wiki, src, lang, &ask.join("|"))?;
            for g in names.iter_mut().filter(|g| !g.english) {
                if let Some(t) = english.get(&g.target) {
                    (g.target, g.english) = (t.clone(), true);
                }
            }
        }
    }
    Ok(Some(AlbumGenres { names, lang: lang.into(), title: a.title.clone() }))
}

/// The articles that `links` lead to in `langs`: MusicBrainz's own links to Wikipedia, else
/// those of the Wikidata item (language, title).
fn articles_of(wiki: &mut WikiClient, src: &Sources, links: &Links, langs: &[&str]) -> Result<Vec<(String, String)>, WebError> {
    let mut out: Vec<(String, String)> = vec![];
    for l in langs {
        out.extend(links.wikipedia.iter().find(|(x, _)| x == l).cloned());
    }
    if let Some(q) = links.wikidata.as_deref().filter(|_| out.len() < langs.len()) {
        for (lang, title) in sitelinks(wiki, src, q, langs)? {
            if !out.iter().any(|(l, _)| *l == lang) {
                out.push((lang, title));
            }
        }
    }
    Ok(out)
}

/// The description in the article that `links` lead to (a Wikipedia link of MusicBrainz in
/// one of `langs`, else the Wikidata item's article), in the first of `langs` that has one.
fn describe(wiki: &mut WikiClient, src: &Sources, links: &Links, langs: &[&str]) -> Result<Option<About>, WebError> {
    let mut found = langs.iter().find_map(|l| links.wikipedia.iter().find(|(x, _)| x == l).cloned());
    if found.is_none() {
        if let Some(q) = &links.wikidata {
            found = sitelinks(wiki, src, q, langs)?.into_iter().next();
        }
    }
    let Some((lang, title)) = found else { return Ok(None) };
    Ok(article(wiki, src, &lang, &title, false)?.and_then(|a| about_of(&lang, &a)))
}

/// The description an article gives.
fn about_of(lang: &str, a: &Article) -> Option<About> {
    let text = concise(&a.intro);
    (!text.is_empty()).then(|| About { url: article_url(lang, &a.title), text, lang: lang.into(), title: a.title.clone() })
}

/// An artist's photo: a square PNG and its credit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArtistPhoto {
    pub png: Vec<u8>,
    pub author: String,
    pub licence: String,
    /// the picture's page on Commons
    pub page: String,
}

/// What was found about an artist: the photo and the description, either or both.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArtistInfo {
    pub photo: Option<ArtistPhoto>,
    pub about: Option<About>,
}

/// The photo and the description of the artist called `name` (whose albums in the library
/// are `albums`, the latest first; `songs`: see `find_artist()`), the description in the first
/// of `langs` that has one; None when the artist is not found or neither is.
pub fn artist_info(
    mb: &mut MusicBrainzClient,
    wiki: &mut WikiClient,
    src: &Sources,
    name: &str,
    albums: &[String],
    songs: &[(String, String)],
    langs: &[&str],
) -> Result<Option<ArtistInfo>, WebError> {
    match find_artist(mb, name, albums, songs)? {
        Some(id) => person_info(mb, wiki, src, &id, langs),
        None => Ok(None),
    }
}

/// 2.61: `artist_info()` for a composer, found through the titles of its songs (`namesake`: see
/// `find_composer()`).
pub fn composer_info(
    mb: &mut MusicBrainzClient,
    wiki: &mut WikiClient,
    src: &Sources,
    name: &str,
    songs: &[String],
    namesake: bool,
    langs: &[&str],
) -> Result<Option<ArtistInfo>, WebError> {
    match find_composer(mb, name, songs, namesake)? {
        Some(id) => person_info(mb, wiki, src, &id, langs),
        None => Ok(None),
    }
}

/// The photo and the description of the artist with this id on MusicBrainz.
fn person_info(
    mb: &mut MusicBrainzClient,
    wiki: &mut WikiClient,
    src: &Sources,
    id: &str,
    langs: &[&str],
) -> Result<Option<ArtistInfo>, WebError> {
    let links = links_of(mb, "artist", id)?;
    let photo = match &links.wikidata {
        Some(q) => photo_of(wiki, src, q)?,
        None => None,
    };
    let about = describe(wiki, src, &links, langs)?;
    if photo.is_none() && about.is_none() {
        return Ok(None);
    }
    Ok(Some(ArtistInfo { photo, about }))
}

/// The photo of the Wikidata item `qid` (its image on Commons), as a square PNG.
fn photo_of(wiki: &mut WikiClient, src: &Sources, qid: &str) -> Result<Option<ArtistPhoto>, WebError> {
    let Some(file) = image_name(wiki, src, qid)? else { return Ok(None) };
    let Some(img) = commons_image(wiki, src, &file)? else { return Ok(None) };
    let Some(bytes) = wiki.get_bytes(&img.url)? else { return Ok(None) };
    let Some(png) = photo_png(&bytes, PHOTO_PX) else {
        crate::applog::warning("webinfo", &format!("The picture {} could not be read.", lyrics::repr(&file)));
        return Ok(None);
    };
    Ok(Some(ArtistPhoto { png, author: img.author, licence: img.licence, page: img.page }))
}

/// A square PNG of `size` pixels from a photo, by FFmpeg: the photo made to fill the square,
/// the middle of a wide one kept and the upper part of a tall one (where faces are).
pub fn photo_png(data: &[u8], size: u32) -> Option<Vec<u8>> {
    let vf = format!(
        "scale=w={size}:h={size}:force_original_aspect_ratio=increase,crop={size}:{size}:(iw-{size})/2:(ih-{size})/4"
    );
    let mut cmd = crate::probe::command(crate::probe::tool("ffmpeg"));
    cmd.args([
        "-v",
        "error",
        "-nostdin",
        "-i",
        "pipe:0",
        "-frames:v",
        "1",
        "-vf",
        &vf,
        "-f",
        "image2pipe",
        "-c:v",
        "png",
        "-",
    ]);
    crate::covers::run_output(cmd, Some(data)).filter(|d| d.starts_with(b"\x89PNG"))
}

// -------------------------------------------------------------- the store ---

const TABLE: &str = "CREATE TABLE IF NOT EXISTS webinfo (kind TEXT, key TEXT, found INTEGER, text TEXT, lang TEXT, \
                     title TEXT, url TEXT, photo TEXT, author TEXT, licence TEXT, page TEXT, time REAL, \
                     PRIMARY KEY (kind, key))";

/// What is known about an album (`ALBUM`), an artist (`ARTIST`) or a composer (`COMPOSER`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub found: bool,
    /// the album's or artist's description, its language, the article's title and address
    pub text: String,
    pub lang: String,
    pub title: String,
    pub url: String,
    /// an artist's photo: its file in the photos' folder, author, licence and page on Commons
    pub photo: String,
    pub author: String,
    pub licence: String,
    pub page: String,
    /// when it was looked up (seconds since 1970)
    pub time: f64,
}

impl Entry {
    pub fn about(info: &About, time: f64) -> Entry {
        Entry {
            found: true,
            text: info.text.clone(),
            lang: info.lang.clone(),
            title: info.title.clone(),
            url: info.url.clone(),
            time,
            ..Default::default()
        }
    }

    /// 2.65: an album's genres, as its article names them.
    pub fn genres(g: &AlbumGenres, time: f64) -> Entry {
        let url = article_url(&g.lang, &g.title);
        Entry { found: true, text: wikigenres::to_text(&g.names), lang: g.lang.clone(), title: g.title.clone(), url, time, ..Default::default() }
    }

    pub fn none(time: f64) -> Entry {
        Entry { time, ..Default::default() }
    }
}

fn key_part(s: &str) -> String {
    let n = normalize_name(s);
    if n.is_empty() {
        clean_value(s).to_lowercase()
    } else {
        n
    }
}

/// An artist's name in a key.  2.62: of two artists with the same name, one the app calls by
/// another name (`samename.rs`) has keys of their own, although `normalize_name()` drops the
/// "(2)" of "Eve (2)".
fn artist_part(name: &str) -> String {
    match samename::tag_name(name) {
        Some(tag) => format!("{}\u{1e}{}", key_part(&tag), samename::name_key(name)),
        None => key_part(name),
    }
}

/// The store's key of an album (its artist and title, as names are compared, and the
/// languages asked for).
pub fn album_key(artist: &str, album: &str, langs: &[&str]) -> String {
    format!("{}\u{1f}{}\u{1f}{}", key_part(artist), key_part(album), langs.join(","))
}

/// 2.65: the store's key of an album's genres: its artist and title, in whatever language.
pub fn genres_key(artist: &str, album: &str) -> String {
    format!("{}\u{1f}{}", key_part(artist), key_part(album))
}

/// The store's key of an artist (its name, as names are compared, and the languages asked
/// for).
pub fn artist_key(name: &str, langs: &[&str]) -> String {
    format!("{}\u{1f}{}", artist_part(name), langs.join(","))
}

/// 2.61: the store's key of a composer: never an artist's, whose photo's file is named by its
/// key too.
pub fn composer_key(name: &str, langs: &[&str]) -> String {
    format!("composer\u{1f}{}", artist_key(name, langs))
}

/// The photo's file name: the SHA-1 of the artist's key.
pub fn photo_name(key: &str) -> String {
    let digest = Sha1::digest(key.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("{hex}.png")
}

pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// What was found (table `webinfo` of library.sqlite) and the photos (`PHOTOS_DIR` beside it).
pub struct InfoStore {
    db: rusqlite::Connection,
    pub dir: PathBuf,
}

impl InfoStore {
    /// `path`: library.sqlite (None: `musiclib::default_path()`).
    pub fn open(path: Option<&Path>) -> rusqlite::Result<InfoStore> {
        let path = path.map(Path::to_path_buf).unwrap_or_else(crate::musiclib::default_path);
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let _ = std::fs::create_dir_all(&folder);
        let db = rusqlite::Connection::open(&path)?;
        db.busy_timeout(Duration::from_secs(30))?;
        db.execute(TABLE, [])?;
        Ok(InfoStore { db, dir: folder.join(PHOTOS_DIR) })
    }

    /// What is known, unless nothing was found more than `RETRY_DAYS` before `now` or an
    /// artist's photo file is gone (then it is looked up again).
    pub fn get(&self, kind: &str, key: &str, now: f64) -> Option<Entry> {
        let e = self
            .db
            .query_row(
                "SELECT found, text, lang, title, url, photo, author, licence, page, time FROM webinfo \
                 WHERE kind = ? AND key = ?",
                [kind, key],
                |r| {
                    Ok(Entry {
                        found: r.get::<_, i64>(0)? != 0,
                        text: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                        lang: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        title: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                        url: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                        photo: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                        author: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
                        licence: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
                        page: r.get::<_, Option<String>>(8)?.unwrap_or_default(),
                        time: r.get::<_, Option<f64>>(9)?.unwrap_or(0.0),
                    })
                },
            )
            .ok()?;
        if !e.found && now - e.time > RETRY_DAYS * 86400.0 {
            return None;
        }
        if e.found && !e.photo.is_empty() && !self.dir.join(&e.photo).is_file() {
            return None;
        }
        Some(e)
    }

    pub fn put(&self, kind: &str, key: &str, e: &Entry) {
        let _ = self.db.execute(
            "INSERT OR REPLACE INTO webinfo VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            rusqlite::params![
                kind,
                key,
                e.found as i64,
                e.text,
                e.lang,
                e.title,
                e.url,
                e.photo,
                e.author,
                e.licence,
                e.page,
                e.time
            ],
        );
    }

    /// 2.65: every album's genres found so far, by `genres_key()`.
    pub fn album_genres(&self) -> HashMap<String, Vec<Named>> {
        let read = || -> rusqlite::Result<HashMap<String, Vec<Named>>> {
            let mut q = self.db.prepare("SELECT key, text FROM webinfo WHERE kind = ? AND found != 0")?;
            let rows = q.query_map([GENRES], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())))?;
            rows.map(|r| r.map(|(key, text)| (key, wikigenres::from_text(&text)))).collect()
        };
        read().unwrap_or_default()
    }

    /// Keep what was found about an artist or composer (`kind`): its entry, and its photo
    /// (written through a temp file).  The entry is returned also when the photo could not be
    /// written (then without it).
    pub fn put_person(&self, kind: &str, key: &str, info: &ArtistInfo, time: f64) -> Entry {
        let mut e = artist_entry(info, time);
        if let Some(photo) = &info.photo {
            let name = photo_name(key);
            match self.write_photo(&name, &photo.png) {
                Ok(()) => e.photo = name,
                Err(why) => {
                    crate::applog::warning("webinfo", &format!("The artist's photo could not be kept: {why}."));
                }
            }
        }
        self.put(kind, key, &e);
        e
    }

    fn write_photo(&self, name: &str, png: &[u8]) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join(format!(".{name}.tmp"));
        std::fs::write(&tmp, png)?;
        std::fs::rename(&tmp, self.dir.join(name))
    }

    /// An artist's photo file.
    pub fn photo_path(&self, e: &Entry) -> Option<PathBuf> {
        (!e.photo.is_empty()).then(|| self.dir.join(&e.photo))
    }

    /// Forget what was looked up (and delete its photos; the photos the user chose stay); the
    /// number of entries.
    pub fn forget(&self) -> usize {
        if let Ok(files) = std::fs::read_dir(&self.dir) {
            for f in files.flatten() {
                if !f.file_name().to_string_lossy().starts_with(CHOSEN_PREFIX) {
                    let _ = std::fs::remove_file(f.path());
                }
            }
        }
        self.db.execute("DELETE FROM webinfo", []).unwrap_or(0)
    }
}

// ------------------------------------------------------ photos the user chose ---

/// The file names of the photos the user chose start with this.
pub const CHOSEN_PREFIX: &str = "chosen-";

/// The folder of the photos (`PHOTOS_DIR` beside library.sqlite; `library`: its path, None:
/// `musiclib::default_path()`).
pub fn photos_dir(library: Option<&Path>) -> PathBuf {
    let path = library.map(Path::to_path_buf).unwrap_or_else(crate::musiclib::default_path);
    path.parent().map(Path::to_path_buf).unwrap_or_default().join(PHOTOS_DIR)
}

/// The file of the photo the user chose for the artist `name` (whatever the app's language).
pub fn chosen_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{CHOSEN_PREFIX}{}", photo_name(&artist_part(name))))
}

/// Why a picture could not be made the artist's photo.
#[derive(Clone, Debug, PartialEq)]
pub enum ChooseError {
    /// FFmpeg could not read it as a picture
    NotAPicture,
    /// it could not be written (the reason)
    Write(String),
}

/// Make the picture `data` (a JPEG, PNG or any picture FFmpeg reads) the photo of the artist
/// `name`, square as the looked-up photos, kept in `dir`; it is shown instead of the photo
/// from the internet, also when the lookups are turned off.
pub fn choose_photo(dir: &Path, name: &str, data: &[u8]) -> Result<(), ChooseError> {
    let png = photo_png(data, PHOTO_PX).ok_or(ChooseError::NotAPicture)?;
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let path = chosen_path(dir, name);
        let tmp = path.with_extension("png.tmp");
        std::fs::write(&tmp, &png)?;
        std::fs::rename(&tmp, &path)
    };
    write().map_err(|e| ChooseError::Write(e.to_string()))
}

/// Go back to the automatic photo of the artist `name`: the chosen one is deleted. Whether
/// there was one.
pub fn forget_chosen(dir: &Path, name: &str) -> bool {
    std::fs::remove_file(chosen_path(dir, name)).is_ok()
}

/// The entry of what was found about an artist, without the photo's file (which
/// `InfoStore::put_person()` names once it is written).
pub fn artist_entry(info: &ArtistInfo, time: f64) -> Entry {
    let mut e = match &info.about {
        Some(a) => Entry::about(a, time),
        None => Entry { found: true, time, ..Default::default() },
    };
    if let Some(p) = &info.photo {
        e.author = p.author.clone();
        e.licence = p.licence.clone();
        e.page = p.page.clone();
    }
    e
}

/// The credit shown with a photo: "Photo: <author> · <licence> · Wikimedia Commons".
pub fn photo_credit(author: &str, licence: &str) -> String {
    let mut parts = vec![];
    if !author.is_empty() {
        parts.push(author.to_string());
    }
    if !licence.is_empty() {
        parts.push(licence.to_string());
    }
    parts.push("Wikimedia Commons".to_string());
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(text: &str) -> Value {
        json::parse(text).unwrap()
    }

    /// A transport answering from a table of (address part → body), recording the addresses.
    fn fake(answers: Vec<(&'static str, String)>, seen: Arc<Mutex<Vec<String>>>) -> Transport {
        Box::new(move |url: &str, headers: &[(&str, &str)], _t: f64| {
            assert!(headers.iter().any(|(k, v)| *k == "User-Agent" && v.starts_with("UniversalMusicPlayer/")));
            seen.lock().unwrap().push(url.to_string());
            for (part, body) in &answers {
                if url.contains(part) {
                    return Ok((200, vec![], body.clone().into_bytes()));
                }
            }
            Ok((404, vec![], vec![]))
        })
    }

    #[test]
    fn names_queries_and_addresses() {
        assert!(same_name("The Beatles", "the beatles"));
        assert!(same_name("Abbey Road (Remastered)", "Abbey Road"));
        assert!(!same_name("Beatles", "The Beatles Revival Band"));
        assert!(!same_name("", ""));
        assert_eq!(
            release_group_query("OK \"Computer\"", "Radiohead"),
            "releasegroup:\"OK \\\"Computer\\\"\" AND artist:\"Radiohead\""
        );
        assert_eq!(release_group_query("1", ""), "releasegroup:\"1\"");
        assert_eq!(wikidata_id("https://www.wikidata.org/wiki/Q213434"), Some("Q213434".into()));
        assert_eq!(wikidata_id("http://www.wikidata.org/entity/Q5/"), Some("Q5".into()));
        assert_eq!(wikidata_id("https://www.wikidata.org/wiki/Property:P18"), None);
        assert_eq!(
            wikipedia_article("https://en.wikipedia.org/wiki/OK_Computer"),
            Some(("en".into(), "OK Computer".into()))
        );
        assert_eq!(
            wikipedia_article("https://ja.wikipedia.org/wiki/%E3%81%82%E3%81%84"),
            Some(("ja".into(), "あい".into()))
        );
        assert_eq!(wikipedia_article("https://example.org/wiki/X"), None);
        assert_eq!(article_url("en", "Kid A (album)"), "https://en.wikipedia.org/wiki/Kid_A_(album)");
        assert_eq!(article_url("ja", "あい"), "https://ja.wikipedia.org/wiki/%E3%81%82%E3%81%84");
        assert_eq!(languages("日本語"), vec!["ja", "en"]);
        assert_eq!(languages("English"), vec!["en"]);
        assert_eq!(strip_html("<a href=\"x\">Jane &amp; Co</a>\n <i>(talk)</i>"), "Jane & Co (talk)");
        assert_eq!(photo_credit("Jane", "CC BY-SA 4.0"), "Jane · CC BY-SA 4.0 · Wikimedia Commons");
        assert_eq!(photo_credit("", ""), "Wikimedia Commons");
        assert_eq!(
            album_key("The Band", "Night Drive (Deluxe)", &["en"]),
            album_key("the band", "Night Drive", &["en"])
        );
        assert_ne!(album_key("A", "B", &["ja", "en"]), album_key("A", "B", &["en"]));
        assert_eq!(photo_name("x").len(), 44);
    }

    #[test]
    fn a_concise_description() {
        assert_eq!(concise("\n  First   paragraph.\nSecond one."), "First paragraph.");
        let long = "Word ".repeat(40) + "ends here. " + &"More words go on and on. ".repeat(40);
        let c = concise(&long);
        assert!(c.ends_with("on and on.") || c.ends_with("ends here."), "{c}");
        assert!(c.chars().count() <= SUMMARY_CHARS);
        let ja = "これはアルバムです。".repeat(100);
        let c = concise(&ja);
        assert!(c.ends_with('。') && c.chars().count() <= SUMMARY_CHARS, "{c}");
        let words = "word ".repeat(200);
        let c = concise(&words);
        assert!(c.ends_with("word…"), "{c}");
        assert_eq!(concise(""), "");
    }

    #[test]
    fn release_groups_and_artists_are_matched_with_care() {
        let data = obj(r#"{"release-groups":[
                {"id":"rg-live","score":100,"title":"Night Drive Live","artist-credit":[{"name":"The Example Band","artist":{"id":"a1","name":"The Example Band"}}]},
                {"id":"rg-other","score":95,"title":"Night Drive","artist-credit":[{"name":"Someone Else","artist":{"id":"a9","name":"Someone Else"}}]},
                {"id":"rg-1","score":90,"title":"Night Drive","artist-credit":[{"name":"The Example Band","joinphrase":" feat. ","artist":{"id":"a1","name":"The Example Band"}},{"name":"Guest","artist":{"id":"a2","name":"Guest"}}]},
                {"id":"rg-low","score":40,"title":"Night Drive","artist-credit":[{"name":"The Example Band","artist":{"id":"a1","name":"The Example Band"}}]}
            ]}"#);
        let groups = parse_groups(&data);
        assert_eq!(groups.len(), 4);
        assert_eq!(groups[2].credit, "The Example Band feat. Guest");
        assert_eq!(pick_group(&groups, "Night Drive", "The Example Band").map(|g| g.id.as_str()), Some("rg-1"));
        assert_eq!(pick_group(&groups, "Night Drive", "Guest").map(|g| g.id.as_str()), Some("rg-1"));
        assert_eq!(pick_group(&groups, "Night Drive", "Nobody"), None);
        assert_eq!(pick_group(&groups, "Night Drive", "").map(|g| g.id.as_str()), Some("rg-other"));
        let artists = obj(r#"{"artists":[
                {"id":"x1","score":100,"name":"Mono"},
                {"id":"x2","score":100,"name":"MONO","aliases":[]},
                {"id":"y","score":100,"name":"Kenshi Yonezu","aliases":[{"name":"米津玄師"}]},
                {"id":"z","score":30,"name":"Mono"}
            ]}"#);
        assert_eq!(
            artists_named(&artists, "Mono"),
            vec!["x1".to_string(), "x2".into()],
            "two of the name: not certain"
        );
        assert_eq!(artists_named(&artists, "米津玄師"), vec!["y".to_string()], "found by an alias");
        let rels = obj(r#"{"relations":[{"type":"allmusic","url":{"resource":"https://www.allmusic.com/x"}},
                             {"type":"wikipedia","url":{"resource":"https://ja.wikipedia.org/wiki/%E5%A4%9C"}},
                             {"type":"wikidata","url":{"resource":"https://www.wikidata.org/wiki/Q42"}}]}"#);
        assert_eq!(
            url_links(&rels),
            Links { wikidata: Some("Q42".into()), wikipedia: vec![("ja".into(), "夜".into())] }
        );
    }

    #[test]
    fn wikimedia_answers_are_read() {
        let site = obj(
            r#"{"entities":{"Q1":{"id":"Q1","sitelinks":{"enwiki":{"site":"enwiki","title":"Night Drive (album)"}}}}}"#,
        );
        assert_eq!(sitelinks_of(&site, "Q1", &["ja", "en"]), vec![("en".to_string(), "Night Drive (album)".to_string())]);
        assert_eq!(sitelinks_of(&site, "Q1", &["ja"]), vec![]);
        let claims = obj(r#"{"claims":{"P18":[
                {"mainsnak":{"snaktype":"value","datavalue":{"value":"Old.jpg","type":"string"}},"rank":"deprecated"},
                {"mainsnak":{"snaktype":"value","datavalue":{"value":"Band 2019.jpg","type":"string"}},"rank":"normal"},
                {"mainsnak":{"snaktype":"value","datavalue":{"value":"Band 2024.jpg","type":"string"}},"rank":"preferred"}]}}"#);
        assert_eq!(image_of(&claims), Some("Band 2024.jpg".into()));
        assert_eq!(image_of(&obj(r#"{"claims":{}}"#)), None);
        let ex = obj(
            r#"{"batchcomplete":true,"query":{"pages":[{"pageid":7,"ns":0,"title":"Night Drive (album)","extract":"Night Drive is an album.\nIt was made."}]}}"#,
        );
        assert_eq!(
            article_of(&ex).map(|a| (a.intro, a.title)),
            Some(("Night Drive is an album.\nIt was made.".into(), "Night Drive (album)".into()))
        );
        assert_eq!(article_of(&obj(r#"{"query":{"pages":[{"ns":0,"title":"X","missing":true}]}}"#)), None);
        let img = obj(
            r#"{"query":{"pages":[{"ns":6,"title":"File:Band.jpg","imageinfo":[{"thumburl":"https://upload.example/960px-Band.jpg",
                "url":"https://upload.example/Band.jpg","descriptionurl":"https://commons.example/wiki/File:Band.jpg",
                "extmetadata":{"Artist":{"value":"<a href=\"//x\">Jane Doe</a>"},"LicenseShortName":{"value":"CC BY-SA 4.0"}}}]}]}}"#,
        );
        assert_eq!(
            commons_image_of(&img),
            Some(CommonsImage {
                url: "https://upload.example/960px-Band.jpg".into(),
                page: "https://commons.example/wiki/File:Band.jpg".into(),
                author: "Jane Doe".into(),
                licence: "CC BY-SA 4.0".into()
            })
        );
    }

    fn clients(answers: Vec<(&'static str, String)>) -> (MusicBrainzClient, WikiClient, Arc<Mutex<Vec<String>>>) {
        let seen = Arc::new(Mutex::new(vec![]));
        let mb = MusicBrainzClient::new("http://mb.test")
            .with_transport(fake(answers.clone(), seen.clone()))
            .with_clock(|| 0.0, |_| {})
            .with_min_interval(0.0);
        let wiki = WikiClient::new().with_transport(fake(answers, seen.clone())).with_min_gap(0.0);
        (mb, wiki, seen)
    }

    #[test]
    fn an_album_description_through_wikidata() {
        let src = Sources {
            musicbrainz: "http://mb.test".into(),
            wikidata: "http://wd.test/w/api.php".into(),
            commons: "http://c.test/w/api.php".into(),
            base: Some("http://wp.test".into()),
        };
        let answers = vec![
            ("/ws/2/release-group?", r#"{"release-groups":[{"id":"rg1","score":100,"title":"Night Drive","artist-credit":[{"name":"The Band","artist":{"id":"a1","name":"The Band"}}]}]}"#.to_string()),
            ("/ws/2/release-group/rg1?", r#"{"id":"rg1","relations":[{"type":"wikidata","url":{"resource":"https://www.wikidata.org/wiki/Q7"}}]}"#.to_string()),
            ("wd.test", r#"{"entities":{"Q7":{"sitelinks":{"enwiki":{"title":"Night Drive (album)"}}}}}"#.to_string()),
            ("/enwiki/w/api.php", r#"{"query":{"pages":[{"title":"Night Drive (album)","extract":"Night Drive is the second album by The Band.\n\nMore."}]}}"#.to_string()),
        ];
        let (mut mb, mut wiki, seen) = clients(answers);
        let (about, genres) = album_info(&mut mb, &mut wiki, &src, "Night Drive", "The Band", &["ja", "en"], false).unwrap();
        assert_eq!(genres, None, "not asked for");
        let got = about.unwrap();
        assert_eq!(got.text, "Night Drive is the second album by The Band.");
        assert_eq!((got.lang.as_str(), got.title.as_str()), ("en", "Night Drive (album)"));
        assert_eq!(got.url, "https://en.wikipedia.org/wiki/Night_Drive_(album)");
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 4, "{seen:?}");
        assert!(seen[0].contains("query=releasegroup%3A%22Night+Drive%22+AND+artist%3A%22The+Band%22"), "{}", seen[0]);
        assert!(seen[1].contains("inc=url-rels"), "{}", seen[1]);
        assert!(seen[2].contains("sitefilter=jawiki%7Cenwiki"), "{}", seen[2]);
        assert!(seen[3].contains("exintro=1") && seen[3].contains("titles=Night+Drive+%28album%29"), "{}", seen[3]);
        // no certain match: nothing more is asked
        let (mut mb, mut wiki, seen) = clients(vec![("/ws/2/release-group?", r#"{"release-groups":[]}"#.to_string())]);
        assert_eq!(album_info(&mut mb, &mut wiki, &src, "Night Drive", "The Band", &["en"], true), Ok((None, None)));
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    /// 2.65: the genres come with the description, in one request where one article has both; a
    /// Japanese article's links are turned into the English articles'.
    #[test]
    fn an_albums_genres_through_its_article() {
        let src = Sources {
            musicbrainz: "http://mb.test".into(),
            wikidata: "http://wd.test/w/api.php".into(),
            commons: "http://c.test/w/api.php".into(),
            base: Some("http://wp.test".into()),
        };
        let page = |title: &str, intro: &str, genre: &str| {
            let str_of = |t: &str| json::dumps(&Value::Str(t.into()), json::Style::COMPACT);
            let lead = str_of(&format!("{{{{Infobox album\n| name = {title}\n| genre = {genre}\n}}}}\n'''{title}''' is."));
            let (title, intro) = (str_of(title), str_of(intro));
            format!(r#"{{"query":{{"pages":[{{"title":{title},"extract":{intro},"revisions":[{{"slots":{{"main":{{"content":{lead}}}}}}}]}}]}}}}"#)
        };
        let found = |sites: &'static str| {
            vec![
                ("/ws/2/release-group?", r#"{"release-groups":[{"id":"rg1","score":100,"title":"Night Drive","artist-credit":[{"name":"The Band","artist":{"id":"a1","name":"The Band"}}]}]}"#.to_string()),
                ("/ws/2/release-group/rg1?", r#"{"id":"rg1","relations":[{"type":"wikidata","url":{"resource":"https://www.wikidata.org/wiki/Q7"}}]}"#.to_string()),
                ("wd.test", format!(r#"{{"entities":{{"Q7":{{"sitelinks":{{{sites}}}}}}}}}"#)),
            ]
        };
        let named = |label: &str, target: &str, english: bool| Named { label: label.into(), target: target.into(), english };
        // the app in English, and an English article: one request
        let mut answers = found(r#""enwiki":{"title":"Night Drive (album)"},"jawiki":{"title":"ナイト"}"#);
        answers.push(("/enwiki/", page("Night Drive (album)", "An album.", "[[Soul music|Soul]], [[funk]]")));
        let (mut mb, mut wiki, seen) = clients(answers.clone());
        let (about, genres) = album_info(&mut mb, &mut wiki, &src, "Night Drive", "The Band", &["en"], true).unwrap();
        assert_eq!(about.unwrap().text, "An album.");
        let genres = genres.unwrap();
        assert_eq!((genres.lang.as_str(), genres.title.as_str()), ("en", "Night Drive (album)"));
        assert_eq!(genres.names, vec![named("Soul", "Soul music", false), named("funk", "funk", false)]);
        let asked = seen.lock().unwrap().clone();
        assert_eq!(asked.len(), 4, "{asked:?}");
        assert!(asked[2].contains("sitefilter=enwiki%7Cjawiki"), "{}", asked[2]);
        assert!(asked[3].contains("prop=extracts%7Crevisions") && asked[3].contains("rvsection=0"), "{}", asked[3]);
        // the app in Japanese: the Japanese description, the English article's genres
        answers.push(("/jawiki/", page("ナイト", "アルバムである。", "[[ソウルミュージック]]")));
        let (mut mb, mut wiki, seen) = clients(answers);
        let (about, genres) = album_info(&mut mb, &mut wiki, &src, "Night Drive", "The Band", &["ja", "en"], true).unwrap();
        assert_eq!((about.unwrap().lang, genres.unwrap().lang), ("ja".to_string(), "en".to_string()));
        assert_eq!(seen.lock().unwrap().len(), 5);
        // a Japanese article only, the app in English: no description, but its genres
        let mut answers = found(r#""jawiki":{"title":"ナイト"}"#);
        answers.push(("prop=langlinks", r#"{"query":{"redirects":[{"from":"ソウル","to":"ソウルミュージック"}],"pages":[{"title":"ソウルミュージック","langlinks":[{"lang":"en","title":"Soul music"}]},{"title":"歌謡曲"}]}}"#.to_string()));
        answers.push(("/jawiki/", page("ナイト", "アルバムである。", "[[ソウル]]<br />[[歌謡曲]]、[[:en:City pop|シティ・ポップ]]")));
        let (mut mb, mut wiki, seen) = clients(answers.clone());
        let (about, genres) = album_info(&mut mb, &mut wiki, &src, "Night Drive", "The Band", &["en"], true).unwrap();
        assert_eq!(about, None);
        let genres = genres.unwrap();
        let want = vec![named("ソウル", "Soul music", true), named("歌謡曲", "歌謡曲", false), named("シティ・ポップ", "City pop", true)];
        assert_eq!((genres.lang.as_str(), &genres.names), ("ja", &want));
        let asked = seen.lock().unwrap().clone();
        assert_eq!(asked.len(), 5, "{asked:?}");
        assert!(asked[4].contains("lllang=en") && !asked[4].contains("City"), "{}", asked[4]);
        // an album whose article is known: MusicBrainz is not asked
        let (mut mb, mut wiki, seen) = clients(answers);
        assert_eq!(article_genres(&mut wiki, &src, "ja", "ナイト"), Ok(Some(genres.clone())));
        assert_eq!(seen.lock().unwrap().len(), 3);
        assert_eq!(album_info(&mut mb, &mut wiki, &src, "Night Drive", "Nobody", &["en"], true), Ok((None, None)));
        // the English article about it first
        let (_, mut wiki, seen) = clients(vec![
            ("prop=langlinks", r#"{"query":{"pages":[{"title":"ナイト","langlinks":[{"lang":"en","title":"Night Drive (album)"}]}]}}"#.to_string()),
            ("/enwiki/", page("Night Drive (album)", "An album.", "[[Funk]]")),
        ]);
        let english = article_genres(&mut wiki, &src, "ja", "ナイト").unwrap().unwrap();
        assert_eq!((english.lang.as_str(), &english.names), ("en", &vec![named("Funk", "Funk", false)]));
        assert_eq!(seen.lock().unwrap().len(), 2);
        // an article without a genre (a film's): none
        let (_, mut wiki, _) = clients(vec![("/enwiki/", r#"{"query":{"pages":[{"title":"X","extract":"A film.","revisions":[{"slots":{"main":{"content":"{{Infobox film|genre=Drama}}"}}}]}]}}"#.to_string())]);
        assert_eq!(article_genres(&mut wiki, &src, "en", "X"), Ok(None));
        // kept, and read back for the whole library
        let dir = std::env::temp_dir().join(format!("webinfo-genres-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = InfoStore::open(Some(&dir.join("library.sqlite"))).unwrap();
        let key = genres_key("The Band", "Night Drive (Deluxe)");
        assert_eq!(key, genres_key("the band", "Night Drive"));
        store.put(GENRES, &key, &Entry::genres(&genres, 5.0));
        store.put(GENRES, "none", &Entry::none(5.0));
        let all = store.album_genres();
        assert_eq!(all.len(), 1);
        let kept: Vec<(&str, &str)> = all[&key].iter().map(|g| (g.label.as_str(), g.target.as_str())).collect();
        assert_eq!(kept, [("ソウル", "Soul music"), ("歌謡曲", "歌謡曲"), ("シティ・ポップ", "City pop")]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_artist_description_and_photo() {
        let src = Sources {
            musicbrainz: "http://mb.test".into(),
            wikidata: "http://wd.test/w/api.php".into(),
            commons: "http://c.test/w/api.php".into(),
            base: Some("http://wp.test".into()),
        };
        let answers = vec![
            ("/ws/2/release-group?", r#"{"release-groups":[{"id":"rg1","score":100,"title":"Night Drive","artist-credit":[{"name":"The Band","artist":{"id":"a1","name":"The Band"}}]}]}"#.to_string()),
            ("/ws/2/artist/a1?", r#"{"id":"a1","relations":[{"type":"wikidata","url":{"resource":"https://www.wikidata.org/wiki/Q8"}}]}"#.to_string()),
            ("wbgetclaims", r#"{"claims":{}}"#.to_string()),
            ("wbgetentities", r#"{"entities":{"Q8":{"sitelinks":{"jawiki":{"title":"ザ・バンド"},"enwiki":{"title":"The Band"}}}}}"#.to_string()),
            ("/jawiki/w/api.php", r#"{"query":{"pages":[{"title":"ザ・バンド","extract":"ザ・バンドは、イギリスのバンドである。2010年に結成された。"}]}}"#.to_string()),
        ];
        let (mut mb, mut wiki, seen) = clients(answers);
        let got =
            artist_info(&mut mb, &mut wiki, &src, "The Band", &["Night Drive".into()], &[], &["ja", "en"]).unwrap().unwrap();
        assert_eq!(got.photo, None, "no image on Wikidata");
        let about = got.about.unwrap();
        assert_eq!(about.text, "ザ・バンドは、イギリスのバンドである。2010年に結成された。");
        assert_eq!((about.lang.as_str(), about.title.as_str()), ("ja", "ザ・バンド"));
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 5, "{seen:?}");
        assert!(seen[1].contains("/ws/2/artist/a1?") && seen[1].contains("inc=url-rels"), "{}", seen[1]);
        assert!(seen[2].contains("property=P18") && seen[2].contains("entity=Q8"), "{}", seen[2]);
        // an artist neither has: None
        let (mut mb, mut wiki, _) = clients(vec![
            ("/ws/2/release-group?", r#"{"release-groups":[{"id":"rg1","score":100,"title":"Night Drive","artist-credit":[{"name":"The Band","artist":{"id":"a1","name":"The Band"}}]}]}"#.to_string()),
            ("/ws/2/artist/a1?", r#"{"id":"a1","relations":[]}"#.to_string()),
        ]);
        assert_eq!(artist_info(&mut mb, &mut wiki, &src, "The Band", &["Night Drive".into()], &[], &["en"]), Ok(None));
    }

    #[test]
    fn an_artist_found_through_its_album_and_the_store() {
        let answers = vec![
            ("/ws/2/release-group?", r#"{"release-groups":[{"id":"rg1","score":100,"title":"Night Drive","artist-credit":[{"name":"The Band","artist":{"id":"a1","name":"The Band"}}]}]}"#.to_string()),
        ];
        let (mut mb, _, seen) = clients(answers);
        assert_eq!(find_artist(&mut mb, "The Band", &["Night Drive".into()], &[]), Ok(Some("a1".into())));
        assert_eq!(seen.lock().unwrap().len(), 1, "no artist search needed");
        // by name, only when one artist has it
        let (mut mb, _, _) = clients(vec![(
            "/ws/2/artist?",
            r#"{"artists":[{"id":"b1","score":100,"name":"Mono"},{"id":"b2","score":99,"name":"Mono"}]}"#.to_string(),
        )]);
        assert_eq!(find_artist(&mut mb, "Mono", &[], &[]), Ok(None));
        let (mut mb, _, _) = clients(vec![(
            "/ws/2/artist?",
            r#"{"artists":[{"id":"b1","score":100,"name":"Mono"},{"id":"b2","score":60,"name":"Monotone"}]}"#
                .to_string(),
        )]);
        assert_eq!(find_artist(&mut mb, "Mono", &[], &[]), Ok(Some("b1".into())));

        // 2.62: one of two artists with this name, a guest on another artist's album, is found
        // through the song, and never by the name alone
        let guest = [("Tonight (feat. Mono)".to_string(), "Planet (Deluxe)".to_string())];
        let recording = |title: &str| {
            format!(
                r#"{{"recordings":[{{"id":"r1","score":100,"title":"{title}","artist-credit":[{{"name":"Marrow","joinphrase":" feat. ","artist":{{"id":"m1","name":"Marrow"}}}},{{"name":"Mono","artist":{{"id":"b2","name":"Mono"}}}}]}}]}}"#
            )
        };
        for (title, want) in [("Tonight", Some("b2".to_string())), ("Tonight Again", None)] {
            let (mut mb, _, seen) = clients(vec![
                ("/ws/2/release-group?", r#"{"release-groups":[]}"#.to_string()),
                ("/ws/2/recording?", recording(title)),
            ]);
            assert_eq!(find_artist(&mut mb, "Mono", &["Planet (Deluxe)".into()], &guest), Ok(want));
            let seen = seen.lock().unwrap().clone();
            assert_eq!(seen.len(), 2, "{seen:?}");
            assert!(seen[1].contains("query=recording%3A%22tonight%22+AND+artist%3A%22Mono%22+AND+release%3A%22planet%22"), "{}", seen[1]);
        }

        let dir = std::env::temp_dir().join(format!("webinfo-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = InfoStore::open(Some(&dir.join("library.sqlite"))).unwrap();
        let key = album_key("The Band", "Night Drive", &["en"]);
        assert_eq!(store.get(ALBUM, &key, 1000.0), None);
        let info = About { text: "About it.".into(), lang: "en".into(), title: "T".into(), url: "u".into() };
        store.put(ALBUM, &key, &Entry::about(&info, 1000.0));
        assert_eq!(store.get(ALBUM, &key, 2000.0).map(|e| e.text), Some("About it.".into()));
        // nothing found: kept for RETRY_DAYS
        store.put(ARTIST, "nobody", &Entry::none(1000.0));
        assert_eq!(store.get(ARTIST, "nobody", 1000.0 + 86400.0).map(|e| e.found), Some(false));
        assert_eq!(store.get(ARTIST, "nobody", 1000.0 + (RETRY_DAYS + 1.0) * 86400.0), None);
        // a photo and a description, and the photo's file gone
        let photo =
            ArtistPhoto { png: b"\x89PNG...".to_vec(), author: "Jane".into(), licence: "CC0".into(), page: "p".into() };
        let about = About { text: "A band.".into(), lang: "en".into(), title: "The Band".into(), url: "w".into() };
        let akey = artist_key("The Band", &["en"]);
        let e = store.put_person(ARTIST, &akey, &ArtistInfo { photo: Some(photo.clone()), about: Some(about) }, 1000.0);
        assert_eq!(
            (e.text.as_str(), e.url.as_str(), e.page.as_str(), e.author.as_str()),
            ("A band.", "w", "p", "Jane")
        );
        assert_eq!(e.photo, photo_name(&akey));
        let path = store.photo_path(&e).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), photo.png);
        assert_eq!(store.get(ARTIST, &akey, 1001.0), Some(e));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(store.get(ARTIST, &akey, 1001.0), None, "looked up again");
        // a description without a photo
        let only = About { text: "Solo.".into(), ..Default::default() };
        let e = store.put_person(ARTIST, "solo", &ArtistInfo { photo: None, about: Some(only) }, 1000.0);
        assert!(e.found && e.photo.is_empty() && store.photo_path(&e).is_none());
        assert_eq!(store.get(ARTIST, "solo", 1001.0).map(|e| e.text), Some("Solo.".into()));
        assert_eq!(store.forget(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2.61: a composer is the person behind a work called as one of the songs, also when the
    /// search does not say who wrote it; else the only artist of that name.
    #[test]
    fn a_composer_found_through_a_song() {
        let songs = ["Night Song".to_string(), "Dawn".to_string(), "Never Asked".to_string()];
        let named = |rels: &str| format!(r#"{{"works":[{{"id":"w0","score":100,"title":"Night Song for Two","relations":[]}},{{"id":"w1","score":98,"title":"Night Song"{rels}}}]}}"#);
        let by = r#","relations":[{"type":"lyricist","artist":{"id":"p0","name":"Someone Else"}},{"type":"composer","artist":{"id":"p1","name":"Aki Mori"}}]"#;
        let (mut mb, _, seen) = clients(vec![("/ws/2/work?", named(by))]);
        assert_eq!(find_composer(&mut mb, "Aki Mori", &songs, false), Ok(Some("p1".into())));
        let asked = seen.lock().unwrap().clone();
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert!(asked[0].contains("query=work%3A%22Night+Song%22+AND+artist%3A%22Aki+Mori%22"), "{}", asked[0]);
        // the works are named without their writers: the work itself says them
        let (mut mb, _, seen) = clients(vec![
            ("/ws/2/work?", named("")),
            ("/ws/2/work/w1?", format!(r#"{{"id":"w1","title":"Night Song"{by}}}"#)),
        ]);
        assert_eq!(find_composer(&mut mb, "AKI MORI", &songs, false), Ok(Some("p1".into())));
        assert!(seen.lock().unwrap()[1].contains("inc=artist-rels"));
        // works by others only: two songs are tried, then the name, which one artist has
        let other = r#","relations":[{"type":"composer","artist":{"id":"p0","name":"Someone Else"}}]"#;
        let (mut mb, _, seen) = clients(vec![
            ("/ws/2/work?", named(other)),
            ("/ws/2/artist?", r#"{"artists":[{"id":"p7","score":100,"name":"Aki Mori"}]}"#.to_string()),
        ]);
        assert_eq!(find_composer(&mut mb, "Aki Mori", &songs, false), Ok(Some("p7".into())));
        assert_eq!(seen.lock().unwrap().len(), 3);
        // 2.62: one of two with the same name is never looked for by the name alone
        let (mut mb, _, seen) = clients(vec![
            ("/ws/2/work?", r#"{"works":[]}"#.to_string()),
            ("/ws/2/artist?", r#"{"artists":[{"id":"p7","score":100,"name":"Aki Mori"}]}"#.to_string()),
        ]);
        assert_eq!(find_composer(&mut mb, "Aki Mori", &songs, true), Ok(None));
        assert_eq!(seen.lock().unwrap().len(), 2);
        // its key and its photo's file are never an artist's of that name
        assert_ne!(composer_key("Aki Mori", &["en"]), artist_key("Aki Mori", &["en"]));
        assert_eq!(composer_key("Aki Mori", &["en"]), composer_key("aki mori", &["en"]));
        // what is found is what an artist's lookup finds
        let src = Sources {
            musicbrainz: "http://mb.test".into(),
            wikidata: "http://wd.test/w/api.php".into(),
            commons: "http://c.test/w/api.php".into(),
            base: Some("http://wp.test".into()),
        };
        let (mut mb, mut wiki, _) = clients(vec![
            ("/ws/2/work?", named(by)),
            ("/ws/2/artist/p1?", r#"{"id":"p1","relations":[{"type":"wikipedia","url":{"resource":"https://en.wikipedia.org/wiki/Aki_Mori"}}]}"#.to_string()),
            ("/enwiki/w/api.php", r#"{"query":{"pages":[{"title":"Aki Mori","extract":"Aki Mori is a composer."}]}}"#.to_string()),
        ]);
        let got = composer_info(&mut mb, &mut wiki, &src, "Aki Mori", &songs, false, &["en"]).unwrap().unwrap();
        assert_eq!((got.photo, got.about.unwrap().text), (None, "Aki Mori is a composer.".to_string()));
    }

    #[test]
    fn a_photo_the_user_chose() {
        let dir = std::env::temp_dir().join(format!("webinfo-chosen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // a picture FFmpeg makes: 64 x 32, made square
        let src = dir.join("pic.png");
        std::fs::create_dir_all(&dir).unwrap();
        let ok = crate::probe::command(crate::probe::tool("ffmpeg"))
            .args(["-v", "error", "-f", "lavfi", "-i", "color=c=blue:s=64x32", "-frames:v", "1"])
            .arg(&src)
            .status()
            .is_ok_and(|s| s.success());
        assert!(ok);
        let photos = dir.join(PHOTOS_DIR);
        assert_eq!(choose_photo(&photos, "The Band", b"not a picture"), Err(ChooseError::NotAPicture));
        choose_photo(&photos, "The Band", &std::fs::read(&src).unwrap()).unwrap();
        let path = chosen_path(&photos, "the band");
        let png = std::fs::read(&path).unwrap();
        // the PNG's IHDR: width and height at bytes 16..24
        let wh = |at: usize| u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]);
        assert!(png.starts_with(b"\x89PNG"));
        assert_eq!((wh(16), wh(20)), (PHOTO_PX, PHOTO_PX), "square, found by the name as names are compared");
        // forgetting the looked-up answers keeps it
        let store = InfoStore::open(Some(&dir.join("library.sqlite"))).unwrap();
        assert_eq!(store.dir, photos);
        std::fs::write(photos.join(photo_name("x")), b"looked up").unwrap();
        store.forget();
        assert!(path.is_file() && !photos.join(photo_name("x")).exists());
        assert!(forget_chosen(&photos, "The Band") && !path.exists());
        assert!(!forget_chosen(&photos, "The Band"));
        assert_eq!(photos_dir(Some(&dir.join("library.sqlite"))), photos);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wikimedia_is_asked_with_care() {
        // 429 with Retry-After: waited for, then answered; a long one ends the lookup
        let calls = Arc::new(Mutex::new(0usize));
        let c2 = calls.clone();
        let mut wiki = WikiClient::new().with_min_gap(0.0).with_transport(Box::new(
            move |_u: &str, _h: &[(&str, &str)], _t: f64| {
                let mut n = c2.lock().unwrap();
                *n += 1;
                if *n == 1 {
                    Ok((429, vec![("retry-after".to_string(), "0.05".to_string())], vec![]))
                } else {
                    Ok((200, vec![], b"{\"ok\":1}".to_vec()))
                }
            },
        ));
        let v = wiki.get_json("http://w.test/w/api.php", &[("action", "query")]).unwrap().unwrap();
        assert_eq!(v.get("ok").and_then(Value::as_i64), Some(1));
        assert_eq!(*calls.lock().unwrap(), 2);
        let mut wiki =
            WikiClient::new().with_min_gap(0.0).with_transport(Box::new(|_u: &str, _h: &[(&str, &str)], _t: f64| {
                Ok((429, vec![("retry-after".to_string(), "3600".to_string())], vec![]))
            }));
        assert!(
            matches!(wiki.get_json("http://w.test/w/api.php", &[]), Err(WebError::Failed(m)) if m.contains("busy"))
        );
        assert_eq!(wiki.requests, 1);
        // an API error is a failure, 404 is "none"
        let mut wiki =
            WikiClient::new().with_min_gap(0.0).with_transport(Box::new(|u: &str, _h: &[(&str, &str)], _t: f64| {
                if u.contains("missing") {
                    Ok((404, vec![], vec![]))
                } else {
                    Ok((200, vec![], br#"{"error":{"code":"x","info":"bad"}}"#.to_vec()))
                }
            }));
        assert!(matches!(wiki.get_json("http://w.test/w/api.php", &[]), Err(WebError::Failed(m)) if m.contains("bad")));
        assert_eq!(wiki.get_bytes("http://w.test/missing.jpg"), Ok(None));
        // the stop is heard while waiting
        let stop = Arc::new(AtomicBool::new(true));
        let mut wiki = WikiClient::new()
            .with_stop(stop)
            .with_transport(Box::new(|_u: &str, _h: &[(&str, &str)], _t: f64| Ok((200, vec![], vec![]))));
        assert_eq!(wiki.get_bytes("http://w.test/x"), Err(WebError::Stopped));
    }
}
